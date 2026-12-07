//! What one session put into a database, compared across two copies of it.
//!
//! The commit-parity gate has E3D save an operation onto one copy of a
//! database and e3d-io commit the same operation onto a second copy that
//! started as the same bytes. The two files cannot be compared byte for byte:
//! the writers number their new pages in a different order, and every address
//! stored in a page follows from that. What can be compared is what each
//! session holds, read through the addresses rather than at them:
//!
//! 1. which elements the session inserted, deleted and rewrote;
//! 2. each record both sessions wrote, word by word: the header (the two
//!    addresses in it apart), the implicit region, the member list and the
//!    explicit attribute stream;
//! 3. every table as of the session — `NAME`, `TYPEX`, the reverse-reference
//!    tables, `SPAMAP`, the claim tree — as a set of key and value words;
//! 4. physical page 1, the bucket table, which both writers update in place.
//!
//! The session page itself and page 0 are compared word by word by the caller
//! (`e3d-descriptor session-diff`), as they were before this module.
//!
//! All of it rests on the two copies having started as the same bytes, so
//! that is checked rather than assumed. The base is the newest session both
//! chains hold on the same page with the same bytes, and every page up to the
//! last one that session wrote is compared, pages 0 and 1 apart ([`BaseDiff`]).
//! A page that differs there means a writer changed a page in place that the
//! other left alone, or that the copies were never equal. One such change is
//! known and named rather than failed: side A's writer claiming, in the base
//! session's claim tree, the primaries its session changed
//! ([`WriterClaimPage`]). Side A is the E3D side; side B, e3d-io, never
//! writes in place.
//!
//! Where a record sits, in what order a writer laid records on a page, and
//! how a member list or an attribute stream is cut into blocks are not
//! compared: they are placement, and placement is what the two writers are
//! known to do differently.
//!
//! Nothing here decides what may differ. Each difference names itself with a
//! key ([`RecordDifference::key`], [`TableDifference::value_keys`]) and the
//! caller holds the table of keys it accepts.
//!
//! Single-extent files only, which is every file of the corpus.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::E3dReaderError;
use crate::index::IndexCursor;
use crate::meta::constants::DATA_PAGE_MAIN;
use crate::page::cache::PageCache;
use crate::page::PageId;
use crate::record::block::{block_at, BlockKind};
use crate::record::read_record_header;
use crate::refno::RefNo;
use crate::session::{at, ChangeKind, DbView, SessionPage, SessionSelector, TableRoot};

/// Words of the header every record starts with ([`crate::record`]).
const RECORD_HEADER_WORDS: usize = 11;
/// Header words 6/7 and 8/9 address the explicit stream and the member list.
/// They follow from where the writer put those blocks, so only whether each
/// is there is compared.
const EXPLICIT_ADDRESS: usize = 6;
const MEMBERS_ADDRESS: usize = 8;

/// `page_type` of every B+tree page.
const TABLE_PAGE_TYPE: u32 = 5;
/// `page_type, name_hash, level, key_dwords, value_dwords, reserved,
/// free_dwords`.
const TABLE_HEADER_DWORDS: usize = 7;
/// `key_dwords` of a table whose keys carry their own length word
/// ([`crate::index::named`]).
const VARIABLE_KEY_DWORDS: u32 = 0xFFFF_FFFF;
/// The key word that opens an internal page.
const SENTINEL_WORD: u32 = 0x8000_0001;
/// An internal entry is its key and then the child's `(pgno, extno)`.
const CHILD_DWORDS: usize = 2;
/// No table of the corpus states a key or a value wider than seven words. A
/// header that states more than this is not a table page.
const MAX_FIXED_DWORDS: u32 = 64;

/// Pages 0 and 1 are rewritten in place by every commit.
const FIRST_SHARED_PAGE: u32 = 2;

/// The session-page word that states the last page the session wrote.
const LAST_PAGE_WORD: usize = at::END_PGNO / 4;
/// Every claim-tree slot is a two-word key and two words behind it: the
/// owner and the session on a leaf, the child's `(pgno, extno)` on an
/// internal page. The third word is the owner, or the child's page.
const CLAIM_SLOT_DWORDS: usize = 4;
const CLAIM_OWNER: usize = 2;
const CLAIM_CHILD: usize = 2;

/// One side of a comparison: a database file and the session to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    pub path: PathBuf,
    /// The session whose content is compared. `None` is the newest.
    pub session: Option<u32>,
}

impl Side {
    pub fn latest(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            session: None,
        }
    }

    pub fn at(path: impl Into<PathBuf>, session: u32) -> Self {
        Self {
            path: path.into(),
            session: Some(session),
        }
    }
}

/// Everything [`compare`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDiff {
    /// The session compared on each side.
    pub session_a: u32,
    pub session_b: u32,
    /// The session both are read as a change to.
    pub base_session: u32,
    pub base: BaseDiff,
    /// How many elements each session changed since the base.
    pub changed_a: usize,
    pub changed_b: usize,
    /// Elements the two sessions did not treat alike.
    pub elements: Vec<ElementDiff>,
    /// Records both sessions wrote, which is how many were compared.
    pub records_compared: usize,
    /// The compared records that differ.
    pub records: Vec<RecordDiff>,
    /// Every table either session holds, in name order.
    pub tables: Vec<TableReport>,
    /// Words of physical page 1 that differ.
    pub page1: Vec<WordDiff>,
    /// Session-page words that root a table at another page on each side
    /// while the two tables hold the same.
    pub table_roots: Vec<TableRootWord>,
}

impl ContentDiff {
    /// Whether the two sessions hold the same content in every part compared.
    pub fn is_same(&self) -> bool {
        self.base.unexplained == 0
            && self.elements.is_empty()
            && self.records.is_empty()
            && self.tables.iter().all(|table| table.differences.is_empty())
            && self.page1.is_empty()
    }
}

/// The pages the two copies should share.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BaseDiff {
    /// Pages compared: from page 2 to the last page the base session wrote,
    /// as side B states it.
    pub pages_compared: u32,
    /// How many of them differ.
    pub differing: u32,
    /// How many of those are not [`Self::writer_claims`], and the first of
    /// them, up to [`BaseDiff::LISTED`].
    pub unexplained: u32,
    pub first_unexplained: Vec<u32>,
    /// The differing pages that are side A's writer claiming primaries.
    pub writer_claims: Vec<WriterClaimPage>,
}

impl BaseDiff {
    /// How many differing page numbers are kept.
    pub const LISTED: usize = 32;
}

/// A word of the session page that roots a table at another page on each
/// side while the two tables hold the same: where each writer put the table,
/// which follows from the order it appended its pages in, not what the table
/// holds. The caller compares the session page word by word and sets these
/// apart as `table_root_page`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRootWord {
    pub word: usize,
    pub table: String,
}

/// A page of the common base that side A changed in place the way E3D claims
/// the primaries its session changes: it writes its writer number, the
/// compared session's `RUNUM`, as the owner of each one's entry in the base
/// session's claim tree. A leaf the base session wrote itself is changed in
/// place ([`WriterClaimKind::Owner`]). An older leaf is copied behind the base
/// session's last page with its owners claimed, the tree is relinked to the
/// copy ([`WriterClaimKind::Link`]) and the base session's last page raised
/// over it ([`WriterClaimKind::LastPage`]). Measured on E3D 3.1:
/// `docs/evidence/2026-12-04-comparator-e3d-claims.md`.
///
/// Side B is never taken for such a writer. e3d-io holds no claim and never
/// writes in place, so every page it changed in the base stays unexplained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriterClaimPage {
    pub page: u32,
    pub kind: WriterClaimKind,
    pub words: Vec<WordDiff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriterClaimKind {
    /// A leaf of the base claim tree: owner words only, each 0 on side B and
    /// side A's `RUNUM` on side A.
    Owner,
    /// An internal page of the base claim tree: child page numbers only, each
    /// from a leaf of the tree to a page behind the base session's last page
    /// that side A holds as that leaf with owners claimed as for [`Self::Owner`].
    Link,
    /// The base session's own page: only the last page it wrote, raised over
    /// exactly the pages the links point at.
    LastPage,
}

impl WriterClaimKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Owner => "claim_owner",
            Self::Link => "claim_link",
            Self::LastPage => "last_page",
        }
    }
}

/// What a session did to an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Treatment {
    Inserted,
    Deleted,
    /// Rewritten with other bytes.
    Modified,
    /// Rewritten at another address with the same bytes.
    Rewritten,
}

impl Treatment {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Inserted => "inserted",
            Self::Deleted => "deleted",
            Self::Modified => "modified",
            Self::Rewritten => "rewritten",
        }
    }

    const fn of(kind: ChangeKind) -> Self {
        match kind {
            ChangeKind::Inserted => Self::Inserted,
            ChangeKind::Deleted => Self::Deleted,
            ChangeKind::Modified {
                relocated_only: true,
            } => Self::Rewritten,
            ChangeKind::Modified {
                relocated_only: false,
            } => Self::Modified,
        }
    }
}

/// An element the two sessions did not treat alike. `None` is a session that
/// left the element as the base had it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementDiff {
    pub refno: RefNo,
    pub a: Option<Treatment>,
    pub b: Option<Treatment>,
}

/// A record both sessions wrote, and where the two copies of it differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordDiff {
    pub refno: RefNo,
    /// The noun side A states.
    pub noun_hash: u32,
    pub differences: Vec<RecordDifference>,
}

impl RecordDiff {
    /// The noun's name, or `#hash` when the hash is not a name.
    pub fn noun(&self) -> String {
        name_of(self.noun_hash)
    }
}

/// One place two copies of a record differ.
///
/// The key says which part:
///
/// * `header:N` — header word `N`. For 6 and 8, the two address slots, the
///   words are 1 or 0: whether the record has an explicit stream, a member
///   list.
/// * `implicit:N` — word `N` of the record, in its implicit region.
/// * `members:only_a`, `members:only_b` — a member only one list holds, as
///   its two RefNo words and its place in that list.
/// * `members:order` — a member both lists hold, out of the order the rest
///   of them keep: its two RefNo words and its place, in each list.
/// * `explicit:NAME` — the attribute `NAME` of the explicit stream, as its
///   type code and data words; `explicit:NAME#2` is its second occurrence.
/// * `explicit:order` — the attributes both hold come in another order; the
///   words are their hashes.
/// * `members:slack`, `explicit:slack` — the words a block holds behind the
///   last member or attribute.
/// * `unreadable` — a side's record could not be taken apart; `detail` says
///   why.
///
/// `None` on a side is a part that side does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordDifference {
    pub key: String,
    pub a: Option<Vec<u32>>,
    pub b: Option<Vec<u32>>,
    /// Set on `unreadable` only.
    pub detail: Option<String>,
}

/// One table, as each session holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableReport {
    /// The name the hash decodes to, or `#hash`. The claim tree, which has
    /// its own pointer in the session page, is `CLAIM`.
    pub name: String,
    pub name_hash: u32,
    /// Leaf entries on each side. `None` is a session without the table, or
    /// an untouched table, which is not walked.
    pub entries_a: Option<usize>,
    pub entries_b: Option<usize>,
    /// Both sessions root the table at one page of the common base: neither
    /// wrote to it.
    pub untouched: bool,
    pub differences: Vec<TableDifference>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableDifferenceKind {
    /// Only session A holds the table at all.
    TableOnlyA,
    /// Only session B holds the table at all.
    TableOnlyB,
    /// The two state another key or value width; `a` and `b` are
    /// `[key_dwords, value_dwords]`.
    Shape,
    /// A key and value only session A holds.
    OnlyA,
    /// A key and value only session B holds.
    OnlyB,
    /// One key with another value on each side.
    Value,
}

impl TableDifferenceKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::TableOnlyA => "table_only_a",
            Self::TableOnlyB => "table_only_b",
            Self::Shape => "shape",
            Self::OnlyA => "only_a",
            Self::OnlyB => "only_b",
            Self::Value => "value",
        }
    }
}

/// One place two copies of a table differ. `key` is the entry's key words,
/// empty for a difference about the whole table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDifference {
    pub kind: TableDifferenceKind,
    pub key: Vec<u32>,
    pub a: Option<Vec<u32>>,
    pub b: Option<Vec<u32>>,
    /// In the claim tree, whose key is one RefNo: the noun of the element the
    /// key names, when either session holds it. `None` in every other table.
    pub element_noun: Option<u32>,
}

impl TableDifference {
    /// For a [`TableDifferenceKind::Value`] difference in the table `table`,
    /// one key per differing value word: `TABLE:value:N`. Empty for every
    /// other kind, which no key stands for.
    pub fn value_keys(&self, table: &str) -> Vec<String> {
        let (TableDifferenceKind::Value, Some(a), Some(b)) = (self.kind, &self.a, &self.b) else {
            return Vec::new();
        };
        (0..a.len().max(b.len()))
            .filter(|&word| a.get(word) != b.get(word))
            .map(|word| format!("{table}:value:{word}"))
            .collect()
    }

    /// The name of [`Self::element_noun`], or `#hash` when it is not a name.
    pub fn element_noun_name(&self) -> Option<String> {
        self.element_noun.map(name_of)
    }
}

/// One word of a page that differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordDiff {
    pub word: usize,
    pub a: u32,
    pub b: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ContentDiffError {
    #[error("{}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: E3dReaderError,
    },
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "{} at session {session_a} and {} at session {session_b} share no earlier session: \
         no session before both is on both chains at one page with the same bytes{}",
        .a.display(),
        .b.display(),
        .wanted.map(|base| format!(" (asked for base {base})")).unwrap_or_default()
    )]
    NoCommonBase {
        a: PathBuf,
        b: PathBuf,
        session_a: u32,
        session_b: u32,
        wanted: Option<u32>,
    },
    #[error("the two files state another page size: {a} and {b} bytes")]
    PageSize { a: u32, b: u32 },
    #[error("{}: table {table} of session {session}: {detail}", .path.display())]
    Table {
        path: PathBuf,
        session: u32,
        table: String,
        detail: String,
    },
}

/// Compare what session `a` and session `b` hold, each read as a change to
/// the newest session the two files share, or to `base` when one is named.
pub fn compare(a: &Side, b: &Side, base: Option<u32>) -> Result<ContentDiff, ContentDiffError> {
    let mut left = Opened::open(a)?;
    let mut right = Opened::open(b)?;
    let page_bytes = (
        left.view.pages().page_size(),
        right.view.pages().page_size(),
    );
    if page_bytes.0 != page_bytes.1 {
        return Err(ContentDiffError::PageSize {
            a: page_bytes.0,
            b: page_bytes.1,
        });
    }
    let base = common_base(&mut left, &mut right, base)?;
    let shared_through = base.end.page.max(base.page.page);

    let base_diff = compare_base(&mut left, &mut right, &base, shared_through)?;
    let changes_a = left.changes(base.sesno)?;
    let changes_b = right.changes(base.sesno)?;

    let mut elements = Vec::new();
    let mut records = Vec::new();
    let mut records_compared = 0;
    let refnos: BTreeSet<(u32, u32)> = changes_a.keys().chain(changes_b.keys()).copied().collect();
    for key in refnos {
        let refno = RefNo::new(key.0, key.1);
        let (in_a, in_b) = (changes_a.get(&key), changes_b.get(&key));
        let (did_a, did_b) = (
            in_a.map(|change| change.treatment),
            in_b.map(|change| change.treatment),
        );
        if did_a != did_b {
            elements.push(ElementDiff {
                refno,
                a: did_a,
                b: did_b,
            });
        }
        if let (Some(Some(record_a)), Some(Some(record_b))) = (
            in_a.map(|change| &change.after),
            in_b.map(|change| &change.after),
        ) {
            records_compared += 1;
            let differences = compare_records(refno, record_a, record_b);
            if !differences.is_empty() {
                records.push(RecordDiff {
                    refno,
                    noun_hash: noun_hash_of(record_a),
                    differences,
                });
            }
        }
    }

    let tables = compare_tables(&mut left, &mut right, shared_through)?;
    let page1 = compare_page(&mut left, &mut right, 1)?;
    let (session_a, session_b) = (left.view.session(), right.view.session());
    let table_roots = equal_table_roots(
        (session_a.index_root, &session_a.tables),
        (session_b.index_root, &session_b.tables),
        &tables,
        elements.is_empty(),
    );

    Ok(ContentDiff {
        session_a: left.session,
        session_b: right.session,
        base_session: base.sesno,
        base: base_diff,
        changed_a: changes_a.len(),
        changed_b: changes_b.len(),
        elements,
        records_compared,
        records,
        tables,
        page1,
        table_roots,
    })
}

/// The session-page words that root a table at another page on each side
/// while the two tables hold the same ([`TableRootWord`]).
///
/// A directory table is held alike when both sessions hold it, its walk on
/// each side found no difference, and it sits at the same place of the
/// directory on both sides: an entry's words follow from its place, so the
/// root of a table that moved is not the same word on the two pages. The
/// index is held alike when the two sessions changed the same elements the
/// same way: then they index the same RefNos, and where each record is,
/// which is the rest of an index entry, is placement.
fn equal_table_roots(
    (index_a, directory_a): (PageId, &[TableRoot]),
    (index_b, directory_b): (PageId, &[TableRoot]),
    tables: &[TableReport],
    elements_alike: bool,
) -> Vec<TableRootWord> {
    let mut out = Vec::new();
    if index_a.page != index_b.page && elements_alike {
        out.push(TableRootWord {
            word: at::INDEX_ROOT_PGNO / 4,
            table: "INDEX".into(),
        });
    }
    if directory_a.len() != directory_b.len() {
        return out;
    }
    for (place, (a, b)) in directory_a.iter().zip(directory_b).enumerate() {
        if a.name_hash != b.name_hash || a.root.page == b.root.page {
            continue;
        }
        let name = directory_name(a.name_hash);
        let alike = tables.iter().any(|table| {
            table.name == name
                && table.entries_a.is_some()
                && table.entries_b.is_some()
                && table.differences.is_empty()
        });
        if alike {
            out.push(TableRootWord {
                word: (at::TABLE_DIR + place * at::TABLE_ENTRY_BYTES) / 4 + 1,
                table: name,
            });
        }
    }
    out
}

/// What a session did to one element, with the record it left.
struct Change {
    treatment: Treatment,
    /// The record as the session holds it; `None` for a deletion.
    after: Option<Vec<u8>>,
}

struct Opened {
    path: PathBuf,
    view: DbView,
    session: u32,
    /// The chain, newest first.
    chain: Vec<SessionPage>,
}

impl Opened {
    fn open(side: &Side) -> Result<Self, ContentDiffError> {
        let at = side
            .session
            .map_or(SessionSelector::Latest, SessionSelector::Exact);
        let mut view = DbView::open_at(&side.path, at).map_err(read_error(&side.path))?;
        let session = view.session().sesno;
        let chain = view.walk_sessions().map_err(read_error(&side.path))?;
        Ok(Self {
            path: side.path.clone(),
            view,
            session,
            chain,
        })
    }

    /// Every element the session changed since `base`, by RefNo.
    fn changes(&mut self, base: u32) -> Result<BTreeMap<(u32, u32), Change>, ContentDiffError> {
        let diff = self
            .view
            .diff_sessions(
                SessionSelector::Exact(base),
                SessionSelector::Exact(self.session),
            )
            .map_err(read_error(&self.path))?;
        let mut out = BTreeMap::new();
        for change in self.view.changed_elements(&diff) {
            let change = change.map_err(read_error(&self.path))?;
            out.insert(
                (change.refno.word0, change.refno.word1),
                Change {
                    treatment: Treatment::of(change.kind),
                    after: change.after.map(|record| record.raw_bytes),
                },
            );
        }
        Ok(out)
    }

    /// The tables the session holds: the directory's, and the claim tree.
    fn tables(&self) -> BTreeMap<String, (u32, PageId)> {
        let session = self.view.session();
        let mut out = BTreeMap::new();
        for table in &session.tables {
            out.insert(
                directory_name(table.name_hash),
                (table.name_hash, table.root),
            );
        }
        if session.claim.page != 0 {
            out.insert(name_of(DATA_PAGE_MAIN), (DATA_PAGE_MAIN, session.claim));
        }
        out
    }
}

fn read_error(path: &Path) -> impl Fn(E3dReaderError) -> ContentDiffError + '_ {
    move |source| ContentDiffError::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn io_error(path: &Path) -> impl Fn(std::io::Error) -> ContentDiffError + '_ {
    move |source| ContentDiffError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The name a directory table is reported under. The claim tree has its own
/// pointer; a directory entry of the same hash would be another tree and is
/// kept apart.
fn directory_name(hash: u32) -> String {
    if hash == DATA_PAGE_MAIN {
        format!("{}(directory)", name_of(hash))
    } else {
        name_of(hash)
    }
}

/// A hash as the name it decodes to, or `#hash`.
pub(crate) fn name_of(hash: u32) -> String {
    e3d_attlib::db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

/// The newest session before both compared sessions that both chains hold on
/// one page with the same bytes; `wanted` names it instead of looking. Side
/// A's copy of that page may also state a later last page than side B's and
/// differ in nothing else: E3D counts its claim copies into the base session
/// ([`WriterClaimKind::LastPage`]), which [`compare_base`] then has to
/// explain. The page is returned as side B states it.
fn common_base(
    left: &mut Opened,
    right: &mut Opened,
    wanted: Option<u32>,
) -> Result<SessionPage, ContentDiffError> {
    let none = |left: &Opened, right: &Opened| ContentDiffError::NoCommonBase {
        a: left.path.clone(),
        b: right.path.clone(),
        session_a: left.session,
        session_b: right.session,
        wanted,
    };
    let candidates: Vec<SessionPage> = left
        .chain
        .iter()
        .filter(|page| page.sesno < left.session && page.sesno < right.session)
        .filter(|page| wanted.is_none_or(|base| page.sesno == base))
        .filter(|page| {
            right
                .chain
                .iter()
                .any(|other| other.sesno == page.sesno && other.page == page.page)
        })
        .cloned()
        .collect();
    for candidate in candidates {
        let ours = left
            .view
            .pages_mut()
            .get(candidate.page)
            .map_err(read_error(&left.path))?
            .to_vec();
        let theirs = right
            .view
            .pages_mut()
            .get(candidate.page)
            .map_err(read_error(&right.path))?;
        if ours == theirs || last_page_raised(&words_of(&ours), &words_of(theirs)) {
            let stated_by_b = right
                .chain
                .iter()
                .find(|page| page.sesno == candidate.sesno && page.page == candidate.page)
                .cloned()
                .expect("the candidates are on both chains");
            return Ok(stated_by_b);
        }
    }
    Err(none(left, right))
}

/// Whether `a` is the session page `b` with only a later last page.
fn last_page_raised(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len()
        && a.len() > LAST_PAGE_WORD
        && a[LAST_PAGE_WORD] > b[LAST_PAGE_WORD]
        && differing_words(a, b).eq([LAST_PAGE_WORD])
}

fn differing_words<'a>(a: &'a [u32], b: &'a [u32]) -> impl Iterator<Item = usize> + 'a {
    a.iter()
        .zip(b)
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(word, _)| word)
}

fn word_diffs(a: &[u32], b: &[u32]) -> Vec<WordDiff> {
    differing_words(a, b)
        .map(|word| WordDiff {
            word,
            a: a[word],
            b: b[word],
        })
        .collect()
}

/// Compare pages 2 through `last` of the two files, and sort the pages that
/// differ into side A's writer claims and the rest.
fn compare_base(
    left: &mut Opened,
    right: &mut Opened,
    base: &SessionPage,
    last: u32,
) -> Result<BaseDiff, ContentDiffError> {
    let differing = differing_pages(left, right, last)?;
    let mut out = BaseDiff {
        pages_compared: last.saturating_sub(FIRST_SHARED_PAGE - 1),
        differing: differing.len() as u32,
        ..BaseDiff::default()
    };
    let rule = WriterClaimRule::of(left, right, base);
    let (claims, unexplained) = {
        let (pages_a, pages_b) = (left.view.pages_mut(), right.view.pages_mut());
        classify_base(
            &differing,
            rule.as_ref(),
            &mut |page| pages_a.get_page(page).ok().map(words_of),
            &mut |page| pages_b.get_page(page).ok().map(words_of),
        )
    };
    out.unexplained = unexplained.len() as u32;
    out.first_unexplained = unexplained.into_iter().take(BaseDiff::LISTED).collect();
    out.writer_claims = claims;
    Ok(out)
}

/// The pages from 2 through `last` whose bytes differ between the two files.
fn differing_pages(left: &Opened, right: &Opened, last: u32) -> Result<Vec<u32>, ContentDiffError> {
    let mut out = Vec::new();
    if last < FIRST_SHARED_PAGE {
        return Ok(out);
    }
    let page_bytes = left.view.pages().page_size() as usize;
    let mut file_a = File::open(&left.path).map_err(io_error(&left.path))?;
    let mut file_b = File::open(&right.path).map_err(io_error(&right.path))?;
    let start = u64::from(FIRST_SHARED_PAGE) * page_bytes as u64;
    file_a
        .seek(SeekFrom::Start(start))
        .map_err(io_error(&left.path))?;
    file_b
        .seek(SeekFrom::Start(start))
        .map_err(io_error(&right.path))?;

    const CHUNK_PAGES: usize = 256;
    let mut bytes_a = vec![0u8; CHUNK_PAGES * page_bytes];
    let mut bytes_b = vec![0u8; CHUNK_PAGES * page_bytes];
    let mut page = FIRST_SHARED_PAGE;
    while page <= last {
        let pages = ((last - page + 1) as usize).min(CHUNK_PAGES);
        let (chunk_a, chunk_b) = (
            &mut bytes_a[..pages * page_bytes],
            &mut bytes_b[..pages * page_bytes],
        );
        file_a.read_exact(chunk_a).map_err(io_error(&left.path))?;
        file_b.read_exact(chunk_b).map_err(io_error(&right.path))?;
        if chunk_a != chunk_b {
            for (index, (page_a, page_b)) in chunk_a
                .chunks(page_bytes)
                .zip(chunk_b.chunks(page_bytes))
                .enumerate()
            {
                if page_a != page_b {
                    out.push(page + index as u32);
                }
            }
        }
        page += pages as u32;
    }
    Ok(out)
}

/// What side A's writer may have changed in the base, and to what.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WriterClaimRule {
    /// `RUNUM` of side A's compared session: the writer number it claims
    /// under. Never 0, which is what an unclaimed entry holds.
    runum: u32,
    /// The base session's page, and the last page it wrote as side B states it.
    session_page: u32,
    last_page: u32,
    /// Every page of the base session's claim tree, as side B holds it.
    claim_tree: HashSet<u32>,
}

impl WriterClaimRule {
    /// `None` when side A states no writer number or the base has no claim
    /// tree to read: then nothing in the base is a writer claim.
    fn of(left: &Opened, right: &mut Opened, base: &SessionPage) -> Option<Self> {
        let runum = left.view.session().tail.map_or(0, |tail| tail.runum);
        if runum == 0 || base.claim.page == 0 {
            return None;
        }
        let (_, visited) = walk_table(right.view.pages_mut(), base.claim).ok()?;
        Some(Self {
            runum,
            session_page: base.page.page,
            last_page: base.end.page,
            claim_tree: visited.into_iter().map(|page| page.page).collect(),
        })
    }
}

/// A page's words as side A or side B holds it, `None` past the file.
type PageWords<'a> = &'a mut dyn FnMut(u32) -> Option<Vec<u32>>;

/// Sort the differing pages of the base into side A's writer claims and the
/// rest, which come back in page order.
fn classify_base(
    differing: &[u32],
    rule: Option<&WriterClaimRule>,
    page_a: PageWords<'_>,
    page_b: PageWords<'_>,
) -> (Vec<WriterClaimPage>, Vec<u32>) {
    let Some(rule) = rule else {
        return (Vec::new(), differing.to_vec());
    };
    let (mut claims, mut unexplained, mut copies) = (Vec::new(), Vec::new(), Vec::new());
    for &page in differing {
        let (Some(a), Some(b)) = (page_a(page), page_b(page)) else {
            unexplained.push(page);
            continue;
        };
        let kind = if page == rule.session_page {
            (last_page_raised(&a, &b) && b[LAST_PAGE_WORD] == rule.last_page)
                .then_some(WriterClaimKind::LastPage)
        } else if !rule.claim_tree.contains(&page) {
            None
        } else if claims_owners(&a, &b, rule.runum) {
            Some(WriterClaimKind::Owner)
        } else if let Some(linked) = relinked(&a, &b, rule, page_a, page_b) {
            copies.extend(linked);
            Some(WriterClaimKind::Link)
        } else {
            None
        };
        match kind {
            Some(kind) => claims.push(WriterClaimPage {
                page,
                kind,
                words: word_diffs(&a, &b),
            }),
            None => unexplained.push(page),
        }
    }

    // The copies and the raised last page are one change: the copies must be
    // exactly the pages the base session now counts beyond its old last page.
    let raised_to = claims
        .iter()
        .find(|claim| claim.kind == WriterClaimKind::LastPage)
        .map(|claim| claim.words[0].a);
    copies.sort_unstable();
    let counted: Vec<u32> =
        raised_to.map_or_else(Vec::new, |to| (rule.last_page + 1..=to).collect());
    if copies != counted {
        claims.retain(|claim| {
            let keep = !matches!(
                claim.kind,
                WriterClaimKind::Link | WriterClaimKind::LastPage
            );
            if !keep {
                unexplained.push(claim.page);
            }
            keep
        });
        unexplained.sort_unstable();
    }
    (claims, unexplained)
}

/// Where the slots of a claim-tree page end, when `words` is one: a leaf
/// (`level` 0) or an internal page, as `leaf` asks.
fn claim_page_end(words: &[u32], leaf: bool) -> Option<usize> {
    let header = words.get(..TABLE_HEADER_DWORDS)?;
    let shape = header[0] == TABLE_PAGE_TYPE
        && header[1] == DATA_PAGE_MAIN
        && (header[2] == 0) == leaf
        && header[3] == 2
        && header[4] == 2;
    let end = words.len().checked_sub(header[6] as usize)?;
    (shape
        && end >= TABLE_HEADER_DWORDS
        && (end - TABLE_HEADER_DWORDS).is_multiple_of(CLAIM_SLOT_DWORDS))
    .then_some(end)
}

/// Which word of its slot `word` is, on a claim-tree page whose slots end at
/// `end`; `None` in the header or behind the slots.
fn slot_word(word: usize, end: usize) -> Option<usize> {
    (TABLE_HEADER_DWORDS..end)
        .contains(&word)
        .then(|| (word - TABLE_HEADER_DWORDS) % CLAIM_SLOT_DWORDS)
}

/// Whether `a` is the claim leaf `b` with some owners claimed: owner words
/// changed from 0 to `runum` and nothing else.
fn claims_owners(a: &[u32], b: &[u32], runum: u32) -> bool {
    let Some(end) = claim_page_end(b, true) else {
        return false;
    };
    let mut words = differing_words(a, b).peekable();
    a.len() == b.len()
        && words.peek().is_some()
        && words.all(|word| {
            slot_word(word, end) == Some(CLAIM_OWNER) && a[word] == runum && b[word] == 0
        })
}

/// When `a` is the internal claim page `b` with only children changed, each
/// from a leaf of the base tree to a page behind the base session's last page
/// that side A holds as that leaf with owners claimed: those pages.
fn relinked(
    a: &[u32],
    b: &[u32],
    rule: &WriterClaimRule,
    page_a: PageWords<'_>,
    page_b: PageWords<'_>,
) -> Option<Vec<u32>> {
    let end = claim_page_end(b, false)?;
    if a.len() != b.len() {
        return None;
    }
    let mut copies = Vec::new();
    for word in differing_words(a, b) {
        let (copy, leaf) = (a[word], b[word]);
        let claimed = slot_word(word, end) == Some(CLAIM_CHILD)
            && copy > rule.last_page
            && rule.claim_tree.contains(&leaf)
            && claims_owners(&page_a(copy)?, &page_b(leaf)?, rule.runum);
        if !claimed {
            return None;
        }
        copies.push(copy);
    }
    (!copies.is_empty()).then_some(copies)
}

fn compare_page(
    left: &mut Opened,
    right: &mut Opened,
    page_no: u32,
) -> Result<Vec<WordDiff>, ContentDiffError> {
    let ours = words_of(
        left.view
            .pages_mut()
            .get_page(page_no)
            .map_err(read_error(&left.path))?,
    );
    let theirs = words_of(
        right
            .view
            .pages_mut()
            .get_page(page_no)
            .map_err(read_error(&right.path))?,
    );
    Ok(ours
        .iter()
        .zip(&theirs)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(word, (&a, &b))| WordDiff { word, a, b })
        .collect())
}

/// Big-endian words of `bytes`; a trailing partial word is dropped.
fn words_of(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_be_bytes(*word))
        .collect()
}

// --- records ---------------------------------------------------------------

/// A record taken apart into what it holds, wherever its blocks were put.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Logical {
    header: [u32; RECORD_HEADER_WORDS],
    /// Words 11 up to the implicit length.
    implicit: Vec<u32>,
    /// The member list: two words a member, up to the pair of zeros.
    members: Vec<u32>,
    /// What the member blocks hold behind the list.
    members_slack: Vec<u32>,
    /// The explicit stream, attribute by attribute.
    explicit: Vec<ExplicitItem>,
    /// What the explicit blocks hold behind the last attribute.
    explicit_slack: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExplicitItem {
    hash: u32,
    /// The type code and then the data words.
    words: Vec<u32>,
}

impl Logical {
    fn read(refno: RefNo, raw: &[u8]) -> Result<Self, String> {
        if !raw.len().is_multiple_of(4) {
            return Err(format!(
                "{} bytes is not a whole number of words",
                raw.len()
            ));
        }
        let words = words_of(raw);
        if words.len() < RECORD_HEADER_WORDS {
            return Err(format!(
                "{} words is shorter than the record header",
                words.len()
            ));
        }
        let implicit_words = words[0] as usize;
        if implicit_words < RECORD_HEADER_WORDS || implicit_words > words.len() {
            return Err(format!(
                "the header states {implicit_words} implicit words of {}",
                words.len()
            ));
        }
        let mut header = [0u32; RECORD_HEADER_WORDS];
        header.copy_from_slice(&words[..RECORD_HEADER_WORDS]);

        let (mut member_bytes, mut explicit_bytes) = (Vec::new(), Vec::new());
        let mut at = implicit_words * 4;
        while let Some(block) = block_at(raw, at, refno) {
            let payload = raw
                .get(block.payload(at))
                .ok_or_else(|| format!("the block at byte {at} runs past the record"))?;
            match block.kind {
                BlockKind::Members => member_bytes.extend_from_slice(payload),
                BlockKind::Explicit => explicit_bytes.extend_from_slice(payload),
            }
            at += block.total_bytes;
        }
        if at != raw.len() {
            return Err(format!(
                "{} bytes behind byte {at} are not a block of {refno}",
                raw.len() - at
            ));
        }

        let member_words = words_of(&member_bytes);
        let listed = member_words
            .as_chunks::<2>()
            .0
            .iter()
            .take_while(|pair| **pair != [0, 0])
            .count()
            * 2;
        let (explicit, explicit_slack) = explicit_items(&words_of(&explicit_bytes));
        Ok(Self {
            header,
            implicit: words[RECORD_HEADER_WORDS..implicit_words].to_vec(),
            members: member_words[..listed].to_vec(),
            members_slack: member_words[listed..].to_vec(),
            explicit,
            explicit_slack,
        })
    }
}

/// An explicit stream as its attributes, `[hash][type:u16 | words:u16][data]`
/// each, and whatever follows the last one: the zero hash that ends the
/// stream and the rest of the block.
fn explicit_items(stream: &[u32]) -> (Vec<ExplicitItem>, Vec<u32>) {
    let mut items = Vec::new();
    let mut at = 0;
    while at + 2 <= stream.len() && stream[at] != 0 {
        let data_words = (stream[at + 1] & 0xFFFF) as usize;
        let Some(data) = stream.get(at + 2..at + 2 + data_words) else {
            break;
        };
        let mut words = vec![stream[at + 1] >> 16];
        words.extend_from_slice(data);
        items.push(ExplicitItem {
            hash: stream[at],
            words,
        });
        at += 2 + data_words;
    }
    (items, stream[at..].to_vec())
}

fn noun_hash_of(raw: &[u8]) -> u32 {
    raw.get(12..16).map_or(0, |word| {
        u32::from_be_bytes(word.try_into().expect("four bytes"))
    })
}

fn compare_records(refno: RefNo, a: &[u8], b: &[u8]) -> Vec<RecordDifference> {
    match (Logical::read(refno, a), Logical::read(refno, b)) {
        (Ok(a), Ok(b)) => compare_logical(&a, &b),
        (a, b) => {
            let side = |name: &str, read: Result<Logical, String>| {
                read.err().map(|detail| format!("{name}: {detail}"))
            };
            let detail: Vec<String> = [side("a", a), side("b", b)].into_iter().flatten().collect();
            vec![RecordDifference {
                key: "unreadable".into(),
                a: None,
                b: None,
                detail: Some(detail.join("; ")),
            }]
        }
    }
}

fn compare_logical(a: &Logical, b: &Logical) -> Vec<RecordDifference> {
    let mut out = Vec::new();
    let mut differs = |key: String, a: Option<Vec<u32>>, b: Option<Vec<u32>>| {
        out.push(RecordDifference {
            key,
            a,
            b,
            detail: None,
        });
    };

    for word in 0..RECORD_HEADER_WORDS {
        let (x, y) = match word {
            EXPLICIT_ADDRESS | MEMBERS_ADDRESS => (
                u32::from(a.header[word] != 0 || a.header[word + 1] != 0),
                u32::from(b.header[word] != 0 || b.header[word + 1] != 0),
            ),
            w if w == EXPLICIT_ADDRESS + 1 || w == MEMBERS_ADDRESS + 1 => continue,
            _ => (a.header[word], b.header[word]),
        };
        if x != y {
            differs(format!("header:{word}"), Some(vec![x]), Some(vec![y]));
        }
    }

    for index in 0..a.implicit.len().max(b.implicit.len()) {
        let (x, y) = (a.implicit.get(index), b.implicit.get(index));
        if x != y {
            differs(
                format!("implicit:{}", RECORD_HEADER_WORDS + index),
                x.map(|&word| vec![word]),
                y.map(|&word| vec![word]),
            );
        }
    }

    for (key, x, y) in compare_members(&a.members, &b.members) {
        differs(format!("members:{key}"), x, y);
    }
    if a.members_slack != b.members_slack {
        differs(
            "members:slack".into(),
            Some(a.members_slack.clone()),
            Some(b.members_slack.clone()),
        );
    }

    let (keyed_a, keyed_b) = (keyed(&a.explicit), keyed(&b.explicit));
    let names: BTreeSet<&String> = keyed_a
        .iter()
        .chain(&keyed_b)
        .map(|(name, _)| name)
        .collect();
    for name in names {
        let find = |items: &[(String, &ExplicitItem)]| {
            items
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, item)| item.words.clone())
        };
        let (x, y) = (find(&keyed_a), find(&keyed_b));
        if x != y {
            differs(format!("explicit:{name}"), x, y);
        }
    }
    let shared =
        |ours: &[(String, &ExplicitItem)], theirs: &[(String, &ExplicitItem)]| -> Vec<u32> {
            ours.iter()
                .filter(|(name, _)| theirs.iter().any(|(other, _)| other == name))
                .map(|(_, item)| item.hash)
                .collect()
        };
    let (order_a, order_b) = (shared(&keyed_a, &keyed_b), shared(&keyed_b, &keyed_a));
    if order_a != order_b {
        differs("explicit:order".into(), Some(order_a), Some(order_b));
    }
    if a.explicit_slack != b.explicit_slack {
        differs(
            "explicit:slack".into(),
            Some(a.explicit_slack.clone()),
            Some(b.explicit_slack.clone()),
        );
    }
    out
}

/// `("only_a" | "only_b" | "order", side A's words, side B's)`, the words
/// being a member's RefNo and its place in that side's list.
pub(crate) type MemberDifference = (&'static str, Option<Vec<u32>>, Option<Vec<u32>>);

/// Two member lists as what sets them apart.
///
/// A list is a sequence, so a member both hold is in order when it can stay
/// where it is while the rest line up: the members outside one longest run
/// that both lists keep in the same order are the ones reported. One element
/// moved from the end of a list to its head is one difference, not one for
/// every member it passed.
pub(crate) fn compare_members(a: &[u32], b: &[u32]) -> Vec<MemberDifference> {
    if a == b {
        return Vec::new();
    }
    // A member by its RefNo and by which occurrence of it this is, so that a
    // list naming one element twice still pairs up.
    type Member = ((u32, u32), usize);
    fn listed(words: &[u32]) -> Vec<Member> {
        let mut seen: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        words
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let occurrence = seen.entry((pair[0], pair[1])).or_insert(0);
                *occurrence += 1;
                ((pair[0], pair[1]), *occurrence)
            })
            .collect()
    }
    let words = |member: &Member, place: usize| vec![member.0 .0, member.0 .1, place as u32];
    let (list_a, list_b) = (listed(a), listed(b));
    let place_in_a: BTreeMap<Member, usize> = list_a
        .iter()
        .enumerate()
        .map(|(place, member)| (*member, place))
        .collect();
    let place_in_b: BTreeMap<Member, usize> = list_b
        .iter()
        .enumerate()
        .map(|(place, member)| (*member, place))
        .collect();

    let mut out = Vec::new();
    for (place, member) in list_a.iter().enumerate() {
        if !place_in_b.contains_key(member) {
            out.push(("only_a", Some(words(member, place)), None));
        }
    }
    for (place, member) in list_b.iter().enumerate() {
        if !place_in_a.contains_key(member) {
            out.push(("only_b", None, Some(words(member, place))));
        }
    }
    // The members both hold, in B's order, each with its place in A.
    let shared: Vec<(usize, usize)> = list_b
        .iter()
        .enumerate()
        .filter_map(|(place_b, member)| place_in_a.get(member).map(|&place_a| (place_a, place_b)))
        .collect();
    let places_in_a: Vec<usize> = shared.iter().map(|&(place_a, _)| place_a).collect();
    for (&(place_a, place_b), kept) in shared.iter().zip(longest_rising(&places_in_a)) {
        if !kept {
            let member = &list_a[place_a];
            out.push((
                "order",
                Some(words(member, place_a)),
                Some(words(member, place_b)),
            ));
        }
    }
    out
}

/// Which of `values` belong to one longest strictly rising subsequence.
fn longest_rising(values: &[usize]) -> Vec<bool> {
    // `tails[n]` is the index of the smallest value that ends a rising run of
    // `n + 1` values; `before` links each value to the one before it in its run.
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; values.len()];
    for (index, &value) in values.iter().enumerate() {
        let length = tails.partition_point(|&tail| values[tail] < value);
        before[index] = length.checked_sub(1).map(|shorter| tails[shorter]);
        if length == tails.len() {
            tails.push(index);
        } else {
            tails[length] = index;
        }
    }
    let mut kept = vec![false; values.len()];
    let mut at = tails.last().copied();
    while let Some(index) = at {
        kept[index] = true;
        at = before[index];
    }
    kept
}

/// Each attribute under the name it is compared by: its own, with `#n` on
/// the n-th occurrence from the second on.
fn keyed(items: &[ExplicitItem]) -> Vec<(String, &ExplicitItem)> {
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    items
        .iter()
        .map(|item| {
            let occurrence = seen.entry(item.hash).or_insert(0);
            *occurrence += 1;
            let name = name_of(item.hash);
            (
                if *occurrence == 1 {
                    name
                } else {
                    format!("{name}#{occurrence}")
                },
                item,
            )
        })
        .collect()
}

// --- tables ----------------------------------------------------------------

/// The leaf entries of one table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Table {
    pub(crate) key_dwords: u32,
    pub(crate) value_dwords: u32,
    pub(crate) entries: Vec<(Vec<u32>, Vec<u32>)>,
}

/// One decoded B+tree page of any table.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TablePage {
    name_hash: u32,
    level: u32,
    key_dwords: u32,
    value_dwords: u32,
    /// Leaf entries as key and value words, the sentinel left out.
    entries: Vec<(Vec<u32>, Vec<u32>)>,
    /// Child page numbers of an internal page, in slot order.
    children: Vec<u32>,
}

/// Decode a page of whatever table it belongs to: the header says how wide
/// its keys and values are, or that each key carries its own length.
fn decode_table_page(data: &[u8]) -> Result<TablePage, String> {
    let words = words_of(data);
    if words.len() < TABLE_HEADER_DWORDS {
        return Err(format!(
            "{} words is shorter than a table page header",
            words.len()
        ));
    }
    let [page_type, name_hash, level, key_dwords, value_dwords, _, free_dwords] =
        <[u32; TABLE_HEADER_DWORDS]>::try_from(&words[..TABLE_HEADER_DWORDS]).expect("seven words");
    if page_type != TABLE_PAGE_TYPE {
        return Err(format!(
            "page type {page_type}, not a table page ({TABLE_PAGE_TYPE})"
        ));
    }
    let usable = words.len() - TABLE_HEADER_DWORDS;
    if free_dwords as usize > usable {
        return Err(format!(
            "free_dwords is {free_dwords} with {usable} words behind the header"
        ));
    }
    let end = TABLE_HEADER_DWORDS + usable - free_dwords as usize;
    let leaf = level == 0;
    let payload = if leaf {
        value_dwords as usize
    } else {
        CHILD_DWORDS
    };
    if value_dwords > MAX_FIXED_DWORDS {
        return Err(format!("a value of {value_dwords} words"));
    }

    let mut page = TablePage {
        name_hash,
        level,
        key_dwords,
        value_dwords,
        entries: Vec::new(),
        children: Vec::new(),
    };
    let slot = |page: &mut TablePage, key: &[u32], sentinel: bool, rest: &[u32]| {
        if leaf {
            if !sentinel {
                page.entries.push((key.to_vec(), rest.to_vec()));
            }
        } else {
            page.children.push(rest[0]);
        }
    };

    if key_dwords == VARIABLE_KEY_DWORDS {
        let mut at = TABLE_HEADER_DWORDS;
        while at < end {
            let key_len = words[at] as usize;
            if key_len == 0 || at + 1 + key_len + payload > end {
                return Err(format!(
                    "the entry at word {at} states a {key_len}-word key and overruns the page"
                ));
            }
            let key = &words[at + 1..at + 1 + key_len];
            let rest = &words[at + 1 + key_len..at + 1 + key_len + payload];
            slot(&mut page, key, key[0] == SENTINEL_WORD, rest);
            at += 1 + key_len + payload;
        }
    } else {
        if key_dwords == 0 || key_dwords > MAX_FIXED_DWORDS {
            return Err(format!("a key of {key_dwords} words"));
        }
        let stride = key_dwords as usize + payload;
        let used = end - TABLE_HEADER_DWORDS;
        if !used.is_multiple_of(stride) {
            return Err(format!(
                "{used} words in use are not a whole number of {stride}-word entries"
            ));
        }
        for entry in words[TABLE_HEADER_DWORDS..end].chunks_exact(stride) {
            let (key, rest) = entry.split_at(key_dwords as usize);
            slot(
                &mut page,
                key,
                key.iter().all(|&word| word == SENTINEL_WORD),
                rest,
            );
        }
    }
    Ok(page)
}

/// Every leaf entry of the tree rooted at `root`, in tree order, and every
/// page of the tree.
pub(crate) fn walk_table(pages: &mut PageCache, root: PageId) -> Result<(Table, HashSet<PageId>), String> {
    let limit = pages.physical_page_count().max(1) as usize;
    let mut visited = HashSet::new();
    let mut table: Option<Table> = None;
    let mut name_hash = None;
    // Depth first, left to right: a page waits with the level its parent
    // implies.
    let mut waiting: Vec<(PageId, Option<u32>)> = vec![(root, None)];
    while let Some((id, expected_level)) = waiting.pop() {
        if !visited.insert(id) {
            return Err(format!("the tree comes back to {id}"));
        }
        if visited.len() > limit {
            return Err(format!(
                "the walk has visited more pages than the {limit} the file holds"
            ));
        }
        let page = decode_table_page(pages.get(id).map_err(|error| format!("{id}: {error}"))?)
            .map_err(|detail| format!("{id}: {detail}"))?;
        if *name_hash.get_or_insert(page.name_hash) != page.name_hash {
            return Err(format!(
                "{id} belongs to table {}, not to the root's",
                name_of(page.name_hash)
            ));
        }
        if expected_level.is_some_and(|level| level != page.level) {
            return Err(format!(
                "{id} is at level {}, its parent implies {}",
                page.level,
                expected_level.unwrap_or(0)
            ));
        }
        if page.level == 0 {
            let table = table.get_or_insert_with(|| Table {
                key_dwords: page.key_dwords,
                value_dwords: page.value_dwords,
                entries: Vec::new(),
            });
            if (table.key_dwords, table.value_dwords) != (page.key_dwords, page.value_dwords) {
                return Err(format!(
                    "{id} states another key or value width than the leaves before it"
                ));
            }
            table.entries.extend(page.entries);
        } else {
            if page.children.is_empty() {
                return Err(format!("{id} is an internal page with no entries"));
            }
            let below = Some(page.level - 1);
            waiting.extend(
                page.children
                    .iter()
                    .rev()
                    .map(|&child| (PageId::new(id.ext, child), below)),
            );
        }
    }
    Ok((table.unwrap_or_default(), visited))
}

fn compare_tables(
    left: &mut Opened,
    right: &mut Opened,
    shared_through: u32,
) -> Result<Vec<TableReport>, ContentDiffError> {
    let (tables_a, tables_b) = (left.tables(), right.tables());
    let names: BTreeSet<&String> = tables_a.keys().chain(tables_b.keys()).collect();
    let mut out = Vec::new();
    for name in names {
        let (in_a, in_b) = (tables_a.get(name).copied(), tables_b.get(name).copied());
        let name_hash = in_a.or(in_b).map_or(0, |(hash, _)| hash);
        let mut report = TableReport {
            name: name.clone(),
            name_hash,
            entries_a: None,
            entries_b: None,
            untouched: false,
            differences: Vec::new(),
        };
        if let (Some((_, root_a)), Some((_, root_b))) = (in_a, in_b) {
            if root_a == root_b && root_a.page <= shared_through {
                report.untouched = true;
                out.push(report);
                continue;
            }
        }
        let table_a = in_a.map(|(_, root)| left.table(name, root)).transpose()?;
        let table_b = in_b.map(|(_, root)| right.table(name, root)).transpose()?;
        report.entries_a = table_a.as_ref().map(|table| table.entries.len());
        report.entries_b = table_b.as_ref().map(|table| table.entries.len());
        report.differences = match (&table_a, &table_b) {
            (Some(a), Some(b)) => compare_entries(a, b),
            (Some(_), None) => vec![whole_table(TableDifferenceKind::TableOnlyA)],
            (None, Some(_)) => vec![whole_table(TableDifferenceKind::TableOnlyB)],
            (None, None) => Vec::new(),
        };
        if name_hash == DATA_PAGE_MAIN && report.name == name_of(DATA_PAGE_MAIN) {
            for difference in &mut report.differences {
                if let [word0, word1] = difference.key[..] {
                    let refno = RefNo::new(word0, word1);
                    difference.element_noun = left.noun_of(refno).or_else(|| right.noun_of(refno));
                }
            }
        }
        out.push(report);
    }
    Ok(out)
}

impl Opened {
    fn table(&mut self, name: &str, root: PageId) -> Result<Table, ContentDiffError> {
        walk_table(self.view.pages_mut(), root)
            .map(|(table, _)| table)
            .map_err(|detail| ContentDiffError::Table {
                path: self.path.clone(),
                session: self.session,
                table: name.to_string(),
                detail,
            })
    }

    /// The noun of `refno` as the compared session holds it. `None` when the
    /// session does not index the element, or its record cannot be read: the
    /// noun only says what a difference is about.
    fn noun_of(&mut self, refno: RefNo) -> Option<u32> {
        let found = IndexCursor::new(&mut self.view).seek(refno).ok()?.found?;
        let header = read_record_header(
            self.view.pages_mut(),
            found.loc.page,
            found.loc.offset_words,
        )
        .ok()?;
        Some(header.noun_hash)
    }
}

fn whole_table(kind: TableDifferenceKind) -> TableDifference {
    TableDifference {
        kind,
        key: Vec::new(),
        a: None,
        b: None,
        element_noun: None,
    }
}

/// The two tables as sets. A key may stand more than once (a reference array
/// naming one element twice files one key for each), so a key's values are
/// compared as a multiset; one value on each side that differ is a
/// [`TableDifferenceKind::Value`] difference, anything else is entries only
/// one side holds.
pub(crate) fn compare_entries(a: &Table, b: &Table) -> Vec<TableDifference> {
    if (a.key_dwords, a.value_dwords) != (b.key_dwords, b.value_dwords)
        && !a.entries.is_empty()
        && !b.entries.is_empty()
    {
        return vec![TableDifference {
            kind: TableDifferenceKind::Shape,
            key: Vec::new(),
            a: Some(vec![a.key_dwords, a.value_dwords]),
            b: Some(vec![b.key_dwords, b.value_dwords]),
            element_noun: None,
        }];
    }
    fn grouped(table: &Table) -> BTreeMap<&[u32], Vec<&[u32]>> {
        let mut by_key: BTreeMap<&[u32], Vec<&[u32]>> = BTreeMap::new();
        for (key, value) in &table.entries {
            by_key
                .entry(key.as_slice())
                .or_default()
                .push(value.as_slice());
        }
        for values in by_key.values_mut() {
            values.sort_unstable();
        }
        by_key
    }
    let (by_a, by_b) = (grouped(a), grouped(b));
    let keys: BTreeSet<&[u32]> = by_a.keys().chain(by_b.keys()).copied().collect();
    let mut out = Vec::new();
    for key in keys {
        let none = Vec::new();
        let (values_a, values_b) = (
            by_a.get(key).unwrap_or(&none),
            by_b.get(key).unwrap_or(&none),
        );
        if values_a == values_b {
            continue;
        }
        if let ([x], [y]) = (values_a.as_slice(), values_b.as_slice()) {
            out.push(TableDifference {
                kind: TableDifferenceKind::Value,
                key: key.to_vec(),
                a: Some(x.to_vec()),
                b: Some(y.to_vec()),
                element_noun: None,
            });
            continue;
        }
        let mut unmatched_b: Vec<&[u32]> = values_b.clone();
        for value in values_a {
            match unmatched_b.iter().position(|other| other == value) {
                Some(found) => {
                    unmatched_b.remove(found);
                }
                None => out.push(TableDifference {
                    kind: TableDifferenceKind::OnlyA,
                    key: key.to_vec(),
                    a: Some(value.to_vec()),
                    b: None,
                    element_noun: None,
                }),
            }
        }
        out.extend(unmatched_b.into_iter().map(|value| TableDifference {
            kind: TableDifferenceKind::OnlyB,
            key: key.to_vec(),
            a: None,
            b: Some(value.to_vec()),
            element_noun: None,
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: RefNo = RefNo::new(24384, 26731);

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_be_bytes()).collect()
    }

    /// One tail block of `OWNER`: kind 2 is a member block, 1 an explicit one.
    fn block(kind: u16, payload: &[u32]) -> Vec<u32> {
        let words = 5 + payload.len() as u32;
        let mut out = vec![
            u32::from(kind) << 16 | words,
            OWNER.word0,
            OWNER.word1,
            0,
            0,
        ];
        out.extend_from_slice(payload);
        out
    }

    /// A record of `OWNER`: thirteen implicit words, two members, and the
    /// attributes 7001 (one data word) and 7002 (two), each stream with one
    /// spare word behind it.
    fn record() -> Vec<u32> {
        let mut words = vec![
            13,
            OWNER.word0,
            OWNER.word1,
            724_361,
            24384,
            47,
            900,
            0x2001,
            901,
            0x2001,
            3,
            111,
            222,
        ];
        words.extend(block(2, &[24384, 1, 24384, 2, 0, 0]));
        words.extend(block(
            1,
            &[7001, 0x0C00_0001, 5, 7002, 0x1C00_0002, 1, 9, 0, 0],
        ));
        words
    }

    fn keys(differences: &[RecordDifference]) -> Vec<&str> {
        differences
            .iter()
            .map(|difference| difference.key.as_str())
            .collect()
    }

    #[test]
    fn a_record_is_taken_apart_into_what_it_holds() {
        let logical = Logical::read(OWNER, &bytes(&record())).expect("a well-formed record");
        assert_eq!(logical.implicit, [111, 222]);
        assert_eq!(logical.members, [24384, 1, 24384, 2]);
        assert_eq!(logical.members_slack, [0, 0]);
        assert_eq!(
            logical.explicit,
            [
                ExplicitItem {
                    hash: 7001,
                    words: vec![0x0C00, 5]
                },
                ExplicitItem {
                    hash: 7002,
                    words: vec![0x1C00, 1, 9]
                },
            ]
        );
        assert_eq!(logical.explicit_slack, [0, 0]);
    }

    #[test]
    fn a_record_compared_with_itself_differs_nowhere() {
        let raw = bytes(&record());
        assert!(compare_records(OWNER, &raw, &raw).is_empty());
    }

    /// Where the blocks are, and how a list is cut into blocks, is placement.
    #[test]
    fn addresses_and_block_cuts_are_not_content() {
        let mut moved = record();
        moved[6] = 4321;
        moved[8] = 4322;
        assert!(compare_records(OWNER, &bytes(&record()), &bytes(&moved)).is_empty());

        // The same member list in two blocks instead of one.
        let mut cut: Vec<u32> = record()[..13].to_vec();
        cut.extend(block(2, &[24384, 1, 24384]));
        cut.extend(block(2, &[2, 0, 0]));
        cut.extend(block(
            1,
            &[7001, 0x0C00_0001, 5, 7002, 0x1C00_0002, 1, 9, 0, 0],
        ));
        assert!(compare_records(OWNER, &bytes(&record()), &bytes(&cut)).is_empty());
    }

    #[test]
    fn one_changed_word_is_one_difference_named_by_its_part() {
        let base = record();
        let cases: [(usize, String); 4] = [
            (3, "header:3".into()),
            (10, "header:10".into()),
            (12, "implicit:12".into()),
            (13 + 11 + 5 + 2, format!("explicit:{}", name_of(7001))),
        ];
        for (word, key) in cases {
            let mut changed = base.clone();
            changed[word] ^= 1;
            let differences = compare_records(OWNER, &bytes(&base), &bytes(&changed));
            assert_eq!(keys(&differences), [key.as_str()], "word {word}");
        }
    }

    /// A member list of the given second RefNo words, all in extent 24384.
    fn members(word1s: &[u32]) -> Vec<u32> {
        word1s.iter().flat_map(|&word1| [24384, word1]).collect()
    }

    #[test]
    fn a_member_moved_is_one_difference_however_many_it_passed() {
        // What `NEW` at the owner does in E3D and an append does not: the new
        // member at the head of the list on one side, at its end on the other.
        let differences = compare_members(&members(&[9, 1, 2, 3, 4]), &members(&[1, 2, 3, 4, 9]));
        assert_eq!(
            differences,
            [("order", Some(vec![24384, 9, 0]), Some(vec![24384, 9, 4]))]
        );

        // Two members swapped: one of them stays, the other is out of order.
        let differences = compare_members(&members(&[1, 2, 3]), &members(&[1, 3, 2]));
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].0, "order");

        assert!(compare_members(&members(&[1, 2, 3]), &members(&[1, 2, 3])).is_empty());
    }

    #[test]
    fn a_member_only_one_list_holds_is_said_with_its_place() {
        let differences = compare_members(&members(&[1, 2, 3]), &members(&[1, 3]));
        assert_eq!(differences, [("only_a", Some(vec![24384, 2, 1]), None)]);

        // One member changed for another is one of each, and the rest are in order.
        let differences = compare_members(&members(&[1, 2, 3]), &members(&[1, 7, 3]));
        assert_eq!(
            differences,
            [
                ("only_a", Some(vec![24384, 2, 1]), None),
                ("only_b", None, Some(vec![24384, 7, 1]))
            ]
        );

        // A member listed twice on one side is one more than the other holds.
        let differences = compare_members(&members(&[1, 2, 2]), &members(&[1, 2]));
        assert_eq!(differences, [("only_a", Some(vec![24384, 2, 2]), None)]);
    }

    #[test]
    fn the_longest_rising_run_keeps_what_is_in_order() {
        assert_eq!(longest_rising(&[1, 2, 3, 0]), [true, true, true, false]);
        assert_eq!(longest_rising(&[3, 0, 1, 2]), [false, true, true, true]);
        assert_eq!(longest_rising(&[]), [false; 0]);
        assert_eq!(longest_rising(&[5]).iter().filter(|&&kept| kept).count(), 1);
        assert_eq!(
            longest_rising(&[2, 1, 0])
                .iter()
                .filter(|&&kept| kept)
                .count(),
            1
        );
    }

    #[test]
    fn a_changed_member_word_is_a_member_each_side_holds_alone() {
        let base = record();
        let mut changed = base.clone();
        changed[13 + 5 + 3] ^= 1;
        let differences = compare_records(OWNER, &bytes(&base), &bytes(&changed));
        assert_eq!(keys(&differences), ["members:only_a", "members:only_b"]);
    }

    #[test]
    fn an_address_slot_counts_only_as_there_or_not() {
        let mut without = record();
        without[6] = 0;
        without[7] = 0;
        let differences = compare_records(OWNER, &bytes(&record()), &bytes(&without));
        assert_eq!(keys(&differences), ["header:6"]);
        assert_eq!(
            (differences[0].a.as_deref(), differences[0].b.as_deref()),
            (Some(&[1][..]), Some(&[0][..]))
        );
    }

    #[test]
    fn attributes_are_compared_by_name_and_their_order_apart() {
        let mut swapped: Vec<u32> = record()[..13 + 11].to_vec();
        swapped.extend(block(
            1,
            &[7002, 0x1C00_0002, 1, 9, 7001, 0x0C00_0001, 5, 0, 0],
        ));
        let differences = compare_records(OWNER, &bytes(&record()), &bytes(&swapped));
        assert_eq!(keys(&differences), ["explicit:order"]);

        let mut missing: Vec<u32> = record()[..13 + 11].to_vec();
        missing.extend(block(1, &[7001, 0x0C00_0001, 5, 0, 0]));
        let differences = compare_records(OWNER, &bytes(&record()), &bytes(&missing));
        assert_eq!(
            keys(&differences),
            [format!("explicit:{}", name_of(7002)).as_str()]
        );
        assert_eq!(differences[0].b, None, "side B has no such attribute");
    }

    #[test]
    fn spare_words_behind_a_stream_are_slack() {
        let mut roomy: Vec<u32> = record()[..13 + 11].to_vec();
        roomy.extend(block(
            1,
            &[7001, 0x0C00_0001, 5, 7002, 0x1C00_0002, 1, 9, 0, 0, 0, 0],
        ));
        let differences = compare_records(OWNER, &bytes(&record()), &bytes(&roomy));
        assert_eq!(keys(&differences), ["explicit:slack"]);
    }

    #[test]
    fn a_record_that_does_not_parse_is_said_to_be_unreadable() {
        let mut cut_short = bytes(&record());
        cut_short.truncate(cut_short.len() - 8);
        let differences = compare_records(OWNER, &bytes(&record()), &cut_short);
        assert_eq!(keys(&differences), ["unreadable"]);
        assert!(differences[0]
            .detail
            .as_deref()
            .is_some_and(|detail| detail.starts_with("b: ")));
    }

    fn table_page(header: [u32; 7], body: &[u32]) -> Vec<u8> {
        let mut words = header.to_vec();
        words.extend_from_slice(body);
        words.resize(64, 0);
        words[6] = (64 - 7 - body.len()) as u32;
        bytes(&words)
    }

    #[test]
    fn a_fixed_width_leaf_is_its_keys_and_values() {
        let page = decode_table_page(&table_page(
            [5, 99, 0, 2, 2, 0, 0],
            &[1, 2, 10, 20, 3, 4, 30, 40],
        ))
        .unwrap();
        assert_eq!(
            page.entries,
            [(vec![1, 2], vec![10, 20]), (vec![3, 4], vec![30, 40])]
        );
        assert!(page.children.is_empty());
    }

    #[test]
    fn an_internal_page_is_its_children_whatever_the_leaf_value_width() {
        let s = SENTINEL_WORD;
        let page = decode_table_page(&table_page(
            [5, 99, 1, 4, 7, 0, 0],
            &[s, s, s, s, 500, 1, 9, 9, 9, 9, 501, 1],
        ))
        .unwrap();
        assert_eq!(page.children, [500, 501]);
        assert!(page.entries.is_empty());
    }

    #[test]
    fn a_variable_key_leaf_carries_each_key_length() {
        let v = VARIABLE_KEY_DWORDS;
        let page = decode_table_page(&table_page(
            [5, 99, 0, v, 2, 0, 0],
            &[1, 0x2F41_0000, 7, 8, 2, 0x2F42_4344, 0x4500_0000, 9, 10],
        ))
        .unwrap();
        assert_eq!(
            page.entries,
            [
                (vec![0x2F41_0000], vec![7, 8]),
                (vec![0x2F42_4344, 0x4500_0000], vec![9, 10])
            ]
        );
    }

    #[test]
    fn a_page_that_is_not_a_table_page_is_refused() {
        assert!(
            decode_table_page(&table_page([7, 99, 0, 2, 2, 0, 0], &[])).is_err(),
            "an element page"
        );
        assert!(
            decode_table_page(&table_page([5, 99, 0, 2, 2, 0, 0], &[1, 2, 3])).is_err(),
            "a partial entry"
        );
        assert!(
            decode_table_page(&bytes(&[5, 99, 0])).is_err(),
            "a short page"
        );
    }

    fn table(entries: &[(&[u32], &[u32])]) -> Table {
        Table {
            key_dwords: 2,
            value_dwords: 1,
            entries: entries
                .iter()
                .map(|(key, value)| (key.to_vec(), value.to_vec()))
                .collect(),
        }
    }

    #[test]
    fn tables_are_compared_as_sets_of_keys_and_values() {
        let a = table(&[(&[1, 1], &[10]), (&[2, 2], &[20]), (&[3, 3], &[30])]);
        let b = table(&[(&[3, 3], &[31]), (&[1, 1], &[10]), (&[4, 4], &[40])]);
        let differences = compare_entries(&a, &b);
        let seen: Vec<(&str, &[u32])> = differences
            .iter()
            .map(|difference| (difference.kind.name(), difference.key.as_slice()))
            .collect();
        assert_eq!(
            seen,
            [
                ("only_a", &[2, 2][..]),
                ("value", &[3, 3][..]),
                ("only_b", &[4, 4][..])
            ]
        );
        assert_eq!(differences[1].value_keys("SPAMAP"), ["SPAMAP:value:0"]);
        assert!(
            differences[0].value_keys("SPAMAP").is_empty(),
            "a missing key has no key to accept it by"
        );
        assert!(compare_entries(&a, &a).is_empty());
    }

    #[test]
    fn a_key_filed_twice_is_compared_as_two() {
        let twice = table(&[(&[1, 1], &[]), (&[1, 1], &[])]);
        let once = table(&[(&[1, 1], &[])]);
        let differences = compare_entries(&twice, &once);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].kind, TableDifferenceKind::OnlyA);
        assert!(compare_entries(&twice, &twice).is_empty());
    }

    // --- writer claims in the base ----------------------------------------

    const RUNUM: u32 = 13;
    /// The base: session page 100, last page 104; the claim tree is the root
    /// 101 over the leaves 102 (an older session's) and 104 (the base's own).
    const SESSION_PAGE: u32 = 100;
    const BASE_LAST: u32 = 104;

    fn claim_page(level: u32, slots: &[[u32; 4]]) -> Vec<u32> {
        let mut words = vec![5, DATA_PAGE_MAIN, level, 2, 2, 0, 0];
        words.extend(slots.iter().flatten());
        words[6] = (512 - words.len()) as u32;
        words.resize(512, 0);
        words
    }

    fn session_page(last: u32) -> Vec<u32> {
        let mut words = vec![0; 512];
        words[0] = 3;
        words[3] = 1214;
        words[LAST_PAGE_WORD] = last;
        words
    }

    /// Both copies of the base as they start: `(side A, side B)`.
    fn base_pages() -> (BTreeMap<u32, Vec<u32>>, BTreeMap<u32, Vec<u32>>) {
        let s = SENTINEL_WORD;
        let pages = BTreeMap::from([
            (SESSION_PAGE, session_page(BASE_LAST)),
            (101, claim_page(1, &[[s, s, 102, 1], [24384, 700, 104, 1]])),
            (
                102,
                claim_page(0, &[[24384, 46, 0, 19], [24384, 47, 0, 19]]),
            ),
            (
                104,
                claim_page(0, &[[24384, 700, 0, 1214], [24384, 776, 0, 1214]]),
            ),
        ]);
        (pages.clone(), pages)
    }

    fn rule() -> WriterClaimRule {
        WriterClaimRule {
            runum: RUNUM,
            session_page: SESSION_PAGE,
            last_page: BASE_LAST,
            claim_tree: HashSet::from([101, 102, 104]),
        }
    }

    /// The pages that differ, each as a writer claim (its kind) or not.
    fn classified(
        a: &BTreeMap<u32, Vec<u32>>,
        b: &BTreeMap<u32, Vec<u32>>,
    ) -> (Vec<(u32, WriterClaimKind)>, Vec<u32>) {
        let differing: Vec<u32> = b
            .keys()
            .copied()
            .filter(|page| a.get(page) != b.get(page))
            .collect();
        let (claims, unexplained) = classify_base(
            &differing,
            Some(&rule()),
            &mut |page| a.get(&page).cloned(),
            &mut |page| b.get(&page).cloned(),
        );
        (
            claims
                .iter()
                .map(|claim| (claim.page, claim.kind))
                .collect(),
            unexplained,
        )
    }

    /// Word of slot `slot` on a claim page.
    fn slot(slot: usize, word: usize) -> usize {
        TABLE_HEADER_DWORDS + slot * CLAIM_SLOT_DWORDS + word
    }

    /// desc, delete-leaf, new-box: E3D claims an EQUI whose entry is on the
    /// base session's own leaf, in place.
    #[test]
    fn an_owner_claimed_in_place_under_runum_is_a_writer_claim() {
        let (mut a, b) = base_pages();
        a.get_mut(&104).unwrap()[slot(1, CLAIM_OWNER)] = RUNUM;
        assert_eq!(
            classified(&a, &b),
            (vec![(104, WriterClaimKind::Owner)], vec![])
        );
    }

    #[test]
    fn an_owner_set_to_another_number_is_not() {
        let (mut a, b) = base_pages();
        a.get_mut(&104).unwrap()[slot(1, CLAIM_OWNER)] = RUNUM + 1;
        assert_eq!(classified(&a, &b), (vec![], vec![104]));
    }

    #[test]
    fn a_claim_that_changes_more_than_the_owner_is_not() {
        let (mut a, b) = base_pages();
        let leaf = a.get_mut(&104).unwrap();
        leaf[slot(1, CLAIM_OWNER)] = RUNUM;
        leaf[slot(1, 3)] = 1215;
        assert_eq!(classified(&a, &b), (vec![], vec![104]));
    }

    #[test]
    fn a_page_outside_the_base_claim_tree_is_not() {
        let (mut a, mut b) = base_pages();
        let stray = claim_page(0, &[[24384, 900, 0, 5]]);
        b.insert(103, stray.clone());
        let mut claimed = stray;
        claimed[slot(0, CLAIM_OWNER)] = RUNUM;
        a.insert(103, claimed);
        assert_eq!(classified(&a, &b), (vec![], vec![103]));
    }

    /// e3d-io never writes in place: the same claim on side B is a failure.
    #[test]
    fn the_same_claim_on_side_b_is_not() {
        let (a, mut b) = base_pages();
        b.get_mut(&104).unwrap()[slot(1, CLAIM_OWNER)] = RUNUM;
        assert_eq!(classified(&a, &b), (vec![], vec![104]));
    }

    /// rename: E3D claims a ZONE whose entry is on an older leaf by copying
    /// the leaf behind the base's last page, relinking the root to the copy
    /// and counting the copy into the base session.
    fn claimed_by_copy() -> (BTreeMap<u32, Vec<u32>>, BTreeMap<u32, Vec<u32>>) {
        let (mut a, b) = base_pages();
        let mut copy = a[&102].clone();
        copy[slot(1, CLAIM_OWNER)] = RUNUM;
        a.insert(BASE_LAST + 1, copy);
        a.get_mut(&101).unwrap()[slot(0, CLAIM_CHILD)] = BASE_LAST + 1;
        a.get_mut(&SESSION_PAGE).unwrap()[LAST_PAGE_WORD] = BASE_LAST + 1;
        (a, b)
    }

    #[test]
    fn a_leaf_claimed_by_copy_is_a_link_and_a_raised_last_page() {
        let (a, b) = claimed_by_copy();
        assert_eq!(
            classified(&a, &b),
            (
                vec![
                    (SESSION_PAGE, WriterClaimKind::LastPage),
                    (101, WriterClaimKind::Link)
                ],
                vec![]
            )
        );
    }

    #[test]
    fn a_copy_that_changes_more_than_the_owner_is_not_a_claim() {
        let (mut a, b) = claimed_by_copy();
        a.get_mut(&(BASE_LAST + 1)).unwrap()[slot(0, 3)] = 1215;
        assert_eq!(classified(&a, &b), (vec![], vec![SESSION_PAGE, 101]));
    }

    #[test]
    fn a_raised_last_page_with_no_copy_linked_is_not() {
        let (mut a, b) = base_pages();
        a.get_mut(&SESSION_PAGE).unwrap()[LAST_PAGE_WORD] = BASE_LAST + 1;
        assert_eq!(classified(&a, &b), (vec![], vec![SESSION_PAGE]));
    }

    #[test]
    fn a_copy_linked_but_not_counted_into_the_base_is_not() {
        let (mut a, b) = claimed_by_copy();
        a.insert(SESSION_PAGE, session_page(BASE_LAST));
        assert_eq!(classified(&a, &b), (vec![], vec![101]));
    }

    #[test]
    fn a_session_page_with_another_word_changed_is_not() {
        let (mut a, b) = claimed_by_copy();
        a.get_mut(&SESSION_PAGE).unwrap()[at::INDEX_ROOT_PGNO / 4] ^= 1;
        assert_eq!(classified(&a, &b), (vec![], vec![SESSION_PAGE, 101]));
    }

    #[test]
    fn without_a_writer_number_nothing_is_a_claim() {
        let (mut a, b) = base_pages();
        a.get_mut(&104).unwrap()[slot(1, CLAIM_OWNER)] = RUNUM;
        let (claims, unexplained) = classify_base(
            &[104],
            None,
            &mut |page| a.get(&page).cloned(),
            &mut |page| b.get(&page).cloned(),
        );
        assert_eq!((claims, unexplained), (vec![], vec![104]));
    }

    #[test]
    fn only_a_raised_last_page_lets_two_session_pages_share_a_base() {
        let base = session_page(BASE_LAST);
        assert!(last_page_raised(&session_page(BASE_LAST + 1), &base));
        assert!(
            !last_page_raised(&session_page(BASE_LAST - 1), &base),
            "lowered"
        );
        assert!(
            !last_page_raised(&base, &session_page(BASE_LAST + 1)),
            "raised on side B"
        );
        let mut more = session_page(BASE_LAST + 1);
        more[at::CLAIM_PGNO / 4] = 7;
        assert!(!last_page_raised(&more, &base), "another word too");
    }

    // --- table roots ---------------------------------------------------------

    fn report(name: &str, differences: Vec<TableDifference>) -> TableReport {
        TableReport {
            name: name.into(),
            name_hash: e3d_attlib::db1_hash(name),
            entries_a: Some(1),
            entries_b: Some(1),
            untouched: false,
            differences,
        }
    }

    fn directory(roots: &[(&str, u32)]) -> Vec<TableRoot> {
        roots
            .iter()
            .map(|&(name, page)| TableRoot {
                name_hash: e3d_attlib::db1_hash(name),
                root: PageId::new(1, page),
            })
            .collect()
    }

    const INDEX_WORD: usize = 7;
    const SPAMAP_WORD: usize = 207;

    fn rooted(
        a: &[(&str, u32)],
        b: &[(&str, u32)],
        tables: &[TableReport],
        index: (u32, u32),
        elements_alike: bool,
    ) -> Vec<(usize, String)> {
        let (directory_a, directory_b) = (directory(a), directory(b));
        equal_table_roots(
            (PageId::new(1, index.0), &directory_a),
            (PageId::new(1, index.1), &directory_b),
            tables,
            elements_alike,
        )
        .into_iter()
        .map(|root| (root.word, root.table))
        .collect()
    }

    const THREE: [(&str, u32); 3] = [("NAME", 50), ("TYPEX", 51), ("SPAMAP", 52)];

    /// delete-leaf, new-box: the two writers rooted SPAMAP at other pages and
    /// the two SPAMAPs hold the same.
    #[test]
    fn a_root_word_of_a_table_held_alike_is_a_table_root() {
        let moved = [("NAME", 50), ("TYPEX", 51), ("SPAMAP", 60)];
        let tables = [report("SPAMAP", vec![])];
        assert_eq!(
            rooted(&THREE, &moved, &tables, (9, 9), true),
            [(SPAMAP_WORD, "SPAMAP".to_string())]
        );
    }

    #[test]
    fn a_root_word_of_a_table_that_differs_is_not() {
        let moved = [("NAME", 50), ("TYPEX", 51), ("SPAMAP", 60)];
        let differing = TableDifference {
            kind: TableDifferenceKind::OnlyA,
            key: vec![1, 2],
            a: Some(vec![3]),
            b: None,
            element_noun: None,
        };
        let tables = [report("SPAMAP", vec![differing])];
        assert!(rooted(&THREE, &moved, &tables, (9, 9), true).is_empty());
    }

    #[test]
    fn a_root_word_of_a_table_not_walked_on_both_sides_is_not() {
        let moved = [("NAME", 50), ("TYPEX", 51), ("SPAMAP", 60)];
        let mut one_sided = report("SPAMAP", vec![]);
        one_sided.entries_b = None;
        assert!(rooted(&THREE, &moved, &[one_sided], (9, 9), true).is_empty());
        assert!(
            rooted(&THREE, &moved, &[], (9, 9), true).is_empty(),
            "no report at all"
        );
    }

    /// The word of an entry follows from its place: a directory in another
    /// order puts another table's root in that word.
    #[test]
    fn a_directory_in_another_order_roots_nothing_alike() {
        let reordered = [("NAME", 50), ("SPAMAP", 60), ("TYPEX", 51)];
        let tables = [report("SPAMAP", vec![]), report("TYPEX", vec![])];
        assert!(rooted(&THREE, &reordered, &tables, (9, 9), true).is_empty());
    }

    /// rename: the index root moved and the two sessions changed the same
    /// elements the same way.
    #[test]
    fn the_index_root_is_a_table_root_only_when_the_elements_are_alike() {
        assert_eq!(
            rooted(&THREE, &THREE, &[], (9, 10), true),
            [(INDEX_WORD, "INDEX".to_string())]
        );
        assert!(rooted(&THREE, &THREE, &[], (9, 10), false).is_empty());
    }
}
