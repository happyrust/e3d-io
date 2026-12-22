//! Writing to a dabacon file: append a session, commit it through page 0.
//!
//! The shape is `core.dll`'s (`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md`,
//! A4–A7): committed data pages are never modified (page 1 aside, below), new
//! pages take the page numbers after the last one the newest session wrote and
//! are appended in order, and the only word that turns them into "the
//! database" is page 0's `LSPGNO` (+0x28/+0x2C), written last. A crash anywhere
//! before that write leaves a file every reader still sees as the previous
//! session.
//!
//! Physical page 1, `core.dll`'s bucket table, is the other committed page
//! this crate rewrites. E3D reads it in place, so a
//! [`Transaction`] whose batch needs a counter raised writes it there
//! (`bucket.rs`, `docs/adr/0003-page-1-in-place-bucket-write.md`) — at the
//! commit, synced on its own just before page 0. A crash between the two
//! leaves the previous session readable and only skips the numbers between.
//!
//! Stage 1 (`docs/plans/2026-09-20-dabacon-write-plan.md` §2) is the smallest
//! closed loop over that shape: a session that changes nothing — same index
//! root, same claim root, same table directory — with its own number, chain
//! link, clocks, user, comment and `BASESN`. [`stage_empty_session`] writes
//! the new page and returns a [`StagedSession`] whose [`StagedSession::commit`]
//! writes page 0; the two steps are separate so that a test can stop between
//! them and read the file as a crash would have left it. Stages 2 and 3 —
//! element writes ([`stage_element_session`]) and merges — use the same
//! two-phase [`StagedSession`].
//!
//! [`Transaction`] wraps all of this for a caller who would rather not mint
//! refnos, thread `NamedEdit`s and edit owner member lists by hand: it opens
//! on the newest session, `insert` / `update` / `rename` / `delete` build the
//! batch, and `commit` hands it here.
//!
//! Windows coordinates with E3D via the exclusive QXMO sentinel byte at
//! 0x7FFFFFF2FFFFFFFF. Other platforms use a whole-file advisory lock between
//! cooperating writers. The staged session holds the lock through commit or
//! rollback. Both paths also re-read page 0 to check the latest session and extent.

pub mod attr;
pub(crate) mod alloc;
pub mod batch;
pub(crate) mod bucket;
pub(crate) mod cachid;
pub mod create;
pub use alloc::{AllocationBasis, CounterUse, ExtentAllocationBasis};
// The copy-on-write mechanics of the tree tables and the claim plan are the
// write path's internals — a caller drives the three steps (open a transaction
// or session, change values, commit), not the per-leaf edits. They are
// `pub(crate)`; only their error types (reachable from [`WriteError`]) and the
// user-facing `NamedEdit` are re-exported below.
pub(crate) mod btree_cow;
pub(crate) mod claim;
pub(crate) mod claim_cow;
pub mod dictionary;
pub mod group;
pub mod hierarchy;
pub(crate) mod index_cow;
pub(crate) mod keyed_cow;
pub mod load;
pub mod merge;
pub(crate) mod named_cow;
pub mod equipment;
pub mod pages;
pub mod project;
pub mod record;
mod recovery_json;
pub use recovery_json::parse_recovery_json;
pub mod reverse;
pub mod session_page;
pub(crate) mod spamap;
pub mod spec_select;
mod integrity;
mod compact;
pub use compact::WidenError;
mod working;
pub use working::{WorkElement, WorkElementPreview, WorkError, WorkMark, WorkNamePreview, WorkPreview, WorkingSession};
pub mod transaction;
pub mod value;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::SessionError;
use crate::meta::descriptor::at as page0;
use crate::meta::DbDescriptor;
use crate::page::{PageId, PageSize, PageType};
use crate::record::hunk;
use crate::record::template::{NounTemplate, StorageLayout, TemplateProvider};
use crate::record::text::TextFormat;
use crate::refno::RefNo;
use crate::session::SessionPage;

pub use attr::{set_attribute, AttributeWriteError};
// Error types are part of [`WriteError`], so they stay public; the edit and
// key types are the mechanics `plan_side_tables` and `place_record` use
// internally.
pub use crate::spatial::{
    CatalogueMount, CatalogueMountError, SpatialError, SpatialPolicy, SpatialReport, WorldAabb,
};
pub use claim_cow::ClaimCowError;
pub use create::{create_database, database_image, CreateError, CreateRequest, CreatedDatabase};
pub use dictionary::{Dictionary, DictionaryEntry, DictionaryError, DictionaryLoadError};
pub use index_cow::IndexCowError;
use index_cow::{EditKind, LeafEdit};
pub use keyed_cow::KeyedCowError;
use keyed_cow::KeyedEditKind;
#[doc(hidden)]
pub use keyed_cow::{build_table, rewrite_table, KeyedKey, KeyedRewrite, TableEdit, TableEditKind};
pub use merge::{
    stage_merge_session_with, write_merge_session, write_merge_session_with, MergeClash,
    MergeConflict, MergeOptions, OnClash,
};
pub use load::{
    load_stream, ElementStream, LoadError, LoadErrorKind, LoadOptions, Loaded, StreamElement,
    StreamHeader, StreamSpamapEntry, StreamUda, StreamUdaValue,
};
pub use named_cow::{NamedCowError, NamedEdit, NamedEditKind};
pub use pages::PageFile;
pub use record::{
    ClashSite, HunkDraft, MemberMerge, MemberStanding, MergeMode, PlacedRecord, RecordDraft,
    RecordEncodeError, FORMAT_COUNT_MAX,
};
pub use reverse::{
    ensure_typex, reference_array, reference_value, set_reference, set_reference_array, table_keys,
    typex_table_hash,
};
pub use session_page::{build_session_page, NewSession, SessionClock, E3DIO_VERSION_TAG};
pub use batch::{
    apply_batch, apply_batch_into, attribute_source_ops, AppliedBatch, AppliedOp,
    AppliedOpDetail, AttrInput, BatchApplyError, BatchOp, BatchParseError, BatchPosition,
    BatchSpec, ElementRef,
};
pub use group::GpsetMember;
pub use hierarchy::{validate_parent_child, HierarchyError};
pub use project::{
    BranchCreateSpec, BranchEndSpec, BranchMemberSpec, BranchRecovery, EquipmentMovePlan, OneWayPeerNotice,
    PeerCommitRecord, PeerWritePolicy, PendingPeer, ProjectBatchReport, ProjectBranchReport,
    PipeBranchReport, PipeCreateSpec, ProjectContext, ProjectOpenConfig, ProjectPipeReport, ProjectWriteError,
    NozzleEnd, ProjectReconnectReport, ReconnectChange, ReconnectSpec,
    ResolvedConnectionPoint, RollbackFailure,
};
pub use spamap::SpamapFallback;
pub use spec_select::{
    select_head_tube, select_spco, SelectedSpco, SpecAnswer, SpecQuery, SpecSelectError,
};
pub use transaction::{MemberPosition, Transaction, TransactionCommit, TransactionError};
pub use value::{parse_value, ValueParseError};

/// A failure while preparing, publishing or rolling back a session.
/// If writing or syncing page 0 fails, check the file before retrying.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error(transparent)]
    Widen(#[from] WidenError),
    #[error("session {sesno}: page 0 write or sync failed, verify the session before retrying: {source}")]
    CommitUncertain {
        sesno: u32,
        #[source]
        source: Box<WriteError>,
    },
    #[error("staging failed: {append}; restoring the original file also failed: {rollback}")]
    AppendRollback {
        #[source]
        append: Box<WriteError>,
        rollback: Box<WriteError>,
    },
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: page {page_no}: {source}")]
    IoPage {
        path: PathBuf,
        page_no: u32,
        source: std::io::Error,
    },
    #[error("{path}: page 0 states a page size of {words} words: {detail}")]
    PageSize {
        path: PathBuf,
        words: u32,
        detail: String,
    },
    #[error("page {page_no}: buffer is {len} bytes, a page is {want}")]
    PageLength {
        page_no: u32,
        len: usize,
        want: usize,
    },
    #[error("{0}")]
    Descriptor(#[from] crate::error::E3dReaderError),
    #[error("{0}")]
    Session(#[from] SessionError),
    #[error("{page}: previous session page is {len} bytes, need {need} to carry it over")]
    PreviousSessionPageTooShort {
        page: PageId,
        len: usize,
        need: usize,
    },
    #[error("{page}: page type {page_type} is not a session page")]
    NotASessionPage { page: PageId, page_type: u32 },
    #[error("{field}: {source}")]
    Text {
        field: &'static str,
        source: crate::record::text::TextEncodeError,
    },
    #[error("{field}: {text:?} holds a control character; the session page is printed as it is")]
    TextControl { field: &'static str, text: String },
    #[error("{field}: {len} bytes, the field holds at most {max}")]
    TextTooLong {
        field: &'static str,
        len: usize,
        max: usize,
    },
    #[error("{path}: extent {ext} — only single-extent files (extent 1) are written")]
    MultiExtent { path: PathBuf, ext: u32 },
    #[error("{path}: the file is in write mode — another writer holds the write lock; nothing was changed")]
    Locked { path: PathBuf },
    #[error(
        "{path}: page 0 moved while staging — LSPGNO was {expected}, is {found}; \
         refusing to publish or roll back this staging"
    )]
    Moved {
        path: PathBuf,
        expected: u32,
        found: u32,
    },
    #[error("{path}: file holds {physical} pages but the newest session ends at page {end}")]
    FileShorterThanSession {
        path: PathBuf,
        physical: u32,
        end: u32,
    },
    #[error("a name was written but the session has no NAME table (hash {name_hash:#x})")]
    NoNameTable { name_hash: u32 },
    #[error("merge refused by {} conflict(s): {}", .0.len(), MergeConflict::summary(.0))]
    MergeConflicts(Vec<MergeConflict>),
    /// Both the writer and the committed session changed the same attribute,
    /// owner or reference list of an element, and the merge was asked to
    /// refuse rather than break the tie ([`merge::OnClash::Refuse`]). Nothing
    /// was written.
    #[error("merge refused by {} clash(es): {}", .0.len(), MergeClash::summary(.0))]
    MergeClashes(Vec<MergeClash>),
    #[error("{0}")]
    Record(#[from] RecordEncodeError),
    #[error("{0}")]
    IndexCow(#[from] IndexCowError),
    #[error("{0}")]
    NameTable(#[from] NamedCowError),
    #[error("{0}")]
    KeyedTable(#[from] KeyedCowError),
    #[error("{0}")]
    ClaimTable(#[from] ClaimCowError),
    #[error(
        "the session page's table directory holds {count} tables and has room for {room}; \
         a new reverse-reference table cannot be listed"
    )]
    TableDirectoryFull { count: u32, room: u32 },
    /// 类型 18 集合字段的计数有误或数据切不成 `[len][key][payload…]` 记录串，派生不出它的按键索引。
    /// 当成空集会让提交时的差分删掉这个元素已有的集合键，所以整笔拒绝，什么都没写。
    #[error(
        "{refno}: the type-18 set field {hash:#x} does not parse as counted [len][key][payload…] records; \
         its keys cannot be derived, nothing was written"
    )]
    UnparsableSet { refno: RefNo, hash: u32 },
    #[error(
        "a record's header and implicit region are {words} words, more than a {page_words}-word \
         page can hold; the implicit region cannot span pages (only the tail blocks do)"
    )]
    RecordTooLong { words: usize, page_words: usize },
    /// A tail block of `0x3FFF` words or more ends in a zero word. Its count in
    /// the record's format word saturates at `0x3FFF`
    /// ([`record::FORMAT_COUNT_MAX`]), and a block whose count reads `0x3FFF`
    /// is measured by `core.dll` along its chain with the zero words at the end
    /// of the last segment dropped (`sub_5AEA500`), so E3D would read this
    /// block short. A member list never ends in zero (a member's `word0` is its
    /// database number); an explicit stream does when its last field's data
    /// does — store such a value as a hunk, or place it earlier in the stream.
    #[error(
        "{refno}: the {block} block is {words} words, at or past the format word's 0x3FFF, and ends \
         in a zero word that core.dll's chain-length reading would drop"
    )]
    SaturatedBlockEndsInZero {
        refno: RefNo,
        block: &'static str,
        words: usize,
    },
    /// The schema templates a write was given could not be read.
    #[error("{0}")]
    Template(#[from] crate::record::template::TemplateLoadError),
    #[error("{0}")]
    Spatial(#[from] crate::spatial::SpatialError),
}

/// What an element write may consult beyond the file itself.
///
/// With the schema's templates at hand the write keeps the keyed tables the
/// way `core.dll` does ([`reverse`]): a new element's `TYPEX` field (which
/// [`RecordDraft::from_template`] gives it) is filed as its key, and every type-16 reference
/// attribute set, changed, cleared or deleted with its element files or
/// withdraws its edge in the table named after the attribute — creating the
/// table when the directory has none. Without templates the tables are
/// carried over untouched, as before: a new element is then not found by
/// type, and its references have no reverse entry.
#[derive(Default)]
pub struct WriteOptions<'a> {
    /// `desvir.dat`'s templates for a DESIGN database, `catvir.dat`'s for a
    /// CATALOGUE one.
    pub templates: Option<&'a mut TemplateProvider>,
}

impl WriteError {
    fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    fn io_page(path: &Path, page_no: u32, source: std::io::Error) -> Self {
        Self::IoPage {
            path: path.to_path_buf(),
            page_no,
            source,
        }
    }
}

/// What a session to be written says about itself.
#[derive(Debug, Clone)]
pub struct SessionRequest<'a> {
    /// `USER`; ASCII, at most 36 bytes.
    pub user: &'a str,
    /// `DESC`; ASCII, at most 632 bytes.
    pub comment: &'a str,
    /// `DATE` / `UDATE`. `None` takes the current time, with the local clock
    /// offset the previous session page states (0 when it states none).
    pub clock: Option<SessionClock>,
}

/// A staged session: every new page (data, index, name-table, session) is on
/// disk and synced, but page 0 still names the old session, so a reader sees
/// the previous session until [`StagedSession::commit`] writes page 0.
///
/// Dropping this without committing leaves the file exactly as readable as
/// before: the appended pages are past the newest session's `end` and no
/// pointer reaches them, which is what a crash between the two syncs would
/// leave. [`StagedSession::rollback`] restores the original tail. Page 1 is not
/// touched either: a raised bucket table waits for the commit.
#[derive(Debug)]
pub struct StagedSession {
    /// Other DESI files whose validated MDSYSF targets must not move
    /// between checking the final RefNos and publication.
    reference_guards: Vec<std::fs::File>,
    file: PageFile,
    previous: SessionSummary,
    written: SessionSummary,
    page0: Vec<u8>,
    /// Page 1 with the batch's bucket counters raised, read under the
    /// sentinel lock this staging holds; `None` leaves page 1 as it is.
    page1: Option<Vec<u8>>,
    undo: pages::AppendUndo,
    appended_pages: Vec<u32>,
    appended_sha256: String,
    spatial: crate::spatial::SpatialReport,
}

/// The session a write is based on, as page 0 and its session page state it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionSummary {
    pub sesno: u32,
    pub page: PageId,
    pub end: PageId,
}

/// What [`StagedSession::commit`] leaves behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReport {
    pub path: PathBuf,
    pub previous: SessionSummary,
    pub written: SessionSummary,
    /// Appended page numbers in ascending order. Pages 0 and 1 are updated in place.
    pub appended_pages: Vec<u32>,
    /// SHA-256 of the full appended pages in ascending page order, excluding pages 0 and 1.
    pub appended_sha256: String,
}

/// Read page 0 and the newest session page, refusing anything stage 1 cannot
/// write on: a multi-extent file, a file shorter than its own session says.
fn read_base(
    file: &mut PageFile,
) -> Result<(Vec<u8>, DbDescriptor, Vec<u8>, SessionPage), WriteError> {
    pages::ensure_single_extent(file.path())?;
    let page0 = file.read_page(0)?;
    let descriptor = DbDescriptor::parse(&page0)?;
    if descriptor.ext_no != u32::from(PageId::PRIMARY) {
        return Err(WriteError::MultiExtent {
            path: file.path().to_path_buf(),
            ext: descriptor.ext_no,
        });
    }
    let text = TextFormat::from_header(descriptor.header_format);
    let latest = PageId::new(PageId::PRIMARY, descriptor.latest_ses_pgno);
    let session_bytes = file.read_page(latest.page)?;
    let session = SessionPage::parse_as(latest, &session_bytes, text)?;
    if session.end.ext != PageId::PRIMARY {
        return Err(WriteError::MultiExtent {
            path: file.path().to_path_buf(),
            ext: u32::from(session.end.ext),
        });
    }
    let physical = file.physical_page_count()?;
    if physical <= session.end.page {
        return Err(WriteError::FileShorterThanSession {
            path: file.path().to_path_buf(),
            physical,
            end: session.end.page,
        });
    }
    Ok((page0, descriptor, session_bytes, session))
}

/// Stage a session that changes nothing, leaving page 0 for
/// [`StagedSession::commit`].
///
/// The new page is `newest.end + 1` — the next page after the last one the
/// newest session wrote, whatever the file's physical length says (a file
/// may carry pages past `end`; `core.dll` defines the file size by `LASTSP`,
/// not by the OS length, §4.2 of the write-path note).
pub fn stage_empty_session(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
) -> Result<StagedSession, WriteError> {
    stage_session_with_base(path, request, &[], &[], None, None, None)
}

impl StagedSession {
    /// The session this write is based on.
    pub fn previous(&self) -> SessionSummary {
        self.previous
    }

    /// Where the staged session page lies and what number it carries.
    pub fn staged(&self) -> SessionSummary {
        self.written
    }

    pub fn page_size(&self) -> PageSize {
        self.file.page_size()
    }

    /// The pages this staging appended, sorted.
    pub fn appended_pages(&self) -> &[u32] {
        &self.appended_pages
    }

    /// Spatial planning result for this staging.
    pub fn spatial(&self) -> &crate::spatial::SpatialReport {
        &self.spatial
    }

    fn check_base(&mut self) -> Result<(), WriteError> {
        pages::ensure_single_extent(self.file.path())?;
        let current = self.file.read_page(0)?;
        let ext = pages::be_word(&current, page0::EXT_NO);
        if ext != u32::from(PageId::PRIMARY) {
            return Err(WriteError::MultiExtent {
                path: self.file.path().to_path_buf(),
                ext,
            });
        }
        let found = pages::be_word(&current, page0::LATEST_SES_PGNO);
        if found != self.previous.page.page {
            return Err(WriteError::Moved {
                path: self.file.path().to_path_buf(),
                expected: self.previous.page.page,
                found,
            });
        }
        Ok(())
    }

    /// Write page 1 if the batch raised a bucket counter and sync, then page 0
    /// and sync: page 0 is the commit point.
    ///
    /// Re-read page 0 first. If its latest session page or extent changed,
    /// leave the file alone. A failure between page 1 and page 0 leaves the
    /// counters raised and the previous session readable. Some numbers
    /// may be skipped. If page 0 fails to write or sync, read back the
    /// file before retrying
    /// ([`WriteError::CommitUncertain`]).
    pub fn commit(self) -> Result<CommitReport, WriteError> {
        self.commit_locked().map(|(report, _)| report)
    }

    fn commit_locked(self) -> Result<(CommitReport, PageFile), WriteError> {
        self.publish_locked(None)
    }

    fn publish_locked(
        mut self,
        marker: Option<&equipment::storage::PendingMarker>,
    ) -> Result<(CommitReport, PageFile), WriteError> {
        self.check_base()?;
        // A marker may have appeared since staging. Only the operation
        // holding the marker it created may publish through it.
        let confirm = |file: &PageFile| {
            let path = file.path();
            match marker {
                Some(owned) => owned.confirm(path).map_err(std::io::Error::other),
                None => pages::ensure_no_pending(path),
            }.map_err(|e| WriteError::io(path, e))
        };
        confirm(&self.file)?;
        debug_assert_eq!(
            PageType::from_raw(pages::be_word(&self.page0, page0::PAGE_TYPE)),
            PageType::Descriptor
        );
        // Synced on its own: page 0 must not reach the disk before page 1.
        if let Some(page1) = &self.page1 {
            self.file.write_page(1, page1)?;
            self.file.sync()?;
            #[cfg(all(test, windows))]
            equipment::storage::synced_for_test("bucket_synced", None);
            confirm(&self.file)?;
        }
        self.file
            .write_page(0, &self.page0)
            .and_then(|()| self.file.sync())
            .map_err(|source| WriteError::CommitUncertain {
                sesno: self.written.sesno,
                source: Box::new(source),
            })?;
        #[cfg(all(test, windows))]
        equipment::storage::synced_for_test("descriptor_synced", None);
        Ok((CommitReport {
            path: self.file.path().to_path_buf(),
            previous: self.previous,
            written: self.written,
            appended_pages: self.appended_pages,
            appended_sha256: self.appended_sha256,
        }, self.file))
    }

    /// Restore the original bytes past LASTSP and the exact file length
    /// before releasing the write lock. If page 0 moved, those bytes may
    /// belong to a later session, so leave them alone.
    pub fn rollback(mut self) -> Result<(), WriteError> {
        self.check_base()?;
        self.file.restore_pages(self.undo)
    }
}

/// [`stage_empty_session`] followed by [`StagedSession::commit`].
pub fn write_empty_session(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
) -> Result<CommitReport, WriteError> {
    stage_empty_session(path, request)?.commit()
}

/// One element change in a session.
///
/// `Insert` adds a new element (a key the tree does not have); `Update`
/// rewrites an existing element's record and re-points its index leaf at the
/// new location (a record is never edited in place — A2, §4.5); `Delete`
/// removes a key. A deleted element's old record bytes stay on disk,
/// unreferenced, so `read_element_direct` at the old address still reads them
/// (§4.5: the page is not reused).
#[derive(Debug, Clone)]
pub enum ElementWrite {
    Insert(RecordDraft),
    Update(RecordDraft),
    Delete(RefNo),
}

/// Append a session that writes `elements`: new element records on fresh data
/// pages, the RefNo index rewritten copy-on-write to point at them, then the
/// session page and the page-0 commit (`docs/plans/2026-09-20-dabacon-write-plan.md`
/// §2 阶段 2).
///
/// Every new page — data, index and the session page — is appended after the
/// previous session's last page and written before page 0, so a crash before
/// the final page-0 write leaves the file reading as the previous session,
/// exactly as [`write_empty_session`] does. [`stage_element_session`] returns
/// the [`StagedSession`] for a caller that wants to observe that mid-state.
///
/// This is [`write_element_session_with`] at [`WriteOptions::default`]: the
/// keyed tables (`TYPEX`, the reverse-reference tables) are carried over
/// untouched.
///
/// The refnos in `elements` are the caller's, and page 1's bucket counters are
/// left as they are: only a [`Transaction`] raises them
/// (`docs/adr/0003-page-1-in-place-bucket-write.md`). A number written here
/// that the counter does not pass can be handed out again by E3D once it is
/// deleted; keeping the counters ahead is the caller's to do.
pub fn write_element_session(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
) -> Result<CommitReport, WriteError> {
    stage_element_session(path, request, elements, name_edits)?.commit()
}

/// [`write_element_session`] with [`WriteOptions`]: hand it the schema's
/// templates and the keyed tables are kept the way `core.dll` keeps them.
pub fn write_element_session_with(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: WriteOptions<'_>,
) -> Result<CommitReport, WriteError> {
    stage_element_session_with(path, request, elements, name_edits, options)?.commit()
}

/// Stage a session that writes `elements`, leaving page 0 for
/// [`StagedSession::commit`] — the two-phase form of [`write_element_session`].
pub fn stage_element_session(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
) -> Result<StagedSession, WriteError> {
    stage_session_with_base(path, request, elements, name_edits, None, None, None)
}

/// [`stage_element_session`] with [`WriteOptions`].
pub fn stage_element_session_with(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: WriteOptions<'_>,
) -> Result<StagedSession, WriteError> {
    stage_session_with_base(
        path,
        request,
        elements,
        name_edits,
        None,
        options.templates,
        None,
    )
}

/// The side-table work of one staging: the per-table keyed edits the writes
/// imply ([`reverse`]), and the claim-tree edits ([`claim`]) for the primaries
/// they touch.
struct SideTableWork {
    keyed: reverse::TableEdits,
    claims: Vec<claim_cow::ClaimEdit>,
}

/// How deep the claim owner-climb may go before giving up — more than any
/// dabacon hierarchy is deep, so it bounds a cyclic chain without cutting a
/// real one short.
const CLAIM_MAX_CLIMB: usize = 256;

/// Plan the keyed-table and claim-tree edits of `elements` against the file's
/// newest session, reading the records an update or delete replaces. Every
/// record's keys are derived by `reverse::side_keys` under its noun's
/// template; the claim edits by [`claim::plan_claim_edits`], which climbs the
/// owner chain (through the batch and then the file) to each touched element's
/// primary. A noun the templates do not know contributes nothing on either
/// side.
fn plan_side_tables(
    path: &Path,
    latest: u32,
    elements: &[ElementWrite],
    templates: &mut TemplateProvider,
    latest_engine: Option<&mut crate::ReadOnlyEngine>,
    reordered: &[RefNo],
) -> Result<SideTableWork, WriteError> {
    // The session this write becomes, for the claim sessions filed below.
    let new_sesno = latest + 1;
    // One read-only view of the newest session, for the records an update or
    // delete replaces and for the owner-climb the claim plan needs.
    let mut owned_engine;
    let engine = match latest_engine {
        Some(engine) if engine.session().sesno == latest => engine,
        _ => {
            owned_engine = crate::ReadOnlyEngine::open_at(path, latest)?;
            &mut owned_engine
        }
    };
    let mut old: HashMap<RefNo, RecordDraft> = HashMap::new();
    for element in elements {
        let refno = match element {
            ElementWrite::Update(draft) => draft.refno,
            ElementWrite::Delete(refno) => *refno,
            ElementWrite::Insert(_) => continue,
        };
        if let Some(view) = engine.find_element(refno)? {
            let mut previous = RecordDraft::from_record_bytes(&view.raw_bytes)?;
            if previous.implicit()[10] & crate::record::template::WIDE_LAYOUT_FLAG == 0 {
                let template = templates.template_for(previous.noun_hash)?
                    .ok_or(WidenError {
                        hash: previous.noun_hash,
                        reason: "no physical descriptor for old side-table keys",
                    })?;
                previous.widen_compact(template)?;
            }
            old.insert(refno, previous);
        }
    }

    /// The references a connection writes on both ends. The dictionary marks exactly these
    /// with its `CONNEX` flag: `CREF` on NOZZ and TEE, `HREF` and `TREF` on BRAN.
    const CONNECTION_REFERENCES: [&str; 3] = ["CREF", "HREF", "TREF"];

    fn keys_of(
        templates: &mut TemplateProvider,
        draft: &RecordDraft,
    ) -> Result<reverse::SideKeys, WriteError> {
        Ok(match templates.template_for(draft.noun_hash)? {
            Some(template) => reverse::side_keys(draft, template)?,
            None => reverse::SideKeys::default(),
        })
    }
    let none = reverse::SideKeys::default();
    let mut keyed = reverse::TableEdits::default();
    let mut touched: Vec<claim::Touched> = Vec::with_capacity(elements.len());
    for element in elements {
        match element {
            ElementWrite::Insert(draft) => {
                let after = keys_of(templates, draft)?;
                keyed.transition_all(&none, &after);
                touched.push(claim::Touched {
                    refno: draft.refno,
                    noun_hash: draft.noun_hash,
                    owner: draft.owner,
                    old_owner: None,
                    kind: claim::TouchKind::Insert,
                });
            }
            ElementWrite::Update(draft) => {
                let before = match old.get(&draft.refno) {
                    Some(previous) => keys_of(templates, previous)?,
                    None => none.clone(),
                };
                let after = keys_of(templates, draft)?;
                keyed.transition_all(&before, &after);
                let previous = old.get(&draft.refno);
                let unmoved = !reordered.contains(&draft.refno);
                // E3D 3.1 writes the connection references without refreshing a CLAIM
                // (docs/evidence/2026-12-08-nf4-cref-claim.md), so they are left out of
                // the comparison: `previous` is compared with the draft's values in them.
                let aligned = match (previous, templates.template_for(draft.noun_hash)?) {
                    (Some(previous), Some(template)) => {
                        let mut aligned = previous.clone();
                        let wide = |record: &RecordDraft| {
                            let format_word = record.implicit().get(10).copied().unwrap_or(0);
                            NounTemplate::layout_from_format_word(format_word) == StorageLayout::Wide
                        };
                        if wide(previous) && wide(draft) {
                            for name in CONNECTION_REFERENCES {
                                let hash = e3d_attlib::db1_hash(name);
                                let Some(attr) = template.attrs.iter().find(|attr| attr.hash == hash) else {
                                    continue;
                                };
                                // Offset 0 means the attribute lives in the explicit stream; none of
                                // the three does on the nouns seen, and such a change still counts.
                                let offset = attr.wide.location.word_offset() as usize;
                                if offset == 0 {
                                    continue;
                                }
                                for word in offset..offset + attr.wide.storage_words as usize {
                                    if let (Some(slot), Some(value)) =
                                        (aligned.implicit_word_mut(word), draft.implicit().get(word))
                                    {
                                        *slot = *value;
                                    }
                                }
                            }
                        }
                        Some(aligned)
                    }
                    _ => previous.cloned(),
                };
                let own_unchanged = unmoved
                    && aligned.is_some_and(|aligned| aligned.own_claim_content_eq(draft));
                let cachid_only = own_unchanged
                    && previous.is_some_and(|previous| {
                        !previous.own_content_eq(draft) && previous.members() == draft.members()
                    });
                let old_owner = previous
                    .filter(|previous| previous.owner != draft.owner)
                    .map(|previous| previous.owner);
                touched.push(claim::Touched {
                    refno: draft.refno,
                    noun_hash: draft.noun_hash,
                    owner: draft.owner,
                    old_owner,
                    kind: if cachid_only {
                        claim::TouchKind::CachidOnly
                    } else if own_unchanged {
                        claim::TouchKind::MembersOnly
                    } else {
                        claim::TouchKind::Update
                    },
                });
            }
            ElementWrite::Delete(refno) => {
                if let Some(previous) = old.get(refno) {
                    let before = keys_of(templates, previous)?;
                    keyed.transition_all(&before, &none);
                    touched.push(claim::Touched {
                        refno: *refno,
                        noun_hash: previous.noun_hash,
                        owner: previous.owner,
                        old_owner: None,
                        kind: claim::TouchKind::Delete,
                    });
                }
            }
        }
    }
    for &refno in reordered {
        if elements.iter().any(|element| match element {
            ElementWrite::Insert(draft) | ElementWrite::Update(draft) => draft.refno == refno,
            ElementWrite::Delete(deleted) => *deleted == refno,
        }) {
            continue;
        }
        let info = if let Some(previous) = old.get(&refno) {
            Some((previous.noun_hash, previous.owner))
        } else {
            engine
                .find_element(refno)?
                .map(|view| (view.header().noun_hash, view.header().owner))
        };
        if let Some((noun_hash, owner)) = info {
            touched.push(claim::Touched {
                refno,
                noun_hash,
                owner,
                old_owner: None,
                kind: claim::TouchKind::Update,
            });
        }
    }

    // Claim edits: climb each touched element to its primary. `is_primary`
    // reads the noun's template word 4; the ancestor lookup reads the newest
    // session for an owner the batch does not carry. If an ancestor read fails,
    // `climb_error` records the first error and `plan_side_tables` returns it
    // after the climb rather than dropping an unreadable database failure.
    let mut climb_error: Option<WriteError> = None;
    let claims = {
        let is_primary = |noun: u32| -> bool {
            templates
                .template_for(noun)
                .map(|template| template.is_some_and(|t| t.is_primary))
                .unwrap_or(false)
        };
        let ancestor = |refno: RefNo| -> Option<(u32, RefNo)> {
            match engine.find_element(refno) {
                Ok(Some(view)) => {
                    let header = view.header();
                    Some((header.noun_hash, header.owner))
                }
                Ok(None) => None,
                Err(error) => {
                    climb_error.get_or_insert_with(|| error.into());
                    None
                }
            }
        };
        claim::plan_claim_edits(&touched, new_sesno, is_primary, ancestor, CLAIM_MAX_CLIMB)
    };
    if let Some(error) = climb_error {
        return Err(error);
    }

    Ok(SideTableWork {
        keyed,
        claims,
    })
}

/// Words of a tail block's header (`[kind|words][owner.0][owner.1][cont.0][cont.1]`).
const BLOCK_HEADER_WORDS: usize = crate::record::block::HEADER_BYTES / 4;

/// A fresh element-data page: `(page_no, bytes, used)` with word 0 the page
/// type and `used` at 1, past it.
fn new_data_page(next: &mut u32, page_words: usize) -> (u32, Vec<u8>, usize) {
    let page_no = *next;
    *next += 1;
    let mut bytes = vec![0u8; page_words * 4];
    bytes[0..4].copy_from_slice(&PageType::ElementData.as_raw().to_be_bytes());
    (page_no, bytes, 1)
}

fn put_word(bytes: &mut [u8], word: usize, value: u32) {
    bytes[word * 4..word * 4 + 4].copy_from_slice(&value.to_be_bytes());
}

/// Bump-packs placed element records and their tail/hunk chains onto data pages.
struct DataPagePacker<'a> {
    page_words: usize,
    ext: u16,
    current: &'a mut Option<(u32, Vec<u8>, usize)>,
    appended: &'a mut Vec<(u32, Vec<u8>)>,
    next: &'a mut u32,
}

/// Active page working state for laying down one record and its chained blocks.
struct BlockCursor<'a> {
    page_words: usize,
    ext: u16,
    working: (u32, Vec<u8>, usize),
    done: Vec<(u32, Vec<u8>)>,
    next: &'a mut u32,
}

impl DataPagePacker<'_> {
    /// Place one record's bytes onto the bump-packed data pages, splitting its
    /// member and explicit blocks across pages when they do not fit
    /// (`docs/plans/2026-09-20-dabacon-write-plan.md` §2 阶段 2b; the reader's
    /// `record::block` continuation, `record::read_record`).
    ///
    /// The record's pending hunks ([`RecordDraft::pending_hunks`]) go down first,
    /// each a kind-3 chain of the same segment shape under a seven-word header,
    /// and their directory entries in the explicit stream are pointed at them.
    /// The eleven-word header and the implicit region then go down contiguously —
    /// the index leaf points at the header, and the reader reads the implicit
    /// region off the one page, so it cannot span (a record whose implicit region
    /// alone overruns a page is [`WriteError::RecordTooLong`]). Each tail block is
    /// then laid down as one or more segments: a segment fills to the page boundary
    /// and, when payload is left, states in its header where the rest continues,
    /// exactly the `(page, packed)` link `record::gather` follows. The header's two
    /// slots are back-patched to where each block's first segment landed, so the
    /// record reads back whole however many pages it took.
    fn place_record(
        &mut self,
        draft: &RecordDraft,
        kind: EditKind,
        edits: &mut Vec<LeafEdit>,
    ) -> Result<(), WriteError> {
        let page_words = self.page_words;
        let ext = self.ext;
        let implicit = draft.implicit();
        let header_words = implicit.len();
        // The header and implicit region are one contiguous run and cannot span.
        if header_words > page_words - 1 {
            return Err(WriteError::RecordTooLong {
                words: header_words,
                page_words,
            });
        }

        let member_payload: Vec<u32> = draft
            .members()
            .iter()
            .flat_map(|member| [member.word0, member.word1])
            .collect();

        // The open bump page, or a fresh one.
        let working = self
            .current
            .take()
            .unwrap_or_else(|| new_data_page(self.next, page_words));
        let mut cursor = BlockCursor {
            page_words,
            ext,
            working,
            done: Vec::new(),
            next: self.next,
        };

        // Hunks first. `4SCEA` writes an out-of-record value into the current
        // output page the moment it is set (`sub_5AEC110`, a3 == 3), before the
        // record itself is laid down at save, so a hunk precedes its record. Each
        // is a kind-3 chain whose seven-word header names the element, the
        // attribute and the hunk type; its directory entry in the explicit stream
        // then gets the address of its first segment (`crate::record::hunk`).
        let mut hunk_addresses: Vec<(u32, u32, u32)> =
            Vec::with_capacity(draft.pending_hunks().len());
        for pending in draft.pending_hunks() {
            let address = cursor.place_block(
                u32::from(hunk::HUNK_KIND),
                &[pending.hash, u32::from(pending.hunk_type)],
                hunk::HUNK_MIN_WORDS - hunk::HUNK_HEADER_WORDS,
                &pending.payload,
                draft.refno,
            );
            hunk_addresses.push((pending.hash, address.0, address.1));
        }
        let explicit_payload: Vec<u32> = draft.explicit_stream_words_with_hunks(&hunk_addresses);

        // A block whose count saturates the format word is read by core.dll along
        // its chain, minus the zero words at the end of its last segment; refuse
        // the one shape that reading would truncate rather than write it.
        for (block, payload) in [("member", &member_payload), ("explicit", &explicit_payload)] {
            if payload.len() >= record::FORMAT_COUNT_MAX && payload.last() == Some(&0) {
                return Err(WriteError::SaturatedBlockEndsInZero {
                    refno: draft.refno,
                    block,
                    words: payload.len(),
                });
            }
        }

        // The header page: the working page when the header and implicit region
        // still fit, else set it aside and start fresh.
        if cursor.working.2 + header_words > page_words {
            let full = std::mem::replace(
                &mut cursor.working,
                new_data_page(cursor.next, page_words),
            );
            cursor.done.push((full.0, full.1));
        }
        let header_page = cursor.working.0;
        let header_off = cursor.working.2;

        // Header (slots 6..9 back-patched once the blocks land) then the implicit
        // region past the header verbatim.
        let explicit_words = explicit_payload.len();
        let mut header_words_buf = [0u32; 11];
        draft.write_header_words(&mut header_words_buf, (0, 0), (0, 0), explicit_words);
        for (index, word) in implicit.iter().enumerate() {
            put_word(&mut cursor.working.1, header_off + index, *word);
        }
        for (slot, word) in header_words_buf.iter().enumerate() {
            put_word(&mut cursor.working.1, header_off + slot, *word);
        }
        cursor.working.2 += header_words;

        edits.push(LeafEdit {
            refno: draft.refno,
            page_no: header_page,
            packed: record::pack_offset(header_off as u32, ext),
            kind,
        });

        // The two tail blocks, members then explicit — the order `encode` uses.
        let member_addr = cursor.place_block(2, &[], 1, &member_payload, draft.refno);
        let explicit_addr = cursor.place_block(1, &[], 1, &explicit_payload, draft.refno);

        // Back-patch the header slots into whichever page still holds the header.
        let header_buf = if cursor.working.0 == header_page {
            &mut cursor.working.1
        } else {
            &mut cursor
                .done
                .iter_mut()
                .find(|(page_no, _)| *page_no == header_page)
                .expect("the header page is either the working page or one already set aside")
                .1
        };
        put_word(header_buf, header_off + 6, explicit_addr.0);
        put_word(header_buf, header_off + 7, explicit_addr.1);
        put_word(header_buf, header_off + 8, member_addr.0);
        put_word(header_buf, header_off + 9, member_addr.1);

        for page in cursor.done {
            self.appended.push(page);
        }
        *self.current = Some(cursor.working);
        Ok(())
    }
}

impl BlockCursor<'_> {
    /// Lay one block's payload down as segments, returning `(page_no, packed)` of
    /// its first segment — the address the record header's slot (or a hunk's
    /// directory entry) names, or `(0, 0)` for an empty block. A segment that
    /// cannot hold the rest of the payload states the `(page, packed)` where it
    /// continues; the continuation opens a fresh page at word 1.
    ///
    /// The header is the five tail-block words — `[kind|words][owner.0][owner.1]
    /// [cont.0][cont.1]` — followed by `header_extra`: nothing for a member or
    /// explicit block, `[hash][hunk type]` for a hunk (kind 3). `min_payload` is
    /// the fewest payload words a segment may open with; a page with less room
    /// than header plus that is set aside first (`sub_5AE9DF0`'s minimum: two
    /// words for a hunk, `a6 = 9`).
    fn place_block(
        &mut self,
        kind_word: u32,
        header_extra: &[u32],
        min_payload: usize,
        payload: &[u32],
        owner: RefNo,
    ) -> (u32, u32) {
        if payload.is_empty() {
            return (0, 0);
        }
        let header_words = BLOCK_HEADER_WORDS + header_extra.len();
        let mut remaining = payload;
        let mut first_addr = None;
        loop {
            // A segment needs its header and at least `min_payload` words; a page
            // with less left is flushed and the segment starts on a fresh one.
            if self.page_words - self.working.2 < header_words + min_payload {
                let full = std::mem::replace(
                    &mut self.working,
                    new_data_page(self.next, self.page_words),
                );
                self.done.push((full.0, full.1));
            }
            let seg_off = self.working.2;
            if first_addr.is_none() {
                first_addr = Some((
                    self.working.0,
                    record::pack_offset(seg_off as u32, self.ext),
                ));
            }
            let capacity = self.page_words - self.working.2 - header_words;
            let take = remaining.len().min(capacity);
            let continues = take < remaining.len();
            // E3D 3.1 writes no tail block shorter than 7 words (1 285 050 blocks
            // of the AvevaMarineSample, examples/record_continuation_probe.rs):
            // a continuation left with one word gets a zero behind it (AF-13).
            let is_continuation = remaining.len() < payload.len();
            let pad = if is_continuation && !continues && header_extra.is_empty() && take < 2 {
                (2 - take).min(capacity - take)
            } else {
                0
            };
            // The continuation page is drawn now so the segment header can name it.
            let cont = if continues {
                let cont_page = *self.next;
                (cont_page, record::pack_offset(1, self.ext))
            } else {
                (0, 0)
            };
            put_word(
                &mut self.working.1,
                seg_off,
                (kind_word << 16) | (header_words + take + pad) as u32,
            );
            put_word(&mut self.working.1, seg_off + 1, owner.word0);
            put_word(&mut self.working.1, seg_off + 2, owner.word1);
            put_word(&mut self.working.1, seg_off + 3, cont.0);
            put_word(&mut self.working.1, seg_off + 4, cont.1);
            for (index, word) in header_extra.iter().enumerate() {
                put_word(&mut self.working.1, seg_off + BLOCK_HEADER_WORDS + index, *word);
            }
            for (index, word) in remaining[..take].iter().enumerate() {
                put_word(&mut self.working.1, seg_off + header_words + index, *word);
            }
            for index in take..take + pad {
                put_word(&mut self.working.1, seg_off + header_words + index, 0);
            }
            self.working.2 += header_words + take + pad;
            if !continues {
                return first_addr.expect("a non-empty block set its first address");
            }
            // Move to the continuation page — the one the segment just named.
            let full = std::mem::replace(
                &mut self.working,
                new_data_page(self.next, self.page_words),
            );
            self.done.push((full.0, full.1));
            debug_assert_eq!(
                self.working.0, cont.0,
                "the continuation page is the one just drawn"
            );
            remaining = &remaining[take..];
        }
    }
}

/// The staging core, shared by the plain, empty and merge paths. `base_sesno`
/// sets the session page's `BASESN`: the previous session for a plain write,
/// the merge base for [`crate::write::merge::write_merge_session`]. With
/// `templates` the keyed tables are maintained ([`reverse`]); without, they
/// are carried over. Writes every new page and syncs, then hands back a
/// [`StagedSession`] whose page 0 is prepared but not yet written.
pub(crate) fn stage_session_with_base(
    path: impl AsRef<Path>,
    request: &SessionRequest<'_>,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    base_sesno: Option<u32>,
    templates: Option<&mut TemplateProvider>,
    spatial: Option<&crate::write::spamap::SpatialStage>,
) -> Result<StagedSession, WriteError> {
    let mut file = PageFile::open(path.as_ref())?;
    file.lock_for_write()?;
    stage_session_locked(StageContext {
        request,
        elements: std::borrow::Cow::Borrowed(elements),
        name_edits,
        base_sesno,
        templates,
        spatial,
        latest_engine: None,
        base_engine: None,
        file,
        expected: None,
        page1: None,
        next_bucket: None,
        reordered: &[],
        equipment_translation: false,
    })
}

pub(crate) struct StageContext<'a> {
    pub request: &'a SessionRequest<'a>,
    pub elements: std::borrow::Cow<'a, [ElementWrite]>,
    pub name_edits: &'a [NamedEdit],
    pub base_sesno: Option<u32>,
    pub templates: Option<&'a mut TemplateProvider>,
    pub spatial: Option<&'a crate::write::spamap::SpatialStage>,
    pub latest_engine: Option<&'a mut crate::ReadOnlyEngine>,
    pub base_engine: Option<&'a mut crate::ReadOnlyEngine>,
    pub file: PageFile,
    pub expected: Option<u32>,
    pub page1: Option<Vec<u8>>,
    /// Page 0's `NXTBKT` (word 12) once the session commits, when it opened a
    /// bucket (AF-60); `None` leaves the word as it is.
    pub next_bucket: Option<u32>,
    /// Elements whose position in their owner's member list changed via
    /// `REORDER`; E3D 3.1 refreshes the claim of their nearest primary.
    pub reordered: &'a [RefNo],
    pub equipment_translation: bool,
}

struct CowStage<'a> {
    file: &'a mut PageFile,
    page_words: usize,
    page_limit: u32,
    next: &'a mut u32,
    appended: &'a mut Vec<(u32, Vec<u8>)>,
}

impl CowStage<'_> {
    fn rewrite<R, E>(
        &mut self,
        run: impl FnOnce(
            usize,
            u32,
            &mut dyn FnMut(u32) -> Result<Vec<u8>, String>,
            &mut dyn FnMut() -> u32,
        ) -> Result<R, E>,
        into_parts: impl FnOnce(R) -> (PageId, Vec<(u32, Vec<u8>)>),
    ) -> Result<(PageId, Vec<u32>), WriteError>
    where
        WriteError: From<E>,
    {
        let file = &mut *self.file;
        let next = &mut *self.next;
        let mut read_page = |page_no: u32| file.read_page(page_no).map_err(|error| error.to_string());
        let mut alloc = || {
            let page = *next;
            *next += 1;
            page
        };
        let rewrite = run(self.page_words, self.page_limit, &mut read_page, &mut alloc)?;
        let (root, pages) = into_parts(rewrite);
        let page_nos = pages.iter().map(|(page, _)| *page).collect();
        self.appended.extend(pages);
        Ok((root, page_nos))
    }
}

pub(crate) fn stage_session_locked(ctx: StageContext<'_>) -> Result<StagedSession, WriteError> {
    let StageContext {
        request,
        elements,
        name_edits,
        base_sesno,
        mut templates,
        spatial,
        mut latest_engine,
        base_engine,
        mut file,
        expected,
        page1,
        next_bucket,
        reordered,
        equipment_translation,
    } = ctx;
    let path = file.path().to_path_buf();
    let (mut page0, descriptor, previous_bytes, previous) = read_base(&mut file)?;
    if let Some(expected) = expected {
        if previous.page.page != expected { return Err(WriteError::Moved { path, expected, found: previous.page.page }); }
    }
    // A translated equipment claims only the original edits. Its spatial
    // patch list may include other records, so keep that input separately.
    let original = equipment_translation.then(|| elements.as_ref().to_vec());
    let mut writes = elements;
    let plan_timer = equipment::metrics::time("spatial");
    let prepared = match (spatial, templates.as_deref_mut()) {
        (Some(stage), Some(provider)) => Some(stage.prepare(
            &path,
            previous.sesno,
            &mut writes,
            provider,
            latest_engine.as_deref_mut(),
            base_engine,
        )?),
        _ => None,
    };
    drop(plan_timer);
    // A 3.1 EQUI translation only claims the actual edits. SPAMAP's extra
    // slot patches are derived data, with no keyed references of their own.
    // Keep the complete write list for INDEX, records and spatial publication.
    let elements = writes.as_ref();
    // The keyed-table and claim plan reads the newest session's records.
    // Compute it only after the sentinel lock and base session are fixed, so
    // no concurrent writer can invalidate the plan before the first append.
    let side = match templates {
        Some(templates) => Some(plan_side_tables(
            &path,
            previous.sesno,
            original.as_deref().unwrap_or(elements),
            templates,
            latest_engine,
            reordered,
        )?),
        None => None,
    };
    // CLCCNT lands this session's dispatched claims ops — one per element
    // added or removed (the owner's member-list update dispatches none), so
    // count the writes that are not updates.
    let element_ops = elements
        .iter()
        .filter(|e| !matches!(e, ElementWrite::Update(_)))
        .count() as u32;

    let text = TextFormat::from_header(descriptor.header_format);
    let page_words = file.page_size().words() as usize;
    let ext = PageId::PRIMARY;

    // Pages are drawn in order from just past the previous session's last one:
    // data pages first, then the index pages the rewrite makes, then the
    // session page last (A5/A6).
    let mut next = previous.end.page + 1;
    let mut appended: Vec<(u32, Vec<u8>)> = Vec::new();

    // --- data pages: bump-pack every written record, and collect the index
    // edits (a delete writes no record, only removes a key) ---
    let mut edits: Vec<LeafEdit> = Vec::new();
    {
        let mut current: Option<(u32, Vec<u8>, usize)> = None;
        {
            let mut packer = DataPagePacker {
                page_words,
                ext,
                current: &mut current,
                appended: &mut appended,
                next: &mut next,
            };
            for element in elements {
                match element {
                    ElementWrite::Insert(draft) => {
                        packer.place_record(draft, EditKind::Insert, &mut edits)?
                    }
                    ElementWrite::Update(draft) => {
                        packer.place_record(draft, EditKind::Update, &mut edits)?
                    }
                    ElementWrite::Delete(refno) => edits.push(LeafEdit {
                        refno: *refno,
                        page_no: 0,
                        packed: 0,
                        kind: EditKind::Delete,
                    }),
                }
            }
        }
        if let Some((page_no, bytes, _)) = current.take() {
            appended.push((page_no, bytes));
        }
    }

    let page_limit = file.physical_page_count()?.max(1);
    let mut table_overrides: Vec<(u32, PageId)> = Vec::new();
    let mut table_additions: Vec<(u32, PageId)> = Vec::new();
    let mut spatial_report = crate::spatial::SpatialReport::default();
    let (index_root, claim_root) = {
        let mut cow = CowStage {
            file: &mut file,
            page_words,
            page_limit,
            next: &mut next,
            appended: &mut appended,
        };

        // A names-only session leaves the refno index alone: no element moved, so
        // its root and every one of its pages stay.
        let index_root = if edits.is_empty() {
            previous.index_root
        } else {
            cow.rewrite(
                |pw, pl, rp, al| index_cow::rewrite_index(previous.index_root, pw, &edits, rp, al, pl),
                |r| (r.root, r.pages),
            )?
            .0
        };

        // --- the NAME table: a second copy-on-write pass when a name was written ---
        if !name_edits.is_empty() {
            let name_hash = crate::index::named::name_table_hash();
            let root = previous
                .table_root(name_hash)
                .ok_or(WriteError::NoNameTable { name_hash })?;
            let (new_root, _) = cow.rewrite(
                |pw, pl, rp, al| named_cow::rewrite_named_table(root, pw, name_edits, rp, al, pl),
                |r| (r.root, r.pages),
            )?;
            table_overrides.push((name_hash, new_root));
        }

        // --- the keyed tables: TYPEX and one reverse-reference table per type-16
        // attribute touched, each rewritten copy-on-write; a table the directory
        // has none of is built for its first key and listed behind the others ---
        if let Some(work) = &side {
            for (table, edits) in work.keyed.iter() {
                let root = previous.table_root(table);
                // Withdrawing keys from a table that does not exist is nothing to
                // do (core's 523 is tolerated on a delete); only an insert builds one.
                if root.is_none() && edits.iter().all(|edit| edit.kind == KeyedEditKind::Delete) {
                    continue;
                }
                let (new_root, _) = cow.rewrite(
                    |pw, pl, rp, al| {
                        keyed_cow::rewrite_keyed_table(root, table, pw, edits, rp, al, pl)
                    },
                    |r| (r.root, r.pages),
                )?;
                match root {
                    Some(_) => table_overrides.push((table, new_root)),
                    None => table_additions.push((table, new_root)),
                }
            }
            for (table, edits) in work.keyed.set_edits() {
                let root = previous.table_root(table);
                let (new_root, _) = cow.rewrite(
                    |pw, pl, rp, al| named_cow::rewrite_set_table(root, table, pw, edits, rp, al, pl),
                    |r| (r.root, r.pages),
                )?;
                match root {
                    Some(_) => table_overrides.push((table, new_root)),
                    None => table_additions.push((table, new_root)),
                }
            }
        }

        // --- the claim tree: the primary-element session index, one CoW pass over
        // the previous session's tree; carried over when nothing primary changed ---
        let claim_root = match &side {
            Some(work) if !work.claims.is_empty() => {
                cow.rewrite(
                    |pw, pl, rp, al| {
                        claim_cow::rewrite_claim_table(previous.claim, pw, &work.claims, rp, al, pl)
                    },
                    |r| (r.root, r.pages),
                )?
                .0
            }
            _ => previous.claim,
        };

        // --- SPAMAP: after all ordinary side tables, before the session page ---
        if let Some(plan) = prepared {
            spatial_report = plan.report;
            if !plan.edits.inserts.is_empty() || !plan.edits.deletes.is_empty() {
                let _spatial = equipment::metrics::time("spatial");
                let root = previous.table_root(crate::index::SPAMAP_NAME_HASH);
                let edits: Vec<crate::write::keyed_cow::TableEdit<7>> = plan
                    .edits
                    .deletes
                    .into_iter()
                    .map(|key| crate::write::keyed_cow::TableEdit {
                        key,
                        kind: crate::write::keyed_cow::TableEditKind::Delete,
                    })
                    .chain(plan.edits.inserts.into_iter().map(|(key, value)| {
                        crate::write::keyed_cow::TableEdit {
                            key,
                            kind: crate::write::keyed_cow::TableEditKind::Insert(value),
                        }
                    }))
                    .collect();
                let (new_root, page_nos) = cow.rewrite(
                    |pw, pl, rp, al| {
                        keyed_cow::rewrite_table::<7>(
                            root,
                            crate::index::SPAMAP_NAME_HASH,
                            1,
                            pw,
                            &edits,
                            rp,
                            al,
                            pl,
                        )
                    },
                    |r| (r.root, r.pages),
                )?;
                spatial_report.pages = page_nos;
                spatial_report.table = if root.is_some() {
                    crate::spatial::SpamapTableChange::Rewritten {
                        root: new_root.page,
                    }
                } else {
                    crate::spatial::SpamapTableChange::Created {
                        root: new_root.page,
                    }
                };
                match root {
                    Some(_) => table_overrides.push((crate::index::SPAMAP_NAME_HASH, new_root)),
                    None => table_additions.push((crate::index::SPAMAP_NAME_HASH, new_root)),
                }
            }
        }

        (index_root, claim_root)
    };

    // --- the session page, last, naming the new index root ---
    let new_sesno = previous.sesno + 1;
    let session_page = PageId::new(ext, next);
    let clock = request
        .clock
        .unwrap_or_else(|| SessionClock::now(previous.zone_offset_seconds().unwrap_or(0)));
    let page = build_session_page(
        &previous_bytes,
        previous.page,
        &NewSession {
            page: session_page,
            sesno: new_sesno,
            end: session_page,
            index_root,
            claim_root,
            table_overrides: &table_overrides,
            table_additions: &table_additions,
            base_sesno: base_sesno.unwrap_or(previous.sesno),
            user: request.user,
            comment: request.comment,
            clock,
            text,
        },
    ).map_err(|error| match error {
        WriteError::TableDirectoryFull { count, room } if spatial.is_some_and(|s| s.policy != crate::spatial::SpatialPolicy::Off) => crate::spatial::SpatialError::DirectoryFull { count, room }.into(),
        error => error,
    })?;
    appended.push((session_page.page, page));

    // --- write every new page and sync; page 0 is left for the commit ---
    let undo = file.stage_pages(&appended)?;

    // Prepare page 0 (LSPGNO → the new session, TMPLVN negated when positive,
    // A6.4) but do not write it: that is the commit point.
    pages::put_be_word(&mut page0, page0::LATEST_SES_PGNO, session_page.page);
    pages::put_be_word(&mut page0, page0::EXT_NO, u32::from(session_page.ext));
    let template_version = pages::be_word(&page0, page0::TEMPLATE_VERSION) as i32;
    if template_version > 0 {
        pages::put_be_word(
            &mut page0,
            page0::TEMPLATE_VERSION,
            template_version.wrapping_neg() as u32,
        );
    }
    // Commit counters, matching `sub_5AE38B0`'s commit point plus the
    // event re-bumps that follow it: CLCCNT is this session's dispatched
    // claims ops, HCCNT stays 0 (the whole append is planned in one pass,
    // so no post-commit high-water raise exists to count), and EXPNG is
    // left alone — it is the expunge counter, not a per-commit one.
    pages::put_be_word(&mut page0, page0::CLCCNT, element_ops);
    pages::put_be_word(&mut page0, page0::HCCNT, 0);
    // A bucket opened this session takes its number: `2GNE` raises NXTBKT
    // and writes page 0 with it, and nothing else on the page (AF-60).
    if let Some(next_bucket) = next_bucket {
        pages::put_be_word(&mut page0, page0::NXTBKT, next_bucket);
    }

    appended.sort_unstable_by_key(|(page_no, _)| *page_no);
    let mut digest = Sha256::new();
    let mut appended_pages = Vec::with_capacity(appended.len());
    for (page_no, bytes) in &appended {
        appended_pages.push(*page_no);
        digest.update(bytes);
    }
    Ok(StagedSession {
        reference_guards: Vec::new(),
        file,
        previous: SessionSummary {
            sesno: previous.sesno,
            page: previous.page,
            end: previous.end,
        },
        written: SessionSummary {
            sesno: new_sesno,
            page: session_page,
            end: session_page,
        },
        page0,
        page1,
        undo,
        appended_pages,
        appended_sha256: format!("{:x}", digest.finalize()),
        spatial: spatial_report,
    })
}
