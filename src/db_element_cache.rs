//! 池级（L2 64 分片）与线程局部（L1 512 槽）元素记录缓存状态机。
//!
//! 统一托管 `ParsedElement` 与 `ElementExtraction` 的双层缓存、单调 `epoch` 失效、
//! 近似条目上限淘汰与 `fork_retaining` 跨代共享计数；未开启缓存的池对所有读/写均直接跳过，
//! 不污染同线程 L1 槽位。

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, Weak};

use crate::db_element::DbElementError;
use crate::fast_hash::FxHashMap;
use crate::record::descriptor::ElementExtraction;
use crate::record::element::ParsedElement;
use crate::refno::RefNo;

const ELEMENT_CACHE_SHARDS: usize = 64;
const TLS_ELEM_SLOTS: usize = 512;
const TLS_DB_RING_SLOTS: usize = 8;

static NEXT_POOL_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_pool_id() -> u64 {
    NEXT_POOL_ID.fetch_add(1, Ordering::Relaxed)
}

/// 池级元素缓存快照（[`crate::DbSet::element_cache_stats`]）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ElementCacheStats {
    /// 已缓存的 `ParsedElement` 条数（与上限计数同一口径）。
    pub parsed_entries: usize,
    /// 已缓存的 `ElementExtraction` 条数。
    pub extraction_entries: usize,
    /// 两张表当前持有的近似字节数；每次询问现算，不随写入常驻累计。
    pub approx_bytes: usize,
    /// 生效中的条目上限（`0` = 不限或缓存未开启）。
    pub limit: usize,
}

#[derive(Default)]
struct ShardTables {
    parsed: FxHashMap<RefNo, Arc<ParsedElement>>,
    extraction: FxHashMap<RefNo, Arc<ElementExtraction>>,
}

#[repr(align(128))]
#[derive(Default)]
struct CacheShard(RwLock<ShardTables>);

struct ShardedDbCache {
    shards: [CacheShard; ELEMENT_CACHE_SHARDS],
    parsed_count: AtomicUsize,
}

impl Default for ShardedDbCache {
    fn default() -> Self {
        Self {
            shards: std::array::from_fn(|_| CacheShard::default()),
            parsed_count: AtomicUsize::new(0),
        }
    }
}

impl ShardedDbCache {
    #[inline]
    fn shard(&self, refno: RefNo) -> &RwLock<ShardTables> {
        let idx = (((refno.word1.wrapping_mul(2_654_435_761)) >> 26) as usize)
            & (ELEMENT_CACHE_SHARDS - 1);
        &self.shards[idx].0
    }
}

type DbCacheMap = FxHashMap<u32, Arc<ShardedDbCache>>;

#[derive(Clone)]
struct TlsDbSlot {
    pool_id: u64,
    epoch: u64,
    dbno: u32,
    cache: Weak<ShardedDbCache>,
}

struct TlsDbCacheRing {
    slots: [Option<TlsDbSlot>; TLS_DB_RING_SLOTS],
    next_evict: usize,
}

impl Default for TlsDbCacheRing {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            next_evict: 0,
        }
    }
}

#[derive(Clone)]
struct TlsElemSlot<T> {
    pool_id: u64,
    epoch: u64,
    refno: RefNo,
    val: Weak<T>,
}

struct TlsElemCache {
    parsed: Box<[Option<TlsElemSlot<ParsedElement>>; TLS_ELEM_SLOTS]>,
    extraction: Box<[Option<TlsElemSlot<ElementExtraction>>; TLS_ELEM_SLOTS]>,
}

impl Default for TlsElemCache {
    fn default() -> Self {
        Self {
            parsed: Box::new(std::array::from_fn(|_| None)),
            extraction: Box::new(std::array::from_fn(|_| None)),
        }
    }
}

#[inline]
fn tls_elem_slot_idx(refno: RefNo) -> usize {
    ((((refno.word1.wrapping_mul(2_654_435_761)) >> 16) ^ refno.word0) as usize)
        & (TLS_ELEM_SLOTS - 1)
}

thread_local! {
    static TLS_DB_CACHE: RefCell<TlsDbCacheRing> = RefCell::new(TlsDbCacheRing::default());
    static TLS_ELEM_CACHE: RefCell<TlsElemCache> = RefCell::new(TlsElemCache::default());
}

trait CacheValueKind: Sized {
    fn tls_slot(cache: &TlsElemCache, idx: usize) -> Option<&TlsElemSlot<Self>>;
    fn tls_slot_set(cache: &mut TlsElemCache, idx: usize, slot: TlsElemSlot<Self>);
    fn shard_map(tables: &ShardTables) -> &FxHashMap<RefNo, Arc<Self>>;
    fn shard_map_mut(tables: &mut ShardTables) -> &mut FxHashMap<RefNo, Arc<Self>>;
    fn on_new_insert(db_cache: &ShardedDbCache);
    fn checks_limit() -> bool;
}

impl CacheValueKind for ParsedElement {
    #[inline]
    fn tls_slot(cache: &TlsElemCache, idx: usize) -> Option<&TlsElemSlot<Self>> {
        cache.parsed[idx].as_ref()
    }

    #[inline]
    fn tls_slot_set(cache: &mut TlsElemCache, idx: usize, slot: TlsElemSlot<Self>) {
        cache.parsed[idx] = Some(slot);
    }

    #[inline]
    fn shard_map(tables: &ShardTables) -> &FxHashMap<RefNo, Arc<Self>> {
        &tables.parsed
    }

    #[inline]
    fn shard_map_mut(tables: &mut ShardTables) -> &mut FxHashMap<RefNo, Arc<Self>> {
        &mut tables.parsed
    }

    #[inline]
    fn on_new_insert(db_cache: &ShardedDbCache) {
        db_cache.parsed_count.fetch_add(1, Ordering::AcqRel);
    }

    #[inline]
    fn checks_limit() -> bool {
        true
    }
}

impl CacheValueKind for ElementExtraction {
    #[inline]
    fn tls_slot(cache: &TlsElemCache, idx: usize) -> Option<&TlsElemSlot<Self>> {
        cache.extraction[idx].as_ref()
    }

    #[inline]
    fn tls_slot_set(cache: &mut TlsElemCache, idx: usize, slot: TlsElemSlot<Self>) {
        cache.extraction[idx] = Some(slot);
    }

    #[inline]
    fn shard_map(tables: &ShardTables) -> &FxHashMap<RefNo, Arc<Self>> {
        &tables.extraction
    }

    #[inline]
    fn shard_map_mut(tables: &mut ShardTables) -> &mut FxHashMap<RefNo, Arc<Self>> {
        &mut tables.extraction
    }

    #[inline]
    fn on_new_insert(_db_cache: &ShardedDbCache) {}

    #[inline]
    fn checks_limit() -> bool {
        false
    }
}

/// 隔离于连接管理之外的纯内存元素记录缓存池。
pub(crate) struct ElementCachePool {
    pool_id: u64,
    epoch: AtomicU64,
    limit: usize,
    enabled: Option<RwLock<DbCacheMap>>,
}

impl ElementCachePool {
    pub(crate) fn disabled() -> Self {
        Self {
            pool_id: next_pool_id(),
            epoch: AtomicU64::new(0),
            limit: 0,
            enabled: None,
        }
    }

    pub(crate) fn enabled(limit: usize) -> Self {
        Self {
            pool_id: next_pool_id(),
            epoch: AtomicU64::new(0),
            limit,
            enabled: Some(RwLock::new(FxHashMap::default())),
        }
    }

    #[inline]
    pub(crate) fn pool_id(&self) -> u64 {
        self.pool_id
    }

    #[inline]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn fork_retaining(&self, keep_db: impl Fn(u32) -> bool) -> Result<Self, DbElementError> {
        let enabled = self
            .enabled
            .as_ref()
            .map(|cache| {
                let retained: DbCacheMap = cache
                    .read()
                    .map_err(|_| DbElementError::Poisoned)?
                    .iter()
                    .filter(|(dbno, _)| keep_db(**dbno))
                    .map(|(dbno, entries)| (*dbno, entries.clone()))
                    .collect();
                Ok::<_, DbElementError>(RwLock::new(retained))
            })
            .transpose()?;
        Ok(Self {
            pool_id: next_pool_id(),
            epoch: AtomicU64::new(0),
            limit: self.limit,
            enabled,
        })
    }

    pub(crate) fn invalidate_db(&self, dbno: u32) {
        if let Some(cache) = self.enabled.as_ref() {
            if let Ok(mut map) = cache.write() {
                map.remove(&dbno);
            }
        }
        self.epoch.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn clear(&self) {
        if let Some(cache) = self.enabled.as_ref() {
            if let Ok(mut map) = cache.write() {
                map.clear();
            }
        }
        self.epoch.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn cached_element_count(&self) -> usize {
        let Some(databases) = self.enabled.as_ref().and_then(|c| c.read().ok()) else {
            return 0;
        };
        databases
            .values()
            .map(|db_cache| db_cache.parsed_count.load(Ordering::Acquire))
            .sum()
    }

    pub(crate) fn stats(&self) -> ElementCacheStats {
        const SLOT: usize = std::mem::size_of::<RefNo>() + std::mem::size_of::<usize>() + 8;
        const ARC: usize = 2 * std::mem::size_of::<usize>();
        let mut stats = ElementCacheStats {
            limit: self.limit,
            ..ElementCacheStats::default()
        };
        let Some(databases) = self.enabled.as_ref().and_then(|c| c.read().ok()) else {
            return stats;
        };
        for shard_tables in databases
            .values()
            .flat_map(|db_cache| db_cache.shards.iter())
            .filter_map(|shard| shard.0.read().ok())
        {
            stats.parsed_entries += shard_tables.parsed.len();
            stats.extraction_entries += shard_tables.extraction.len();
            stats.approx_bytes += shard_tables
                .parsed
                .values()
                .map(|parsed| {
                    SLOT + ARC + std::mem::size_of::<ParsedElement>() + parsed.approx_heap_bytes()
                })
                .sum::<usize>();
            stats.approx_bytes += shard_tables
                .extraction
                .values()
                .map(|extraction| {
                    SLOT + ARC
                        + std::mem::size_of::<ElementExtraction>()
                        + extraction.approx_heap_bytes()
                })
                .sum::<usize>();
        }
        stats
    }

    #[inline]
    pub(crate) fn lookup_parsed(&self, refno: RefNo) -> Option<Arc<ParsedElement>> {
        self.lookup(refno)
    }

    #[inline]
    pub(crate) fn store_parsed(&self, refno: RefNo, parsed: Arc<ParsedElement>) {
        self.store(refno, parsed);
    }

    #[inline]
    pub(crate) fn lookup_extraction(&self, refno: RefNo) -> Option<Arc<ElementExtraction>> {
        self.lookup(refno)
    }

    #[inline]
    pub(crate) fn store_extraction(&self, refno: RefNo, extraction: Arc<ElementExtraction>) {
        self.store(refno, extraction);
    }

    fn db_cache_slow(&self, dbno: u32) -> Option<Arc<ShardedDbCache>> {
        let caches = self.enabled.as_ref()?;
        if let Some(cache) = caches.read().ok()?.get(&dbno) {
            return Some(cache.clone());
        }
        Some(caches.write().ok()?.entry(dbno).or_default().clone())
    }

    #[inline]
    fn with_db_cache<R>(
        &self,
        dbno: u32,
        epoch: u64,
        f: impl FnOnce(&ShardedDbCache) -> R,
    ) -> Option<R> {
        self.enabled.as_ref()?;
        let pool_id = self.pool_id;
        let mut f = Some(f);
        let fast = TLS_DB_CACHE.with(|cell| {
            let ring = cell.borrow();
            for slot in ring.slots.iter().flatten() {
                if slot.pool_id == pool_id && slot.epoch == epoch && slot.dbno == dbno {
                    if let Some(cache) = slot.cache.upgrade() {
                        return f.take().map(|cb| cb(&cache));
                    }
                }
            }
            None
        });
        if let Some(res) = fast {
            return Some(res);
        }
        let cache = self.db_cache_slow(dbno)?;
        if self.epoch.load(Ordering::Acquire) == epoch {
            TLS_DB_CACHE.with(|cell| {
                let mut ring = cell.borrow_mut();
                let entry = TlsDbSlot {
                    pool_id,
                    epoch,
                    dbno,
                    cache: Arc::downgrade(&cache),
                };
                if let Some(existing) = ring
                    .slots
                    .iter_mut()
                    .find_map(|s| s.as_mut().filter(|e| e.pool_id == pool_id && e.dbno == dbno))
                {
                    *existing = entry;
                } else {
                    let idx = ring.next_evict;
                    ring.next_evict = (idx + 1) & (TLS_DB_RING_SLOTS - 1);
                    ring.slots[idx] = Some(entry);
                }
            });
        }
        f.take().map(|cb| cb(&cache))
    }

    fn lookup<T: CacheValueKind>(&self, refno: RefNo) -> Option<Arc<T>> {
        self.enabled.as_ref()?;
        let epoch = self.epoch.load(Ordering::Acquire);
        let pool_id = self.pool_id;
        let idx = tls_elem_slot_idx(refno);
        let l1_hit = TLS_ELEM_CACHE.with(|cell| {
            let cache = cell.borrow();
            T::tls_slot(&cache, idx).and_then(|slot| {
                if slot.pool_id == pool_id && slot.epoch == epoch && slot.refno == refno {
                    slot.val.upgrade()
                } else {
                    None
                }
            })
        });
        if let Some(hit) = l1_hit {
            return Some(hit);
        }
        let shared = self.with_db_cache(refno.dbno(), epoch, |cache| {
            let shard = cache.shard(refno).read().ok()?;
            T::shard_map(&shard).get(&refno).cloned()
        })??;
        if self.epoch.load(Ordering::Acquire) == epoch {
            TLS_ELEM_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                T::tls_slot_set(
                    &mut cache,
                    idx,
                    TlsElemSlot {
                        pool_id,
                        epoch,
                        refno,
                        val: Arc::downgrade(&shared),
                    },
                );
            });
        }
        Some(shared)
    }

    fn store<T: CacheValueKind>(&self, refno: RefNo, value: Arc<T>) {
        if self.enabled.is_none() {
            return;
        }
        if T::checks_limit() && self.limit > 0 && self.cached_element_count() >= self.limit {
            self.clear();
        }
        let epoch = self.epoch.load(Ordering::Acquire);
        let pool_id = self.pool_id;
        let idx = tls_elem_slot_idx(refno);
        let weak = Arc::downgrade(&value);
        self.with_db_cache(refno.dbno(), epoch, |cache| {
            if let Ok(mut guard) = cache.shard(refno).write() {
                if T::shard_map_mut(&mut guard).insert(refno, value).is_none() {
                    T::on_new_insert(cache);
                }
            }
        });
        // Re-check epoch so concurrent `clear`/`invalidate_db` cannot leave stale entries in TLS L1.
        if self.epoch.load(Ordering::Acquire) == epoch {
            TLS_ELEM_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                T::tls_slot_set(
                    &mut cache,
                    idx,
                    TlsElemSlot {
                        pool_id,
                        epoch,
                        refno,
                        val: weak,
                    },
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::template::StorageLayout;
    use crate::record::text::TextFormat;

    fn make_refno(dbno: u32, elem: u32) -> RefNo {
        let low = dbno & 0x1FFF;
        let high = (dbno >> 13) << 26;
        RefNo::new(low | high | (1 << 13), elem)
    }

    fn dummy_parsed(refno: RefNo, impl_len_words: i32) -> Arc<ParsedElement> {
        Arc::new(ParsedElement {
            impl_len_words,
            refno,
            noun_hash: 1,
            owner: RefNo::new(0, 0),
            prefix_offset: 0,
            implicit_data: Vec::new(),
            members: Vec::new(),
            explicit_attributes: Vec::new(),
            record_end: 0,
            total_size: 44,
            text_format: TextFormat::Detect,
        })
    }

    fn dummy_extraction(refno: RefNo) -> Arc<ElementExtraction> {
        Arc::new(ElementExtraction {
            refno,
            owner: RefNo::new(0, 0),
            noun_hash: 1,
            noun_name: Some("BOX".to_owned()),
            implicit_word_count: 0,
            format_word_10: 0,
            layout: StorageLayout::Compact,
            attributes: Vec::new(),
            attr_index: Default::default(),
        })
    }

    #[test]
    fn tls_cache_drops_stale_weak_entries_and_overwrites_same_db_epoch() {
        let pool = ElementCachePool::enabled(2);
        let r1 = make_refno(7999, 1);
        let r2 = make_refno(7999, 2);
        pool.store_parsed(r1, dummy_parsed(r1, 10));
        let weak_first = Arc::downgrade(&pool.lookup_parsed(r1).expect("cached r1"));
        assert_eq!(weak_first.strong_count(), 1);

        pool.clear();
        assert_eq!(weak_first.strong_count(), 0);
        assert!(pool.lookup_parsed(r1).is_none());

        pool.store_parsed(r2, dummy_parsed(r2, 20));
        let weak_second = Arc::downgrade(&pool.lookup_parsed(r2).expect("cached r2"));
        assert_eq!(weak_second.strong_count(), 1);

        drop(pool);
        assert_eq!(weak_second.strong_count(), 0);
    }

    #[test]
    fn disabled_cache_never_evicts_other_pools_tls_l1_entries() {
        let cached_pool = ElementCachePool::enabled(0);
        let bare_pool = ElementCachePool::disabled();
        let r1 = make_refno(8101, 17);
        let p1 = dummy_parsed(r1, 42);
        let e1 = dummy_extraction(r1);
        cached_pool.store_parsed(r1, p1.clone());
        cached_pool.store_extraction(r1, e1.clone());

        bare_pool.store_parsed(r1, dummy_parsed(r1, 999));
        bare_pool.store_extraction(r1, dummy_extraction(r1));
        assert!(bare_pool.lookup_parsed(r1).is_none());
        assert!(bare_pool.lookup_extraction(r1).is_none());

        TLS_ELEM_CACHE.with(|cell| {
            let tls = cell.borrow();
            let idx = tls_elem_slot_idx(r1);
            let p_slot = tls.parsed[idx].as_ref().expect("L1 parsed intact");
            let e_slot = tls.extraction[idx].as_ref().expect("L1 extraction intact");
            assert_eq!(p_slot.pool_id, cached_pool.pool_id());
            assert_eq!(e_slot.pool_id, cached_pool.pool_id());
        });
        assert!(Arc::ptr_eq(&cached_pool.lookup_parsed(r1).unwrap(), &p1));
        assert!(Arc::ptr_eq(
            &cached_pool.lookup_extraction(r1).unwrap(),
            &e1
        ));
    }

    #[test]
    fn fork_retaining_keeps_shared_db_counts_consistent_and_isolates_invalidation() {
        let parent = ElementCachePool::enabled(0);
        let r_db1_a = make_refno(7001, 1);
        let r_db1_b = make_refno(7001, 2);
        let r_db2 = make_refno(7002, 1);

        parent.store_parsed(r_db1_a, dummy_parsed(r_db1_a, 1));
        parent.store_parsed(r_db1_b, dummy_parsed(r_db1_b, 2));
        parent.store_parsed(r_db2, dummy_parsed(r_db2, 3));
        assert_eq!(parent.cached_element_count(), 3);

        let child = parent.fork_retaining(|dbno| dbno == 7001).expect("fork");
        assert_eq!(child.cached_element_count(), 2);
        assert_eq!(child.epoch(), 0);

        let r_db1_c = make_refno(7001, 3);
        child.store_parsed(r_db1_c, dummy_parsed(r_db1_c, 4));
        assert_eq!(child.cached_element_count(), 3);
        assert_eq!(parent.cached_element_count(), 4);

        child.invalidate_db(7001);
        assert_eq!(child.cached_element_count(), 0);
        assert_eq!(child.epoch(), 1);
        assert!(child.lookup_parsed(r_db1_a).is_none());
        assert_eq!(parent.cached_element_count(), 4);
        assert!(parent.lookup_parsed(r_db1_a).is_some());
    }

    #[test]
    fn concurrent_clear_and_store_never_serves_stale_tls_entry() {
        let pool = Arc::new(ElementCachePool::enabled(0));
        let refnos: Vec<RefNo> = (1..=32).map(|i| make_refno(8200, i)).collect();

        std::thread::scope(|scope| {
            for worker in 0..4 {
                let pool = Arc::clone(&pool);
                let refnos = &refnos;
                scope.spawn(move || {
                    for round in 0..150 {
                        for &r in refnos {
                            pool.store_parsed(r, dummy_parsed(r, round));
                        }
                        if worker == 0 && round % 5 == 0 {
                            pool.clear();
                        }
                    }
                });
            }
        });

        pool.clear();
        for &r in &refnos {
            assert!(pool.lookup_parsed(r).is_none());
        }
    }
}
