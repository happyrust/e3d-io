//! 读取侧计数器：回答「同一个元素被重复取了多少次」，以及读路径实际做了多少
//! 开库、全树扫描和索引点查。
//!
//! [`DbElement`](crate::db_element::DbElement) 的 `parsed` / `extraction` 是**逐句柄**
//! 记忆化的（各一个 `OnceLock`），而 [`DbSet::element`](crate::db_element::DbSet::element)
//! 每次都造一个新句柄。于是同一个 refno 被两条路径拿到时，索引查找 + 记录读 + 解析
//! 会整套重做一遍——典型的重复源是 owner 链上溯（每个元素都把祖先重走一遍）与
//! 目录链走查（同一只目录件被成百上千个成员引用）。
//!
//! 这一层只统计，不改行为：命中一次加一个计数，未命中额外记耗时。判断「要不要给
//! `DbSet` 加共享解析缓存」靠的就是 miss/hit 比和 miss 耗时占比，不是感觉。
//!
//! 计数基于各线程私有的 128B 对齐槽位做无跨核乒乓累加，并通过全局 `RESET_BASE` 与
//! 线程退出归还实现零竞态的 [`reset`] / [`snapshot`]，不改任何读取行为。做区间基准时
//! 优先使用 [`ScopedReadStats`] 取差值。
//!
//! 除了计数，这里还有一件**按需开**的记录器：[`trace_element_reads`] 在当前线程上开一段
//! 作用域，作用域内每一个真被读到的元素（`parsed` / `extraction` 走到并读成功，不只是造了句柄）
//! 按首次读到的顺序记下 refno。它回答的不是「读了多少次」而是「读了**哪些**」——
//! e3d-model 用它给一次生成交出 `catalogue_visited`（gen-model ADR-064 D5 的对拍 oracle）。
//! 记录器是线程局部的：生成是同步 DFS，跨线程的读不属于这一次生成。没开作用域时每次读
//! 只多一次线程局部计数器的读取。

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::fast_hash::FxHashSet;
use crate::refno::RefNo;

const NUM_COUNTERS: usize = 13;
const IDX_PARSE_HITS: usize = 0;
const IDX_PARSE_SHARED_HITS: usize = 1;
const IDX_PARSE_MISSES: usize = 2;
const IDX_PARSE_NANOS: usize = 3;
const IDX_EXTRACT_HITS: usize = 4;
const IDX_EXTRACT_SHARED_HITS: usize = 5;
const IDX_EXTRACT_MISSES: usize = 6;
const IDX_EXTRACT_NANOS: usize = 7;
const IDX_ATTR_LOOKUPS: usize = 8;
const IDX_DATABASE_OPENS: usize = 9;
const IDX_SCAN_CALLS: usize = 10;
const IDX_SCANNED_ELEMENTS: usize = 11;
const IDX_INDEX_POINT_LOOKUPS: usize = 12;

static RETIRED_TOTALS: [AtomicU64; NUM_COUNTERS] = [const { AtomicU64::new(0) }; NUM_COUNTERS];
static RESET_BASE: [AtomicU64; NUM_COUNTERS] = [const { AtomicU64::new(0) }; NUM_COUNTERS];

/// 每个线程独享的 128B 对齐计数槽：本线程单写者做 relaxed load+store（零跨核缓存行乒乓与原子 RMW）。
#[repr(align(128))]
struct ThreadSlot {
    values: [AtomicU64; NUM_COUNTERS],
}

impl ThreadSlot {
    fn new() -> Self {
        Self {
            values: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    #[inline(always)]
    fn add(&self, idx: usize, delta: u64) {
        let cur = self.values[idx].load(Ordering::Relaxed);
        self.values[idx].store(cur.wrapping_add(delta), Ordering::Relaxed);
    }
}

fn all_slots() -> &'static Mutex<Vec<Arc<ThreadSlot>>> {
    static SLOTS: OnceLock<Mutex<Vec<Arc<ThreadSlot>>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(Vec::new()))
}

struct ThreadSlotHandle(Arc<ThreadSlot>);

impl Drop for ThreadSlotHandle {
    fn drop(&mut self) {
        if let Ok(mut list) = all_slots().lock() {
            list.retain(|entry| !Arc::ptr_eq(entry, &self.0));
            for i in 0..NUM_COUNTERS {
                let v = self.0.values[i].load(Ordering::Relaxed);
                if v != 0 {
                    RETIRED_TOTALS[i].fetch_add(v, Ordering::Relaxed);
                }
            }
        }
    }
}

fn register_thread_slot() -> ThreadSlotHandle {
    let slot = Arc::new(ThreadSlot::new());
    if let Ok(mut list) = all_slots().lock() {
        list.push(slot.clone());
    }
    ThreadSlotHandle(slot)
}

thread_local! {
    static THREAD_SLOT: ThreadSlotHandle = register_thread_slot();
}

#[inline(always)]
fn add_counter(idx: usize, delta: u64) {
    THREAD_SLOT.with(|handle| handle.0.add(idx, delta));
}

fn raw_totals() -> [u64; NUM_COUNTERS] {
    let mut totals = [0u64; NUM_COUNTERS];
    if let Ok(slots) = all_slots().lock() {
        for slot in slots.iter() {
            for (i, total) in totals.iter_mut().enumerate() {
                *total = total.wrapping_add(slot.values[i].load(Ordering::Relaxed));
            }
        }
        for (i, total) in totals.iter_mut().enumerate() {
            *total = total.wrapping_add(RETIRED_TOTALS[i].load(Ordering::Relaxed));
        }
    }
    totals
}

/// 某一刻的读取计数。差值用 [`ReadStats::delta_from`]，别自己相减——
/// 少减一项就得到一个看着像真的数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadStats {
    /// 句柄自己的 `OnceLock` 命中次数（零 I/O）。
    pub parse_hits: u64,
    /// 池级缓存命中次数（[`DbSet::with_element_cache`](crate::db_element::DbSet::with_element_cache)
    /// 打开时才可能非零）。它与 `parse_hits` 分开记：这一档正是「跨句柄的重复」，
    /// 合进去就看不出开关到底省了什么。
    pub parse_shared_hits: u64,
    /// 真去查索引 + 读记录 + 解析的次数。
    pub parse_misses: u64,
    /// 未命中路径的累计耗时（纳秒）。
    pub parse_nanos: u64,
    pub extract_hits: u64,
    pub extract_shared_hits: u64,
    pub extract_misses: u64,
    pub extract_nanos: u64,
    /// 按名字取属性的次数（[`DbElement::attribute`](crate::db_element::DbElement::attribute)
    /// 一族）。取到抽取件之后还要在名字表里找那一条，这一档量的是后半程。
    ///
    /// 2026-09-04 实测 ams8000 一次生成 104 万次，当时是顺序扫、平均比 9 个名字，
    /// 于是有了
    /// [`TemplateAttrIndex`](crate::record::descriptor::TemplateAttrIndex)。留着这个计数
    /// 是为了下次有人怀疑那张索引时，先看这个数还在不在同一个量级。
    pub attr_lookups: u64,
    /// 成功打开并冻结到一个会话的 [`ReadOnlyEngine`](crate::ReadOnlyEngine) 数。
    pub database_opens: u64,
    /// 调用 [`ReadOnlyEngine::scan_elements`](crate::ReadOnlyEngine::scan_elements) 的次数。
    pub scan_calls: u64,
    /// `ElementScan` 真正被迭代过的条目数；只创建扫描器而不消费时保持为零。
    pub scanned_elements: u64,
    /// 通过 [`ReadOnlyEngine::search_index`](crate::ReadOnlyEngine::search_index)
    /// 发起的 B+tree 单点查找数，命中与未命中都计。
    pub index_point_lookups: u64,
}

impl ReadStats {
    pub fn parse_time(&self) -> Duration {
        Duration::from_nanos(self.parse_nanos)
    }

    pub fn extract_time(&self) -> Duration {
        Duration::from_nanos(self.extract_nanos)
    }

    /// 本区间的增量。全局计数器是进程级的，跨库或跨阶段比较一律走这个。
    pub fn delta_from(&self, earlier: ReadStats) -> ReadStats {
        ReadStats {
            parse_hits: self.parse_hits.saturating_sub(earlier.parse_hits),
            parse_shared_hits: self
                .parse_shared_hits
                .saturating_sub(earlier.parse_shared_hits),
            parse_misses: self.parse_misses.saturating_sub(earlier.parse_misses),
            parse_nanos: self.parse_nanos.saturating_sub(earlier.parse_nanos),
            extract_hits: self.extract_hits.saturating_sub(earlier.extract_hits),
            extract_shared_hits: self
                .extract_shared_hits
                .saturating_sub(earlier.extract_shared_hits),
            extract_misses: self.extract_misses.saturating_sub(earlier.extract_misses),
            extract_nanos: self.extract_nanos.saturating_sub(earlier.extract_nanos),
            attr_lookups: self.attr_lookups.saturating_sub(earlier.attr_lookups),
            database_opens: self.database_opens.saturating_sub(earlier.database_opens),
            scan_calls: self.scan_calls.saturating_sub(earlier.scan_calls),
            scanned_elements: self
                .scanned_elements
                .saturating_sub(earlier.scanned_elements),
            index_point_lookups: self
                .index_point_lookups
                .saturating_sub(earlier.index_point_lookups),
        }
    }

    /// 一行摘要，直接进日志。
    pub fn summary(&self) -> String {
        format!(
            "parse hit={} shared={} miss={} {}ms | extract hit={} shared={} miss={} {}ms | \
             attr lookups={} | db opens={} scans={} scanned elements={} point lookups={}",
            self.parse_hits,
            self.parse_shared_hits,
            self.parse_misses,
            self.parse_time().as_millis(),
            self.extract_hits,
            self.extract_shared_hits,
            self.extract_misses,
            self.extract_time().as_millis(),
            self.attr_lookups,
            self.database_opens,
            self.scan_calls,
            self.scanned_elements,
            self.index_point_lookups,
        )
    }
}

pub fn snapshot() -> ReadStats {
    let raw = raw_totals();
    let mut totals = [0u64; NUM_COUNTERS];
    for i in 0..NUM_COUNTERS {
        totals[i] = raw[i].wrapping_sub(RESET_BASE[i].load(Ordering::Relaxed));
    }
    ReadStats {
        parse_hits: totals[IDX_PARSE_HITS],
        parse_shared_hits: totals[IDX_PARSE_SHARED_HITS],
        parse_misses: totals[IDX_PARSE_MISSES],
        parse_nanos: totals[IDX_PARSE_NANOS],
        extract_hits: totals[IDX_EXTRACT_HITS],
        extract_shared_hits: totals[IDX_EXTRACT_SHARED_HITS],
        extract_misses: totals[IDX_EXTRACT_MISSES],
        extract_nanos: totals[IDX_EXTRACT_NANOS],
        attr_lookups: totals[IDX_ATTR_LOOKUPS],
        database_opens: totals[IDX_DATABASE_OPENS],
        scan_calls: totals[IDX_SCAN_CALLS],
        scanned_elements: totals[IDX_SCANNED_ELEMENTS],
        index_point_lookups: totals[IDX_INDEX_POINT_LOOKUPS],
    }
}

/// Captures a baseline [`ReadStats`] snapshot and computes deltas without
/// resetting the process-global counters.
#[derive(Debug, Clone, Copy)]
pub struct ScopedReadStats {
    start: ReadStats,
}

impl ScopedReadStats {
    /// Captures the current global counters as the interval baseline.
    pub fn start() -> Self {
        Self { start: snapshot() }
    }

    /// Returns the delta accumulated since [`Self::start`] without consuming
    /// the scope.
    pub fn elapsed(&self) -> ReadStats {
        snapshot().delta_from(self.start)
    }

    /// Consumes the scope and returns the delta accumulated since [`Self::start`].
    pub fn finish(self) -> ReadStats {
        self.elapsed()
    }
}

/// 清零。基准跑之间用；生产路径不调。
pub fn reset() {
    let raw = raw_totals();
    for (i, base) in raw.into_iter().enumerate() {
        RESET_BASE[i].store(base, Ordering::Relaxed);
    }
}

pub(crate) fn note_parse_hit() {
    add_counter(IDX_PARSE_HITS, 1);
}

pub(crate) fn note_parse_shared_hit() {
    add_counter(IDX_PARSE_SHARED_HITS, 1);
}

pub(crate) fn note_extract_shared_hit() {
    add_counter(IDX_EXTRACT_SHARED_HITS, 1);
}

pub(crate) fn note_parse_miss(elapsed: Duration) {
    let nanos = elapsed.as_nanos() as u64;
    THREAD_SLOT.with(|slot| {
        slot.0.add(IDX_PARSE_MISSES, 1);
        slot.0.add(IDX_PARSE_NANOS, nanos);
    });
}

pub(crate) fn note_extract_hit() {
    add_counter(IDX_EXTRACT_HITS, 1);
}

pub(crate) fn note_extract_miss(elapsed: Duration) {
    let nanos = elapsed.as_nanos() as u64;
    THREAD_SLOT.with(|slot| {
        slot.0.add(IDX_EXTRACT_MISSES, 1);
        slot.0.add(IDX_EXTRACT_NANOS, nanos);
    });
}

/// 一次按名字取属性。
pub(crate) fn note_attr_lookup() {
    add_counter(IDX_ATTR_LOOKUPS, 1);
}

/// 一个引擎已成功打开，并冻结到了请求的会话。
pub(crate) fn note_database_open() {
    add_counter(IDX_DATABASE_OPENS, 1);
}

/// 一次全树元素扫描已被请求。
pub(crate) fn note_scan_call() {
    add_counter(IDX_SCAN_CALLS, 1);
}

/// 扫描器消费了一条索引项；记录读失败也算扫描成本。
pub(crate) fn note_scanned_element() {
    add_counter(IDX_SCANNED_ELEMENTS, 1);
}

/// 一次 B+tree 单元素定位已被请求。
pub(crate) fn note_index_point_lookup() {
    add_counter(IDX_INDEX_POINT_LOOKUPS, 1);
}

// ---- 按需开的「读了哪些元素」记录器（线程局部、可嵌套） ---------------------

/// 一层作用域：去重集 + 首次读到的顺序。
struct TraceFrame {
    seen: FxHashSet<RefNo>,
    order: Vec<RefNo>,
    last_refno: Option<RefNo>,
    propagate_to_outer: bool,
}

impl TraceFrame {
    fn new(propagate_to_outer: bool) -> Self {
        Self {
            seen: FxHashSet::default(),
            order: Vec::new(),
            last_refno: None,
            propagate_to_outer,
        }
    }
}

thread_local! {
    /// 打开着的作用域数。读路径先看它，为零就一个字都不记——记录器关着时的全部开销。
    static TRACE_DEPTH: Cell<usize> = const { Cell::new(0) };
    /// 作用域栈，最内层在末尾。嵌套时一次读记进**每一层**：外层要的是它整段里读过的全部元素，
    /// 内层开过一段不该把这些读从外层的账上拿走。
    static TRACE_FRAMES: RefCell<Vec<TraceFrame>> = const { RefCell::new(Vec::new()) };
}

/// 一段正在记录的作用域。用 [`ReadTrace::finish`] 收账；直接 drop 则丢掉这一层的记录
/// （`?` 早退的路径不会留下一层挂着的作用域）。
///
/// 作用域**按后开先收**配对——它们是一个栈；乱序收账在 debug 构建里断言，release 下
/// 收的是最内层那一层。
#[must_use = "不 finish 就拿不到读到的元素；只想开关请别调这个函数"]
pub struct ReadTrace {
    /// 开这一层时的栈深（1 起），收账时核对配对。
    depth: usize,
}

/// 在当前线程开一段「记录读到的元素」作用域。
///
/// 记的是**读成功**的元素：[`DbElement::parsed`](crate::db_element::DbElement::parsed) 或
/// [`DbElement::extraction`](crate::db_element::DbElement::extraction) 走到并回了 `Ok`——包括句柄级
/// 与池级缓存命中的那几次（缓存命中仍是一次读，只是没花 I/O）；只造了句柄
/// （[`DbSet::element`](crate::db_element::DbSet::element) / `get_element`）没读它的不算，
/// 索引里没有的 refno（悬空引用，`NotFound`）也不算——它不是一个元素。
fn push_trace_frame(propagate_to_outer: bool) -> ReadTrace {
    let depth = TRACE_FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        frames.push(TraceFrame::new(propagate_to_outer));
        frames.len()
    });
    TRACE_DEPTH.with(|d| d.set(depth));
    ReadTrace { depth }
}

pub fn trace_element_reads() -> ReadTrace {
    push_trace_frame(true)
}

/// 在当前线程开一段隔离的「记录读到的元素」作用域，不向更外层作用域传播。
pub fn trace_element_reads_isolated() -> ReadTrace {
    push_trace_frame(false)
}

/// 当前线程是否开启了元素读追踪作用域。
#[inline]
pub fn is_tracing_element_reads() -> bool {
    TRACE_DEPTH.with(|d| d.get() > 0)
}

impl ReadTrace {
    /// 收账：这一层作用域内读到的元素，按首次读到的顺序去重。
    pub fn finish(self) -> Vec<RefNo> {
        let frame = TRACE_FRAMES.with(|frames| {
            let mut frames = frames.borrow_mut();
            debug_assert_eq!(
                frames.len(),
                self.depth,
                "ReadTrace 收账顺序乱了：作用域是一个栈，后开的先收"
            );
            frames.pop()
        });
        TRACE_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        // 栈已经弹过了，drop 不能再弹一次。
        std::mem::forget(self);
        frame.map(|frame| frame.order).unwrap_or_default()
    }
}

impl Drop for ReadTrace {
    fn drop(&mut self) {
        TRACE_FRAMES.with(|frames| {
            let mut frames = frames.borrow_mut();
            debug_assert_eq!(
                frames.len(),
                self.depth,
                "ReadTrace 丢弃顺序乱了：作用域是一个栈，后开的先丢"
            );
            frames.pop();
        });
        TRACE_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// 一个元素真被读到了（`parsed` / `extraction` 的入口）。没开作用域时只读一次线程局部计数器。
pub(crate) fn note_element_read(refno: RefNo) {
    if TRACE_DEPTH.with(|d| d.get()) == 0 {
        return;
    }
    TRACE_FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        if let Some(top) = frames.last() {
            if top.last_refno == Some(refno) {
                return;
            }
        }
        for frame in frames.iter_mut().rev() {
            frame.last_refno = Some(refno);
            if frame.seen.insert(refno) {
                frame.order.push(refno);
            }
            if !frame.propagate_to_outer {
                break;
            }
        }
    });
}

/// 按原顺序把子任务捕获的元素读轨迹合并写入当前线程活动的追踪栈。
pub fn replay_element_reads(reads: &[RefNo]) {
    if TRACE_DEPTH.with(|d| d.get()) == 0 {
        return;
    }
    for &refno in reads {
        note_element_read(refno);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 差值只认区间内的增量：跨阶段比较全靠它，自己相减少一项就得到假数。
    #[test]
    fn delta_reports_only_the_interval() {
        let earlier = ReadStats {
            parse_hits: 10,
            parse_shared_hits: 2,
            parse_misses: 3,
            parse_nanos: 500,
            extract_hits: 1,
            extract_shared_hits: 0,
            extract_misses: 1,
            extract_nanos: 100,
            attr_lookups: 4,
            database_opens: 1,
            scan_calls: 2,
            scanned_elements: 50,
            index_point_lookups: 3,
        };
        let later = ReadStats {
            parse_hits: 25,
            parse_shared_hits: 9,
            parse_misses: 8,
            parse_nanos: 1500,
            extract_hits: 4,
            extract_shared_hits: 6,
            extract_misses: 2,
            extract_nanos: 350,
            attr_lookups: 30,
            database_opens: 5,
            scan_calls: 7,
            scanned_elements: 80,
            index_point_lookups: 11,
        };
        let delta = later.delta_from(earlier);
        assert_eq!(delta.parse_hits, 15);
        assert_eq!(delta.parse_shared_hits, 7);
        assert_eq!(delta.extract_shared_hits, 6);
        assert_eq!(delta.parse_misses, 5);
        assert_eq!(delta.parse_nanos, 1000);
        assert_eq!(delta.extract_hits, 3);
        assert_eq!(delta.extract_misses, 1);
        assert_eq!(delta.extract_nanos, 250);
        assert_eq!(delta.attr_lookups, 26);
        assert_eq!(delta.database_opens, 4);
        assert_eq!(delta.scan_calls, 5);
        assert_eq!(delta.scanned_elements, 30);
        assert_eq!(delta.index_point_lookups, 8);
    }

    fn refno(dbno: u32, word1: u32) -> RefNo {
        RefNo::new(dbno, word1)
    }

    /// 作用域内的读按首次顺序去重；作用域外的读一个都不记；嵌套时内层的读同时记进外层。
    #[test]
    fn a_trace_records_each_read_once_in_first_seen_order_and_nests() {
        note_element_read(refno(7000, 1)); // 没开作用域：不记
        let outer = trace_element_reads();
        note_element_read(refno(8000, 10));
        note_element_read(refno(7000, 2));
        note_element_read(refno(8000, 10)); // 重复读只记一次
        let inner = trace_element_reads();
        note_element_read(refno(7000, 3));
        note_element_read(refno(7000, 2)); // 外层已见、内层首次
        assert_eq!(inner.finish(), vec![refno(7000, 3), refno(7000, 2)]);
        note_element_read(refno(7000, 4));
        assert_eq!(
            outer.finish(),
            vec![
                refno(8000, 10),
                refno(7000, 2),
                refno(7000, 3),
                refno(7000, 4)
            ]
        );
        // 全部收完之后又回到「不记」。
        note_element_read(refno(7000, 5));
        assert_eq!(TRACE_DEPTH.with(|d| d.get()), 0);
        assert!(TRACE_FRAMES.with(|frames| frames.borrow().is_empty()));
    }

    /// `?` 早退把作用域直接 drop 掉：那一层的记录丢弃、栈弹回，外层不受影响。
    #[test]
    fn dropping_a_trace_unwinds_its_frame_without_touching_the_outer_one() {
        let outer = trace_element_reads();
        {
            let _inner = trace_element_reads();
            note_element_read(refno(7000, 9));
        }
        assert_eq!(TRACE_DEPTH.with(|d| d.get()), 1);
        note_element_read(refno(7000, 8));
        assert_eq!(outer.finish(), vec![refno(7000, 9), refno(7000, 8)]);
        assert_eq!(TRACE_DEPTH.with(|d| d.get()), 0);
    }

    #[test]
    fn isolated_trace_does_not_leak_to_outer_frame() {
        let outer = trace_element_reads();
        note_element_read(refno(7000, 1));
        {
            let isolated = trace_element_reads_isolated();
            note_element_read(refno(8000, 2));
            let inner = trace_element_reads();
            note_element_read(refno(8000, 3));
            assert_eq!(inner.finish(), vec![refno(8000, 3)]);
            assert_eq!(isolated.finish(), vec![refno(8000, 2), refno(8000, 3)]);
        }
        note_element_read(refno(7000, 4));
        assert_eq!(outer.finish(), vec![refno(7000, 1), refno(7000, 4)]);
        assert_eq!(TRACE_DEPTH.with(|d| d.get()), 0);
    }

    #[test]
    fn replay_merges_reads_in_order_and_respects_outer_propagation() {
        let outer = trace_element_reads();
        note_element_read(refno(7000, 1));
        {
            let isolated = trace_element_reads_isolated();
            let worker_a = vec![refno(8000, 1), refno(8000, 2), refno(8000, 1)];
            let worker_b = vec![refno(8000, 2), refno(8000, 3)];
            replay_element_reads(&worker_a);
            replay_element_reads(&worker_b);
            assert_eq!(
                isolated.finish(),
                vec![refno(8000, 1), refno(8000, 2), refno(8000, 3)]
            );
        }
        let inner = trace_element_reads();
        replay_element_reads(&[refno(7000, 2), refno(7000, 1), refno(7000, 3)]);
        assert_eq!(
            inner.finish(),
            vec![refno(7000, 2), refno(7000, 1), refno(7000, 3)]
        );
        assert_eq!(
            outer.finish(),
            vec![refno(7000, 1), refno(7000, 2), refno(7000, 3)]
        );
        assert_eq!(TRACE_DEPTH.with(|d| d.get()), 0);
    }

    /// 计数器是进程全局的，别的用例先跑过就会让差值为负——饱和减是刻意的。
    #[test]
    fn a_reversed_interval_saturates_instead_of_wrapping() {
        let later = ReadStats {
            parse_hits: 1,
            ..Default::default()
        };
        assert_eq!(
            later
                .delta_from(ReadStats {
                    parse_hits: 9,
                    ..Default::default()
                })
                .parse_hits,
            0
        );
    }

    #[test]
    fn scoped_read_stats_tracks_deltas_without_resetting() {
        let baseline = ScopedReadStats::start();
        note_parse_hit();
        note_database_open();
        let mid = baseline.elapsed();
        assert!(mid.parse_hits >= 1);
        assert!(mid.database_opens >= 1);
        note_attr_lookup();
        let end = baseline.finish();
        assert!(end.parse_hits >= mid.parse_hits);
        assert!(end.attr_lookups >= 1);
    }

    #[test]
    fn thread_exit_retires_counts_and_retires_slot_without_reset_race() {
        let base = ScopedReadStats::start();
        let handle = std::thread::spawn(|| {
            for _ in 0..50 {
                note_parse_hit();
                note_attr_lookup();
            }
        });
        handle.join().unwrap();
        let after_join = base.elapsed();
        assert!(after_join.parse_hits >= 50);
        assert!(after_join.attr_lookups >= 50);
    }
}
