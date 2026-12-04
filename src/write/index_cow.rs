//! Copy-on-write edits to the RefNo index (`docs/plans/2026-09-20-dabacon-write-plan.md`
//! §2 阶段 2, A2.2/A5).
//!
//! A single writer that never rewrites a live page: to change the tree it
//! copies every page from the root down to each affected leaf, gives the
//! copies fresh page numbers (which the caller draws from `old_end + 1` up, so
//! they are all appended), and leaves every other page — and its old page
//! number — exactly where it was. The result references only new pages and
//! untouched old ones, which is what [`crate::index::IndexCursor`] and
//! [`crate::index::IndexDiff`] read against the previous session to report the
//! change.
//!
//! Edits are batched so that a page shared by two of them is copied once. Each
//! [`LeafEdit`] either inserts a key or replaces the value under an existing
//! one; the routing down the tree is [`crate::index::choose_child`], the same
//! rule the reader descends with, so a key lands in the leaf a later lookup
//! will find it in.
//!
//! **Keys never move on an insert.** An internal separator is the least key of
//! the subtree behind it, and `choose_child` sends a key to the child behind
//! the greatest separator at or below it — so a newly inserted key is never
//! below its leaf's existing minimum, and no separator above it has to change.
//! Only page numbers propagate up an insert that does not split. A page that
//! overflows its `page_words` splits at the median (§5 Q5); a root that splits
//! grows a new root above the pieces.

use super::btree_cow::{
    rewrite_btree, split_fixed, BTreeTable, DecodedNode, PageBuf, PageIo, HEADER_DWORDS,
    SENTINEL_WORD,
};
use crate::index::{choose_child, cmp_refno, IndexEntry, IndexNode, IndexPageError};
use crate::meta::constants::DATA_PAGE_INDEX;
use crate::page::PageId;
use crate::refno::RefNo;

const ENTRY_DWORDS: usize = 4;

/// What a [`LeafEdit`] does to its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    /// Add a key the tree does not have (a new element).
    Insert,
    /// Replace the value under a key it does have (a record that moved).
    Update,
    /// Remove a key (a deleted element). `page_no`/`packed` are ignored.
    Delete,
}

/// One change to the leaf level: a key, what to do with it, and — for an
/// insert or an update — the record address it should point at.
#[derive(Debug, Clone, Copy)]
pub struct LeafEdit {
    pub refno: RefNo,
    /// The record's page number.
    pub page_no: u32,
    /// The packed second word of the leaf value: `ext | (word_offset << 13)`
    /// with the offset in 4-byte words ([`super::record::pack_offset`]).
    pub packed: u32,
    pub kind: EditKind,
}

/// The new tree: its root, and every page the rewrite produced.
#[derive(Debug)]
pub struct IndexRewrite {
    pub root: PageId,
    /// `(page_no, bytes)` for each new page, in no particular order — the
    /// caller writes them all before the session page.
    pub pages: Vec<(u32, Vec<u8>)>,
}

#[derive(Debug, thiserror::Error)]
pub enum IndexCowError {
    #[error("index page {page_no} could not be read: {detail}")]
    Unreadable { page_no: u32, detail: String },
    #[error("index page {page_no} is not a usable index page: {source}")]
    Malformed {
        page_no: u32,
        #[source]
        source: IndexPageError,
    },
    #[error("{refno} was to be updated but the tree has no such key")]
    UpdateMissing { refno: RefNo },
    #[error("{refno} was to be deleted but the tree has no such key")]
    DeleteMissing { refno: RefNo },
    #[error("{refno} was to be inserted but the tree already has it")]
    DuplicateInsert { refno: RefNo },
    #[error("an internal page routes {refno} to a child it does not list")]
    ChildNotFound { refno: RefNo },
    #[error("the tree is deeper than the {limit} pages the file holds")]
    TooDeep { limit: u32 },
}

struct IndexTablePolicy {
    max_entries: usize,
}

impl BTreeTable for IndexTablePolicy {
    type Key = RefNo;
    type Slot = IndexEntry;
    type Edit = LeafEdit;
    type Meta = ();
    type Error = IndexCowError;

    fn decode_page(
        &self,
        page_no: u32,
        data: &[u8],
    ) -> Result<DecodedNode<IndexEntry, ()>, IndexCowError> {
        let node = IndexNode::decode(data).map_err(|source| IndexCowError::Malformed {
            page_no,
            source,
        })?;
        Ok(DecodedNode {
            level: node.level,
            meta: (),
            slots: node.entries().collect(),
        })
    }

    fn apply_leaf(
        &self,
        entries: Vec<IndexEntry>,
        edits: &[LeafEdit],
    ) -> Result<Vec<IndexEntry>, IndexCowError> {
        apply_leaf_edits(self.max_entries, entries, edits)
    }

    fn route(
        &self,
        _page_no: u32,
        slots: &[IndexEntry],
        edit: &LeafEdit,
    ) -> Result<usize, IndexCowError> {
        let child = choose_child(slots.iter().copied(), edit.refno)
            .ok_or(IndexCowError::ChildNotFound { refno: edit.refno })?;
        slots
            .iter()
            .position(|entry| entry.page_no == child)
            .ok_or(IndexCowError::ChildNotFound { refno: edit.refno })
    }

    fn child_page(&self, slot: &IndexEntry) -> Option<u32> {
        Some(slot.page_no)
    }

    fn with_child_page(&self, slot: &IndexEntry, page_no: u32, _ext: u16) -> IndexEntry {
        let mut updated = *slot;
        updated.page_no = page_no;
        updated
    }

    fn make_child_slot(&self, key: Option<RefNo>, page_no: u32, ext: u16) -> IndexEntry {
        IndexEntry {
            refno: key.unwrap_or_else(|| RefNo::new(SENTINEL_WORD, SENTINEL_WORD)),
            page_no,
            offset_words: 0,
            flag: ext,
        }
    }

    fn first_key(&self, chunk: &[IndexEntry]) -> Option<RefNo> {
        chunk.first().map(|entry| entry.refno)
    }

    fn split_slots(
        &self,
        _level: u32,
        slots: Vec<IndexEntry>,
    ) -> Result<Vec<Vec<IndexEntry>>, IndexCowError> {
        Ok(split_fixed(slots, self.max_entries))
    }

    fn encode_page(
        &self,
        level: u32,
        _meta: (),
        entries: &[IndexEntry],
        page_words: usize,
        _ext: u16,
    ) -> Vec<u8> {
        write_index_page(level, entries, page_words)
    }

    fn err_unreadable(&self, page_no: u32, detail: String) -> IndexCowError {
        IndexCowError::Unreadable { page_no, detail }
    }

    fn err_too_deep(&self, limit: u32) -> IndexCowError {
        IndexCowError::TooDeep { limit }
    }
}

/// Rewrite the tree at `root` with `edits`, reading old pages through
/// `read_page` and drawing new page numbers from `alloc`.
pub fn rewrite_index(
    root: PageId,
    page_words: usize,
    edits: &[LeafEdit],
    read_page: &mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
    alloc: &mut dyn FnMut() -> u32,
    page_limit: u32,
) -> Result<IndexRewrite, IndexCowError> {
    let policy = IndexTablePolicy {
        max_entries: (page_words - HEADER_DWORDS) / ENTRY_DWORDS,
    };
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
    Ok(IndexRewrite {
        root: rewrite.root,
        pages: rewrite.pages,
    })
}

fn apply_leaf_edits(
    max_entries: usize,
    entries: Vec<IndexEntry>,
    edits: &[LeafEdit],
) -> Result<Vec<IndexEntry>, IndexCowError> {
    // Keep the original path for small edits and noncanonical input. A
    // large tail batch otherwise scans its growing leaf for every insert.
    if edits.len() <= max_entries
        || !entries
            .windows(2)
            .all(|w| cmp_refno(w[0].refno, w[1].refno).is_lt())
    {
        return apply_leaf_linear(entries, edits);
    }
    let mut entries: std::collections::BTreeMap<_, _> =
        entries.into_iter().map(|e| (e.refno, e)).collect();
    for edit in edits {
        use std::collections::btree_map::Entry;
        match (edit.kind, entries.entry(edit.refno)) {
            (EditKind::Insert, Entry::Occupied(_)) => {
                return Err(IndexCowError::DuplicateInsert { refno: edit.refno })
            }
            (EditKind::Update, Entry::Vacant(_)) => {
                return Err(IndexCowError::UpdateMissing { refno: edit.refno })
            }
            (EditKind::Delete, Entry::Vacant(_)) => {
                return Err(IndexCowError::DeleteMissing { refno: edit.refno })
            }
            (EditKind::Update, Entry::Occupied(mut entry)) => {
                entry.insert(leaf_entry(edit.refno, edit.page_no, edit.packed));
            }
            (EditKind::Delete, Entry::Occupied(entry)) => {
                entry.remove();
            }
            (EditKind::Insert, Entry::Vacant(entry)) => {
                entry.insert(leaf_entry(edit.refno, edit.page_no, edit.packed));
            }
        }
    }
    Ok(entries.into_values().collect())
}

fn apply_leaf_linear(
    mut entries: Vec<IndexEntry>,
    edits: &[LeafEdit],
) -> Result<Vec<IndexEntry>, IndexCowError> {
    for edit in edits {
        let position = entries.iter().position(|e| e.refno == edit.refno);
        match (edit.kind, position) {
            (EditKind::Insert, Some(_)) => {
                return Err(IndexCowError::DuplicateInsert { refno: edit.refno })
            }
            (EditKind::Update, None) => {
                return Err(IndexCowError::UpdateMissing { refno: edit.refno })
            }
            (EditKind::Delete, None) => {
                return Err(IndexCowError::DeleteMissing { refno: edit.refno })
            }
            (EditKind::Update, Some(index)) => {
                entries[index] = leaf_entry(edit.refno, edit.page_no, edit.packed);
            }
            (EditKind::Delete, Some(index)) => {
                entries.remove(index);
            }
            (EditKind::Insert, None) => {
                let at = entries
                    .iter()
                    .position(|e| cmp_refno(e.refno, edit.refno) == std::cmp::Ordering::Greater)
                    .unwrap_or(entries.len());
                entries.insert(at, leaf_entry(edit.refno, edit.page_no, edit.packed));
            }
        }
    }
    Ok(entries)
}

fn leaf_entry(refno: RefNo, page_no: u32, packed: u32) -> IndexEntry {
    IndexEntry {
        refno,
        page_no,
        offset_words: packed >> 12,
        flag: (packed & 0xFFF) as u16,
    }
}

fn write_index_page(level: u32, entries: &[IndexEntry], page_words: usize) -> Vec<u8> {
    let free = page_words - HEADER_DWORDS - entries.len() * ENTRY_DWORDS;
    let mut buf = PageBuf::new_table(page_words, DATA_PAGE_INDEX, level, 2, 2, 0, free);
    let mut at = HEADER_DWORDS;
    for entry in entries {
        buf.put_word(at, entry.refno.word0);
        buf.put_word(at + 1, entry.refno.word1);
        buf.put_word(at + 2, entry.page_no);
        buf.put_word(at + 3, (entry.offset_words << 12) | u32::from(entry.flag));
        at += ENTRY_DWORDS;
    }
    buf.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::IndexNode;
    use std::collections::HashMap;

    const PAGE_WORDS: usize = 32;

    fn child_entry(key: RefNo, page_no: u32) -> IndexEntry {
        IndexEntry {
            refno: key,
            page_no,
            offset_words: 0,
            flag: 1,
        }
    }

    fn sentinel_entry(page_no: u32) -> IndexEntry {
        child_entry(RefNo::new(SENTINEL_WORD, SENTINEL_WORD), page_no)
    }

    // Feature: write-path-phase-3, Property 23: indexed leaf edits preserve
    // the sequential reference's result and its first rejection.
    proptest::proptest! {
        #[test]
        fn indexed_leaf_matches_sequential_reference(ops in proptest::collection::vec((0u32..100, 0u8..3, proptest::num::u32::ANY), 7..180)) {
            let initial: Vec<_> = (0..40).map(|i| leaf_entry(RefNo::new(10, i*2), i+1, 1)).collect();
            let edits: Vec<_> = ops.into_iter().map(|(key, kind, page)| LeafEdit {
                refno: RefNo::new(10, key), page_no: page, packed: page,
                kind: match kind { 0 => EditKind::Insert, 1 => EditKind::Update, _ => EditKind::Delete },
            }).collect();
            let reference = apply_leaf_linear(initial.clone(), &edits);
            let indexed = apply_leaf_edits(6, initial, &edits);
            match (reference, indexed) {
                (Ok(a), Ok(b)) => proptest::prop_assert_eq!(a, b),
                (Err(a), Err(b)) => proptest::prop_assert_eq!(a.to_string(), b.to_string()),
                (a, b) => proptest::prop_assert!(false, "reference {a:?}, indexed {b:?}"),
            }
        }
    }

    /// A tiny tree store keyed by page number, so a rewrite can be read back.
    struct Store {
        pages: HashMap<u32, Vec<u8>>,
        next: u32,
    }

    impl Store {
        fn leaf(&mut self, entries: &[(RefNo, u32)]) -> u32 {
            let entries: Vec<IndexEntry> = entries
                .iter()
                .map(|(refno, page)| leaf_entry(*refno, *page, (1 << 13) | 1))
                .collect();
            let page = self.next;
            self.next += 1;
            self.pages.insert(page, write_index_page(0, &entries, PAGE_WORDS));
            page
        }

        fn internal(&mut self, level: u32, entries: &[IndexEntry]) -> u32 {
            let page = self.next;
            self.next += 1;
            self.pages
                .insert(page, write_index_page(level, entries, PAGE_WORDS));
            page
        }
    }

    fn rewrite(store: &mut Store, root: u32, edits: &[LeafEdit]) -> IndexRewrite {
        let snapshot: HashMap<u32, Vec<u8>> = store.pages.clone();
        let mut next = store.next;
        let result = {
            let mut read = |page_no: u32| {
                snapshot
                    .get(&page_no)
                    .cloned()
                    .ok_or_else(|| format!("no page {page_no}"))
            };
            let mut alloc = || {
                let page = next;
                next += 1;
                page
            };
            rewrite_index(
                PageId::primary(root),
                PAGE_WORDS,
                edits,
                &mut read,
                &mut alloc,
                1000,
            )
            .expect("rewrite")
        };
        store.next = next;
        for (page, bytes) in &result.pages {
            store.pages.insert(*page, bytes.clone());
        }
        result
    }

    /// Walk a tree to its leaves in key order.
    fn leaves(store: &Store, root: u32) -> Vec<(RefNo, u32, u32)> {
        fn walk(store: &Store, page: u32, out: &mut Vec<(RefNo, u32, u32)>) {
            let data = &store.pages[&page];
            let node = IndexNode::decode(data).unwrap();
            if node.is_leaf() {
                for entry in node.entries() {
                    out.push((entry.refno, entry.page_no, entry.offset_words));
                }
            } else {
                for entry in node.entries() {
                    walk(store, entry.page_no, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(store, root, &mut out);
        out
    }

    fn edit(refno: RefNo, page_no: u32, kind: EditKind) -> LeafEdit {
        LeafEdit {
            refno,
            page_no,
            packed: (1 << 13) | 1,
            kind,
        }
    }

    #[test]
    fn an_insert_lands_in_key_order_and_leaves_the_rest_untouched() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let left = store.leaf(&[(RefNo::new(10, 0), 5), (RefNo::new(20, 0), 6)]);
        let right = store.leaf(&[(RefNo::new(40, 0), 7), (RefNo::new(50, 0), 8)]);
        let root = store.internal(
            1,
            &[
                sentinel_entry(left),
                child_entry(RefNo::new(40, 0), right),
            ],
        );

        let result = rewrite(&mut store, root, &[edit(RefNo::new(30, 0), 9, EditKind::Insert)]);
        let keys: Vec<RefNo> = leaves(&store, result.root.page)
            .into_iter()
            .map(|(refno, _, _)| refno)
            .collect();
        assert_eq!(
            keys,
            vec![
                RefNo::new(10, 0),
                RefNo::new(20, 0),
                RefNo::new(30, 0),
                RefNo::new(40, 0),
                RefNo::new(50, 0),
            ]
        );
        // The right subtree had no edit: its page number is unchanged.
        let root_node = store.pages[&result.root.page].clone();
        let node = IndexNode::decode(&root_node).unwrap();
        let right_child = node.entries().nth(1).unwrap().page_no;
        assert_eq!(right_child, right, "an untouched subtree keeps its page");
    }

    #[test]
    fn an_update_replaces_the_value_under_an_existing_key() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let leaf = store.leaf(&[(RefNo::new(10, 0), 5), (RefNo::new(20, 0), 6)]);

        let result = rewrite(
            &mut store,
            leaf,
            &[LeafEdit {
                refno: RefNo::new(20, 0),
                page_no: 999,
                packed: (44 << 13) | 1,
                kind: EditKind::Update,
            }],
        );
        let updated = leaves(&store, result.root.page)
            .into_iter()
            .find(|(refno, _, _)| *refno == RefNo::new(20, 0))
            .unwrap();
        assert_eq!(updated.1, 999, "the value's page moved");
        assert_eq!(updated.2, 44 << 1, "and its 2-byte word offset with it");
    }

    #[test]
    fn a_delete_removes_the_key_and_leaves_the_others() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let leaf = store.leaf(&[
            (RefNo::new(10, 0), 5),
            (RefNo::new(20, 0), 6),
            (RefNo::new(30, 0), 7),
        ]);

        let result = rewrite(&mut store, leaf, &[edit(RefNo::new(20, 0), 0, EditKind::Delete)]);
        let keys: Vec<RefNo> = leaves(&store, result.root.page)
            .into_iter()
            .map(|(refno, _, _)| refno)
            .collect();
        assert_eq!(keys, vec![RefNo::new(10, 0), RefNo::new(30, 0)], "the middle key is gone");

        // Deleting a key the tree does not have is an error, not a silent no-op.
        let snapshot: HashMap<u32, Vec<u8>> = store.pages.clone();
        let mut next = store.next;
        let mut read = |page_no: u32| snapshot.get(&page_no).cloned().ok_or_else(|| format!("no page {page_no}"));
        let mut alloc = || {
            let page = next;
            next += 1;
            page
        };
        let error = rewrite_index(
            PageId::primary(result.root.page),
            PAGE_WORDS,
            &[edit(RefNo::new(99, 0), 0, EditKind::Delete)],
            &mut read,
            &mut alloc,
            1000,
        )
        .unwrap_err();
        assert!(matches!(error, IndexCowError::DeleteMissing { .. }), "{error}");
    }

    #[test]
    fn a_leaf_that_overflows_splits_and_the_root_grows() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        // A single leaf at capacity: (32 - 7) / 4 = 6 entries.
        let entries: Vec<(RefNo, u32)> = (0..6).map(|i| (RefNo::new(i * 10, 0), 500 + i)).collect();
        let leaf = store.leaf(&entries);

        let result = rewrite(&mut store, leaf, &[edit(RefNo::new(5, 0), 900, EditKind::Insert)]);
        // The root is no longer the leaf: it split and a new root points at
        // the pieces.
        assert_ne!(result.root.page, leaf);
        let root = IndexNode::decode(&store.pages[&result.root.page]).unwrap();
        assert!(!root.is_leaf(), "the new root is internal");
        assert_eq!(root.entries().next().unwrap().refno, RefNo::new(SENTINEL_WORD, SENTINEL_WORD));
        let keys: Vec<RefNo> = leaves(&store, result.root.page)
            .into_iter()
            .map(|(refno, _, _)| refno)
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_by(|a, b| cmp_refno(*a, *b));
        assert_eq!(keys, sorted, "keys stay in order across the split");
        assert_eq!(keys.len(), 7);
    }

    #[test]
    fn deleting_every_entry_in_a_split_leaf_leaves_remaining_keys_intact() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let entries: Vec<(RefNo, u32)> = (0..6).map(|i| (RefNo::new(i * 10, 0), 500 + i)).collect();
        let leaf = store.leaf(&entries);
        let split = rewrite(&mut store, leaf, &[edit(RefNo::new(5, 0), 900, EditKind::Insert)]);

        // Delete every key that landed in the second child leaf (`30/0`, `40/0`, `50/0`),
        // emptying that leaf completely (reproducing Q15's `q15_delete` batch).
        let deletes = [
            edit(RefNo::new(30, 0), 0, EditKind::Delete),
            edit(RefNo::new(40, 0), 0, EditKind::Delete),
            edit(RefNo::new(50, 0), 0, EditKind::Delete),
        ];
        let emptied = rewrite(&mut store, split.root.page, &deletes);
        let remaining: Vec<RefNo> = leaves(&store, emptied.root.page)
            .into_iter()
            .map(|(refno, _, _)| refno)
            .collect();
        assert_eq!(
            remaining,
            vec![
                RefNo::new(0, 0),
                RefNo::new(5, 0),
                RefNo::new(10, 0),
                RefNo::new(20, 0),
            ],
            "emptying one child leaf keeps every remaining key in order"
        );

        // Also delete the remaining four keys so the root leaf / whole tree empties cleanly.
        let rest = [
            edit(RefNo::new(0, 0), 0, EditKind::Delete),
            edit(RefNo::new(5, 0), 0, EditKind::Delete),
            edit(RefNo::new(10, 0), 0, EditKind::Delete),
            edit(RefNo::new(20, 0), 0, EditKind::Delete),
        ];
        let all_gone = rewrite(&mut store, emptied.root.page, &rest);
        assert!(leaves(&store, all_gone.root.page).is_empty());
    }

    #[test]
    fn bulk_insert_splitting_past_one_internal_page_grows_multi_level_root() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let leaf = store.leaf(&[(RefNo::new(10, 0), 1)]);
        let edits: Vec<LeafEdit> = (1..=50)
            .map(|i| edit(RefNo::new(10, i), 100 + i, EditKind::Insert))
            .collect();

        let result = rewrite(&mut store, leaf, &edits);
        let root = IndexNode::decode(&store.pages[&result.root.page]).unwrap();
        assert!(root.level >= 2, "expected multi-level root growth, got level {}", root.level);

        let keys: Vec<RefNo> = leaves(&store, result.root.page)
            .into_iter()
            .map(|(refno, _, _)| refno)
            .collect();
        let mut expected: Vec<RefNo> = (0..=50).map(|i| RefNo::new(10, i)).collect();
        expected.sort_by(|a, b| cmp_refno(*a, *b));
        assert_eq!(keys, expected);
    }

    #[test]
    fn root_split_on_non_primary_extent_writes_extent_as_internal_flag() {
        let mut store = Store {
            pages: HashMap::new(),
            next: 100,
        };
        let entries: Vec<(RefNo, u32)> = (0..6).map(|i| (RefNo::new(i * 10, 0), 500 + i)).collect();
        let leaf = store.leaf(&entries);
        let snapshot = store.pages.clone();
        let mut next = store.next;
        let mut read = |page_no: u32| {
            snapshot
                .get(&page_no)
                .cloned()
                .ok_or_else(|| format!("no page {page_no}"))
        };
        let mut alloc = || {
            let page = next;
            next += 1;
            page
        };
        let result = rewrite_index(
            PageId::new(2, leaf),
            PAGE_WORDS,
            &[edit(RefNo::new(5, 0), 900, EditKind::Insert)],
            &mut read,
            &mut alloc,
            1000,
        )
        .expect("non-primary root split");
        assert_eq!(result.root.ext, 2);
        let root_bytes = result
            .pages
            .iter()
            .find(|(page, _)| *page == result.root.page)
            .map(|(_, bytes)| bytes.as_slice())
            .unwrap();
        let root = IndexNode::decode(root_bytes).unwrap();
        assert!(root.entries().all(|entry| entry.flag == 2));
    }
}
