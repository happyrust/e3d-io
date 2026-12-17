//! Page 1 on write: the bucket counters a [`Transaction`](super::Transaction)
//! raises in place (S6b, requirement 13; `docs/adr/0003-page-1-in-place-bucket-write.md`).
//!
//! E3D hands out a new element's `word1` from the counter on physical page 1
//! ([`crate::meta::bucket`]) and reuses a number e3d-io issued and deleted when
//! the counter never passed it (`bucket.collision`). It reads and writes page 1
//! in place, not through page 0 (`bucket.persist`), so the counter is raised
//! where it lives.
//!
//! Each listed extent's counter becomes `max(counter, required)`, `required`
//! being one past the highest `word1` of that extent in the pinned index (the
//! base, or Merge_Latest when merging) and among issued IDs. A committed
//! batch includes cancelled automatic IDs and surviving caller-given IDs. Nothing
//! else on the page changes: entries keep their order, word 2 its count, and
//! every third word — E3D's claim — the value it had. Multiwrite can append
//! new buckets for previously unlisted secondary extents.

use std::collections::BTreeMap;

use crate::engine::ReadOnlyEngine;
use crate::meta::bucket::{BucketEntry, BucketTable, ENTRY_WORDS, HEADER_WORDS};
use crate::page::PageSize;
use crate::refno::RefNo;

use super::TransactionError;

/// Page 1 with the batch's counters raised, or `None` when it stays as it is:
/// no counter to raise, a page that does not read as a bucket table, or an
/// extent listed twice. `engine` reads the pinned session. `issued` includes
/// automatically allocated IDs cancelled before SAVEWORK (X5 V3a and V3b).
/// Each of `added` ([`new_buckets`]) is appended as
/// `(word0, its highest issued word1 + 1, 0)`, word 2 growing by 3, as
/// `2GNE` appends a bucket it opens and SAVEWORK raises it (AF-60).
pub(crate) fn raised_page1(
    engine: &mut ReadOnlyEngine,
    page1: &[u8],
    issued: &[RefNo],
    added: &[u32],
) -> Result<Option<Vec<u8>>, TransactionError> {
    let raised = raised_listed(engine, page1, issued)?;
    if added.is_empty() {
        return Ok(raised);
    }
    let page = raised.as_deref().unwrap_or(page1);
    let Ok(mut table) = BucketTable::parse(page) else {
        return Ok(raised);
    };
    for &word0 in added {
        let Some(max) = issued.iter().filter(|r| r.word0 == word0).map(|r| r.word1).max() else { continue };
        if table.entries.iter().any(|e| e.extent_word0 == word0) {
            continue;
        }
        table.entries.push(BucketEntry {
            extent_word0: word0,
            next_word1: max.checked_add(1).ok_or(TransactionError::RefnoExhausted { word0 })?,
            extra: 0,
        });
    }
    let size = PageSize::from_header_words((page.len() / 4) as u32)
        .map_err(|e| TransactionError::NoBucket { detail: format!("page 1: {e}") })?;
    let page = table.to_page(size).map_err(|e| TransactionError::NoBucket { detail: e.to_string() })?;
    Ok(Some(page))
}

/// The bucket number an extent word0 of database `dbno` stands for: the
/// inverse of `dbno & 0x1FFF | ((bucket | dbno & 0x3E000) << 13)`.
pub(crate) fn bucket_number(word0: u32) -> u32 {
    (word0 >> 13) & 0x1FFF
}

/// Extents with issued IDs that page 1 does not list, the
/// primary one aside, in bucket order: a bucket the session opened, and the
/// extents of refnos a caller gave (`Transaction::insert_with_refno`) — each
/// needs its entry, or E3D's next session would open that bucket again over
/// the elements already in it.
///
/// 这批插入有落在主 extent 之外的，page 1 却读不成 bucket 表时报错：返回空表就等于不给
/// 这些 bucket 登记。只往主 extent 插入时用不到这张表，不报错。
pub(crate) fn new_buckets(
    page1: &[u8],
    primary: u32,
    issued: &[RefNo],
) -> Result<Vec<u32>, TransactionError> {
    let mut added: Vec<u32> = issued.iter().map(|r| r.word0).filter(|&w| w != primary).collect();
    if added.is_empty() {
        return Ok(added);
    }
    let table = BucketTable::parse(page1)
        .map_err(|e| TransactionError::NoBucket { detail: format!("page 1: {e}") })?;
    added.retain(|&w| table.next_word1(w).is_none());
    added.sort_unstable_by_key(|&w| (bucket_number(w), w));
    added.dedup();
    Ok(added)
}

/// [`raised_page1`] for the extents page 1 already lists.
fn raised_listed(
    engine: &mut ReadOnlyEngine,
    page1: &[u8],
    issued: &[RefNo],
) -> Result<Option<Vec<u8>>, TransactionError> {
    let Ok(table) = BucketTable::parse(page1) else {
        return Ok(None);
    };
    let mut highest: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    for entry in &table.entries {
        if highest.insert(entry.extent_word0, None).is_some() {
            return Ok(None);
        }
    }
    if highest.is_empty() {
        return Ok(None);
    }
    index_maxima(engine, &mut highest)?;
    for refno in issued {
        if let Some(max) = highest.get_mut(&refno.word0) {
            *max = Some(max.map_or(refno.word1, |m| m.max(refno.word1)));
        }
    }
    let mut required = BTreeMap::new();
    for (word0, max) in highest {
        if let Some(max) = max {
            required.insert(word0, max.checked_add(1).ok_or(TransactionError::RefnoExhausted { word0 })?);
        }
    }
    Ok(raise(page1, &required))
}

/// Each listed extent's highest `word1` in the engine's index via rightmost-path seek.
fn index_maxima(
    engine: &mut ReadOnlyEngine,
    highest: &mut BTreeMap<u32, Option<u32>>,
) -> Result<(), TransactionError> {
    let root = engine.index_root();
    for (&word0, max) in highest.iter_mut() {
        let mut cursor = engine.index_cursor();
        let hit = match word0.checked_add(1) {
            Some(next) => cursor.last_before(RefNo::new(next, 0)),
            None => cursor.last(),
        }
        .map_err(|error| crate::error::E3dReaderError::IndexError { page_no: root.page, detail: error.to_string() })?;
        *max = hit.filter(|r| r.refno.word0 == word0).map(|r| r.refno.word1);
    }
    Ok(())
}

/// `page1` with each listed extent's counter raised to its `required` value,
/// or `None` when none rises. Counters only go up, and only counter words are
/// written.
pub(crate) fn raise(page1: &[u8], required: &BTreeMap<u32, u32>) -> Option<Vec<u8>> {
    let table = BucketTable::parse(page1).ok()?;
    let mut page = page1.to_vec();
    let mut raised = false;
    for (index, entry) in table.entries.iter().enumerate() {
        let Some(&floor) = required.get(&entry.extent_word0) else {
            continue;
        };
        if floor > entry.next_word1 {
            super::pages::put_be_word(&mut page, (HEADER_WORDS + index * ENTRY_WORDS + 1) * 4, floor);
            raised = true;
        }
    }
    raised.then_some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(words: &[u32]) -> Vec<u8> {
        let mut page = vec![0u8; 2048];
        for (i, w) in words.iter().enumerate() {
            page[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
        }
        page
    }

    fn words(page: &[u8], count: usize) -> Vec<u32> {
        (0..count).map(|i| u32::from_be_bytes(page[i * 4..i * 4 + 4].try_into().unwrap())).collect()
    }

    const AMS8000: [u32; 9] = [1, 0xFFFF_FFFF, 8, 24_384, 26_506, 0, 32_576, 98, 0];

    // Feature: write-path-phase-3, Property 27: 页 1 桶表写侧（仅当需求 13 第 3 条成立）
    #[test]
    fn a_counter_below_its_floor_rises_and_nothing_else_moves() {
        let before = page(&AMS8000);
        let after = raise(&before, &BTreeMap::from([(24_384, 26_509)])).unwrap();
        assert_eq!(words(&after, 9), [1, 0xFFFF_FFFF, 8, 24_384, 26_509, 0, 32_576, 98, 0]);
        assert_eq!(after[36..], before[36..]);
    }

    // Feature: write-path-phase-3, Property 27: 页 1 桶表写侧（仅当需求 13 第 3 条成立）
    #[test]
    fn a_counter_never_goes_down() {
        let before = page(&AMS8000);
        assert_eq!(raise(&before, &BTreeMap::from([(24_384, 26_000)])), None);
        assert_eq!(raise(&before, &BTreeMap::from([(24_384, 26_506)])), None, "equal is not a raise");
    }

    // Feature: write-path-phase-3, Property 27: 页 1 桶表写侧（仅当需求 13 第 3 条成立）
    #[test]
    fn the_third_word_is_kept_as_found() {
        let mut claimed = AMS8000;
        claimed[5] = 4;
        let after = raise(&page(&claimed), &BTreeMap::from([(24_384, 26_510), (32_576, 120)])).unwrap();
        assert_eq!(words(&after, 9), [1, 0xFFFF_FFFF, 8, 24_384, 26_510, 4, 32_576, 120, 0]);
    }

    // Feature: write-path-phase-3, Property 27: 页 1 桶表写侧（仅当需求 13 第 3 条成立）
    #[test]
    fn an_extent_page_1_does_not_list_gets_no_entry() {
        assert_eq!(raise(&page(&AMS8000), &BTreeMap::from([(16_192, 900)])), None);
        assert_eq!(raise(&page(&[1, 0xFFFF_FFFF, 2]), &BTreeMap::from([(13_292, 5)])), None, "a dictionary with no entries");
    }

    #[test]
    fn a_page_that_is_not_a_bucket_table_is_left_alone() {
        let mut not_a_bucket = AMS8000;
        not_a_bucket[0] = 0;
        assert_eq!(raise(&page(&not_a_bucket), &BTreeMap::from([(24_384, 30_000)])), None);
    }

    #[test]
    fn a_page_1_that_is_not_a_bucket_table_refuses_an_extent_it_would_have_to_list() {
        let mut not_a_bucket = AMS8000;
        not_a_bucket[0] = 0;
        let not_a_table = page(&not_a_bucket);
        assert!(matches!(
            new_buckets(&not_a_table, 24_384, &[RefNo::new(16_192, 1)]),
            Err(TransactionError::NoBucket { .. })
        ));
        assert_eq!(
            new_buckets(&not_a_table, 24_384, &[RefNo::new(24_384, 900)]).expect("no table is needed"),
            Vec::<u32>::new(),
            "an insert into the primary extent needs no entry"
        );
    }
}
