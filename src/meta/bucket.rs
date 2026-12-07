//! The page-1 bucket table: `core.dll`'s per-extent refno counter
//! (`docs/evidence/2026-09-22-core-dll-refno-allocation.md`, S6b read side).
//!
//! Physical page 1 of a dabacon file is a **bucket page** (its first word is the
//! page type 1, as page 0 is 0, a session page 3 and an index page 5). It holds,
//! for each extent that has grown, the next `word1` to hand out there. E3D
//! claims the extent's entry at NEW and advances the counter in place at
//! SAVEWORK (`2GNE` / `2UP1UOR`); `DB_DB::updateBucketList` rebuilds the table
//! from the live elements only under the ADMIN reconfigurer
//! (`docs/evidence/2026-10-05-s6b-bucket-evidence.md`). A new element takes its
//! `word1` from this counter, which is why a database keeps allocating past the
//! highest live `word1` after E3D's own deletes — and why a number issued
//! without advancing the counter is handed out again.
//!
//! Layout (big-endian words), read off four installed databases:
//!
//! ```text
//! word 0 : 1            page type (bucket)
//! word 1 : 0xFFFFFFFF   marker
//! word 2 : 2 + 3·n      n = number of entries below
//! word 3.. : { [extent_word0][next_word1][0] }·n
//! ```
//!
//! Only the **secondary** extents appear — the ones E3D allocates new elements
//! into. The primary extent (`primary_extent_ref`) holds the bootstrap `WORLD`
//! and `MNUM` and does not grow, so it has no entry; a database whose elements
//! are all in the primary extent (a small dictionary) has no entries at all.
//! `ams8000_0001`: `(24384, 26506)` `(32576, 98)`; `ams251142_0001`:
//! `(2013287686, 947)`; `TES023`: `(17419, 331)`; `ams5100_0001`: none.
//!
//! Transaction allocates from the greater of the pinned index maximum plus one
//! and this NextAvailable counter, and on commit raises each listed counter
//! above every `word1` it issued, rewriting page 1 in place
//! (`docs/adr/0003-page-1-in-place-bucket-write.md`).

/// One extent's next-`word1` counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketEntry {
    /// The extent's `RefNo::word0` prefix — `primary_extent_ref + 0x2000·(ext-1)`.
    pub extent_word0: u32,
    /// The next `word1` E3D would hand out in this extent: above every live
    /// `word1` there (a number E3D deleted is not reused).
    pub next_word1: u32,
    /// The entry's third word: E3D's claim, the number of the user holding the
    /// bucket from NEW until leaving. Zero on every installed database at rest;
    /// carried so a round-trip is exact and the write side keeps it as found.
    pub extra: u32,
}

/// The page-1 bucket table: one [`BucketEntry`] per grown extent.
///
/// [`BucketTable::to_page`] is the inverse of [`BucketTable::parse`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BucketTable {
    pub entries: Vec<BucketEntry>,
    /// Everything on the page past the entries, and word 2 when it states
    /// more entries than the walk read.
    pub(crate) unparsed: Unparsed,
}

use super::{be_u32_at, put_be_u32, MetaPageError, Unparsed};
use crate::page::PageSize;

/// The bucket page's type word (word 0).
pub const BUCKET_PAGE_TYPE: u32 = 1;
/// The physical page the table lives on.
const PAGE_INDEX: u32 = 1;
/// The marker at word 1.
const MARKER: u32 = 0xFFFF_FFFF;
/// Words of the fixed header before the entries.
pub(crate) const HEADER_WORDS: usize = 3;
/// Words per entry.
pub(crate) const ENTRY_WORDS: usize = 3;

/// Word 2 for `entries` entries: `2 + 3·n`.
fn entry_count_word(entries: usize) -> u32 {
    (2 + entries * ENTRY_WORDS) as u32
}

impl BucketTable {
    /// Parse physical page 1. `None`-shaped errors are returned as `Err(String)`
    /// naming what did not fit the shape, so a page that is not a bucket table is
    /// refused rather than read as garbage.
    pub fn parse(page: &[u8]) -> Result<Self, String> {
        let word = |i: usize| -> Result<u32, String> {
            page.get(i * 4..i * 4 + 4)
                .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
                .ok_or_else(|| format!("bucket page is too short for word {i} ({} bytes)", page.len()))
        };
        let page_type = word(0)?;
        if page_type != BUCKET_PAGE_TYPE {
            return Err(format!("page 1 word 0 is {page_type}, not the bucket page type {BUCKET_PAGE_TYPE}"));
        }
        let marker = word(1)?;
        if marker != MARKER {
            return Err(format!("page 1 word 1 is {marker:#x}, not the bucket marker {MARKER:#x}"));
        }
        // Word 2 is `2 + 3·n`. Take the entry count from it, and stop early at a
        // zero extent word so a shorter-than-stated table is read, not overrun.
        let n = word(2)?;
        if n < 2 || !(n - 2).is_multiple_of(ENTRY_WORDS as u32) {
            return Err(format!("bucket word count {n} is not 2 + 3*n"));
        }
        let count = ((n - 2) / ENTRY_WORDS as u32) as usize;
        let available = (page.len() / 4).saturating_sub(HEADER_WORDS) / ENTRY_WORDS;
        if count > available {
            return Err(format!("bucket page claims {count} entries but holds at most {available}"));
        }
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let base = HEADER_WORDS + index * ENTRY_WORDS;
            let extent_word0 = word(base)?;
            if extent_word0 == 0 {
                break;
            }
            entries.push(BucketEntry {
                extent_word0,
                next_word1: word(base + 1)?,
                extra: word(base + 2)?,
            });
        }

        let mut unparsed = page.to_vec();
        unparsed[..8].fill(0);
        if n == entry_count_word(entries.len()) {
            unparsed[8..12].fill(0);
        }
        unparsed[HEADER_WORDS * 4..(HEADER_WORDS + entries.len() * ENTRY_WORDS) * 4].fill(0);
        Ok(Self { entries, unparsed: Unparsed::new(unparsed) })
    }

    /// The table as a page of `page_size`: the inverse of [`Self::parse`].
    ///
    /// For a page `p` that parses, `parse(p)?.to_page(size)? == p` byte for
    /// byte, `size` being the page size page 0 states; the words past the
    /// entries are carried as `parse` found them. A table that was not parsed
    /// ([`BucketTable::default`] plus entries) writes them as zero.
    ///
    /// Word 2 is `2 + 3n` for the `n` entries, except that a count `parse`
    /// found larger than the entries it read (the walk stopped at a zero
    /// extent word) is kept while the page still stops the walk there.
    ///
    /// Refused ([`MetaPageError::Unwritable`]): a size other than the page the
    /// table was parsed from, more entries than the page holds, and an entry
    /// whose extent word is 0, which would end the table at that entry.
    pub fn to_page(&self, page_size: PageSize) -> Result<Vec<u8>, MetaPageError> {
        let unwritable = |detail: String| MetaPageError::Unwritable { page_no: PAGE_INDEX, detail };
        let len = page_size.bytes();
        let mut page = match self.unparsed.bytes() {
            [] => vec![0; len],
            carried if carried.len() == len => carried.to_vec(),
            carried => {
                return Err(unwritable(format!(
                    "the table was parsed from a {}-byte page, not a {len}-byte one",
                    carried.len()
                )))
            }
        };
        let capacity = (len / 4).saturating_sub(HEADER_WORDS) / ENTRY_WORDS;
        if self.entries.len() > capacity {
            return Err(unwritable(format!(
                "{} bucket entries do not fit a {len}-byte page, which holds {capacity}",
                self.entries.len()
            )));
        }
        if let Some(index) = self.entries.iter().position(|e| e.extent_word0 == 0) {
            return Err(unwritable(format!("bucket entry {index} has extent word 0, which ends the table there")));
        }

        put_be_u32(&mut page, 0, BUCKET_PAGE_TYPE);
        put_be_u32(&mut page, 4, MARKER);
        let exact = entry_count_word(self.entries.len());
        let stated = be_u32_at(&page, 8).unwrap_or(0);
        let walk_stops = be_u32_at(&page, (HEADER_WORDS + self.entries.len() * ENTRY_WORDS) * 4).is_none_or(|w| w == 0);
        put_be_u32(&mut page, 8, if stated > exact && walk_stops { stated } else { exact });
        for (index, entry) in self.entries.iter().enumerate() {
            let at = (HEADER_WORDS + index * ENTRY_WORDS) * 4;
            put_be_u32(&mut page, at, entry.extent_word0);
            put_be_u32(&mut page, at + 4, entry.next_word1);
            put_be_u32(&mut page, at + 8, entry.extra);
        }

        let back = Self::parse(&page).map_err(unwritable)?;
        if back.entries != self.entries {
            return Err(unwritable("the written page does not read back as this bucket table".to_string()));
        }
        Ok(page)
    }

    /// The next `word1` E3D would hand out in `extent_word0`, if the table names
    /// that extent (the primary extent and an ungrown one are not named).
    pub fn next_word1(&self, extent_word0: u32) -> Option<u32> {
        self.entries.iter().find(|e| e.extent_word0 == extent_word0).map(|e| e.next_word1)
    }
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

    #[test]
    fn two_entries_are_read_as_the_ams8000_bucket_table() {
        let table = BucketTable::parse(&page(&[1, 0xFFFF_FFFF, 8, 24_384, 26_496, 0, 32_576, 98, 0])).unwrap();
        assert_eq!(
            table.entries,
            vec![
                BucketEntry { extent_word0: 24_384, next_word1: 26_496, extra: 0 },
                BucketEntry { extent_word0: 32_576, next_word1: 98, extra: 0 },
            ]
        );
        assert_eq!(table.next_word1(24_384), Some(26_496));
        assert_eq!(table.next_word1(32_576), Some(98));
        assert_eq!(table.next_word1(16_192), None, "the primary extent has no counter");
    }

    #[test]
    fn no_entries_is_a_dictionary_that_never_grew() {
        let table = BucketTable::parse(&page(&[1, 0xFFFF_FFFF, 2])).unwrap();
        assert!(table.entries.is_empty());
        assert_eq!(table.next_word1(13_292), None);
    }

    #[test]
    fn a_page_that_is_not_a_bucket_table_is_refused() {
        assert!(BucketTable::parse(&page(&[0, 0xFFFF_FFFF, 2])).is_err(), "page type 0 is page 0, not a bucket");
        assert!(BucketTable::parse(&page(&[1, 0, 2])).is_err(), "the marker must be present");
        assert!(BucketTable::parse(&[0u8; 4]).is_err(), "a truncated page is refused");
    }

    #[test]
    fn a_zero_extent_word_stops_the_walk() {
        // Word 2 claims three entries, but the second is zeroed: read one.
        let table = BucketTable::parse(&page(&[1, 0xFFFF_FFFF, 11, 24_384, 26_496, 0, 0, 0, 0])).unwrap();
        assert_eq!(table.entries.len(), 1);
    }

    /// Page sizes `PageSize` accepts; the smallest holds 9 entries.
    const PAGE_WORDS: [u32; 4] = [32, 128, 512, 1024];

    fn capacity(words: u32) -> usize {
        (words as usize - HEADER_WORDS) / ENTRY_WORDS
    }

    fn size(words: u32) -> PageSize {
        PageSize::from_header_words(words).unwrap()
    }

    fn word(page: &[u8], index: usize) -> u32 {
        u32::from_be_bytes(page[index * 4..index * 4 + 4].try_into().unwrap())
    }

    /// A page 1 that parses: type 1, the marker and a count of `2 + 3k` for
    /// `k` up to what the page holds. Every other word is random, and about
    /// one extent word in eight is zero, which ends the walk early.
    fn valid_page1() -> impl proptest::strategy::Strategy<Value = (u32, Vec<u8>)> {
        use proptest::prelude::*;
        proptest::sample::select(PAGE_WORDS.to_vec())
            .prop_flat_map(|words| {
                (
                    Just(words),
                    0..=capacity(words),
                    proptest::collection::vec(any::<u32>(), words as usize),
                    proptest::collection::vec(0u8..8, capacity(words)),
                )
            })
            .prop_map(|(words, k, mut body, zero)| {
                body[0] = BUCKET_PAGE_TYPE;
                body[1] = MARKER;
                body[2] = entry_count_word(k);
                for (index, roll) in zero.into_iter().enumerate() {
                    if roll == 0 {
                        body[HEADER_WORDS + index * ENTRY_WORDS] = 0;
                    }
                }
                (words, page_of(&body))
            })
    }

    fn page_of(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn entries(max: usize) -> impl proptest::strategy::Strategy<Value = Vec<BucketEntry>> {
        use proptest::prelude::*;
        proptest::collection::vec((1u32.., any::<u32>(), any::<u32>()), 0..=max).prop_map(|raw| {
            raw.into_iter()
                .map(|(extent_word0, next_word1, extra)| BucketEntry { extent_word0, next_word1, extra })
                .collect()
        })
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

        /// Parse, then write: the same bytes, past the entries included.
        #[test]
        fn a_page_that_parses_writes_back_byte_for_byte((words, page) in valid_page1()) {
            let table = BucketTable::parse(&page).unwrap();
            proptest::prop_assert_eq!(table.to_page(size(words)).unwrap(), page);
        }

        /// Random legal entries over a parsed page (or none): they read back,
        /// and the words past both the old and the new table are carried.
        #[test]
        fn random_legal_entries_read_back_as_themselves(
            (words, page) in valid_page1(),
            new in entries(9),
            fresh in proptest::bool::ANY,
        ) {
            let mut table = if fresh { BucketTable::default() } else { BucketTable::parse(&page).unwrap() };
            table.entries = new.clone();
            let written = table.to_page(size(words)).unwrap();
            let back = BucketTable::parse(&written).unwrap();
            proptest::prop_assert_eq!(&back.entries, &new);
            proptest::prop_assert_eq!(back.to_page(size(words)).unwrap(), written.clone(), "writing what was read back changes nothing");
            let old_table_end = HEADER_WORDS + ((word(&page, 2) as usize - 2) / ENTRY_WORDS).max(new.len()) * ENTRY_WORDS;
            for index in old_table_end..words as usize {
                let expected = if fresh { 0 } else { word(&page, index) };
                proptest::prop_assert_eq!(word(&written, index), expected, "word {} is carried", index);
            }
        }
    }

    #[test]
    fn the_ams8000_table_writes_back_and_a_raised_counter_lands_in_place() {
        let before = page(&[1, MARKER, 8, 24_384, 26_496, 0, 32_576, 98, 0]);
        let mut table = BucketTable::parse(&before).unwrap();
        assert_eq!(table.to_page(size(512)).unwrap(), before);
        table.entries[0].next_word1 = 26_510;
        let after = table.to_page(size(512)).unwrap();
        let changed: Vec<usize> = (0..512).filter(|&i| word(&after, i) != word(&before, i)).collect();
        assert_eq!(changed, vec![4]);
    }

    /// A count past a zero extent word is kept while the walk still stops
    /// at the entries. Once it would run on into a carried slot, word 2
    /// becomes `2 + 3n` and the slot stays as found.
    #[test]
    fn a_count_past_a_zero_extent_word_is_kept_while_the_walk_stops_there() {
        let before = page(&[1, MARKER, 11, 24_384, 26_496, 0, 0, 7, 0, 99, 5, 0]);
        let mut table = BucketTable::parse(&before).unwrap();
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.to_page(size(512)).unwrap(), before);

        let shrunk = BucketTable { entries: vec![], ..table.clone() }.to_page(size(512)).unwrap();
        assert_eq!(word(&shrunk, 2), 11, "slot 0 is now zero, so the stated count still ends the walk");
        assert!(BucketTable::parse(&shrunk).unwrap().entries.is_empty());

        table.entries.push(BucketEntry { extent_word0: 32_576, next_word1: 1, extra: 0 });
        let grown = table.to_page(size(512)).unwrap();
        assert_eq!(word(&grown, 2), 8, "slot 2 holds 99, so a count of 11 would read it as a third entry");
        assert_eq!(BucketTable::parse(&grown).unwrap().entries, table.entries);
        assert_eq!((word(&grown, 9), word(&grown, 10)), (99, 5), "the slot past the table is carried");
    }

    #[test]
    fn a_table_the_page_cannot_state_is_refused() {
        let unwritable = |table: &BucketTable, words: u32| match table.to_page(size(words)) {
            Err(MetaPageError::Unwritable { page_no: 1, detail }) => detail,
            other => panic!("expected a refusal, got {other:?}"),
        };
        let parsed = BucketTable::parse(&page(&[1, MARKER, 2])).unwrap();
        assert!(unwritable(&parsed, 1024).contains("2048-byte page"));

        let mut zero = BucketTable::default();
        zero.entries.push(BucketEntry { extent_word0: 0, next_word1: 1, extra: 0 });
        assert!(unwritable(&zero, 512).contains("extent word 0"));

        let full = BucketTable {
            entries: vec![BucketEntry { extent_word0: 1, next_word1: 1, extra: 0 }; capacity(32) + 1],
            ..BucketTable::default()
        };
        assert!(unwritable(&full, 32).contains("holds 9"));
    }

    #[test]
    fn a_fresh_table_writes_a_zero_page_but_for_its_words() {
        let table = BucketTable {
            entries: vec![BucketEntry { extent_word0: 17_419, next_word1: 331, extra: 0 }],
            ..BucketTable::default()
        };
        assert_eq!(table.to_page(size(512)).unwrap(), page(&[1, MARKER, 5, 17_419, 331, 0]));
    }

    #[test]
    fn malformed_count_is_refused_before_allocating_entries() {
        for count in [0, 1, 3, 4, 6, u32::MAX] {
            assert!(BucketTable::parse(&page(&[1, MARKER, count])).is_err(), "bad word count {count}");
        }
        assert!(BucketTable::parse(&[1u32, MARKER, 5].into_iter().flat_map(u32::to_be_bytes).collect::<Vec<_>>()).is_err());
    }
}
