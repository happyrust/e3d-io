//! Allocation uses a pinned index and the bucket page read when it opens.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::engine::ReadOnlyEngine;
use crate::meta::bucket::BucketTable;
use crate::page::PageId;
use crate::refno::RefNo;

use super::TransactionError;

/// Whether page 1 contributed an allocation floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterUse {
    /// Byte-neutral optimization phase: keep the previous index-only policy.
    IndexOnly,
    /// Confirmed page-1 values are the first unused sequence numbers.
    NextAvailable,
    /// Counter interpretation is pending; only the index contributes.
    Unconfirmed,
    /// Page 1 is unavailable or malformed; only the index contributes.
    Unavailable,
}

/// The first allocation made in one extent, before the local counter advances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtentAllocationBasis {
    pub index_max_word1: Option<u32>,
    pub bucket_floor: Option<u32>,
    pub first_word1: u32,
}

/// The snapshot and policy used by this transaction's allocator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllocationBasis {
    pub index_session: u32,
    pub index_root: PageId,
    pub open_fast_path: bool,
    pub counter: CounterUse,
    pub bucket_error: Option<String>,
    pub extents: BTreeMap<u32, ExtentAllocationBasis>,
}

#[derive(Clone)]
pub(crate) struct Allocator {
    floors: BTreeMap<u32, u32>,
    next: HashMap<u32, u32>,
    /// Refnos a caller gives itself (`Transaction::insert_with_refno`): never
    /// minted.
    reserved: HashSet<RefNo>,
    pub(crate) basis: AllocationBasis,
    buckets: Buckets,
}

/// What `2GNE` (`0x5AF7480`) looks at to give a session its bucket (AF-60,
/// AF-61, `docs/evidence/2026-12-07-b3-new-extent.md`): page 1's entries in
/// page order with their claim words, and page 0's `NXTBKT` (word 12),
/// `OWNEXT` (word 6) and DBNO.
#[derive(Clone, Default)]
struct Buckets {
    /// `(extent word0, claim word)` in page order; `None` when page 1 does not
    /// read as a bucket table.
    entries: Option<Vec<(u32, u32)>>,
    /// Page 1 word 2, `2 + 3n`.
    table_end_word: u32,
    page_words: u32,
    nxtbkt: u32,
    ownext: u32,
    dbno: u32,
    /// The session's bucket, chosen at its first allocation.
    session: Option<u32>,
}

/// `OWNEXT` of a master file: no owning extract.
const NO_OWNING_EXTRACT: u32 = u32::MAX;
/// The largest bucket number an extent word holds.
const MAX_BUCKET: u32 = 0x1FFF;

/// Mutable part of automatic allocation. Bucket entries, floors and explicitly
/// reserved IDs cannot change during a declarative instruction.
pub(super) struct AllocationMark {
    session: Option<u32>,
    next: HashMap<u32, u32>,
    extents: BTreeMap<u32, ExtentAllocationBasis>,
}

impl Allocator {
    pub(super) fn mark(&self) -> AllocationMark {
        AllocationMark {
            session: self.buckets.session,
            next: self.next.clone(),
            extents: self.basis.extents.clone(),
        }
    }

    pub(super) fn restore(&mut self, mark: AllocationMark) {
        self.buckets.session = mark.session;
        self.next = mark.next;
        self.basis.extents = mark.extents;
    }

    pub(crate) fn open(engine: &mut ReadOnlyEngine) -> Result<Self, TransactionError> {
        let table = engine.read_page(1).map_err(|e| e.to_string()).and_then(BucketTable::parse);
        Ok(Self::from_table(engine, table))
    }

    /// Staging must use the physical page just read under the write lock.
    /// The engine may still cache the page from transaction open.
    pub(crate) fn for_stage(engine: &ReadOnlyEngine, page: Option<&[u8]>) -> Self {
        let table = page.ok_or_else(|| "missing page 1".to_owned()).and_then(BucketTable::parse);
        Self::from_table(engine, table)
    }

    fn from_table(engine: &ReadOnlyEngine, table: Result<BucketTable, String>) -> Self {
        let descriptor = engine.descriptor();
        let carried = descriptor.unparsed.bytes();
        let ownext = carried.get(24..28).map_or(NO_OWNING_EXTRACT, |w| u32::from_be_bytes(w.try_into().unwrap()));
        let mut buckets = Buckets {
            page_words: descriptor.page_size_words,
            nxtbkt: descriptor.session_page_no,
            ownext,
            dbno: descriptor.db_mark,
            ..Buckets::default()
        };
        let mut allocator = Self {
            floors: BTreeMap::new(),
            next: HashMap::new(),
            reserved: HashSet::new(),
            buckets: Buckets::default(),
            basis: AllocationBasis {
                index_session: engine.session().sesno,
                index_root: engine.index_root(),
                open_fast_path: true,
                counter: CounterUse::Unavailable,
                bucket_error: None,
                extents: BTreeMap::new(),
            },
        };
        match table {
            Err(error) => allocator.basis.bucket_error = Some(error),
            Ok(table) => {
                allocator.basis.counter = CounterUse::NextAvailable;
                buckets.table_end_word = (2 + 3 * table.entries.len()) as u32;
                buckets.entries = Some(table.entries.iter().map(|e| (e.extent_word0, e.extra)).collect());
                for entry in table.entries {
                    if allocator.floors.insert(entry.extent_word0, entry.next_word1).is_some() {
                        allocator.basis.counter = CounterUse::Unavailable;
                        allocator.basis.bucket_error = Some(format!("duplicate bucket extent {}", entry.extent_word0));
                        allocator.floors.clear();
                        buckets.entries = None;
                        break;
                    }
                }
            }
        }
        allocator.buckets = buckets;
        allocator
    }

    pub(crate) fn already_issued(&self, r: RefNo) -> bool {
        self.floors.get(&r.word0).is_some_and(|&next| r.word1 < next)
    }

    pub(crate) fn into_reserved(self) -> HashSet<RefNo> {
        self.reserved
    }

    /// The extent word0 this session numbers new elements in, as `2GNE` picks
    /// it at the session's first NEW: the first page-1 entry in page order no
    /// one claims (third word 0), else a new bucket numbered `NXTBKT`. `None`
    /// when page 1 does not read as a bucket table, which leaves the caller to
    /// its own choice. A new bucket is refused where E3D refuses one: an
    /// extract (`OWNEXT` set, 601), no bucket number left (504), no room on
    /// page 1 (514).
    pub(crate) fn session_bucket(&mut self) -> Result<Option<u32>, TransactionError> {
        let b = &mut self.buckets;
        if let Some(word0) = b.session {
            return Ok(Some(word0));
        }
        let Some(entries) = &b.entries else { return Ok(None) };
        if let Some(&(word0, _)) = entries.iter().find(|(_, claim)| *claim == 0) {
            b.session = Some(word0);
            return Ok(Some(word0));
        }
        let refuse = |detail: String| TransactionError::NoBucket { detail };
        if b.ownext != NO_OWNING_EXTRACT {
            return Err(refuse(format!("the database is an extract (OWNEXT {}), whose buckets its master gives", b.ownext as i32)));
        }
        if b.nxtbkt == 0 || b.nxtbkt > MAX_BUCKET {
            return Err(refuse(format!("NXTBKT {} is past the last bucket number {MAX_BUCKET}", b.nxtbkt)));
        }
        if b.table_end_word + 3 > b.page_words.saturating_sub(1) {
            return Err(refuse(format!("page 1 holds no more bucket entries ({} words used)", b.table_end_word)));
        }
        let word0 = (b.dbno & 0x1FFF) | ((b.nxtbkt | (b.dbno & 0x3E000)) << 13);
        // The entry and NXTBKT follow at the commit (`bucket::new_buckets`).
        b.session = Some(word0);
        Ok(Some(word0))
    }

    #[cfg(test)]
    fn open_with_rules(engine: &mut ReadOnlyEngine, rules: &crate::core_rules::RuleSet) -> Result<Self, TransactionError> {
        let bucket = engine.read_page(1).map_err(|e| e.to_string()).and_then(BucketTable::parse);
        let mut allocator = Self::open_with_order(engine, rules.index_order().is_some())?;
        match bucket {
            Err(error) => {
                allocator.basis.counter = CounterUse::Unavailable;
                allocator.basis.bucket_error = Some(error);
            }
            Ok(table) => match rules.counter_semantics() {
                Some(crate::core_rules::CounterSemantics::NextAvailable) => {
                    allocator.basis.counter = CounterUse::NextAvailable;
                    for entry in table.entries {
                        if allocator.floors.insert(entry.extent_word0, entry.next_word1).is_some() {
                            allocator.basis.counter = CounterUse::Unavailable;
                            allocator.basis.bucket_error = Some(format!("duplicate bucket extent {}", entry.extent_word0));
                            allocator.floors.clear();
                            break;
                        }
                    }
                }
                None => allocator.basis.counter = CounterUse::Unconfirmed,
            },
        }
        let eager: Vec<_> = allocator.basis.extents.iter().map(|(&word0, b)| (word0, b.index_max_word1)).collect();
        for (word0, max) in eager { allocator.seed(word0, max)?; }
        Ok(allocator)
    }

    #[cfg(test)]
    fn open_with_order(engine: &mut ReadOnlyEngine, lazy: bool) -> Result<Self, TransactionError> {
        let mut allocator = Self {
            floors: BTreeMap::new(),
            next: HashMap::new(),
            reserved: HashSet::new(),
            buckets: Buckets::default(),
            basis: AllocationBasis {
                index_session: engine.session().sesno,
                index_root: engine.index_root(),
                open_fast_path: lazy,
                counter: CounterUse::IndexOnly,
                bucket_error: None,
                extents: BTreeMap::new(),
            },
        };
        if !lazy {
            let mut max: BTreeMap<u32, u32> = BTreeMap::new();
            for element in engine.scan_elements(crate::engine::ScanTier::Header)? {
                let r = element?.refno;
                max.entry(r.word0).and_modify(|m| *m = (*m).max(r.word1)).or_insert(r.word1);
            }
            for (word0, max) in max { allocator.seed(word0, Some(max))?; }
        }
        Ok(allocator)
    }

    fn seed(&mut self, word0: u32, max: Option<u32>) -> Result<(), TransactionError> {
        let index_first = max.unwrap_or(0).checked_add(1).ok_or(TransactionError::RefnoExhausted { word0 })?;
        let floor = self.floors.get(&word0).copied();
        let first = index_first.max(floor.unwrap_or(0));
        self.next.insert(word0, first);
        self.basis.extents.insert(word0, ExtentAllocationBasis { index_max_word1: max, bucket_floor: floor, first_word1: first });
        Ok(())
    }

    /// The first extent page 1 keeps a counter for, in extent order.
    pub(crate) fn first_growing_extent(&self) -> Option<u32> {
        self.floors.keys().next().copied()
    }

    pub(crate) fn allocate(&mut self, engine: &mut ReadOnlyEngine, word0: u32) -> Result<RefNo, TransactionError> {
        if !self.next.contains_key(&word0) {
            let max = if self.basis.open_fast_path {
                let root = self.basis.index_root;
                let mut cursor = engine.index_cursor();
                let hit = match word0.checked_add(1) {
                    Some(next) => cursor.last_before(RefNo::new(next, 0)),
                    None => cursor.last(),
                }.map_err(|error| crate::error::E3dReaderError::IndexError { page_no: root.page, detail: error.to_string() })?;
                hit.filter(|r| r.refno.word0 == word0).map(|r| r.refno.word1)
            } else { None };
            self.seed(word0, max)?;
        }
        let next = self.next.get_mut(&word0).expect("extent seeded");
        loop {
            if (*next as i32) < 0 { return Err(TransactionError::RefnoExhausted { word0 }); }
            let refno = RefNo::new(word0, *next);
            *next = next.checked_add(1).ok_or(TransactionError::RefnoExhausted { word0 })?;
            if !self.reserved.contains(&refno) {
                return Ok(refno);
            }
        }
    }

    pub(crate) fn reserve(&mut self, refno: RefNo) {
        self.reserved.insert(refno);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_rules_choose_only_the_confirmed_sources() {
        use crate::core_rules::{RuleSet, Slot};
        let path = crate::sample_roots::ams000("ams8000_0001");
        if !path.exists() {
            eprintln!("skipped: fixture not installed: {}", path.display());
            return;
        }
        for (counter, order) in [(false, true), (true, false), (false, false)] {
            let mut rules = *RuleSet::confirmed();
            if !counter { rules.counter_semantics = Slot::Pending; }
            if !order { rules.index_order = Slot::Pending; }
            let mut engine = ReadOnlyEngine::open(&path).expect("required fixture");
            let mut alloc = Allocator::open_with_rules(&mut engine, &rules).unwrap();
            assert_eq!(alloc.basis.open_fast_path, order);
            assert_eq!(alloc.basis.counter, if counter { CounterUse::NextAvailable } else { CounterUse::Unconfirmed });
            assert_eq!(alloc.basis.extents.is_empty(), order);
            let r = alloc.allocate(&mut engine, 24384).unwrap();
            let basis = &alloc.basis.extents[&24384];
            let want = (basis.index_max_word1.unwrap() + 1).max(basis.bucket_floor.unwrap_or(0));
            assert_eq!(r.word1, want);
            assert_eq!(basis.bucket_floor.is_some(), counter);
        }
    }

    #[test]
    fn overflow_and_signed_limit_never_wrap() {
        let path = crate::sample_roots::ams000("ams8000_0001");
        if !path.exists() {
            eprintln!("skipped: fixture not installed: {}", path.display());
            return;
        }
        let mut engine = ReadOnlyEngine::open(&path).expect("required fixture");
        let mut alloc = Allocator::open_with_order(&mut engine, true).unwrap();
        assert!(matches!(alloc.seed(24384, Some(u32::MAX)), Err(TransactionError::RefnoExhausted { .. })));
        alloc.floors.insert(24384, i32::MAX as u32);
        alloc.seed(24384, None).unwrap();
        assert_eq!(alloc.allocate(&mut engine, 24384).unwrap().word1, i32::MAX as u32);
        assert!(matches!(alloc.allocate(&mut engine, 24384), Err(TransactionError::RefnoExhausted { .. })));
        assert_eq!(alloc.next[&24384], i32::MAX as u32 + 1);
    }

    #[test]
    fn unconfirmed_order_keeps_eager_scan_and_matches_lazy_numbers() {
        let path = crate::sample_roots::ams000("ams8000_0001");
        if !path.exists() {
            eprintln!("skipped: fixture not installed: {}", path.display());
            return;
        }
        let mut model = ReadOnlyEngine::open(&path).expect("required fixture");
        let mut maxima = BTreeMap::new();
        for (r, _, _) in model.indexed_refnos().unwrap() {
            maxima.entry(r.word0).and_modify(|m: &mut u32| *m = (*m).max(r.word1)).or_insert(r.word1);
        }
        let mut eager_engine = ReadOnlyEngine::open(&path).unwrap();
        let mut lazy_engine = ReadOnlyEngine::open(&path).unwrap();
        let mut eager = Allocator::open_with_order(&mut eager_engine, false).unwrap();
        let mut lazy = Allocator::open_with_order(&mut lazy_engine, true).unwrap();
        assert_eq!(eager.basis.extents.len(), maxima.len(), "fallback scans during open");
        assert!(lazy.basis.extents.is_empty(), "confirmed order defers extent seeks");
        maxima.insert(u32::MAX, 0);
        for (word0, max) in maxima {
            for i in 1..=3 {
                let expected = RefNo::new(word0, max + i);
                assert_eq!(eager.allocate(&mut eager_engine, word0).unwrap(), expected);
                assert_eq!(lazy.allocate(&mut lazy_engine, word0).unwrap(), expected);
            }
        }
    }
}
