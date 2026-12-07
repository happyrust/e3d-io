//! Creating a database from nothing: the ten pages ADMIN's `CREATE DB` writes
//! for a new DESI database (`docs/evidence/2026-12-06-core-dll-db-create.md`).
//!
//! A new database is two writes laid over each other. `db_create_master_db`
//! (`sub_5AF46F0`) writes pages 0 to 4 in one go: the descriptor, an empty
//! bucket table, an empty `INDEX` tree, an empty `CLAIM` tree and session 1.
//! `DB_DB::createWorld` then makes the `WORL` (named `/*`, carrying `UPGDNO`)
//! and the `MNUM` (named `/**`), and `DB_DB::saveWork("Create Initial
//! elements")` writes them as a plain `SAVEWORK`: the data page 5, the
//! `INDEX` leaf 6, the `NAME` leaf 7, session 2 on page 8 and the `CLAIM` leaf
//! 9. Page 0 is written last, already naming session 2.
//!
//! Every word is either a constant of that path or comes from the
//! [`CreateRequest`]. Two kinds of word are this crate's own, as on every
//! session it writes: the `DBVRSN` engine tag of both session pages is
//! [`E3DIO_VERSION_TAG`](super::E3DIO_VERSION_TAG), and `RUNUM` of session 2
//! is 0 where ADMIN states the number of its own writer.
//!
//! Only what the two ADMIN-made samples cover is written: a DESI database,
//! `ACCESS Multiwrite`, `FORMAT 1` and 512-word pages. Anything else is
//! refused, not guessed.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use e3d_attlib::db1_hash;

use crate::meta::bucket::BucketTable;
use crate::meta::descriptor::at as page0;
use crate::meta::{put_be_u32, DbDescriptor, Unparsed};
use crate::page::{PageId, PageSize, PageType};
use crate::record::text::TextFormat;
use crate::refno::RefNo;
use crate::session::SessionDate;

use super::pages::put_be_word;
use super::session_page::{build_first_session_page, build_session_page, NewSession, SessionClock};
use super::WriteError;

/// What a new database is made of. Every field is a word or a run of words of
/// the file; the ones a real `CREATE DB` takes from the machine or the clock
/// are given here so that a database can be written again word for word.
#[derive(Debug, Clone)]
pub struct CreateRequest<'a> {
    /// The database type name. Only `DESI` is written.
    pub db_type: &'a str,
    /// `DBNO`, 1 to 262 143 (full 18-bit DABACON database number range;
    /// ADMIN's interactive `CREATE DB` stops at 7 000).
    pub dbno: u32,
    /// The page size. Only 512 words (2048 bytes) is written.
    pub page_size: PageSize,
    /// The header's `FORMAT`. Only 1 (text stored as UTF-8) is written.
    pub format: u32,
    /// `SUBTYP` (page 0 word 93): 1 in a Marine project, 0 otherwise.
    pub sub_type: u32,
    /// `USER` of both sessions: the operating-system user, as ADMIN writes it.
    pub user: &'a str,
    /// `CRINFO`, the creator banner of page 0: printable ASCII, at most 53
    /// words (212 bytes), the limit `sub_5AF46F0` refuses past (error 525).
    /// ADMIN writes `<user> at <hh:mm:ss> on <Day>, <d> <Mon> <yyyy> using
    /// <os> <version> on <host> with <program banner>`.
    pub creation_info: &'a str,
    /// The clocks of session 1.
    pub created: SessionClock,
    /// The clocks of session 2, `Create Initial elements`; its local clock is
    /// also the `WORL`'s `UPDT`. ADMIN writes it a few milliseconds after
    /// session 1.
    pub initial_elements: SessionClock,
}

/// What [`create_database`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatedDatabase {
    /// The `WORL`, element 0 of the primary extent.
    pub world: RefNo,
    /// The `MNUM`, element 1 of the primary extent.
    pub mnum: RefNo,
    /// Pages written: always [`PAGES`].
    pub pages: u32,
}

/// Why a database was not created. Nothing is left at the path when this is
/// returned, except a file that was there before (`Exists`).
#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    #[error("{path}: already exists; a database is only created where there is no file")]
    Exists { path: PathBuf },
    #[error("{field} {value}: {reason}")]
    Unsupported { field: &'static str, value: String, reason: &'static str },
    #[error("{field}: {detail}")]
    Invalid { field: &'static str, detail: String },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error(transparent)]
    Write(#[from] WriteError),
}

/// Pages in a new database.
pub const PAGES: u32 = 10;

/// `DBNO` range DABACON encodes in a 2-word `RefNo` (18 bits). ADMIN's
/// interactive `CREATE DB` stops at `7000`, whereas real project databases use
/// numbers up to `251142` (`ams251142_0001`).
const DBNO_RANGE: std::ops::RangeInclusive<u32> = 1..=0x3_FFFF;
/// The page size the samples were written with.
const PAGE_WORDS: u32 = 512;
/// The `FORMAT` the samples were written with: text as UTF-8.
const FORMAT_UTF8: u32 = 1;
/// `sub_5AF46F0` refuses a `CRINFO` of more words than this (error 525).
const CRINFO_MAX_WORDS: usize = 53;

/// Page 0 word 1, `dword_6453B88`.
const PAGE0_NOUN: u32 = 2;
/// `TMPLVN` of a DESI database: minus the template version 1.
const DESI_TEMPLATE_VERSION: i32 = -1;
/// `ACCMOD` of `ACCESS Multiwrite`, restored after session 2.
const ACCMOD_MULTIWRITE: u32 = 1;
/// `EXTID` and `ext_no`: the master file, number 1.
const MASTER_FILE: u32 = 1;
/// `CLCCNT` after session 2: one claims operation, for the one primary
/// element (`WORL`).
const CLCCNT_INITIAL: u32 = 1;
/// Page 0 word 15 after session 2. No name in `sub_5AF7C30`'s table; it reads
/// as the next `word1` of the primary extent (2 once `WORL` and `MNUM` exist)
/// on every sampled database, which is an inference.
const PRIMARY_NEXT_WORD1: u32 = 2;
/// Page 0 words 99 and 100, both -1 from `sub_5AF46F0`; unnamed.
const PAGE0_WORDS_99_100: u32 = u32::MAX;

/// `UPGDNO` of the new `WORL`: `DB_UpgradeCtrl::highVersion(1)` of the
/// Administration 1.8 `core.dll` that wrote both samples.
const UPGDNO: u32 = 12_010_104;
/// The `MNUM`'s implicit `MARK`: the noun template's default, four words.
const MNUM_MARK: [u32; 4] = [116, 6, 4, 4];
/// `CLAIM` leaf value of the `WORL`: `(0, 1)`. Session 2 wrote it, yet it
/// states 1; the read side's "last session that changed it" does not fit
/// here and the reading "newest session when it was made" is unverified.
const WORL_CLAIM_VALUE: [u32; 2] = [0, 1];
/// `DESC` of session 2.
const INITIAL_ELEMENTS_COMMENT: &str = "Create Initial elements";

/// Where everything goes.
const PAGE_BUCKETS: u32 = 1;
const PAGE_EMPTY_INDEX: u32 = 2;
const PAGE_EMPTY_CLAIM: u32 = 3;
const PAGE_SESSION_1: u32 = 4;
const PAGE_DATA: u32 = 5;
const PAGE_INDEX: u32 = 6;
const PAGE_NAME: u32 = 7;
const PAGE_SESSION_2: u32 = 8;
const PAGE_CLAIM: u32 = 9;

/// Tree page header: type, tree hash, a zero word, key words, value words, a
/// zero word, free words.
const TREE_HEADER_WORDS: usize = 7;
/// A key word count of -1: keys of the `NAME` table carry their own length.
const VARIABLE_KEY: u32 = u32::MAX;

/// Record header words before the implicit area, and the explicit block's
/// own header words before its items.
const RECORD_HEADER_WORDS: usize = 11;
const BLOCK_HEADER_WORDS: usize = 5;
/// The explicit block's kind, in the high half of its first word.
const BLOCK_KIND_EXPLICIT: u32 = 1;
/// Storage format word: bit 29 set, the explicit item words in bits 14 up.
const FORMAT_WORD_BASE: u32 = 0x2000_0000;
const FORMAT_WORD_COUNT_SHIFT: u32 = 14;
/// Explicit item descriptor: storage type in the top six bits, value words
/// below. 3 is an integer, 15 a text.
const ITEM_INTEGER: u32 = 3;
const ITEM_TEXT: u32 = 15;
const ITEM_TYPE_SHIFT: u32 = 26;

/// The database [`create_database`] would write, as bytes.
pub fn database_image(request: &CreateRequest<'_>) -> Result<Vec<u8>, CreateError> {
    check(request)?;
    let size = request.page_size;
    let bytes = size.bytes();
    let word0 = primary_extent_ref(request.dbno);
    let world = RefNo::new(word0, 0);
    let mnum = RefNo::new(word0, 1);

    let mut image = vec![0u8; PAGES as usize * bytes];
    let mut put_page = |page_no: u32, page: &[u8]| {
        let at = page_no as usize * bytes;
        image[at..at + bytes].copy_from_slice(page);
    };

    put_page(PAGE_BUCKETS, &BucketTable::default().to_page(size).map_err(|e| invalid("page 1", e))?);
    put_page(PAGE_EMPTY_INDEX, &tree_page(bytes, index_hash(), 2, 2, &[]));
    put_page(PAGE_EMPTY_CLAIM, &tree_page(bytes, claim_hash(), 2, 2, &[]));

    let id = |page| PageId::new(PageId::PRIMARY, page);
    let session_1 = build_first_session_page(
        bytes,
        &NewSession {
            page: id(PAGE_SESSION_1),
            sesno: 1,
            end: id(PAGE_SESSION_1),
            index_root: id(PAGE_EMPTY_INDEX),
            claim_root: id(PAGE_EMPTY_CLAIM),
            table_overrides: &[],
            table_additions: &[],
            base_sesno: 0,
            user: request.user,
            comment: "",
            clock: request.created,
            text: TextFormat::Utf8,
        },
    )?;
    put_page(PAGE_SESSION_1, &session_1);

    let (data, world_at, mnum_at) = data_page(bytes, world, mnum, request.initial_elements.local);
    put_page(PAGE_DATA, &data);
    put_page(
        PAGE_INDEX,
        &tree_page(
            bytes,
            index_hash(),
            2,
            2,
            &[
                vec![world.word0, world.word1, PAGE_DATA, packed(world_at)],
                vec![mnum.word0, mnum.word1, PAGE_DATA, packed(mnum_at)],
            ],
        ),
    );
    put_page(
        PAGE_NAME,
        &tree_page(
            bytes,
            name_hash(),
            VARIABLE_KEY,
            2,
            &[name_entry("/*", world), name_entry("/**", mnum)],
        ),
    );
    let session_2 = build_session_page(
        &session_1,
        id(PAGE_SESSION_1),
        &NewSession {
            page: id(PAGE_SESSION_2),
            sesno: 2,
            end: id(PAGE_CLAIM),
            index_root: id(PAGE_INDEX),
            claim_root: id(PAGE_CLAIM),
            table_overrides: &[],
            table_additions: &[(name_hash(), id(PAGE_NAME))],
            base_sesno: 1,
            user: request.user,
            comment: INITIAL_ELEMENTS_COMMENT,
            clock: request.initial_elements,
            text: TextFormat::Utf8,
        },
    )?;
    put_page(PAGE_SESSION_2, &session_2);
    put_page(
        PAGE_CLAIM,
        &tree_page(bytes, claim_hash(), 2, 2, &[vec![world.word0, world.word1, WORL_CLAIM_VALUE[0], WORL_CLAIM_VALUE[1]]]),
    );

    put_page(0, &descriptor_page(request, word0)?);
    Ok(image)
}

/// Write a new database at `path`. Refuses when anything is there already;
/// on any failure after the file was made, the file is removed again.
pub fn create_database(path: impl AsRef<Path>, request: &CreateRequest<'_>) -> Result<CreatedDatabase, CreateError> {
    let path = path.as_ref();
    let image = database_image(request)?;
    let io = |source| CreateError::Io { path: path.to_path_buf(), source };
    let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(CreateError::Exists { path: path.to_path_buf() })
        }
        Err(e) => return Err(io(e)),
    };
    if let Err(e) = file.write_all(&image).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(io(e));
    }
    let word0 = primary_extent_ref(request.dbno);
    Ok(CreatedDatabase { world: RefNo::new(word0, 0), mnum: RefNo::new(word0, 1), pages: PAGES })
}

fn check(request: &CreateRequest<'_>) -> Result<(), CreateError> {
    let unsupported = |field, value: String, reason| Err(CreateError::Unsupported { field, value, reason });
    if request.db_type != "DESI" {
        return unsupported("db_type", request.db_type.to_string(), "only DESI databases are written");
    }
    if !DBNO_RANGE.contains(&request.dbno) {
        return unsupported("dbno", request.dbno.to_string(), "DBNO must be in 1..=262143");
    }
    if request.page_size.words() != PAGE_WORDS {
        return unsupported("page_size", format!("{} words", request.page_size.words()), "only 512-word pages are written");
    }
    if request.format != FORMAT_UTF8 {
        return unsupported("format", request.format.to_string(), "only FORMAT 1 (UTF-8) is written");
    }
    if request.sub_type > 1 {
        return unsupported("sub_type", request.sub_type.to_string(), "SUBTYP is 0, or 1 in a Marine project");
    }
    let banner = request.creation_info;
    if banner.is_empty() || !banner.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        return Err(CreateError::Invalid { field: "creation_info", detail: format!("{banner:?} is not non-empty printable ASCII") });
    }
    if banner.len().div_ceil(4) > CRINFO_MAX_WORDS {
        return Err(CreateError::Invalid {
            field: "creation_info",
            detail: format!("{} bytes is more than {CRINFO_MAX_WORDS} words", banner.len()),
        });
    }
    Ok(())
}

fn invalid(field: &'static str, error: impl std::fmt::Display) -> CreateError {
    CreateError::Invalid { field, detail: error.to_string() }
}

/// `RefNo::word0` of the primary extent: `v48[14]` of `sub_5AF46F0`,
/// `dbno & 0x1FFF | ((dbno & 0x3E000 | 1) << 13)`.
fn primary_extent_ref(dbno: u32) -> u32 {
    (dbno & 0x1FFF) | (((dbno & 0x3E000) | 1) << 13)
}

fn index_hash() -> u32 {
    crate::meta::constants::DATA_PAGE_INDEX
}

fn claim_hash() -> u32 {
    crate::meta::constants::DATA_PAGE_MAIN
}

fn name_hash() -> u32 {
    db1_hash("NAME")
}

/// A record or block's place on the data page: word offset over the extent.
fn packed(word: usize) -> u32 {
    ((word as u32) << 13) | MASTER_FILE
}

/// Page 0 after session 2, through [`DbDescriptor::to_page`].
fn descriptor_page(request: &CreateRequest<'_>, word0: u32) -> Result<Vec<u8>, CreateError> {
    let bytes = request.page_size.bytes();
    let mut carried = vec![0u8; bytes];
    for (word, value) in [
        (3, MASTER_FILE),
        (4, ACCMOD_MULTIWRITE),
        (6, u32::MAX),
        (15, PRIMARY_NEXT_WORD1),
        (93, request.sub_type),
        (page0::CLCCNT / 4, CLCCNT_INITIAL),
        (99, PAGE0_WORDS_99_100),
        (100, PAGE0_WORDS_99_100),
    ] {
        put_be_u32(&mut carried, word * 4, value);
    }
    let descriptor = DbDescriptor {
        page_size: bytes as u32,
        page_size_words: request.page_size.words(),
        db_mark: request.dbno,
        noun: PAGE0_NOUN,
        db_type_hash: db1_hash(request.db_type),
        template_version: DESI_TEMPLATE_VERSION,
        latest_ses_pgno: PAGE_SESSION_2,
        ext_no: MASTER_FILE,
        // `NXTBKT`, `a3 + 1` in `sub_5AF46F0`.
        session_page_no: MASTER_FILE + 1,
        primary_extent_ref: word0,
        bucket_type_id: PageType::Descriptor.as_raw(),
        creation_info: Some(request.creation_info.to_string()),
        header_format: Some(request.format),
        unparsed: Unparsed::new(carried),
    };
    descriptor.to_page().map_err(|e| invalid("page 0", e))
}

/// A B+ tree leaf (or an empty root) of `hash` holding `entries`, each one
/// key and value as stored.
fn tree_page(bytes: usize, hash: u32, key_words: u32, value_words: u32, entries: &[Vec<u32>]) -> Vec<u8> {
    let mut page = vec![0u8; bytes];
    let used: usize = entries.iter().map(Vec::len).sum();
    put_be_word(&mut page, 0, PageType::Tree.as_raw());
    put_be_word(&mut page, 4, hash);
    put_be_word(&mut page, 12, key_words);
    put_be_word(&mut page, 16, value_words);
    put_be_word(&mut page, 24, (bytes / 4 - TREE_HEADER_WORDS - used) as u32);
    for (index, word) in entries.iter().flatten().enumerate() {
        put_be_word(&mut page, (TREE_HEADER_WORDS + index) * 4, *word);
    }
    page
}

/// A `NAME` table entry: key length in words, the key, the refno.
fn name_entry(name: &str, refno: RefNo) -> Vec<u32> {
    let mut entry = vec![name.len().div_ceil(4) as u32];
    entry.extend(text_words(name));
    entry.extend([refno.word0, refno.word1]);
    entry
}

/// `text`, NUL-padded to whole words.
fn text_words(text: &str) -> Vec<u32> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(text.len().div_ceil(4) * 4, 0);
    bytes.chunks(4).map(|w| u32::from_be_bytes(w.try_into().unwrap())).collect()
}

/// An explicit integer item: hash, descriptor, value.
fn integer_item(attribute: &str, value: u32) -> Vec<u32> {
    vec![db1_hash(attribute), (ITEM_INTEGER << ITEM_TYPE_SHIFT) | 1, value]
}

/// An explicit text item: hash, descriptor, byte length, the text.
fn text_item(attribute: &str, text: &str) -> Vec<u32> {
    let words = text_words(text);
    let mut item = vec![db1_hash(attribute), (ITEM_TEXT << ITEM_TYPE_SHIFT) | (1 + words.len() as u32), text.len() as u32];
    item.extend(words);
    item
}

/// One record and its explicit block, from word `at` of the data page: the
/// record header, the implicit words, then the block. Returns the next free
/// word.
fn put_record(page: &mut [u8], at: usize, refno: RefNo, noun: &str, implicit: &[u32], explicit: &[u32]) -> usize {
    let block = at + RECORD_HEADER_WORDS + implicit.len();
    let mut words = vec![0u32; RECORD_HEADER_WORDS];
    words[0] = (RECORD_HEADER_WORDS + implicit.len()) as u32;
    words[1] = refno.word0;
    words[2] = refno.word1;
    words[3] = db1_hash(noun);
    // Words 4 and 5, the owner, stay zero: neither element has one.
    words[6] = PAGE_DATA;
    words[7] = packed(block);
    words[10] = FORMAT_WORD_BASE | ((explicit.len() as u32) << FORMAT_WORD_COUNT_SHIFT);
    words.extend_from_slice(implicit);
    let mut header = vec![0u32; BLOCK_HEADER_WORDS];
    header[0] = (BLOCK_KIND_EXPLICIT << 16) | (BLOCK_HEADER_WORDS + explicit.len()) as u32;
    header[1] = refno.word0;
    header[2] = refno.word1;
    words.extend(header);
    words.extend_from_slice(explicit);
    for (i, word) in words.iter().enumerate() {
        put_be_word(page, (at + i) * 4, *word);
    }
    at + words.len()
}

/// Page 5: the `WORL` (implicit `UPDT`; `UPGDNO` and `NAME /*`) and the
/// `MNUM` (implicit `MARK`; `NAME /**`), from word 1. Returns the page and
/// where each record starts.
fn data_page(bytes: usize, world: RefNo, mnum: RefNo, updt: SessionDate) -> (Vec<u8>, usize, usize) {
    let mut page = vec![0u8; bytes];
    put_be_word(&mut page, 0, PageType::ElementData.as_raw());
    let updt = [4, updt.year, updt.month, updt.day * 24 + updt.hour, updt.minute * 60 + updt.second];
    let world_at = 1;
    let mut world_items = integer_item("UPGDNO", UPGDNO);
    world_items.extend(text_item("NAME", "/*"));
    let mnum_at = put_record(&mut page, world_at, world, "WORL", &updt, &world_items);
    let mark: Vec<u32> = std::iter::once(MNUM_MARK.len() as u32).chain(MNUM_MARK).collect();
    put_record(&mut page, mnum_at, mnum, "MNUM", &mark, &text_item("NAME", "/**"));
    (page, world_at, mnum_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hashes_are_the_samples_words() {
        assert_eq!(db1_hash("DESI"), 0x000B_0692);
        assert_eq!(db1_hash("WORL"), 0x000B_EB83);
        assert_eq!(db1_hash("MNUM"), 0x000C_40CC);
        assert_eq!(db1_hash("NAME"), 0x0009_C18E);
        assert_eq!(db1_hash("UPGDNO"), 0x0D4F_20A4);
        assert_eq!(index_hash(), 0x00CC_47DF);
        assert_eq!(claim_hash(), 0x0074_3F49);
    }

    #[test]
    fn the_primary_extent_ref_is_sub_5af46f0s() {
        assert_eq!(primary_extent_ref(1), 0x2001);
        assert_eq!(primary_extent_ref(101), 0x2065);
        assert_eq!(primary_extent_ref(8000), 16_192);
        assert_eq!(RefNo::new(primary_extent_ref(6901), 0).dbno(), 6901);
    }
}
