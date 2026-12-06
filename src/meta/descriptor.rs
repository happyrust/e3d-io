use super::{put_be_u32, DbDescriptor, MetaPageError, Unparsed};
use crate::error::E3dReaderError;
use crate::page::{PageId, PageSize, PageType};

/// Byte offsets inside page 0, all big-endian words.
///
/// `pub(crate)` so that [`crate::write`] commits through the same offsets this
/// module reads: the write side changes `LATEST_SES_PGNO` / `EXT_NO`, negates
/// `TEMPLATE_VERSION` when positive, and lands the commit counters `CLCCNT`
/// / `HCCNT` — everything else on the page stays.
pub(crate) mod at {
    pub const PAGE_TYPE: usize = 0x00;
    pub const NOUN: usize = 0x04;
    pub const DB_NUM: usize = 0x08;
    pub const DB_TYPE_HASH: usize = 0x20;
    pub const TEMPLATE_VERSION: usize = 0x24;
    pub const LATEST_SES_PGNO: usize = 0x28;
    pub const EXT_NO: usize = 0x2C;
    pub const FIRST_SES_PGNO: usize = 0x30;
    /// The same word under `core.dll`'s name: `NXTBKT`, the next bucket number
    /// `2GNE` gives a new extent (`docs/evidence/2026-12-07-b3-new-extent.md`).
    pub const NXTBKT: usize = FIRST_SES_PGNO;
    pub const PAGE_SIZE_WORDS: usize = 0x34;
    pub const PRIMARY_EXTENT_REF: usize = 0x38;
    pub const CREATION_INFO_WORDS: usize = 0x40;
    pub const CREATION_INFO: usize = 0x44;
    pub const FORMAT: usize = 0x154;
    /// `CLCCNT`, +0x178 (word 94). `sub_5AE38B0` n418 clears it at the commit
    /// point, then the flush that follows re-bumps it once per dispatched
    /// claims op — one per element added or removed (`DAB_NativeClaimsManager`
    /// vtable +0x50..0x68 handlers, one `++image[94]` each). Real E3D saves:
    /// one new EQUI → 1, two → 2, one new BOX under an existing EQUI → 1,
    /// and an owner's member-list update dispatches no op of its own.
    pub const CLCCNT: usize = 0x178;
    /// `HCCNT`, +0x180 (word 96). Cleared alongside `CLCCNT` at the commit
    /// point (n419), then bumped once per allocation that raises the
    /// descriptor's high-water field outside the flush plan (`sub_5AF2970`
    /// and ten sibling sites). e3d-io plans its whole append in one pass, so
    /// no such bump exists and the word stays 0.
    pub const HCCNT: usize = 0x180;
}

/// The words every parse reads, all of them inside [`DbDescriptor::MIN_BYTES`].
const FIXED_WORDS: [usize; 10] = [
    at::PAGE_TYPE,
    at::NOUN,
    at::DB_NUM,
    at::DB_TYPE_HASH,
    at::TEMPLATE_VERSION,
    at::LATEST_SES_PGNO,
    at::EXT_NO,
    at::FIRST_SES_PGNO,
    at::PAGE_SIZE_WORDS,
    at::PRIMARY_EXTENT_REF,
];

impl DbDescriptor {
    pub const PAGE_INDEX: u32 = 0;

    /// Smallest page 0 this parser will read: through `primary_extent_ref`.
    const MIN_BYTES: usize = at::PRIMARY_EXTENT_REF + 4;

    /// Parse the descriptor from page 0.
    ///
    /// Layout, verified word by word against `ams8000_0001`. The `core.dll`
    /// column is the name the file-header attribute is served under: the
    /// header is addressed by attribute hash, and `sub_5AF7C30` is the
    /// integer table that turns each hash into a word index (IDB
    /// `plant3/core.dll.i64`, 2026-09-12; the 2.1 `core.dll` has the same
    /// words). Rows this crate does not read yet say so; nothing in the 643
    /// local databases exercises them (every file states `EXTID 1`,
    /// `OWNEXT 255`, `NOWNEX 0`, `INCON 0`, `CPYFLG 0` — no extract exists
    /// on this machine), so their meaning below is from the product's own
    /// code paths and not from data.
    ///
    /// | offset | word | `core.dll` | this crate | `ams8000_0001` |
    /// |---|---|---|---|---|
    /// | +0x00 | 0 | — | page type (0 = descriptor) | 0 |
    /// | +0x04 | 1 | — | noun | 2 |
    /// | +0x08 | 2 | `DBNO` | `db_mark` | 8000 |
    /// | +0x0C | 3 | `EXTID` — extract number of this file; 1 is the master | *not read* | 1 |
    /// | +0x10 | 4 | `ACCMOD` — access mode | *not read* | 0 / 1 / 2 (209 / 432 / 2 files) |
    /// | +0x14 | 5 | `CPYFLG` | *not read* | 0 |
    /// | +0x18 | 6 | `OWNEXT` — owning extract; 255 = none | *not read* | 255 |
    /// | +0x1C | 7 | `INCON` — inconsistent-database flag | *not read* | 0 |
    /// | +0x20 | 8 | `TMPLNO` | `db_type_hash`, db1 hash of the type name | 722578 (`DESI`) |
    /// | +0x24 | 9 | `TMPLVN` | `template_version`, signed | -1 |
    /// | +0x28 | 10 | `LSPGNO` | `latest_ses_pgno` — page of the **newest** session | 8897 |
    /// | +0x2C | 11 | *not in the integer table* | `ext_no` of this file | 1 |
    /// | +0x30 | 12 | `NXTBKT` — next bucket of the bucket chain (`db_add_bucket` / `db_get_bucket`) | `session_page_no`, read as the page of the **oldest** session | 4 |
    /// | +0x34 | 13 | `PGSIZE` | page size, in 4-byte words | 512 (= 2048 bytes) |
    /// | +0x38 | 14 | *not in the integer table* | `primary_extent_ref` | 16192 |
    /// | +0x40/+0x44 | 16/17 | `CRINFO` | `creation_info`: word count / packed ASCII creator banner | varies |
    /// | +0x154 | 85 | `FORMAT` | `header_format` — 1 = UTF-8 as stored, else the escaped project charset (`&~ … &`, GBK here); what `core.dll` branches on before reading any string, see [`crate::record::text`] | 1 |
    /// | +0x168 | 90 | `EXPIRY` | *not read* | — |
    /// | +0x16C | 91 | `CPCNT` | *not read* | — |
    /// | +0x170 | 92 | `OCPCNT` | *not read* | — |
    /// | +0x174 | 93 | `SUBTYP` — 1 = Marine (`DB_DB::setSubTypeMarine`) | *not read* | 0 (1 on 13 marine files) |
    /// | +0x178 | 94 | `CLCCNT` — dispatched claims ops of the last committed session | *not read* | 0 on 748/1002, 1 on 231, else ≤10 |
    /// | +0x17C | 95 | `EXPNG` — expunge counter | *not read* | 0..2994 across the corpus |
    /// | +0x180 | 96 | `HCCNT` — post-commit high-water raises | *not read* | 0 on 661/1002, 3–4 most common rest |
    /// | +0x188 | 98 | `NACCNT` | *not read* | — |
    /// | +0x198 | 102 | `USERID` | *not read* | — |
    /// | +0x19C | 103 | `NOWNEX` — number of owned extracts | *not read* | 0 |
    ///
    /// `LSTSNO`, the latest session number, is not a header word: `core.dll`
    /// answers it from word 3 of the page `LSPGNO` names.
    ///
    /// The two session pointers are easy to mistake for each other and are not
    /// interchangeable: page 8897 states `sesno` 264 and page 4 states 1. A
    /// reader that starts from +0x30 expecting the current state gets the
    /// database as it was at its very first session. `core.dll` does not call
    /// +0x30 a session pointer at all — it is `NXTBKT`, the head of the bucket
    /// chain — and the reading "oldest session" rests on the sampled files,
    /// where the oldest session page is the first bucket; a file that has
    /// been through `MERGE CHANGES` / `EXPUNGE` (`EXPNG` > 0) is where that
    /// reading would be tested.
    ///
    /// +0x38 was read as a stored page count until a census showed it is the
    /// `RefNo::word0` of the elements stored in the database's first extent:
    /// it decodes back to `db_num` through `RefNo::dbno` with an extent index
    /// of 1, in all 448 databases of `AvevaMarineSample\ams000`. It is a refno
    /// prefix, not a length — `ams7330_0001` states 15522 and is 644 pages
    /// long.
    ///
    /// Byte order: BIG-ENDIAN (Fortran legacy).
    pub fn parse(data: &[u8]) -> Result<Self, E3dReaderError> {
        if data.len() < Self::MIN_BYTES {
            return Err(E3dReaderError::InvalidPage {
                page_no: Self::PAGE_INDEX,
                detail: format!(
                    "descriptor page too small: {} bytes, need {}",
                    data.len(),
                    Self::MIN_BYTES
                ),
            });
        }
        let r = |off: usize| u32::from_be_bytes(data[off..off + 4].try_into().unwrap());

        // Session pages check for type 3 and index pages for type 5; page 0
        // gets the same courtesy. A file whose first word is not 0 is not a
        // database opened at the wrong session, it is not this kind of file.
        let bucket_type_id = r(at::PAGE_TYPE);
        if PageType::from_raw(bucket_type_id) != PageType::Descriptor {
            return Err(E3dReaderError::InvalidPage {
                page_no: Self::PAGE_INDEX,
                detail: format!("page type {bucket_type_id} is not a descriptor page (type 0)"),
            });
        }

        // `extent()` hands this out as a u16 page address. Refusing the
        // overflow here keeps that conversion infallible, where it used to
        // fall back to the primary extent without a word.
        let ext_no = r(at::EXT_NO);
        if u16::try_from(ext_no).is_err() {
            return Err(E3dReaderError::InvalidPage {
                page_no: Self::PAGE_INDEX,
                detail: format!("ext_no {ext_no} does not fit in a u16 extent number"),
            });
        }

        let page_size_words = r(at::PAGE_SIZE_WORDS);
        let page_size = PageSize::from_header_words(page_size_words).map_err(|source| {
            E3dReaderError::InvalidPage {
                page_no: Self::PAGE_INDEX,
                detail: source.to_string(),
            }
        })?;

        // Everything below reads page 0 alone, never the page after it.
        let page = &data[..data.len().min(page_size.bytes())];
        let creation_info = creation_info(page);
        let header_format = optional_u32(page, at::FORMAT);

        let mut unparsed = page.to_vec();
        for word in FIXED_WORDS {
            unparsed[word..word + 4].fill(0);
        }
        if header_format.is_some() {
            unparsed[at::FORMAT..at::FORMAT + 4].fill(0);
        }
        // A banner stored the way `to_page` stores one is a parsed field; any
        // other shape (a stale count, bytes after the NUL) stays as found.
        if let Some(stored) = creation_info.as_deref().and_then(|text| canonical_creation_info(page, text)) {
            unparsed[stored].fill(0);
        }

        Ok(Self {
            bucket_type_id,
            noun: r(at::NOUN),
            page_size: page_size.bytes() as u32,
            page_size_words,
            db_mark: r(at::DB_NUM),
            db_type_hash: r(at::DB_TYPE_HASH),
            template_version: r(at::TEMPLATE_VERSION) as i32,
            latest_ses_pgno: r(at::LATEST_SES_PGNO),
            ext_no,
            session_page_no: r(at::FIRST_SES_PGNO),
            primary_extent_ref: r(at::PRIMARY_EXTENT_REF),
            creation_info,
            header_format,
            unparsed: Unparsed::new(unparsed),
        })
    }

    /// Page 0 as bytes: the inverse of [`Self::parse`].
    ///
    /// Each field goes back to the offset `parse` read it from, and every
    /// other word of the page is the one `parse` found there. For a page `p`
    /// that parses, `parse(p)?.to_page()? == p`, byte for byte; for a
    /// descriptor `d` that writes, `parse(&d.to_page()?)` states the same
    /// fields as `d`.
    ///
    /// `creation_info` is written as the word count at +0x40 and the ASCII
    /// bytes from +0x44, NUL-padded to a whole word, when it differs from what
    /// the carried page states; otherwise the stored bytes are kept as they
    /// are. Setting it to `None` clears the count.
    ///
    /// Refused: a descriptor parsed from a header prefix ([`Self::read_file`],
    /// [`Self::probe_file`]), which has no rest of page to carry
    /// ([`MetaPageError::Incomplete`]), and any field `parse` would refuse or
    /// read back as something else ([`MetaPageError::Unwritable`]).
    pub fn to_page(&self) -> Result<Vec<u8>, MetaPageError> {
        let unwritable = |detail: String| MetaPageError::Unwritable { page_no: Self::PAGE_INDEX, detail };
        if PageType::from_raw(self.bucket_type_id) != PageType::Descriptor {
            return Err(unwritable(format!(
                "page type {} is not a descriptor page (type 0)",
                self.bucket_type_id
            )));
        }
        if u16::try_from(self.ext_no).is_err() {
            return Err(unwritable(format!("ext_no {} does not fit in a u16 extent number", self.ext_no)));
        }
        let size = PageSize::from_header_words(self.page_size_words).map_err(|e| unwritable(e.to_string()))?;
        if self.page_size as usize != size.bytes() {
            return Err(unwritable(format!(
                "page_size {} bytes disagrees with page_size_words {} ({} bytes)",
                self.page_size,
                self.page_size_words,
                size.bytes()
            )));
        }
        let carried = self.unparsed.bytes();
        if carried.len() != size.bytes() {
            return Err(MetaPageError::Incomplete { page_no: Self::PAGE_INDEX, have: carried.len(), need: size.bytes() });
        }

        let mut page = carried.to_vec();
        for (word, value) in [
            (at::PAGE_TYPE, self.bucket_type_id),
            (at::NOUN, self.noun),
            (at::DB_NUM, self.db_mark),
            (at::DB_TYPE_HASH, self.db_type_hash),
            (at::TEMPLATE_VERSION, self.template_version as u32),
            (at::LATEST_SES_PGNO, self.latest_ses_pgno),
            (at::EXT_NO, self.ext_no),
            (at::FIRST_SES_PGNO, self.session_page_no),
            (at::PAGE_SIZE_WORDS, self.page_size_words),
            (at::PRIMARY_EXTENT_REF, self.primary_extent_ref),
        ] {
            put_be_u32(&mut page, word, value);
        }
        write_creation_info(&mut page, self.creation_info.as_deref()).map_err(unwritable)?;
        let holds_format = page.len() >= at::FORMAT + 4;
        match (self.header_format, holds_format) {
            (Some(format), true) => put_be_u32(&mut page, at::FORMAT, format),
            (None, false) => {}
            (Some(_), false) => {
                return Err(unwritable(format!("a {}-byte page has no FORMAT word at +0x154", page.len())));
            }
            (None, true) => {
                return Err(unwritable("header_format is unset but the page holds FORMAT at +0x154".to_string()));
            }
        }

        // Whatever the checks above missed, the page must say what `self` says.
        let back = Self::parse(&page).map_err(|e| unwritable(e.to_string()))?;
        if (Self { unparsed: self.unparsed.clone(), ..back }) != *self {
            return Err(unwritable("the written page does not read back as this descriptor".to_string()));
        }
        Ok(page)
    }

    /// The database type name (`DESI`, `CATA`, …), dehashed from +0x20.
    ///
    /// `None` when the word does not decode as a db1 name. The aios reader
    /// (`old-parse-pdms-db::parse_file_basic_info`) reads the same word with
    /// the same guard, so the two stacks agree on what a file claims to be.
    pub fn db_type_name(&self) -> Option<String> {
        e3d_attlib::db1_dehash(self.db_type_hash)
    }

    /// Reads the 64-byte (`0x40`) page-0 prefix of `path` and parses its descriptor.
    ///
    /// Only the fixed 64-byte header prefix is read; extended diagnostics at later
    /// offsets (`creation_info` at `+0x40/+0x44` and `header_format` at `+0x154`)
    /// remain `None`. Use [`crate::ReadOnlyEngine`] or pass the full page 0 to
    /// [`Self::parse`] when extended header fields are required.
    pub fn read_file(path: &std::path::Path) -> Result<Self, E3dReaderError> {
        use std::io::Read;
        let mut header = [0u8; 0x40];
        let mut file = std::fs::File::open(path).map_err(|source| {
            E3dReaderError::Page(crate::error::PageIoError::io(path, None, source))
        })?;
        file.read_exact(&mut header).map_err(|source| {
            E3dReaderError::Page(crate::error::PageIoError::io(path, None, source))
        })?;
        Self::parse(&header)
    }

    /// Probes `path` as a Dabacon database by reading page 0's 64-byte prefix
    /// and verifying page 1's `FileInfo::SIGNATURE`.
    ///
    /// As with [`Self::read_file`], `creation_info` and `header_format` remain
    /// `None` in the returned descriptor. Returns `Ok(None)` when the file is
    /// shorter than expected or lacks valid page-0/page-1 database headers, and
    /// propagates non-EOF I/O errors.
    pub fn probe_file(path: &std::path::Path) -> std::io::Result<Option<Self>> {
        use std::io::{Read, Seek, SeekFrom};
        let eof_is_not_a_db = |error: std::io::Error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                Ok(None)
            } else {
                Err(error)
            }
        };
        let mut file = std::fs::File::open(path)?;
        let mut header = [0u8; 0x40];
        if let Err(error) = file.read_exact(&mut header) {
            return eof_is_not_a_db(error);
        }
        let Ok(descriptor) = Self::parse(&header) else {
            return Ok(None);
        };
        let mut page1_head = [0u8; 8];
        file.seek(SeekFrom::Start(u64::from(descriptor.page_size)))?;
        if let Err(error) = file.read_exact(&mut page1_head) {
            return eof_is_not_a_db(error);
        }
        let signature =
            u32::from_be_bytes([page1_head[4], page1_head[5], page1_head[6], page1_head[7]]);
        if signature != super::FileInfo::SIGNATURE {
            return Ok(None);
        }
        Ok(Some(descriptor))
    }

    /// Page size as the unit-carrying type. Prefer it over the byte field.
    pub fn page_size_typed(&self) -> PageSize {
        PageSize::from_header_words(self.page_size_words).expect("validated in DbDescriptor::parse")
    }

    /// Address of the newest session page.
    pub fn latest_session_page(&self) -> PageId {
        PageId::new(self.extent(), self.latest_ses_pgno)
    }

    /// Address of the oldest session page.
    pub fn first_session_page(&self) -> PageId {
        PageId::new(self.extent(), self.session_page_no)
    }

    /// RefNo of this database's WORLD element: `primary_extent_ref / 0`.
    ///
    /// Census over every primary database of the installed E3D 2.1 and 3.1
    /// projects (2026-09-12, 1,947 files): each database holds exactly one
    /// `WORL`, its owner is null, and for all 1,905 element/catalogue/dictionary
    /// databases (DESI, CATA, DICT, PROP, PADD, ISOD, …) that element is
    /// `RefNo(primary_extent_ref, 0)` — the first extent's word0 with element
    /// number 0. This is what `DB_DB::getWorld` in `core.dll` hands back.
    ///
    /// The three project-administration types are the only exceptions and are
    /// not element databases of any MDB: `COMM` (8190) keeps its WORLD at
    /// element 1, `MISC` (8189) at element 1, `SYST` (8191) in its second
    /// extent at element 3. Callers that route through an MDB's CURD never
    /// meet them; anyone opening those files must scan for the `WORL` noun.
    ///
    /// The descriptor only states where the WORLD *should* be. Confirm it
    /// with [`crate::ReadOnlyEngine::world`], which point-looks it up and
    /// checks the record's noun, before treating the address as fact.
    pub fn world_refno(&self) -> crate::refno::RefNo {
        crate::refno::RefNo::new(self.primary_extent_ref, 0)
    }

    /// This file's extent number, falling back to the primary when the header
    /// states 0 — which no sampled database does. A value past `u16::MAX` was
    /// refused by [`DbDescriptor::parse`], so the conversion cannot truncate.
    fn extent(&self) -> u16 {
        let ext = u16::try_from(self.ext_no).expect("validated in DbDescriptor::parse");
        if ext == 0 {
            PageId::PRIMARY
        } else {
            ext
        }
    }

    /// Page 0 must be a descriptor page.
    pub fn page_type(&self) -> PageType {
        PageType::from_raw(self.bucket_type_id)
    }
}

fn optional_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn creation_info(data: &[u8]) -> Option<String> {
    let words = optional_u32(data, at::CREATION_INFO_WORDS)? as usize;
    let bytes = words.checked_mul(4)?;
    let stored = data.get(at::CREATION_INFO..at::CREATION_INFO.checked_add(bytes)?)?;
    let text: String = stored
        .iter()
        .copied()
        .take_while(|byte| *byte != 0)
        .take_while(|byte| byte.is_ascii_graphic() || *byte == b' ')
        .map(char::from)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// The count word and the NUL-padded bytes `text` is stored as.
fn encode_creation_info(text: &str) -> (u32, Vec<u8>) {
    let words = text.len().div_ceil(4);
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(words * 4, 0);
    (words as u32, bytes)
}

/// The byte range of `page` holding `text` as [`encode_creation_info`] stores
/// it, count word included, or `None` when the page stores it some other way.
fn canonical_creation_info(page: &[u8], text: &str) -> Option<std::ops::Range<usize>> {
    let (words, bytes) = encode_creation_info(text);
    let end = at::CREATION_INFO + bytes.len();
    (optional_u32(page, at::CREATION_INFO_WORDS)? == words && page.get(at::CREATION_INFO..end)? == bytes.as_slice())
        .then_some(at::CREATION_INFO_WORDS..end)
}

/// Make `page` state `wanted` as its `CRINFO`, leaving it alone when it
/// already does. The banner must end before `FORMAT` (or the page end).
fn write_creation_info(page: &mut [u8], wanted: Option<&str>) -> Result<(), String> {
    if creation_info(page).as_deref() == wanted {
        return Ok(());
    }
    let limit = if page.len() >= at::FORMAT + 4 { at::FORMAT } else { page.len() };
    // Clear the banner the page states now. A count that states none (it
    // overruns the page) covers no bytes anybody read as a banner, so the
    // words after +0x44 stay unless the new banner needs them.
    if creation_info(page).is_some() {
        let stated = optional_u32(page, at::CREATION_INFO_WORDS).unwrap_or(0) as usize;
        let stated_end = (at::CREATION_INFO + stated * 4).min(limit);
        page[at::CREATION_INFO..stated_end.max(at::CREATION_INFO)].fill(0);
    }
    put_be_u32(page, at::CREATION_INFO_WORDS, 0);

    let Some(text) = wanted else {
        return Ok(());
    };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        return Err(format!("creation_info {text:?} is not non-empty printable ASCII"));
    }
    let (words, bytes) = encode_creation_info(text);
    let end = at::CREATION_INFO + bytes.len();
    if end > limit {
        return Err(format!(
            "creation_info of {} bytes runs to +{end:#x}, past +{limit:#x}",
            text.len()
        ));
    }
    put_be_u32(page, at::CREATION_INFO_WORDS, words);
    page[at::CREATION_INFO..end].copy_from_slice(&bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Every page size `PageSize` accepts that a descriptor fits in.
    const PAGE_WORDS: [u32; 6] = [32, 64, 128, 256, 512, 1024];

    fn page_of(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn word(page: &[u8], index: usize) -> u32 {
        u32::from_be_bytes(page[index * 4..index * 4 + 4].try_into().unwrap())
    }

    /// Page 0 of `ams8000_0001` through word 14, the rest of a 2048-byte page
    /// zero, with its creator banner and `FORMAT 1`.
    fn ams8000_page0() -> Vec<u8> {
        let mut words = vec![0, 2, 8000, 1, 1, 0, u32::MAX, 0, 722_578, u32::MAX, 8897, 1, 4, 512, 16_192];
        words.resize(512, 0);
        let mut page = page_of(&words);
        let (count, bytes) = encode_creation_info("dpc using AVEVA Administration Admin Mk1.4.0.3");
        put_be_u32(&mut page, at::CREATION_INFO_WORDS, count);
        page[at::CREATION_INFO..at::CREATION_INFO + bytes.len()].copy_from_slice(&bytes);
        put_be_u32(&mut page, at::FORMAT, 1);
        page
    }

    /// How a random page stores its banner.
    #[derive(Debug, Clone)]
    enum Banner {
        /// The way `to_page` writes one.
        Canonical(String),
        /// A count one word longer than the text, and a non-zero word there.
        Overlong(String, u32),
        /// Whatever the random words say, which almost never decodes.
        Raw,
    }

    fn banner() -> impl Strategy<Value = Banner> {
        prop_oneof![
            "[ -~]{1,56}".prop_map(Banner::Canonical),
            ("[ -~]{1,56}", 1u32..).prop_map(|(text, junk)| Banner::Overlong(text, junk)),
            Just(Banner::Raw),
        ]
    }

    /// A page 0 that parses: page type 0, an extent number that fits a u16
    /// and a page size `PageSize` accepts. Every other word is random.
    fn valid_page0() -> impl Strategy<Value = Vec<u8>> {
        (proptest::sample::select(PAGE_WORDS.to_vec()), any::<u16>(), banner())
            .prop_flat_map(|(words, ext, banner)| {
                (Just(words), Just(ext), Just(banner), proptest::collection::vec(any::<u32>(), words as usize))
            })
            .prop_map(|(words, ext, banner, mut body)| {
                body[0] = 0;
                body[at::EXT_NO / 4] = u32::from(ext);
                body[at::PAGE_SIZE_WORDS / 4] = words;
                let mut page = page_of(&body);
                let (text, extra) = match banner {
                    Banner::Canonical(text) => (text, None),
                    Banner::Overlong(text, junk) => (text, Some(junk)),
                    Banner::Raw => return page,
                };
                let (count, bytes) = encode_creation_info(&text);
                let count = count + u32::from(extra.is_some());
                put_be_u32(&mut page, at::CREATION_INFO_WORDS, count);
                page[at::CREATION_INFO..at::CREATION_INFO + bytes.len()].copy_from_slice(&bytes);
                if let Some(junk) = extra {
                    put_be_u32(&mut page, at::CREATION_INFO + bytes.len(), junk);
                }
                page
            })
    }

    /// The fields a caller sets on a descriptor, all of them values the page
    /// can state.
    #[derive(Debug, Clone)]
    struct Fields {
        noun: u32,
        db_mark: u32,
        db_type_hash: u32,
        template_version: i32,
        latest_ses_pgno: u32,
        ext_no: u16,
        session_page_no: u32,
        primary_extent_ref: u32,
        creation_info: Option<String>,
        header_format: u32,
    }

    fn fields() -> impl Strategy<Value = Fields> {
        (
            (any::<u32>(), any::<u32>(), any::<u32>(), any::<i32>(), any::<u32>()),
            (any::<u16>(), any::<u32>(), any::<u32>(), proptest::option::of("[ -~]{1,56}"), any::<u32>()),
        )
            .prop_map(|((noun, db_mark, db_type_hash, template_version, latest_ses_pgno), rest)| {
                let (ext_no, session_page_no, primary_extent_ref, creation_info, header_format) = rest;
                Fields {
                    noun,
                    db_mark,
                    db_type_hash,
                    template_version,
                    latest_ses_pgno,
                    ext_no,
                    session_page_no,
                    primary_extent_ref,
                    creation_info,
                    header_format,
                }
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Parse, then write: the same bytes, the words no field names included.
        #[test]
        fn a_page_that_parses_writes_back_byte_for_byte(page in valid_page0()) {
            let descriptor = DbDescriptor::parse(&page).unwrap();
            prop_assert_eq!(descriptor.to_page().unwrap(), page);
        }

        /// Set every field to a random legal value, write, parse: the same
        /// fields, and the words no field names still as they were found.
        #[test]
        fn a_random_legal_descriptor_reads_back_as_itself(page in valid_page0(), set in fields()) {
            let mut descriptor = DbDescriptor::parse(&page).unwrap();
            descriptor.noun = set.noun;
            descriptor.db_mark = set.db_mark;
            descriptor.db_type_hash = set.db_type_hash;
            descriptor.template_version = set.template_version;
            descriptor.latest_ses_pgno = set.latest_ses_pgno;
            descriptor.ext_no = u32::from(set.ext_no);
            descriptor.session_page_no = set.session_page_no;
            descriptor.primary_extent_ref = set.primary_extent_ref;
            descriptor.creation_info = set.creation_info;
            if descriptor.header_format.is_some() {
                descriptor.header_format = Some(set.header_format);
            }

            let written = descriptor.to_page().unwrap();
            let back = DbDescriptor::parse(&written).unwrap();
            prop_assert_eq!(&DbDescriptor { unparsed: descriptor.unparsed.clone(), ..back.clone() }, &descriptor);
            prop_assert_eq!(back.to_page().unwrap(), written.clone(), "writing what was read back changes nothing");
            for index in [3, 4, 5, 6, 7, 15] {
                prop_assert_eq!(word(&written, index), word(&page, index), "word {} is carried", index);
            }
            if written.len() > at::FORMAT + 4 {
                prop_assert_eq!(&written[at::FORMAT + 4..], &page[at::FORMAT + 4..], "the words after FORMAT are carried");
            }
        }
    }

    #[test]
    fn ams8000_page0_writes_back_and_says_what_it_read() {
        let page = ams8000_page0();
        let descriptor = DbDescriptor::parse(&page).unwrap();
        assert_eq!(descriptor.creation_info.as_deref(), Some("dpc using AVEVA Administration Admin Mk1.4.0.3"));
        assert_eq!(descriptor.to_page().unwrap(), page);
        // Words 3..7 (`EXTID`, `ACCMOD`, `CPYFLG`, `OWNEXT`, `INCON`) have no
        // field, and are all that is left once the fields are taken out.
        let nonzero: Vec<usize> =
            (0..512).filter(|&i| word(descriptor.unparsed.bytes(), i) != 0).collect();
        assert_eq!(nonzero, vec![3, 4, 6]);
    }

    #[test]
    fn a_changed_field_lands_at_its_offset_and_nowhere_else() {
        let page = ams8000_page0();
        let mut descriptor = DbDescriptor::parse(&page).unwrap();
        descriptor.latest_ses_pgno = 9001;
        descriptor.template_version = -42;
        let written = descriptor.to_page().unwrap();
        let changed: Vec<usize> = (0..512).filter(|&i| word(&written, i) != word(&page, i)).collect();
        assert_eq!(changed, vec![at::TEMPLATE_VERSION / 4, at::LATEST_SES_PGNO / 4]);
        assert_eq!(word(&written, at::TEMPLATE_VERSION / 4) as i32, -42);
    }

    /// A count that runs past the text is not how `to_page` stores a banner,
    /// so it is carried as found, and replaced whole when the banner changes.
    #[test]
    fn an_overlong_banner_count_is_carried_until_the_banner_changes() {
        let mut page = ams8000_page0();
        page[at::CREATION_INFO_WORDS..at::FORMAT].fill(0);
        put_be_u32(&mut page, at::CREATION_INFO_WORDS, 3);
        page[at::CREATION_INFO..at::CREATION_INFO + 8].copy_from_slice(b"user\0\0\0\0");
        put_be_u32(&mut page, at::CREATION_INFO + 8, 0xDEAD_BEEF);
        let mut descriptor = DbDescriptor::parse(&page).unwrap();
        assert_eq!(descriptor.creation_info.as_deref(), Some("user"));
        assert_eq!(descriptor.to_page().unwrap(), page);

        descriptor.creation_info = Some("someone else".to_string());
        let written = descriptor.to_page().unwrap();
        assert_eq!(word(&written, at::CREATION_INFO_WORDS / 4), 3);
        assert_eq!(&written[at::CREATION_INFO..at::CREATION_INFO + 12], b"someone else");

        descriptor.creation_info = None;
        let cleared = descriptor.to_page().unwrap();
        assert!(cleared[at::CREATION_INFO_WORDS..at::CREATION_INFO + 12].iter().all(|b| *b == 0));
        assert_eq!(DbDescriptor::parse(&cleared).unwrap().creation_info, None);
    }

    #[test]
    fn a_header_prefix_has_no_page_to_write() {
        let page = ams8000_page0();
        let probe = DbDescriptor::parse(&page[..0x40]).unwrap();
        assert_eq!(probe.to_page(), Err(MetaPageError::Incomplete { page_no: 0, have: 0x40, need: 2048 }));
    }

    #[test]
    fn a_field_the_page_cannot_state_is_refused() {
        let base = DbDescriptor::parse(&ams8000_page0()).unwrap();
        let refused = |change: &dyn Fn(&mut DbDescriptor)| {
            let mut descriptor = base.clone();
            change(&mut descriptor);
            match descriptor.to_page() {
                Err(MetaPageError::Unwritable { page_no: 0, detail }) => detail,
                other => panic!("expected a refusal, got {other:?}"),
            }
        };
        assert!(refused(&|d| d.bucket_type_id = 3).contains("page type 3"));
        assert!(refused(&|d| d.ext_no = 0x1_0000).contains("65536"));
        assert!(refused(&|d| d.page_size_words = 700).contains("700"));
        assert!(refused(&|d| d.page_size = 4096).contains("disagrees"));
        assert!(refused(&|d| d.header_format = None).contains("FORMAT"));
        assert!(refused(&|d| d.creation_info = Some(String::new())).contains("printable"));
        assert!(refused(&|d| d.creation_info = Some("中文".to_string())).contains("printable"));
        assert!(refused(&|d| d.creation_info = Some("x".repeat(273))).contains("past"));
        let mut fits = base.clone();
        fits.creation_info = Some("x".repeat(at::FORMAT - at::CREATION_INFO));
        assert!(fits.to_page().is_ok(), "a banner may run right up to FORMAT");
    }
}
