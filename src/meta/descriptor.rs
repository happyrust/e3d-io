use super::DbDescriptor;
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
            creation_info: creation_info(data),
            header_format: optional_u32(data, at::FORMAT),
        })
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
