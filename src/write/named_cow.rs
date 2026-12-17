//! Copy-on-write edits to variable-key tables. Set tables have valueless
//! leaves and two-word child pointers. NAME is the B+tree
//! `core.dll` keeps a type-15 attribute's uniqueness in
//! (`docs/plans/2026-09-20-dabacon-write-plan.md` §2 阶段 2 用例 D, A3a.4).
//!
//! The shape is [`crate::index::named`]'s: page type 5, `key_dwords`
//! `0xFFFFFFFF`, `value_dwords` 2, each entry `[key_len][key word × key_len]
//! [value word × 2]`, the sentinel opening an internal page by its first key
//! word being [`SENTINEL_WORD`], and keys ordered by [`compare_keys`]. The CoW
//! is the one [`super::index_cow`] does — copy the root-to-leaf path, append
//! fresh page numbers, leave every other subtree alone — but for variable-
//! length keys, so "full" is a dword budget rather than a fixed entry count.
//!
//! Only two edits: **insert** a name the table does not have, and **delete**
//! one it does. A rename is a delete of the old key and an insert of the new;
//! `core.dll`'s own uniqueness check — a second element writing a name already
//! taken reports conflict 561 — is this module refusing an insert whose key is
//! already present ([`NamedCowError::Duplicate`]). As on the refno index, an
//! insert never lowers a subtree's least key, so no separator moves; a delete
//! leaves the separator it emptied in place, which still routes every live key
//! correctly (a lookup for the gone key lands in the same leaf and finds
//! nothing).

use super::btree_cow::{
    rewrite_btree, BTreeTable, DecodedNode, PageBuf, PageIo, HEADER_DWORDS, SENTINEL_WORD,
    TABLE_PAGE_TYPE,
};
use crate::index::named::{
    compare_keys, decode_variable_page, name_table_hash, NamedKey, NamedPageError, NamedSlot,
    VariableLayout, VARIABLE_KEY_DWORDS,
};
use crate::page::PageId;
use crate::refno::RefNo;

/// What a [`NamedEdit`] does to its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedEditKind {
    Insert,
    Delete,
}

/// One variable-key edit. Only NAME inserts store the RefNo as a leaf value.
#[derive(Debug, Clone)]
pub struct NamedEdit {
    pub key: NamedKey,
    pub refno: RefNo,
    pub kind: NamedEditKind,
}

/// The new table: its root and every page the rewrite produced.
#[derive(Debug)]
pub struct NamedRewrite {
    pub root: PageId,
    pub pages: Vec<(u32, Vec<u8>)>,
}

#[derive(Debug, thiserror::Error)]
pub enum NamedCowError {
    #[error("NAME table page {page_no} could not be read: {detail}")]
    Unreadable { page_no: u32, detail: String },
    #[error("NAME table page {page_no} is page type {found}, expected {TABLE_PAGE_TYPE}")]
    NotATablePage { page_no: u32, found: u32 },
    #[error("NAME table page {page_no} belongs to table {found:#x}, expected {expected:#x}")]
    WrongTable { page_no: u32, found: u32, expected: u32 },
    #[error("NAME table page {page_no} states key width {key_dwords:#x}/value width {value_dwords}, not a name table")]
    NotANameTable { page_no: u32, key_dwords: u32, value_dwords: u32 },
    #[error("NAME table page {page_no} entry at word {at} runs past the {used} words in use")]
    EntryOverrun { page_no: u32, at: usize, used: usize },
    #[error("the name {name:?} is already in the table, naming {existing} — a second element cannot take it (conflict 561)")]
    Duplicate { name: String, existing: RefNo },
    #[error("the name {name:?} was to be deleted but the table has no such key")]
    DeleteMissing { name: String },
    #[error("set index {table:#x}: {detail}")]
    InvalidSetIndex { table: u32, detail: String },
    #[error("a variable-length key does not fit on a {page_words}-word page")]
    KeyTooLong { page_words: usize },
    #[error("the variable-key table is deeper than the {limit} pages the file holds")]
    TooDeep { limit: u32 },
}

fn slot_dwords(slot: &NamedSlot, width: usize) -> usize {
    let key_len = slot.key.as_ref().map_or(1, |k| k.0.len());
    1 + key_len + width
}

struct NamedTablePolicy {
    layout: VariableLayout,
    name_hash: u32,
    page_words: usize,
    budget: usize,
}

impl BTreeTable for NamedTablePolicy {
    type Key = NamedKey;
    type Slot = NamedSlot;
    type Edit = NamedEdit;
    type Meta = ();
    type Error = NamedCowError;

    fn decode_page(
        &self,
        page_no: u32,
        data: &[u8],
    ) -> Result<DecodedNode<NamedSlot, ()>, NamedCowError> {
        let raw = decode_variable_page(data, self.name_hash, self.layout).map_err(|error| match error {
            error if self.layout == VariableLayout::Set => NamedCowError::InvalidSetIndex {
                table: self.name_hash,
                detail: format!("invalid page {page_no}: {error:?}"),
            },
            NamedPageError::PageNotDwordAligned { len } => NamedCowError::Unreadable {
                page_no,
                detail: format!("page length {len} is not a whole number of 4-byte words"),
            },
            NamedPageError::PageTooSmall { len, .. } => NamedCowError::Unreadable {
                page_no,
                detail: format!("page is {len} bytes, shorter than its header"),
            },
            NamedPageError::UnexpectedPageType { found } => {
                NamedCowError::NotATablePage { page_no, found }
            }
            NamedPageError::WrongTable { found } => NamedCowError::WrongTable {
                page_no,
                found,
                expected: self.name_hash,
            },
            NamedPageError::NotANamedTable {
                key_dwords,
                value_dwords,
            } => NamedCowError::NotANameTable {
                page_no,
                key_dwords,
                value_dwords,
            },
            NamedPageError::FreeSpaceOutOfRange {
                free_dwords,
                usable_dwords,
            } => NamedCowError::Unreadable {
                page_no,
                detail: format!("free_dwords {free_dwords} exceeds usable {usable_dwords}"),
            },
            NamedPageError::EntryOverrunsPage { at, used, .. }
            | NamedPageError::TrailingWords { at, used } => {
                NamedCowError::EntryOverrun { page_no, at, used }
            }
        })?;
        if self.layout == VariableLayout::Set {
            let mut previous: Option<&NamedKey> = None;
            for (i, slot) in raw.slots.iter().enumerate() {
                let valid = match &slot.key {
                    None => raw.level > 0 && i == 0,
                    Some(key) => {
                        (raw.level > 0 || (key.0.len() >= 4 && key.0[key.0.len() - 3] == 0))
                            && previous.is_none_or(|prev| compare_keys(&prev.0, &key.0).is_lt())
                    }
                };
                if !valid {
                    return Err(NamedCowError::InvalidSetIndex {
                        table: self.name_hash,
                        detail: format!("malformed or unordered key at page {page_no}, slot {i}"),
                    });
                }
                previous = slot.key.as_ref();
            }
        }
        Ok(DecodedNode {
            level: raw.level,
            meta: (),
            slots: raw.slots,
        })
    }

    fn apply_leaf(
        &self,
        mut slots: Vec<NamedSlot>,
        edits: &[NamedEdit],
    ) -> Result<Vec<NamedSlot>, NamedCowError> {
        for edit in edits {
            let position = slots
                .iter()
                .position(|s| s.key.as_ref().is_some_and(|k| k.0 == edit.key.0));
            if self.layout == VariableLayout::Set
                && position.is_some() == (edit.kind == NamedEditKind::Insert)
            {
                return Err(NamedCowError::InvalidSetIndex {
                    table: self.name_hash,
                    detail: format!("cannot {:?} key {:x?}", edit.kind, edit.key.0),
                });
            }
            match edit.kind {
                NamedEditKind::Insert => {
                    if let Some(index) = position {
                        let existing = slots[index].value;
                        return Err(NamedCowError::Duplicate {
                            name: edit.key.text(),
                            existing: RefNo::new(existing[0], existing[1]),
                        });
                    }
                    let at = slots
                        .iter()
                        .position(|s| {
                            s.key.as_ref().is_some_and(|k| {
                                compare_keys(&k.0, &edit.key.0) == std::cmp::Ordering::Greater
                            })
                        })
                        .unwrap_or(slots.len());
                    slots.insert(
                        at,
                        NamedSlot {
                            key: Some(edit.key.clone()),
                            value: [edit.refno.word0, edit.refno.word1],
                        },
                    );
                }
                NamedEditKind::Delete => {
                    let Some(index) = position else {
                        return Err(NamedCowError::DeleteMissing {
                            name: edit.key.text(),
                        });
                    };
                    slots.remove(index);
                }
            }
        }
        Ok(slots)
    }

    fn route(
        &self,
        page_no: u32,
        slots: &[NamedSlot],
        edit: &NamedEdit,
    ) -> Result<usize, NamedCowError> {
        if slots.is_empty() {
            return Err(NamedCowError::Unreadable {
                page_no,
                detail: "internal page has no children".to_string(),
            });
        }
        Ok(route(slots, &edit.key.0))
    }

    fn child_page(&self, slot: &NamedSlot) -> Option<u32> {
        Some(slot.value[0])
    }

    fn with_child_page(&self, slot: &NamedSlot, page_no: u32, ext: u16) -> NamedSlot {
        NamedSlot {
            key: slot.key.clone(),
            value: [page_no, u32::from(ext)],
        }
    }

    fn make_child_slot(&self, key: Option<NamedKey>, page_no: u32, ext: u16) -> NamedSlot {
        NamedSlot {
            key,
            value: [page_no, u32::from(ext)],
        }
    }

    fn first_key(&self, chunk: &[NamedSlot]) -> Option<NamedKey> {
        chunk.first().and_then(|slot| slot.key.clone())
    }

    fn split_slots(
        &self,
        level: u32,
        slots: Vec<NamedSlot>,
    ) -> Result<Vec<Vec<NamedSlot>>, NamedCowError> {
        let width = self.layout.value_words(level);
        let total: usize = slots.iter().map(|slot| slot_dwords(slot, width)).sum();
        if total <= self.budget {
            return Ok(vec![slots]);
        }
        let mut chunks: Vec<Vec<NamedSlot>> = Vec::new();
        let mut current: Vec<NamedSlot> = Vec::new();
        let mut used = 0usize;
        for slot in slots {
            let need = slot_dwords(&slot, width);
            if need > self.budget {
                return Err(NamedCowError::KeyTooLong {
                    page_words: self.page_words,
                });
            }
            if used + need > self.budget && !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
                used = 0;
            }
            used += need;
            current.push(slot);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        // New roots always start with the four-word sentinel and child.
        // If no separator fits beside it, another level cannot make progress.
        if level > 0 && chunks[0].len() == 1 && chunks[0][0].key.is_none() {
            return Err(NamedCowError::KeyTooLong { page_words: self.page_words });
        }
        Ok(chunks)
    }

    fn encode_page(
        &self,
        level: u32,
        _meta: (),
        slots: &[NamedSlot],
        page_words: usize,
        _ext: u16,
    ) -> Vec<u8> {
        write_named_page(level, slots, self.name_hash, page_words, self.layout)
    }

    fn err_unreadable(&self, page_no: u32, detail: String) -> NamedCowError {
        NamedCowError::Unreadable { page_no, detail }
    }

    fn err_too_deep(&self, limit: u32) -> NamedCowError {
        NamedCowError::TooDeep { limit }
    }
}

/// Rewrite the `NAME` table at `root` with `edits`.
pub fn rewrite_named_table(
    root: PageId,
    page_words: usize,
    edits: &[NamedEdit],
    read_page: &mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
    alloc: &mut dyn FnMut() -> u32,
    page_limit: u32,
) -> Result<NamedRewrite, NamedCowError> {
    rewrite_variable_table(
        Some(root), name_table_hash(), VariableLayout::Name, edits,
        PageIo { page_words, read_page, alloc, page_limit },
    )
}

pub(super) fn rewrite_set_table(
    root: Option<PageId>,
    table: u32,
    page_words: usize,
    edits: &[NamedEdit],
    read_page: &mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
    alloc: &mut dyn FnMut() -> u32,
    page_limit: u32,
) -> Result<NamedRewrite, NamedCowError> {
    rewrite_variable_table(
        root, table, VariableLayout::Set, edits,
        PageIo { page_words, read_page, alloc, page_limit },
    )
}

fn rewrite_variable_table(
    root: Option<PageId>,
    name_hash: u32,
    layout: VariableLayout,
    edits: &[NamedEdit],
    io: PageIo<'_>,
) -> Result<NamedRewrite, NamedCowError> {
    let policy = NamedTablePolicy {
        layout,
        name_hash,
        page_words: io.page_words,
        budget: io.page_words.saturating_sub(HEADER_DWORDS),
    };
    let rewrite = rewrite_btree(&policy, root, (), edits, io)?;
    Ok(NamedRewrite {
        root: rewrite.root,
        pages: rewrite.pages,
    })
}

/// The slot to descend through for `target`: the greatest key `<= target`,
/// else the sentinel's slot, else the first. Mirrors [`crate::index::named`]'s
/// `Node::route`.
fn route(slots: &[NamedSlot], target: &[u32]) -> usize {
    let mut best: Option<usize> = None;
    let mut leftmost: Option<usize> = None;
    for (index, slot) in slots.iter().enumerate() {
        let Some(key) = &slot.key else {
            if leftmost.is_none() {
                leftmost = Some(index);
            }
            continue;
        };
        if leftmost.is_none() {
            leftmost = Some(index);
        }
        if compare_keys(&key.0, target) == std::cmp::Ordering::Greater {
            continue;
        }
        match best {
            Some(b) => {
                let best_key = slots[b].key.as_ref().expect("best is never the sentinel");
                if compare_keys(&key.0, &best_key.0) == std::cmp::Ordering::Greater {
                    best = Some(index);
                }
            }
            None => best = Some(index),
        }
    }
    best.or(leftmost).unwrap_or(0)
}

/// Serialise a `NAME`-shaped page: the seven-word header, then the entries,
/// the sentinel written as a one-word key whatever it was read as.
fn write_named_page(
    level: u32,
    slots: &[NamedSlot],
    name_hash: u32,
    page_words: usize,
    layout: VariableLayout,
) -> Vec<u8> {
    let width = layout.value_words(level);
    let used: usize = slots.iter().map(|slot| slot_dwords(slot, width)).sum();
    let free = page_words - HEADER_DWORDS - used;
    let mut buf = PageBuf::new_table(
        page_words,
        name_hash,
        level,
        VARIABLE_KEY_DWORDS,
        layout.value_words(0) as u32,
        layout.flags(),
        free,
    );
    let mut at = HEADER_DWORDS;
    for slot in slots {
        match &slot.key {
            Some(key) => {
                buf.put_word(at, key.0.len() as u32);
                for (i, word) in key.0.iter().enumerate() {
                    buf.put_word(at + 1 + i, *word);
                }
                at += 1 + key.0.len();
            }
            None => {
                buf.put_word(at, 1);
                buf.put_word(at + 1, SENTINEL_WORD);
                at += 2;
            }
        }
        for &word in &slot.value[..width] {
            buf.put_word(at, word);
            at += 1;
        }
    }
    buf.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::named::{decode_page as decode_named_page, encode_name};
    use std::collections::HashMap;

    #[test]
    fn set_rejects_incompatible_headers_missing_entries_and_unusable_separators() {
        let table = e3d_attlib::db1_hash("UDASTB");
        let edit = |key: Vec<u32>, kind| NamedEdit {
            key: NamedKey(key),
            kind,
            refno: RefNo::new(0, 0),
        };
        let insert = edit(vec![42, 77, 0, 1, 2], NamedEditKind::Insert);
        let delete = edit(vec![42, 77, 0, 1, 2], NamedEditKind::Delete);
        let page = write_named_page(0, &[], table, PAGE_WORDS, VariableLayout::Set);
        for (offset, word) in [(3, 4u32), (4, 2), (5, 0), (6, u32::MAX)] {
            let mut bad = page.clone();
            bad[4 * offset..4 * offset + 4].copy_from_slice(&word.to_be_bytes());
            let result = rewrite_set_table(
                Some(PageId::primary(1)), table, PAGE_WORDS, std::slice::from_ref(&insert),
                &mut |_| Ok(bad.clone()), &mut || panic!("must reject before allocation"), 3,
            );
            assert!(matches!(result, Err(NamedCowError::InvalidSetIndex { .. })));
        }
        let missing = rewrite_set_table(None, table, PAGE_WORDS, &[delete],
            &mut |_| unreachable!(), &mut || unreachable!(), 3);
        assert!(matches!(missing, Err(NamedCowError::InvalidSetIndex { .. })));
        let long = edit(vec![43; PAGE_WORDS - HEADER_DWORDS - 1], NamedEditKind::Insert);
        let result = rewrite_set_table(None, table, PAGE_WORDS, &[insert, long],
            &mut |_| unreachable!(), &mut || 1, 3);
        assert!(matches!(result, Err(NamedCowError::KeyTooLong { .. })));
    }

    const PAGE_WORDS: usize = 64;

    struct Store {
        pages: HashMap<u32, Vec<u8>>,
        next: u32,
    }

    impl Store {
        fn leaf(&mut self, entries: &[(&str, RefNo)]) -> u32 {
            let slots: Vec<NamedSlot> = entries
                .iter()
                .map(|(name, refno)| NamedSlot {
                    key: Some(encode_name(name)),
                    value: [refno.word0, refno.word1],
                })
                .collect();
            let page = self.next;
            self.next += 1;
            self.pages
                .insert(page, write_named_page(0, &slots, name_table_hash(), PAGE_WORDS, VariableLayout::Name));
            page
        }
    }

    fn rewrite(store: &mut Store, root: u32, edits: &[NamedEdit]) -> Result<NamedRewrite, NamedCowError> {
        let snapshot: HashMap<u32, Vec<u8>> = store.pages.clone();
        let mut next = store.next;
        let result = {
            let mut read = |p: u32| snapshot.get(&p).cloned().ok_or_else(|| format!("no page {p}"));
            let mut alloc = || {
                let p = next;
                next += 1;
                p
            };
            rewrite_named_table(PageId::primary(root), PAGE_WORDS, edits, &mut read, &mut alloc, 1000)
        };
        if let Ok(rewrite) = &result {
            store.next = next;
            for (page, bytes) in &rewrite.pages {
                store.pages.insert(*page, bytes.clone());
            }
        }
        result
    }

    fn names(store: &Store, root: u32) -> Vec<(String, RefNo)> {
        fn walk(store: &Store, page: u32, out: &mut Vec<(String, RefNo)>) {
            let data = &store.pages[&page];
            let node = decode_named_page(data, name_table_hash()).unwrap();
            for slot in &node.slots {
                match &slot.key {
                    Some(key) if node.level == 0 => {
                        out.push((key.text(), RefNo::new(slot.value[0], slot.value[1])))
                    }
                    _ if node.level == 0 => {}
                    _ => walk(store, slot.value[0], out),
                }
            }
        }
        let mut out = Vec::new();
        walk(store, root, &mut out);
        out
    }

    #[test]
    fn insert_places_in_key_order_and_delete_removes() {
        let mut store = Store { pages: HashMap::new(), next: 100 };
        let leaf = store.leaf(&[("/AAA", RefNo::new(1, 1)), ("/CCC", RefNo::new(1, 3))]);

        let result = rewrite(
            &mut store,
            leaf,
            &[NamedEdit { key: encode_name("/BBB"), refno: RefNo::new(1, 2), kind: NamedEditKind::Insert }],
        )
        .unwrap();
        assert_eq!(
            names(&store, result.root.page),
            vec![
                ("/AAA".into(), RefNo::new(1, 1)),
                ("/BBB".into(), RefNo::new(1, 2)),
                ("/CCC".into(), RefNo::new(1, 3)),
            ]
        );

        let result = rewrite(
            &mut store,
            result.root.page,
            &[NamedEdit { key: encode_name("/AAA"), refno: RefNo::new(0, 0), kind: NamedEditKind::Delete }],
        )
        .unwrap();
        assert_eq!(
            names(&store, result.root.page),
            vec![("/BBB".into(), RefNo::new(1, 2)), ("/CCC".into(), RefNo::new(1, 3))]
        );
    }

    #[test]
    fn a_duplicate_name_is_refused_as_conflict_561() {
        let mut store = Store { pages: HashMap::new(), next: 100 };
        let leaf = store.leaf(&[("/AAA", RefNo::new(1, 1))]);
        let error = rewrite(
            &mut store,
            leaf,
            &[NamedEdit { key: encode_name("/AAA"), refno: RefNo::new(9, 9), kind: NamedEditKind::Insert }],
        )
        .unwrap_err();
        assert!(matches!(error, NamedCowError::Duplicate { existing, .. } if existing == RefNo::new(1, 1)), "{error}");
    }

    #[test]
    fn a_leaf_that_overflows_splits_and_grows_a_root() {
        let mut store = Store { pages: HashMap::new(), next: 100 };
        // Budget is 64 - 7 = 57 dwords; each /NAMEnn is 1 + 2 + 2 = 5 dwords,
        // so eleven of them (55) is near full and one more forces a split.
        let entries: Vec<(String, RefNo)> = (0..11).map(|i| (format!("/NAME{i:02}"), RefNo::new(1, i + 1))).collect();
        let refs: Vec<(&str, RefNo)> = entries.iter().map(|(n, r)| (n.as_str(), *r)).collect();
        let leaf = store.leaf(&refs);
        let result = rewrite(
            &mut store,
            leaf,
            &[NamedEdit { key: encode_name("/NAME99"), refno: RefNo::new(1, 99), kind: NamedEditKind::Insert }],
        )
        .unwrap();
        let out = names(&store, result.root.page);
        assert_eq!(out.len(), 12);
        let mut sorted = out.clone();
        sorted.sort_by(|a, b| compare_keys(&encode_name(&a.0).0, &encode_name(&b.0).0));
        assert_eq!(out, sorted, "still in key order across the split");
    }

    #[test]
    fn deleting_every_entry_in_a_split_leaf_leaves_remaining_names_intact() {
        let mut store = Store { pages: HashMap::new(), next: 100 };
        let entries: Vec<(String, RefNo)> = (0..12)
            .map(|i| (format!("/NAME{i:02}"), RefNo::new(1, i + 1)))
            .collect();
        let refs: Vec<(&str, RefNo)> = entries.iter().map(|(n, r)| (n.as_str(), *r)).collect();
        let leaf = store.leaf(&refs[..11]);
        let split = rewrite(
            &mut store,
            leaf,
            &[NamedEdit {
                key: encode_name(&entries[11].0),
                refno: entries[11].1,
                kind: NamedEditKind::Insert,
            }],
        )
        .unwrap();
        // Delete the upper 8 keys so the second split child leaf is completely emptied.
        let deletes: Vec<NamedEdit> = entries[4..]
            .iter()
            .map(|(n, _)| NamedEdit {
                key: encode_name(n),
                refno: RefNo::new(0, 0),
                kind: NamedEditKind::Delete,
            })
            .collect();
        let after = rewrite(&mut store, split.root.page, &deletes).unwrap();
        let remaining = names(&store, after.root.page);
        assert_eq!(remaining.len(), 4);
    }

    #[test]
    fn bulk_insert_splitting_past_one_internal_page_grows_multi_level_root() {
        let small_page_words = 40;
        let leaf_slots = vec![NamedSlot {
            key: Some(encode_name("/N0000")),
            value: [1, 1],
        }];
        let mut pages = HashMap::from([(
            100u32,
            write_named_page(0, &leaf_slots, name_table_hash(), small_page_words, VariableLayout::Name),
        )]);
        let mut next = 101u32;
        let edits: Vec<NamedEdit> = (1..=50)
            .map(|i| NamedEdit {
                key: encode_name(&format!("/N{i:04}")),
                refno: RefNo::new(1, i + 1),
                kind: NamedEditKind::Insert,
            })
            .collect();

        let snapshot = pages.clone();
        let mut read = |p: u32| snapshot.get(&p).cloned().ok_or_else(|| format!("no page {p}"));
        let mut alloc = || {
            let p = next;
            next += 1;
            p
        };
        let rewrite = rewrite_named_table(
            PageId::primary(100),
            small_page_words,
            &edits,
            &mut read,
            &mut alloc,
            1000,
        )
        .expect("multi-level named root split");
        for (page, bytes) in rewrite.pages {
            pages.insert(page, bytes);
        }
        let root = decode_named_page(&pages[&rewrite.root.page], name_table_hash()).unwrap();
        assert!(root.level >= 2, "expected multi-level root growth, got level {}", root.level);

        let store = Store { pages, next };
        let all = names(&store, rewrite.root.page);
        assert_eq!(all.len(), 51);
        let mut sorted = all.clone();
        sorted.sort_by(|a, b| compare_keys(&encode_name(&a.0).0, &encode_name(&b.0).0));
        assert_eq!(all, sorted);
    }

    #[test]
    fn truncated_or_unaligned_page_is_rejected_without_panicking() {
        for bad in [vec![0u8; 12], vec![0u8; 29]] {
            let mut read = |_: u32| Ok(bad.clone());
            let mut alloc = || 2u32;
            let err = rewrite_named_table(
                PageId::primary(1),
                PAGE_WORDS,
                &[],
                &mut read,
                &mut alloc,
                100,
            )
            .unwrap_err();
            assert!(matches!(err, NamedCowError::Unreadable { page_no: 1, .. }), "{err}");
        }
    }
}
