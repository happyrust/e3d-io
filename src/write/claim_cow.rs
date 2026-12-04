//! Copy-on-write edits to the `(5, 7618377)` claim tree — the primary-element
//! session index ([`crate::index::claim`], `docs/plans/2026-09-20-dabacon-write-plan.md`
//! §7 CLAIM, A3a.6 `sub_5B0C760`).
//!
//! The tree is the refno index's page shape with a different value: a 2-dword
//! refno key and a 2-dword `(owner, session)` value, page type 5, the name
//! hash `7618377` in word 1. So this is [`super::index_cow`]'s copy-on-write —
//! copy the root-to-leaf path, append fresh page numbers, leave every other
//! subtree alone, split an overflowing page at the median and grow a root above
//! a split root — but the leaf value is the two claim words rather than a
//! packed record address, and a key may be updated in place (a primary's
//! session is bumped) as well as inserted or removed.
//!
//! An insert of a key already present updates it, and a delete of a key that is
//! not there is nothing to do — the tolerances `sub_5B0C760` keeps through the
//! claims manager's 529/534 (`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md`
//! A3a.6).

use super::btree_cow::{
    rewrite_btree, split_fixed, BTreeTable, DecodedNode, PageBuf, PageIo, HEADER_DWORDS,
    SENTINEL_WORD, TABLE_PAGE_TYPE,
};
use crate::index::claim::{decode_page as decode_claim_page, ClaimPageError, ClaimSlot};
use crate::index::cmp_refno;
use crate::meta::constants::DATA_PAGE_MAIN;
use crate::page::PageId;
use crate::refno::RefNo;

const ENTRY_DWORDS: usize = 4;
const CHILD_ENTRY_DWORDS: usize = 4;

/// What a [`ClaimEdit`] does to its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimEditKind {
    /// File `(owner, session)` for the primary, or update it if already there
    /// — a newly created primary.
    Set { owner: u32, session: u32 },
    /// Set an *existing* primary's session, keeping its owner; a key that is
    /// not there is nothing to do (the claims manager's 534). This is the bump
    /// a touched primary gets, which must not conjure a claim for a primary the
    /// tree never held.
    Refresh { session: u32 },
    /// Remove the primary's claim; a key that is not there is nothing to do.
    Remove,
}

/// One change to the claim tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimEdit {
    pub refno: RefNo,
    pub kind: ClaimEditKind,
}

/// The new tree: its root and every page the rewrite produced.
#[derive(Debug)]
pub struct ClaimRewrite {
    pub root: PageId,
    pub pages: Vec<(u32, Vec<u8>)>,
}

#[derive(Debug, thiserror::Error)]
pub enum ClaimCowError {
    #[error("claim page {page_no} could not be read: {detail}")]
    Unreadable { page_no: u32, detail: String },
    #[error("claim page {page_no} is page type {found}, expected {TABLE_PAGE_TYPE}")]
    NotATablePage { page_no: u32, found: u32 },
    #[error("page {page_no} belongs to table {found}, expected {expected} for the claim tree")]
    WrongTable { page_no: u32, found: u32, expected: u32 },
    #[error("claim page {page_no} states a {key_dwords}-dword key and a {value_dwords}-dword value; the claim tree states 2 and 2")]
    NotAClaimTable { page_no: u32, key_dwords: u32, value_dwords: u32 },
    #[error("claim page {page_no}: free_dwords {free_dwords} exceeds the {usable_dwords} usable")]
    FreeSpaceOutOfRange { page_no: u32, free_dwords: u32, usable_dwords: u32 },
    #[error("claim page {page_no}: {used_dwords} dwords in use is not a whole number of {stride}-dword entries")]
    NotEntryAligned { page_no: u32, used_dwords: usize, stride: usize },
    #[error("an internal claim page routes {refno} to a child it does not list")]
    ChildNotFound { refno: RefNo },
    #[error("the claim tree is deeper than the {limit} pages the file holds")]
    TooDeep { limit: u32 },
}

/// The slot to descend through for `refno`: the greatest separator at or below
/// it, the sentinel's (or first) child below every separator.
fn route(slots: &[ClaimSlot], refno: RefNo) -> Option<usize> {
    let mut best: Option<(usize, RefNo)> = None;
    let mut leftmost: Option<usize> = None;
    for (index, slot) in slots.iter().enumerate() {
        if slot.child.is_none() {
            continue;
        }
        if leftmost.is_none() {
            leftmost = Some(index);
        }
        let Some(separator) = slot.key else {
            continue;
        };
        if cmp_refno(separator, refno) == std::cmp::Ordering::Greater {
            continue;
        }
        if best.is_none_or(|(_, best_key)| cmp_refno(separator, best_key) == std::cmp::Ordering::Greater) {
            best = Some((index, separator));
        }
    }
    best.map(|(index, _)| index).or(leftmost)
}

struct ClaimTablePolicy {
    page_words: usize,
}

impl BTreeTable for ClaimTablePolicy {
    type Key = RefNo;
    type Slot = ClaimSlot;
    type Edit = ClaimEdit;
    type Meta = ();
    type Error = ClaimCowError;

    fn decode_page(
        &self,
        page_no: u32,
        data: &[u8],
    ) -> Result<DecodedNode<ClaimSlot, ()>, ClaimCowError> {
        let raw = decode_claim_page(data).map_err(|error| match error {
            ClaimPageError::PageNotDwordAligned { len } => ClaimCowError::Unreadable {
                page_no,
                detail: format!("page length {len} is not a whole number of 4-byte words"),
            },
            ClaimPageError::PageTooSmall { len, .. } => ClaimCowError::Unreadable {
                page_no,
                detail: format!("page is {len} bytes, shorter than its header"),
            },
            ClaimPageError::UnexpectedPageType { found } => {
                ClaimCowError::NotATablePage { page_no, found }
            }
            ClaimPageError::WrongTable { found } => ClaimCowError::WrongTable {
                page_no,
                found,
                expected: DATA_PAGE_MAIN,
            },
            ClaimPageError::NotAClaimTable {
                key_dwords,
                value_dwords,
            } => ClaimCowError::NotAClaimTable {
                page_no,
                key_dwords,
                value_dwords,
            },
            ClaimPageError::FreeSpaceOutOfRange {
                free_dwords,
                usable_dwords,
            } => ClaimCowError::FreeSpaceOutOfRange {
                page_no,
                free_dwords,
                usable_dwords,
            },
            ClaimPageError::NotEntryAligned {
                used_dwords,
                stride_dwords,
            } => ClaimCowError::NotEntryAligned {
                page_no,
                used_dwords: used_dwords as usize,
                stride: stride_dwords as usize,
            },
        })?;
        Ok(DecodedNode {
            level: raw.level,
            meta: (),
            slots: raw.slots,
        })
    }

    fn apply_leaf(
        &self,
        slots: Vec<ClaimSlot>,
        edits: &[ClaimEdit],
    ) -> Result<Vec<ClaimSlot>, ClaimCowError> {
        Ok(rewrite_leaf(slots, edits))
    }

    fn route(
        &self,
        _page_no: u32,
        slots: &[ClaimSlot],
        edit: &ClaimEdit,
    ) -> Result<usize, ClaimCowError> {
        route(slots, edit.refno).ok_or(ClaimCowError::ChildNotFound { refno: edit.refno })
    }

    fn child_page(&self, slot: &ClaimSlot) -> Option<u32> {
        slot.child
    }

    fn with_child_page(&self, slot: &ClaimSlot, page_no: u32, _ext: u16) -> ClaimSlot {
        ClaimSlot {
            key: slot.key,
            value: [0, 0],
            child: Some(page_no),
        }
    }

    fn make_child_slot(&self, key: Option<RefNo>, page_no: u32, _ext: u16) -> ClaimSlot {
        ClaimSlot {
            key,
            value: [0, 0],
            child: Some(page_no),
        }
    }

    fn first_key(&self, chunk: &[ClaimSlot]) -> Option<RefNo> {
        chunk.first().and_then(|slot| slot.key)
    }

    fn split_slots(
        &self,
        level: u32,
        slots: Vec<ClaimSlot>,
    ) -> Result<Vec<Vec<ClaimSlot>>, ClaimCowError> {
        let stride = if level == 0 {
            ENTRY_DWORDS
        } else {
            CHILD_ENTRY_DWORDS
        };
        let max_slots = (self.page_words - HEADER_DWORDS) / stride;
        Ok(split_fixed(slots, max_slots))
    }

    fn encode_page(
        &self,
        level: u32,
        _meta: (),
        slots: &[ClaimSlot],
        page_words: usize,
        ext: u16,
    ) -> Vec<u8> {
        write_claim_page(level, slots, page_words, ext)
    }

    fn err_unreadable(&self, page_no: u32, detail: String) -> ClaimCowError {
        ClaimCowError::Unreadable { page_no, detail }
    }

    fn err_too_deep(&self, limit: u32) -> ClaimCowError {
        ClaimCowError::TooDeep { limit }
    }
}

/// Rewrite the claim tree at `root` with `edits`.
pub fn rewrite_claim_table(
    root: PageId,
    page_words: usize,
    edits: &[ClaimEdit],
    read_page: &mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
    alloc: &mut dyn FnMut() -> u32,
    page_limit: u32,
) -> Result<ClaimRewrite, ClaimCowError> {
    let policy = ClaimTablePolicy { page_words };
    let rewrite = rewrite_btree(
        &policy,
        Some(root),
        (),
        edits,
        PageIo {
            page_words,
            read_page,
            alloc,
            page_limit,
        },
    )?;
    Ok(ClaimRewrite {
        root: rewrite.root,
        pages: rewrite.pages,
    })
}

/// Apply the edits to a leaf's keys, keeping them in refno order. A `Set` of a
/// key already present updates its value; a `Remove` of a key that is not there
/// does nothing.
fn rewrite_leaf(slots: Vec<ClaimSlot>, edits: &[ClaimEdit]) -> Vec<ClaimSlot> {
    let mut entries: Vec<(RefNo, [u32; 2])> = slots
        .into_iter()
        .filter_map(|slot| slot.key.map(|key| (key, slot.value)))
        .collect();
    for edit in edits {
        let found = entries.binary_search_by(|(key, _)| cmp_refno(*key, edit.refno));
        match (edit.kind, found) {
            (ClaimEditKind::Set { owner, session }, Ok(at)) => entries[at].1 = [owner, session],
            (ClaimEditKind::Set { owner, session }, Err(at)) => {
                entries.insert(at, (edit.refno, [owner, session]))
            }
            // Bump an existing claim's session, keep its owner; absent → skip.
            (ClaimEditKind::Refresh { session }, Ok(at)) => entries[at].1[1] = session,
            (ClaimEditKind::Refresh { .. }, Err(_)) => {}
            (ClaimEditKind::Remove, Ok(at)) => {
                entries.remove(at);
            }
            (ClaimEditKind::Remove, Err(_)) => {}
        }
    }
    entries
        .into_iter()
        .map(|(key, value)| ClaimSlot {
            key: Some(key),
            value,
            child: None,
        })
        .collect()
}

fn write_claim_page(level: u32, slots: &[ClaimSlot], page_words: usize, ext: u16) -> Vec<u8> {
    let stride = if level == 0 {
        ENTRY_DWORDS
    } else {
        CHILD_ENTRY_DWORDS
    };
    let free = page_words - HEADER_DWORDS - slots.len() * stride;
    let mut buf = PageBuf::new_table(page_words, DATA_PAGE_MAIN, level, 2, 2, 0, free);
    let mut at = HEADER_DWORDS;
    for slot in slots {
        match slot.key {
            Some(refno) => {
                buf.put_word(at, refno.word0);
                buf.put_word(at + 1, refno.word1);
            }
            None => {
                buf.put_word(at, SENTINEL_WORD);
                buf.put_word(at + 1, SENTINEL_WORD);
            }
        }
        if level == 0 {
            buf.put_word(at + 2, slot.value[0]);
            buf.put_word(at + 3, slot.value[1]);
        } else {
            buf.put_word(at + 2, slot.child.unwrap_or(0));
            buf.put_word(at + 3, u32::from(ext));
        }
        at += stride;
    }
    buf.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::claim::ClaimTable;
    use crate::page::cache::PageCache;
    use crate::page::io::PageReader;
    use std::collections::HashMap;
    use std::io::Write;

    /// A leaf holds (32 - 7) / 4 = 6 entries, an internal page 6 children too.
    const PAGE_WORDS: usize = 32;

    struct Store {
        pages: HashMap<u32, Vec<u8>>,
        next: u32,
    }

    impl Store {
        fn new() -> Self {
            Self { pages: HashMap::new(), next: 1 }
        }

        fn leaf(&mut self, entries: &[(RefNo, u32, u32)]) -> u32 {
            let slots: Vec<ClaimSlot> = entries
                .iter()
                .map(|(key, owner, session)| ClaimSlot {
                    key: Some(*key),
                    value: [*owner, *session],
                    child: None,
                })
                .collect();
            let page = self.next;
            self.next += 1;
            self.pages.insert(page, write_claim_page(0, &slots, PAGE_WORDS, PageId::PRIMARY));
            page
        }

        fn internal(&mut self, level: u32, children: &[(Option<RefNo>, u32)]) -> u32 {
            let slots: Vec<ClaimSlot> = children
                .iter()
                .map(|(key, child)| ClaimSlot {
                    key: *key,
                    value: [0, 0],
                    child: Some(*child),
                })
                .collect();
            let page = self.next;
            self.next += 1;
            self.pages.insert(page, write_claim_page(level, &slots, PAGE_WORDS, PageId::PRIMARY));
            page
        }

        fn rewrite(&mut self, root: u32, edits: &[ClaimEdit]) -> ClaimRewrite {
            let snapshot = self.pages.clone();
            let mut next = self.next;
            let result = {
                let mut read = |page_no: u32| snapshot.get(&page_no).cloned().ok_or_else(|| format!("no page {page_no}"));
                let mut alloc = || {
                    let page = next;
                    next += 1;
                    page
                };
                rewrite_claim_table(PageId::primary(root), PAGE_WORDS, edits, &mut read, &mut alloc, 1000).expect("rewrite")
            };
            self.next = next;
            for (page, bytes) in &result.pages {
                self.pages.insert(*page, bytes.clone());
            }
            result
        }

        fn read_back(&self, root: u32) -> Vec<(RefNo, u32, u32)> {
            let dir = tempfile::TempDir::new().unwrap();
            let path = dir.path().join("ams1000_0001");
            let mut file = std::fs::File::create(&path).unwrap();
            let mut page0 = vec![0u8; PAGE_WORDS * 4];
            page0[0x34..0x38].copy_from_slice(&(PAGE_WORDS as u32).to_be_bytes());
            file.write_all(&page0).unwrap();
            for page in 1..self.next {
                let bytes = self.pages.get(&page).cloned().unwrap_or_else(|| vec![0u8; PAGE_WORDS * 4]);
                file.write_all(&bytes).unwrap();
            }
            file.flush().unwrap();
            let mut cache = PageCache::new(PageReader::open(&path).unwrap(), 8);
            let mut table = ClaimTable::at_root(&mut cache, PageId::primary(root));
            table
                .iter()
                .map(|entry| {
                    let entry = entry.expect("the reader walks what the writer wrote");
                    (entry.refno, entry.owner, entry.session)
                })
                .collect()
        }
    }

    fn refno(word1: u32) -> RefNo {
        RefNo::new(24_384, word1)
    }

    fn set(word1: u32, session: u32) -> ClaimEdit {
        ClaimEdit { refno: refno(word1), kind: ClaimEditKind::Set { owner: 0, session } }
    }

    fn remove(word1: u32) -> ClaimEdit {
        ClaimEdit { refno: refno(word1), kind: ClaimEditKind::Remove }
    }

    #[test]
    fn a_set_inserts_in_key_order_and_updates_in_place() {
        let mut store = Store::new();
        let leaf = store.leaf(&[(refno(10), 0, 5), (refno(30), 0, 7)]);

        // Insert 20, bump 10's session to 99.
        let result = store.rewrite(leaf, &[set(20, 42), set(10, 99)]);
        assert_eq!(
            store.read_back(result.root.page),
            vec![(refno(10), 0, 99), (refno(20), 0, 42), (refno(30), 0, 7)]
        );
    }

    #[test]
    fn a_remove_takes_the_key_out_and_a_missing_remove_is_a_no_op() {
        let mut store = Store::new();
        let leaf = store.leaf(&[(refno(10), 0, 5), (refno(20), 0, 6), (refno(30), 0, 7)]);
        let result = store.rewrite(leaf, &[remove(20), remove(999)]);
        assert_eq!(store.read_back(result.root.page), vec![(refno(10), 0, 5), (refno(30), 0, 7)]);
    }

    #[test]
    fn an_untouched_subtree_keeps_its_page_and_a_split_grows_a_root() {
        let mut store = Store::new();
        let left = store.leaf(&[(refno(10), 0, 1), (refno(20), 0, 1)]);
        let right = store.leaf(&[(refno(40), 0, 1), (refno(50), 0, 1)]);
        let root = store.internal(1, &[(None, left), (Some(refno(40)), right)]);

        let result = store.rewrite(root, &[set(30, 9)]);
        let new_root = decode_claim_page(&store.pages[&result.root.page]).unwrap();
        assert_eq!(new_root.slots[1].child, Some(right), "the right subtree had no edit and keeps its page");
        assert_eq!(
            store.read_back(result.root.page),
            vec![(refno(10), 0, 1), (refno(20), 0, 1), (refno(30), 0, 9), (refno(40), 0, 1), (refno(50), 0, 1)]
        );

        // Overflow the left leaf so it splits and the root grows.
        let mut store = Store::new();
        let entries: Vec<(RefNo, u32, u32)> = (0..6).map(|i| (refno(i * 10), 0, 1)).collect();
        let leaf = store.leaf(&entries);
        let result = store.rewrite(leaf, &[set(5, 2)]);
        let root = decode_claim_page(&store.pages[&result.root.page]).unwrap();
        assert_eq!(root.level, 1, "a new root above the pieces");
        assert!(root.slots[0].key.is_none(), "opening with the sentinel");
        let mut expected: Vec<(RefNo, u32, u32)> = entries;
        expected.push((refno(5), 0, 2));
        expected.sort_by(|a, b| cmp_refno(a.0, b.0));
        assert_eq!(store.read_back(result.root.page), expected);
    }

    #[test]
    fn a_page_of_the_index_tree_is_refused() {
        // A page carrying the RefNo index's name hash, not the claim tree's.
        let mut bytes = write_claim_page(0, &[ClaimSlot { key: Some(refno(1)), value: [0, 1], child: None }], PAGE_WORDS, PageId::PRIMARY);
        bytes[4..8].copy_from_slice(&crate::meta::constants::DATA_PAGE_INDEX.to_be_bytes());
        let snapshot: HashMap<u32, Vec<u8>> = HashMap::from([(1u32, bytes)]);
        let mut read = |page_no: u32| snapshot.get(&page_no).cloned().ok_or_else(|| format!("no page {page_no}"));
        let mut next = 2u32;
        let mut alloc = || {
            let page = next;
            next += 1;
            page
        };
        let error = rewrite_claim_table(PageId::primary(1), PAGE_WORDS, &[set(2, 2)], &mut read, &mut alloc, 1000).unwrap_err();
        assert!(matches!(error, ClaimCowError::WrongTable { .. }), "{error}");
    }

    #[test]
    fn bulk_set_splitting_past_one_internal_page_grows_multi_level_root() {
        let mut store = Store::new();
        let leaf = store.leaf(&[(refno(0), 0, 1)]);
        let edits: Vec<ClaimEdit> = (1..=50).map(|i| set(i, i + 1)).collect();

        let result = store.rewrite(leaf, &edits);
        let root = decode_claim_page(&store.pages[&result.root.page]).unwrap();
        assert!(root.level >= 2, "expected multi-level root growth, got level {}", root.level);

        let mut expected: Vec<(RefNo, u32, u32)> = (0..=50).map(|i| (refno(i), 0, i + 1)).collect();
        expected.sort_by(|a, b| cmp_refno(a.0, b.0));
        assert_eq!(store.read_back(result.root.page), expected);
    }

    #[test]
    fn truncated_or_unaligned_page_is_rejected_without_panicking() {
        for bad in [vec![0u8; 12], vec![0u8; 29]] {
            let mut read = |_: u32| Ok(bad.clone());
            let mut alloc = || 2u32;
            let err = rewrite_claim_table(
                PageId::primary(1),
                PAGE_WORDS,
                &[],
                &mut read,
                &mut alloc,
                100,
            )
            .unwrap_err();
            assert!(matches!(err, ClaimCowError::Unreadable { page_no: 1, .. }), "{err}");
        }
    }
}
