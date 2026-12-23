//! A transaction facade over the element write path: mint refnos, keep owner
//! member lists and the `NAME` table in step, and hand the batch to
//! [`super::stage_element_session_with`] — the three chores a caller of
//! [`write_element_session_with`](super::write_element_session_with) does by hand today
//! (`docs/plans/2026-09-21-write-path-next-steps.md` S6, §6).
//!
//! ```no_run
//! # use e3d_io::record::template::TemplateProvider;
//! # use e3d_io::record::descriptor::DescriptorValue;
//! # use e3d_io::write::{Transaction, SessionRequest};
//! # use e3d_io::{RefNo};
//! # fn go(path: &str, zone: RefNo, box_noun: u32, pos_hash: u32) -> Result<(), Box<dyn std::error::Error>> {
//! let mut provider = TemplateProvider::open(r"schema\e3d31\binaries\desvir.dat", Some(0x000B_0692))?;
//! let mut tx = Transaction::open(path, &mut provider)?;
//! let the_box = tx.insert(zone, box_noun, None, |draft, t| {
//!     draft.set_attribute(t, pos_hash, &DescriptorValue::RealArray(vec![1.0, 2.0, 3.0]), tx_format())?;
//!     Ok(())
//! })?;
//! let report = tx.commit(&SessionRequest { user: "e3dio", comment: "one box", clock: None })?;
//! # let _ = (the_box, report); Ok(()) }
//! # fn tx_format() -> e3d_io::record::text::TextFormat { e3d_io::record::text::TextFormat::Utf8 }
//! ```
//!
//! What it does for you, and what it does not:
//!
//! - **refno** — a new element is given `(owner.word0, next)`, where `next` is
//!   the greater of the pinned base index maximum plus one and the confirmed
//!   page-1 NextAvailable counter read at open, handed out in sequence within
//!   the transaction (`docs/evidence/2026-10-05-allocation-counter-index.md`).
//!   Missing, malformed or unconfirmed counters fall back to the index;
//!   [`Transaction::allocation_basis`] reports that choice. This crate reads
//!   page 1 at open and raises its counters in place at commit (S6b), even
//!   for automatic IDs cancelled in the same batch. If the latest index took
//!   the number or the locked counter passed an automatic ID, the insert is
//!   **re-minted** using the pinned index and current page-1 floor, with
//!   every owner word, member list, name key and reference in the
//!   batch that named it following — and the mapping is reported
//!   ([`TransactionCommit::reminted`]).
//! - **the base and the merge** — [`Transaction::open`] opens at the newest
//!   session, [`Transaction::open_at`] at any retained one. At commit the file's
//!   newest session is compared with the base the transaction was opened at:
//!   equal, the batch is written on top of it as before; moved on, the batch is
//!   **merged** the way `core.dll`'s `SAVEWORK` merges — the three-view conflict
//!   scan ([`TransactionError::Conflicts`]: 561 / 562 / 590, nothing written),
//!   then each update rebased attribute by attribute onto the committed record
//!   ([`write_merge_session_with`](super::write_merge_session_with)) and written
//!   on top of latest with `BASESN` = the base. Where both sides changed the
//!   *same* attribute, owner or reference list, the facade **refuses** by
//!   default ([`OnClash::Refuse`], [`TransactionError::Clashes`] naming each
//!   clash) rather than let one side win silently; [`Transaction::with_on_clash`]
//!   `(OnClash::WriterWins)` is plain `SAVEWORK`. If yet another writer commits
//!   between the staging and the page-0 write ([`WriteError::Moved`]), the
//!   facade stages once more on the new latest before it gives up.
//! - **owner membership** — an insert adds the new element to its owner's
//!   member list; a delete takes it out; [`Transaction::move_to`] takes it out
//!   of one owner's list and puts it into another's at a [`MemberPosition`]
//!   (changing the record's owner word and nothing else in it, as `INCLUDE`
//!   does); [`Transaction::reorder`] moves it within its owner's list
//!   (`REORDER`). If the owner is already in the batch the pending draft is
//!   edited; otherwise the owner is read from the base and added as an update.
//!   A reference-list owner (`GROU`) holds references, not children: an insert
//!   under it changes no list, a child cannot be moved under it, and its list
//!   is edited through [`Transaction::add_reference_member`] /
//!   [`Transaction::remove_reference_member`].
//! - **`NAME`** — [`Transaction::rename`], and the `name` an insert is given,
//!   set the record's `NAME` attribute and file the matching [`NamedEdit`], so
//!   the record and the `NAME` table never drift apart. The old name's key is
//!   withdrawn first, so a rename is one net change.
//! - **the default record** — an insert starts from what `4CEIL` starts from:
//!   the noun's chunk-1 implicit defaults and the chunk-2 explicit prefix
//!   followed by `TYPEX` ([`RecordDraft::from_template`]), so a new `BRAN`
//!   opens its stream with `[ISOH DELDSG SLOREF AEXCES LEXCES LOOS TYPEX]` as
//!   E3D 3.1's own does; `build` sets values on top of that.
//! - **the `TYPEX` key, the reverse-reference tables and the claim tree**
//!   follow every write through [`super::stage_element_session_with`], because
//!   the transaction always carries the schema.
//!
//! A caller who wants the merge's tie-breaking without the facade uses
//! [`write_merge_session_with`](crate::write::write_merge_session_with) directly.

#[path = "transaction/uda.rs"]
mod uda;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::record::descriptor::DescriptorValue;
use crate::record::template::{
    MemberListKind, NounTemplate, StorageLayout, TemplateAttr, TemplateProvider,
};
use crate::record::text::{TextEncodeError, TextFormat};
use crate::refno::RefNo;
use crate::session::SessionSelector;
use crate::ReadOnlyEngine;

mod instruction;

use super::attr::AttributeWriteError;
use super::cachid;
use super::dictionary::{Dictionary, DictionaryError};
use super::merge::{MergeClash, MergeConflict, MergeOptions, OnClash};
use super::named_cow::{NamedEdit, NamedEditKind};
use super::record::{RecordDraft, RecordEncodeError};
use super::value::{parse_value, ValueParseError};
use super::{CommitReport, ElementWrite, SessionRequest, StagedSession, WriteError};
use crate::schema::SchemaPack;
use crate::spatial::branch::catalogue::{CatalogueMount, CatalogueMountError, CatalogueSource};
use crate::spatial::{
    SpatialError, SpatialPolicy, SpatialReport, WorldAabb,
};

/// Why a transaction operation could not be recorded. Nothing is written until
/// [`Transaction::stage`] / [`Transaction::commit`]; these are raised while the
/// batch is being built, and a commit raises [`WriteError`] as before.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum TransactionError {
    #[error("{detail}")]
    Integrity { detail: String },
    #[error(transparent)]
    Spatial(#[from] SpatialError),
    #[error(transparent)]
    Write(WriteError),
    #[error(transparent)]
    Record(#[from] RecordEncodeError),
    #[error(transparent)]
    Attribute(#[from] AttributeWriteError),
    #[error("name {name:?}: {source}")]
    Name {
        name: String,
        source: TextEncodeError,
    },
    #[error("{0}")]
    Read(#[from] crate::error::E3dReaderError),
    #[error("{0}")]
    TemplateLoad(#[from] crate::record::template::TemplateLoadError),
    #[error("record {refno} parse failed: {detail}")]
    Parse { refno: RefNo, detail: String },
    #[error("noun {noun:#x} has no template in the schema")]
    NoTemplate { noun: u32 },
    #[error("{refno} is not indexed in the base session")]
    NotFound { refno: RefNo },
    #[error("{refno} is deleted in this transaction and cannot be {what}")]
    Deleted { refno: RefNo, what: &'static str },
    #[error("owner {owner} is deleted in this transaction")]
    OwnerDeleted { owner: RefNo },
    #[error("extent {word0} has no more refnos below the sign bit")]
    RefnoExhausted { word0: u32 },
    /// [`Transaction::insert_with_refno`] / [`Transaction::reserve_refno`]
    /// was given a refno an element of the base or of this batch already has.
    #[error("{refno} is already an element of this database or of this batch")]
    RefnoTaken { refno: RefNo },
    /// A given refno whose extent belongs to another database.
    #[error("{refno} belongs to database {dbno}, not to this one ({this})")]
    ForeignRefno { refno: RefNo, dbno: u32, this: u32 },
    /// Page 1 has no bucket to claim and a new one cannot be opened (E3D's
    /// 504, 514, 601).
    #[error("no bucket to number new elements in: {detail}")]
    NoBucket { detail: String },
    #[error("{owner} is a reference-list noun: it has no children to move under it (use add_reference_member)")]
    OwnerIsReferenceList { owner: RefNo },
    #[error("{owner} is not a reference-list noun: its members are its children (use move_to)")]
    NotAReferenceList { owner: RefNo },
    /// A group writer ([`Transaction::insert_gpwl`] and friends) was handed a
    /// parent whose noun is not the container it needs — a `GPSET` under
    /// something that is not a `GPWL`, a `GPWL` under something that is not a
    /// `WORL`. E3D would file the child anyway and the secondary hierarchy
    /// would never reach it.
    #[error("{refno} is a {found}, not the {expected} a {what} needs")]
    NotAGroupContainer {
        refno: RefNo,
        what: &'static str,
        expected: &'static str,
        found: String,
    },
    /// A `GPITEM`'s `SITEM` was given as `ILEA TUBE OF <component>` and no
    /// implied tube can be shown to leave the component; E3D refuses a tube
    /// shorter than 1 mm ([`Transaction::set`] on `SITEM`).
    #[error("no implied tube leaves {component}: {reason}")]
    NoImpliedTube { component: RefNo, reason: &'static str },
    #[error("moving {refno} under {owner} would make it its own ancestor")]
    WouldOwnItself { refno: RefNo, owner: RefNo },
    #[error("{anchor} is not a member of {owner}, so nothing can be placed next to it")]
    AnchorNotAMember { owner: RefNo, anchor: RefNo },
    #[error("{member} is not a member of {owner}")]
    NotAMember { owner: RefNo, member: RefNo },
    #[error("{refno}.{name} already points to {existing}, refusing to replace the connection")]
    ReferenceOccupied {
        refno: RefNo,
        name: &'static str,
        existing: RefNo,
    },
    #[error("noun {noun:#x} has no attribute named {name}")]
    UnknownAttribute { noun: u32, name: String },
    #[error("{name} = {input:?}: {source}")]
    Value {
        name: String,
        input: String,
        source: ValueParseError,
    },
    #[error(transparent)]
    Dictionary(#[from] DictionaryError),
    /// [`Transaction::set_hunk`] was asked to store out of the record what
    /// only lives inline: a value that is not a text, a real array, an integer
    /// array or a string list; `NAME`; an attribute with an implicit slot.
    #[error("{name} cannot be stored as a hunk: {reason}")]
    NotAHunk { name: String, reason: &'static str },
    #[error("invalid UDA {hash:#x} (type {type_code:#x}): {reason}")]
    InvalidUda {
        hash: u32,
        type_code: u16,
        reason: &'static str,
    },
    /// The database moved on since the base and the committed sessions conflict
    /// with this batch the way `core.dll` refuses a `SAVEWORK`: 561 a name
    /// taken, 562 an element changed here but deleted there, 590 deleted here
    /// but changed there (or a refno inserted here that is already there and
    /// could not be re-minted). Nothing was written.
    #[error("merge refused by {} conflict(s): {}", .0.len(), MergeConflict::summary(.0))]
    Conflicts(Vec<MergeConflict>),
    /// The database moved on since the base and both sides changed the same
    /// attribute, owner or reference list of an element, and the transaction
    /// was to refuse rather than break the tie ([`OnClash::Refuse`], the
    /// default). Nothing was written; [`Transaction::with_on_clash`] takes the
    /// writer's side instead.
    #[error("merge refused by {} clash(es): {}", .0.len(), MergeClash::summary(.0))]
    Clashes(Vec<MergeClash>),
}

impl From<WriteError> for TransactionError {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Spatial(error) => Self::Spatial(error),
            error => Self::Write(error),
        }
    }
}

/// What [`Transaction::commit_reporting`] says about a commit beyond the
/// [`CommitReport`] the write path returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionCommit {
    pub report: CommitReport,
    /// The session the transaction was opened at.
    pub base_sesno: u32,
    /// The newest session the batch was merged onto, when the database had
    /// moved on since the base; `None` when it was written straight on top of
    /// the base.
    pub merged_onto: Option<u32>,
    /// `(the refno the insert was given, the refno it was written as)` for
    /// every insert whose number was taken by the latest index or bucket counter.
    pub reminted: Vec<(RefNo, RefNo)>,
    /// Whether the page-0 write found yet another session committed after the
    /// staging and the batch was staged a second time on the new latest.
    pub retried_after_move: bool,
    pub spatial: SpatialReport,
}

/// Where a member goes in its owner's list — the positions `REORDER` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberPosition {
    /// At the end of the list (where an insert puts a new element).
    Last,
    /// At the front.
    First,
    /// Directly after this member, which must be in the list.
    After(RefNo),
    /// Directly before this member, which must be in the list.
    Before(RefNo),
}

/// One queued member-list change, applied at stage time in registration order.
#[derive(Debug, Clone, Copy)]
enum MemberOp {
    /// Put `member` into `owner`'s list at `at`. `reference` says the owner is a
    /// reference-list noun and the caller means its list (a child insert under
    /// such an owner changes nothing).
    Add {
        owner: RefNo,
        member: RefNo,
        at: MemberPosition,
        reference: bool,
    },
    /// Take `member` out of `owner`'s list.
    Remove {
        owner: RefNo,
        member: RefNo,
        reference: bool,
    },
}

/// Preserve global application order, but inspect only one owner's pending
/// operations when walking a subtree. Cancelled owners leave no live slots.
#[derive(Default)]
struct MemberOps {
    ordered: Vec<Option<MemberOp>>,
    by_owner: HashMap<RefNo, Vec<usize>>,
}

impl MemberOps {
    fn push(&mut self, op: MemberOp) {
        let (MemberOp::Add { owner, .. } | MemberOp::Remove { owner, .. }) = op;
        self.by_owner.entry(owner).or_default().push(self.ordered.len());
        self.ordered.push(Some(op));
    }

    fn for_owner(&self, owner: RefNo) -> impl DoubleEndedIterator<Item = &MemberOp> {
        self.by_owner.get(&owner).into_iter().flatten().filter_map(|&i| self.ordered[i].as_ref())
    }

    fn discard_owner(&mut self, owner: RefNo) {
        if let Some(indices) = self.by_owner.remove(&owner) {
            for i in indices {
                self.ordered[i] = None;
            }
        }
    }
}

/// Only drafts touched since the previous lookup need classification. GPREF
/// values and group members are always re-read from the current transaction.
#[derive(Default)]
struct PendingReferences {
    dirty: Vec<RefNo>,
    items: HashSet<RefNo>,
    lists: HashSet<RefNo>,
}

/// A batch of element writes against the newest session of one database.
///
/// Held open with the schema's [`TemplateProvider`], which it needs to build a
/// new element's default record, to place values by descriptor, and to keep the
/// keyed tables. Reads the base session lazily for the records an update, a
/// rename, a delete or an owner-membership change touches.
pub struct Transaction<'a> {
    savepoint: Option<Box<instruction::Instruction>>,
    // Work sessions trace each resolved operand, including reference attributes.
    work_operands: Option<Vec<RefNo>>,
    widen_compact_on_edit: bool,
    pinned_identity: Option<String>,
    pub(super) batch_checks: super::integrity::BatchChecks,
    path: PathBuf,
    engine: ReadOnlyEngine,
    templates: &'a mut TemplateProvider,
    text_format: TextFormat,
    /// Only IDs in this list reach staging. Cancelled inserts stay in `writes`
    /// as deleted so later operations cannot use their IDs.
    order: Vec<RefNo>,
    writes: HashMap<RefNo, ElementWrite>,
    names: Vec<NamedEdit>,
    /// Owner member-list changes, applied at stage time so an owner-only update
    /// lands after the child inserts that name it — the order the primitive path
    /// writes in, which keeps a new element's tail blocks (and hunks) where a
    /// hand-written batch would put them.
    member_ops: MemberOps,
    pending_refs: PendingReferences,
    cancelled_inserts: HashSet<RefNo>,
    /// Elements [`Transaction::reorder`] moved within their owner's list.
    reordered: Vec<RefNo>,
    /// New branches whose pending non-carrier child was cancelled before staging.
    cancelled_member_owners: HashSet<RefNo>,
    /// Per-extent (`word0`) next `word1` to hand out; seeded from the base.
    allocator: super::alloc::Allocator,
    /// Page 0's `ACCMOD` is 1 (`ACCESS Multiwrite`): new elements are numbered
    /// in the session's bucket.
    multiwrite: bool,
    /// E3D's dictionary limits, applied by [`Transaction::set`] when given.
    dictionary: Option<&'a Dictionary>,
    /// The session the batch is relative to: the one `engine` reads.
    base_sesno: u32,
    /// What a merge does where both sides changed the same thing.
    on_clash: OnClash,
    spatial_policy: SpatialPolicy,
    spatial_given: std::collections::HashMap<RefNo, WorldAabb>,
    spatial_fallback: std::collections::HashMap<RefNo, Vec<super::spamap::SpamapFallback>>,
    spatial_preserved: HashSet<RefNo>,
    catalogue: Option<std::rc::Rc<CatalogueSource>>,
    /// Read on the first [`Transaction::delete`].
    secondary: Option<SecondaryIndex>,
}

/// What in the base session holds an element by reference without owning it:
/// the `GPITEM`s of each `GPREF` target, and the elements whose member list
/// is a reference list (`GROU`).
#[derive(Default)]
struct SecondaryIndex {
    gpref: HashMap<RefNo, Vec<RefNo>>,
    lists: Vec<RefNo>,
}

struct PreparedBatch<'a> {
    widen_compact_on_edit: bool,
    pinned_identity: Option<String>,
    batch_checks: super::integrity::BatchChecks,
    path: PathBuf,
    base_sesno: u32,
    on_clash: OnClash,
    spatial_policy: SpatialPolicy,
    spatial_given: std::rc::Rc<std::collections::HashMap<RefNo, WorldAabb>>,
    spatial_fallback: std::rc::Rc<std::collections::HashMap<RefNo, Vec<super::spamap::SpamapFallback>>>,
    spatial_preserved: HashSet<RefNo>,
    catalogue: Option<std::rc::Rc<CatalogueSource>>,
    templates: &'a mut TemplateProvider,
    elements: Vec<ElementWrite>,
    /// Minted IDs whose inserts vanished from the final batch (X5 V3a/b).
    cancelled: Vec<RefNo>,
    /// IDs given or reserved by the caller. These are never minted on retry.
    reserved: HashSet<RefNo>,
    names: Vec<NamedEdit>,
    base_engine: ReadOnlyEngine,
    dictionary: Option<&'a Dictionary>,
    reordered: Vec<RefNo>,
    /// Page 0's `ACCMOD` is 1: new extents get their page-1 entries (AF-60).
    multiwrite: bool,
}

impl<'a> Transaction<'a> {
    /// Open a transaction on `path`'s newest session with the schema at hand —
    /// [`Transaction::open_at`] with [`SessionSelector::Latest`].
    pub fn open(
        path: impl AsRef<Path>,
        templates: &'a mut TemplateProvider,
    ) -> Result<Self, TransactionError> {
        Self::open_at(path, SessionSelector::Latest, templates)
    }

    /// Open a single database for the typed business editing API. Pin its
    /// identity while opening and apply the same topology and target checks as
    /// ordinary batches. Raw draft callbacks remain a trusted import surface.
    pub fn open_managed_at(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
        templates: &'a mut TemplateProvider,
    ) -> Result<Self, TransactionError> {
        let path = path.as_ref();
        let error = |detail: String| TransactionError::Integrity { detail };
        let guard = super::equipment::storage::reader(path).map_err(|e| error(e.to_string()))?;
        super::pages::ensure_no_pending(path).map_err(|e| error(e.to_string()))?;
        super::pages::ensure_single_extent(path).map_err(|e| error(e.to_string()))?;
        let mut tx = Self::open_at(path, at, templates)?;
        tx.pin_file_identity(super::equipment::storage::file_id(&guard).map_err(|e| error(e.to_string()))?);
        tx.batch_checks.managed = true;
        tx.batch_checks.direct = true;
        Ok(tx)
    }

    /// Include another visible design DB in final inbound and reference checks.
    /// The peer is read under a lock, and never written by this transaction.
    pub fn bind_design_peer(&mut self, dbno: u32, path: &Path) {
        self.batch_checks.mount(dbno, path);
    }

    fn protect_edit(&mut self, id: RefNo) -> Result<(), TransactionError> {
        if self.batch_checks.direct {
            // Resolve missing and deleted objects before converting topology
            // violations, so callers keep their original typed errors.
            self.draft_noun(id, "edited")?;
            super::integrity::protect(self, id).map_err(|detail| TransactionError::Integrity { detail })?;
        }
        Ok(())
    }

    fn protect_new_owner(&mut self, id: RefNo) -> Result<(), TransactionError> {
        if self.batch_checks.direct && self.noun_of(id)? == e3d_attlib::db1_hash("BRAN") {
            self.protect_edit(id)?;
        }
        Ok(())
    }

    /// Open a transaction on the session `at` selects — the **base** every
    /// edit is relative to and every read (`update`, `set`, `delete`, an owner
    /// read for its member list) comes from. A commit onto a database whose
    /// newest session is no longer the base is a merge (module docs).
    ///
    /// Pins the base index and reads page 1. Confirmed ordering defers each
    /// extent's maximum lookup to its first allocation; pending ordering
    /// preserves the eager scan. See [`Self::allocation_basis`].
    pub fn open_at(
        path: impl AsRef<Path>,
        at: impl Into<SessionSelector>,
        templates: &'a mut TemplateProvider,
    ) -> Result<Self, TransactionError> {
        let path = path.as_ref().to_path_buf();
        let mut engine = ReadOnlyEngine::open_at(&path, at)?;
        let base_sesno = engine.session().sesno;
        let text_format = engine.text_format();
        let allocator = super::alloc::Allocator::open(&mut engine)?;
        let multiwrite = engine.descriptor().unparsed.bytes().get(16..20) == Some(&1u32.to_be_bytes()[..]);
        Ok(Self {
            path,
            engine,
            templates,
            text_format,
            savepoint: None,
            work_operands: None,
            order: Vec::new(),
            writes: HashMap::new(),
            names: Vec::new(),
            member_ops: MemberOps::default(),
            pending_refs: PendingReferences::default(),
            cancelled_inserts: HashSet::new(),
            reordered: Vec::new(),
            cancelled_member_owners: HashSet::new(),
            allocator,
            multiwrite,
            dictionary: None,
            base_sesno,
            on_clash: OnClash::Refuse,
            spatial_policy: SpatialPolicy::Require,
            spatial_given: std::collections::HashMap::new(),
            spatial_fallback: std::collections::HashMap::new(),
            spatial_preserved: HashSet::new(),
            catalogue: None,
            secondary: None,
            batch_checks: Default::default(),
            pinned_identity: None,
            widen_compact_on_edit: false,
        })
    }

    /// The `WORL` element of the opened base session, if indexed.
    pub fn world(&mut self) -> Result<Option<RefNo>, TransactionError> {
        Ok(self.engine.world()?.map(|view| view.header().refno))
    }

    /// Opt into descriptor-based widening on the first modification.
    /// This is for controlled, single-extent compatibility work. A concurrent
    /// commit requires a fresh transaction rather than a mixed-layout merge.
    pub fn with_compact_widening(mut self) -> Self {
        self.widen_compact_on_edit = true;
        self
    }

    fn normalize_old_draft(
        draft: &mut RecordDraft,
        templates: &mut TemplateProvider,
    ) -> Result<(), TransactionError> {
        if draft.implicit()[10] & crate::record::template::WIDE_LAYOUT_FLAG == 0 {
            let t = templates
                .template_for(draft.noun_hash)?
                .ok_or(TransactionError::NoTemplate { noun: draft.noun_hash })?;
            draft.widen_compact(t).map_err(|e| TransactionError::Integrity {
                detail: e.to_string(),
            })?;
        }
        Ok(())
    }

    fn widen_if_needed(&mut self, mut draft: RecordDraft) -> Result<RecordDraft, TransactionError> {
        if self.widen_compact_on_edit {
            Self::normalize_old_draft(&mut draft, self.templates)?;
        }
        Ok(draft)
    }

    /// Whether `refno` exists in this transaction's live state (pending insert/update
    /// or untouched base element not deleted in this transaction).
    pub fn contains(&mut self, refno: RefNo) -> Result<bool, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(_) | ElementWrite::Update(_)) => Ok(true),
            Some(ElementWrite::Delete(_)) => Ok(false),
            None => Ok(self.engine.find_element(refno)?.is_some()),
        }
    }

    pub(crate) fn is_known_refno(&mut self, refno: RefNo) -> Result<bool, TransactionError> {
        match self.writes.get(&refno) {
            Some(_) => Ok(true),
            None => Ok(self.engine.find_element(refno)?.is_some()),
        }
    }

    /// Resolve an element `NAME` against the transaction's live state: pending
    /// inserts, renames, `set("NAME", ...)` and deletes take precedence over the
    /// base `NAME` table.
    pub fn find_by_name(&mut self, name: &str) -> Result<Option<RefNo>, TransactionError> {
        Self::resolve_name_in(
            &mut self.engine,
            self.text_format,
            &self.names,
            &self.writes,
            name,
        )
    }

    fn resolve_pending_name(
        names: &[NamedEdit],
        text_format: TextFormat,
        name: &str,
    ) -> Option<Option<RefNo>> {
        let key = crate::index::named::encode_name_as(name, text_format).ok()?;
        if let Some(last_insert) = names
            .iter()
            .rev()
            .find(|edit| edit.key == key && edit.kind == NamedEditKind::Insert)
        {
            return Some(Some(last_insert.refno));
        }
        if names
            .iter()
            .any(|edit| edit.key == key && edit.kind == NamedEditKind::Delete)
        {
            return Some(None);
        }
        None
    }

    fn resolve_name_in(
        engine: &mut ReadOnlyEngine,
        text_format: TextFormat,
        names: &[NamedEdit],
        writes: &HashMap<RefNo, ElementWrite>,
        name: &str,
    ) -> Result<Option<RefNo>, TransactionError> {
        if let Some(resolved) = Self::resolve_pending_name(names, text_format, name) {
            return Ok(resolved);
        }
        let Some(refno) = engine.find_by_name(name)? else {
            return Ok(None);
        };
        if matches!(writes.get(&refno), Some(ElementWrite::Delete(_))) {
            return Ok(None);
        }
        Ok(Some(refno))
    }

    /// Database number from the descriptor of the opened file.
    pub fn dbno(&self) -> u32 {
        self.engine.descriptor().db_mark
    }

    /// The session this transaction was opened at — what its edits are
    /// relative to, and the `BASESN` a merged commit records.
    pub fn base_sesno(&self) -> u32 {
        self.base_sesno
    }

    /// Snapshot and first-number evidence; extent rows appear on first allocation.
    pub fn allocation_basis(&self) -> &super::AllocationBasis {
        &self.allocator.basis
    }

    /// What a merged commit does where this batch and the committed sessions
    /// changed the same attribute, owner or reference list of an element:
    /// [`OnClash::Refuse`] (the default) refuses the commit with the list of
    /// clashes and writes nothing; [`OnClash::WriterWins`] takes this batch's
    /// value, as `core.dll`'s plain `SAVEWORK` does.
    pub fn with_on_clash(mut self, on_clash: OnClash) -> Self {
        self.on_clash = on_clash;
        self
    }

    /// Select how missing World_AABB values are handled when staging.
    pub fn with_spatial(mut self, policy: SpatialPolicy) -> Self {
        self.spatial_policy = policy;
        self
    }

    pub(crate) fn preserve_existing_spamap(&mut self, refno: RefNo) {
        self.remember_spatial(refno);
        self.spatial_preserved.insert(refno);
    }

    /// Mount one read-only catalogue database for branch SPAMAP planning
    /// (requirements 6.1, 6.4, 6.6).
    ///
    /// Canonicalized duplicates return the existing mount without reopening the
    /// file. Any failure (`NotFound`, `NotOpenable`, `SameAsDesign`) leaves the
    /// mounted catalogue set and the rest of the transaction untouched.
    pub fn mount_catalogue(
        &mut self,
        path: impl AsRef<Path>,
        schema: &SchemaPack,
    ) -> Result<&CatalogueMount, TransactionError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(SpatialError::Catalogue(CatalogueMountError::NotFound {
                path: path.to_path_buf(),
            })
            .into());
        }
        let canonical = std::fs::canonicalize(path).map_err(|error| {
            SpatialError::Catalogue(CatalogueMountError::NotOpenable {
                path: path.to_path_buf(),
                detail: error.to_string(),
            })
        })?;
        let design_canonical = std::fs::canonicalize(&self.path).map_err(|error| {
            SpatialError::Catalogue(CatalogueMountError::NotOpenable {
                path: self.path.clone(),
                detail: error.to_string(),
            })
        })?;
        if canonical == design_canonical {
            return Err(SpatialError::Catalogue(CatalogueMountError::SameAsDesign {
                path: path.to_path_buf(),
            })
            .into());
        }
        match &mut self.catalogue {
            None => {
                let mut source =
                    CatalogueSource::new(schema).map_err(SpatialError::Catalogue)?;
                source.mount(path).map_err(SpatialError::Catalogue)?;
                self.catalogue = Some(std::rc::Rc::new(source));
            }
            Some(rc) => {
                let source = std::rc::Rc::get_mut(rc)
                    .expect("Transaction owns its CatalogueSource uniquely before staging");
                source.mount(path).map_err(SpatialError::Catalogue)?;
            }
        }
        let mounts = self.catalogues();
        let index = mounts
            .iter()
            .position(|mount| mount.canonical == canonical)
            .expect("successful mount is present in mounts");
        Ok(&mounts[index])
    }

    /// The mounted catalogue databases, in mount order.
    pub fn catalogues(&self) -> &[CatalogueMount] {
        self.catalogue
            .as_deref()
            .map_or(&[], CatalogueSource::mounts)
    }

    /// Provide or replace the World_AABB used for `refno` during spatial planning.
    pub fn set_aabb(&mut self, refno: RefNo, aabb_mm: [f64; 6]) -> Result<(), TransactionError> {
        let aabb = WorldAabb::from_mm(aabb_mm).map_err(|error| {
            let axis = match error {
                crate::spatial::InvalidAabb::NotFinite { axis }
                | crate::spatial::InvalidAabb::MinAboveMax { axis, .. } => axis,
            };
            SpatialError::InvalidAabb { refno, axis }
        })?;
        let noun = self.draft_noun(refno, "set AABB")?;
        let is_geometric = matches!(crate::spatial::rules::imap_of(noun), 1 | 5 | 7)
            || crate::spatial::rules::records_its_members(noun)
            || match self.owner_of(refno)? {
                Some(owner) if owner.is_valid() => self
                    .draft_noun(owner, "set AABB")
                    .is_ok_and(crate::spatial::rules::records_its_members),
                _ => false,
            };
        if !is_geometric {
            return Err(SpatialError::NotGeometric { refno, noun }.into());
        }
        self.protect_edit(refno)?;
        self.remember_spatial(refno);
        self.spatial_given.insert(refno, aabb);
        Ok(())
    }

    /// Supply fallback SPAMAP entries from a dumped element stream for `refno`.
    ///
    /// Confirmed spatial rules still run first during planning; entries passed
    /// here are encoded via confirmed `MAPKEY` rules only where confirmed rules
    /// cannot compute the element or entry on their own.
    pub fn set_spamap_fallback(
        &mut self,
        refno: RefNo,
        entries: Vec<(u32, [f64; 6], u32)>,
    ) -> Result<(), TransactionError> {
        let noun = self.draft_noun(refno, "set SPAMAP fallback")?;
        let spamap_hash = crate::index::SPAMAP_NAME_HASH;
        let max_slots = self
            .templates
            .template_for(noun)?
            .and_then(|t| t.attrs.iter().find(|a| a.hash == spamap_hash))
            .map_or(1024usize, |attr| {
                if attr.wide.location.word_offset() != 0 {
                    attr.wide.storage_words as usize
                } else if attr.logical_count != 0 {
                    attr.logical_count as usize
                } else {
                    1024
                }
            });
        let mut parsed = Vec::with_capacity(entries.len());
        for (k, aabb_mm, flags) in entries {
            if k as usize >= max_slots {
                return Err(SpatialError::UndecodableAttr {
                    refno,
                    name: format!("SPAMAP k={k} exceeds slot capacity ({max_slots})"),
                    hash: spamap_hash,
                }
                .into());
            }
            let aabb = WorldAabb::from_mm(aabb_mm).map_err(|error| {
                let axis = match error {
                    crate::spatial::InvalidAabb::NotFinite { axis }
                    | crate::spatial::InvalidAabb::MinAboveMax { axis, .. } => axis,
                };
                SpatialError::InvalidAabb { refno, axis }
            })?;
            parsed.push(super::spamap::SpamapFallback { k, aabb, flags });
        }
        parsed.sort_by_key(|entry| entry.k);
        parsed.dedup_by_key(|entry| entry.k);
        self.remember_spatial(refno);
        self.spatial_fallback.insert(refno, parsed);
        Ok(())
    }

    /// Apply E3D's dictionary to every [`Transaction::set`] / [`Transaction::set_hunk`]: an attribute the
    /// dictionary does not know is refused as E3D refuses it, a text is held
    /// to the dictionary's character count as well as the template's byte
    /// capacity, an array to its element count, a set-once attribute to one
    /// setting, a pseudo attribute to none (see [`super::dictionary`]).
    /// Without one, `set` checks only what the template says.
    pub fn with_dictionary(mut self, dictionary: &'a Dictionary) -> Self {
        self.dictionary = Some(dictionary);
        self
    }

    /// The header `FORMAT` reading text on this database is stored under, for a
    /// caller placing a text value.
    pub fn text_format(&self) -> TextFormat {
        self.text_format
    }

    /// Set attribute `name` of `refno` from its textual form — `"DESC"` to
    /// `"反应堆厂房"`, `"POS"` to `"1000 2000 3000"`, `"LOCK"` to `"true"`,
    /// `"SPRE"` to `"/A3B-SPEC"` or `"=13244/108564"`, `"ROKEYS"` to `"K1|K2"`,
    /// anything to `"unset"` ([`super::value`] has the table). The element may
    /// be one inserted in this transaction. The name is resolved on the noun's
    /// template (`UnknownAttribute` when it is not there), the text read into
    /// the shape the descriptor stores (`Value` when it cannot be), the value
    /// checked against the dictionary when one was given
    /// ([`Transaction::with_dictionary`]), then placed as
    /// [`RecordDraft::set_attribute`] places it — so the template's own
    /// capacity check applies as well. `NAME` goes through
    /// [`Transaction::rename`], keeping the `NAME` table in step.
    pub fn set(&mut self, refno: RefNo, name: &str, value: &str) -> Result<(), TransactionError> {
        self.set_stored(refno, name, value, false)
    }

    /// [`Transaction::set`], with the value stored **out of the record** as a
    /// hunk (storage types 20–23): a text as type 22, a real array as 21, an
    /// integer array as 20, a string list as 23 — what `core.dll` does on its
    /// own for a value past `HUNK_THRESHOLD_WORDS`, and what the E3D gate asks
    /// E3D to read back (`tools/e3d/write_gate.ps1` Q3 / Q4b). The name, the
    /// text and the dictionary are handled exactly as `set` handles them; the
    /// placing goes through [`RecordDraft::set_text_hunk`] and its siblings
    /// instead of [`RecordDraft::set_attribute`]. Refused as
    /// [`TransactionError::NotAHunk`]: a value of any other shape (a scalar, a
    /// reference, `unset` — use `set`), `NAME`, and an attribute with an
    /// implicit slot, which E3D reads instead of the explicit stream the
    /// hunk's directory entry sits in. An array past the descriptor's count
    /// is refused as an inline one is.
    pub fn set_hunk(
        &mut self,
        refno: RefNo,
        name: &str,
        value: &str,
    ) -> Result<(), TransactionError> {
        self.set_stored(refno, name, value, true)
    }

    /// Set attribute `name` of `refno` to a pre-parsed [`DescriptorValue`].
    ///
    /// Shares attribute lookup, dictionary enforcement, `NAME` table updates,
    /// `FORMAT` handling, and staging diff generation with [`Transaction::set`],
    /// without parsing from text.
    pub fn set_value(
        &mut self,
        refno: RefNo,
        name: &str,
        value: &DescriptorValue,
    ) -> Result<(), TransactionError> {
        let (template, attr) = self.resolve_attr_for_set(refno, name)?;
        self.apply_resolved_value(refno, name, &template, &attr, value, false, None)
    }

    fn set_stored(
        &mut self,
        refno: RefNo,
        name: &str,
        value: &str,
        hunk: bool,
    ) -> Result<(), TransactionError> {
        if !hunk
            && name.eq_ignore_ascii_case("SITEM")
            && self.draft_noun(refno, "set")? == e3d_attlib::db1_hash("GPITEM")
        {
            return self.set_sitem(refno, value);
        }
        let (template, attr) = self.resolve_attr_for_set(refno, name)?;
        let parsed = self.parse_for(&attr, name, value)?;
        self.apply_resolved_value(refno, name, &template, &attr, &parsed, hunk, Some(value))
    }

    /// The value `value` reads as for attribute `name` of `refno`, as
    /// [`Transaction::set`] reads it, without setting anything.
    pub(crate) fn parse_attr_value(
        &mut self,
        refno: RefNo,
        name: &str,
        value: &str,
    ) -> Result<DescriptorValue, TransactionError> {
        let (_, attr) = self.resolve_attr_for_set(refno, name)?;
        self.parse_for(&attr, name, value)
    }

    fn parse_for(
        &mut self,
        attr: &TemplateAttr,
        name: &str,
        value: &str,
    ) -> Result<DescriptorValue, TransactionError> {
        {
            let engine = &mut self.engine;
            let text_format = self.text_format;
            let names = &self.names;
            let writes = &self.writes;
            parse_value(attr, value, &mut |named: &str| {
                Self::resolve_name_in(engine, text_format, names, writes, named)
                    .map_err(|e| e.to_string())
            })
        }
        .map_err(|source| TransactionError::Value {
            name: name.to_string(),
            input: value.to_string(),
            source,
        })
    }

    /// Sets `UNIPAR` dimension units during a stream `load`, bypassing the
    /// interactive [`Dictionary`] (which omits `UNIPAR`, as E3D writes it
    /// alongside `DESP` rather than letting `UNIPAR` be assigned directly).
    pub fn set_unipar(&mut self, refno: RefNo, value: &str) -> Result<(), TransactionError> {
        let (template, attr) = self.resolve_attr_for_set(refno, "UNIPAR")?;
        let parsed = parse_value(&attr, value, &mut |_| Ok(None)).map_err(|source| {
            TransactionError::Value {
                name: "UNIPAR".to_string(),
                input: value.to_string(),
                source,
            }
        })?;
        let format = self.text_format;
        let draft = self.draft_mut(refno, "set")?;
        super::attr::set_attribute(draft, &template, attr.hash, &parsed, format)?;
        Ok(())
    }

    fn check_uda_target(hash: u32, type_code: u16) -> Result<(), TransactionError> {
        if hash <= crate::record::explicit::UDA_HASH_THRESHOLD {
            return Err(TransactionError::InvalidUda {
                hash,
                type_code,
                reason: "hash is not in the UDA range",
            });
        }
        if crate::record::hunk::is_hunk_type(type_code >> 10) {
            return Err(TransactionError::InvalidUda {
                hash,
                type_code,
                reason: "hunk UDAs cannot be written inline",
            });
        }
        Ok(())
    }

    /// Writes an inline text UDA directly into `refno`'s explicit stream under
    /// this database's `TextFormat`.
    pub fn set_text_uda(
        &mut self,
        refno: RefNo,
        hash: u32,
        type_code: u16,
        value: &str,
    ) -> Result<(), TransactionError> {
        Self::check_uda_target(hash, type_code)?;
        if !matches!(type_code, 0x3C00 | 0x2800) {
            return Err(TransactionError::InvalidUda {
                hash,
                type_code,
                reason: "expected text UDA type code (0x3C00 or 0x2800)",
            });
        }
        let format = self.text_format;
        let bytes = crate::record::text::encode_as(value, format)
            .map_err(|source| AttributeWriteError::Text { hash, source })?;
        let mut words = Vec::with_capacity(1 + bytes.len().div_ceil(4));
        words.push(bytes.len() as u32);
        words.extend(crate::record::text::pack_words(&bytes));
        let draft = self.draft_mut(refno, "set UDA")?;
        draft.set_explicit_words_checked(hash, type_code, words)?;
        Ok(())
    }

    /// Writes raw words of a non-text inline UDA directly into `refno`'s
    /// explicit stream.
    pub fn set_raw_uda(
        &mut self,
        refno: RefNo,
        hash: u32,
        type_code: u16,
        words: Vec<u32>,
    ) -> Result<(), TransactionError> {
        Self::check_uda_target(hash, type_code)?;
        let draft = self.draft_mut(refno, "set UDA")?;
        draft.set_explicit_words_checked(hash, type_code, words)?;
        Ok(())
    }

    fn resolve_attr_for_set(
        &mut self,
        refno: RefNo,
        name: &str,
    ) -> Result<(NounTemplate, TemplateAttr), TransactionError> {
        let noun = self.draft_noun(refno, "set")?;
        let template = self
            .templates
            .template_for(noun)?
            .ok_or(TransactionError::NoTemplate { noun })?
            .clone();
        let hash = e3d_attlib::db1_hash(name);
        let attr = template
            .attrs
            .iter()
            .find(|attr| attr.hash == hash)
            .ok_or_else(|| TransactionError::UnknownAttribute {
                noun,
                name: name.to_string(),
            })?
            .clone();
        Ok((template, attr))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_resolved_value(
        &mut self,
        refno: RefNo,
        name: &str,
        template: &NounTemplate,
        attr: &TemplateAttr,
        value: &DescriptorValue,
        hunk: bool,
        raw_input: Option<&str>,
    ) -> Result<(), TransactionError> {
        if self.batch_checks.direct {
            if super::integrity::touches_geometry(name) {
                self.protect_edit(refno)?;
            }
            super::integrity::qualify_value(self, refno, name, value)
                .map_err(|detail| TransactionError::Integrity { detail })?;
        }
        if let Some(operands) = &mut self.work_operands {
            match value {
                DescriptorValue::RefNo(id) => operands.push(*id),
                DescriptorValue::RefNoArray(ids) => operands.extend_from_slice(ids),
                _ => {}
            }
        }
        if let Some(dictionary) = self.dictionary {
            let already_set = self.attribute_is_set(refno, attr)?;
            dictionary.check(attr.hash, name, value, already_set)?;
        }
        if hunk {
            return self.set_as_hunk(refno, name, attr, value);
        }
        if attr.hash == e3d_attlib::db1_hash("NAME") {
            return match value {
                DescriptorValue::Text(new_name) => {
                    self.set_name_to(refno, template, Some(new_name))
                }
                DescriptorValue::Unset => self.set_name_to(refno, template, None),
                other => match raw_input {
                    Some(input) => Err(TransactionError::Value {
                        name: name.to_string(),
                        input: input.to_string(),
                        source: ValueParseError::Token {
                            token: format!("{other:?}"),
                            expected: "a name",
                        },
                    }),
                    None => Err(AttributeWriteError::TypeMismatch {
                        hash: attr.hash,
                        storage_type: attr.storage_type_code,
                        shape: "a text",
                        given: super::attr::value_name(other),
                    }
                    .into()),
                },
            };
        }
        let units = self.design_parameter_units(name, template, attr, value, raw_input)?;
        let format = self.text_format;
        let draft = self.draft_mut(refno, "set")?;
        if let Some((unipar, units)) = units {
            super::attr::set_attribute(draft, template, unipar, &units, format)?;
        }
        super::attr::set_attribute(draft, template, attr.hash, value, format)?;
        Ok(())
    }

    /// The `UNIPAR` E3D 3.1 writes along with a `DESP` of n values: one unit
    /// word per value, `NONE` for a number given without a unit, set just
    /// before `DESP` so that a record gaining both carries `UNIPAR DESP`
    /// (AF-6, parity case `attrs/desp-real-array`). Across the installed
    /// corpus every record holding both has as many units as parameters. A
    /// value typed with a unit is refused: the corpus stores dimension words
    /// (`DIST`, `ANGL`, ...) there, and how E3D maps a unit to one is not
    /// measured.
    fn design_parameter_units(
        &self,
        name: &str,
        template: &NounTemplate,
        attr: &TemplateAttr,
        value: &DescriptorValue,
        raw_input: Option<&str>,
    ) -> Result<Option<(u32, DescriptorValue)>, TransactionError> {
        let unipar = e3d_attlib::db1_hash("UNIPAR");
        let has_unipar = template
            .attrs
            .iter()
            .any(|a| a.hash == unipar && a.authoritative);
        if attr.hash != e3d_attlib::db1_hash("DESP") || !has_unipar {
            return Ok(None);
        }
        let values = match value {
            DescriptorValue::Unset => return Ok(Some((unipar, DescriptorValue::Unset))),
            DescriptorValue::RealArray(values) if values.is_empty() => {
                return Ok(Some((unipar, DescriptorValue::Unset)));
            }
            DescriptorValue::RealArray(values) => values,
            _ => return Ok(None),
        };
        if let Some(input) = raw_input {
            let with_unit = input
                .split(|c: char| c.is_whitespace() || c == ',')
                .find(|item| item.ends_with("mm") || item.ends_with("deg"));
            if let Some(token) = with_unit {
                return Err(TransactionError::Value {
                    name: name.to_string(),
                    input: input.to_string(),
                    source: ValueParseError::Token {
                        token: token.to_string(),
                        expected: "a design parameter without a unit",
                    },
                });
            }
        }
        let none = e3d_attlib::db1_hash("NONE");
        Ok(Some((unipar, DescriptorValue::WordArray(vec![none; values.len()]))))
    }

    /// Place a parsed value as a hunk ([`Transaction::set_hunk`]): the shape
    /// picks the hunk type, the descriptor's count bounds an array as
    /// [`super::attr::set_attribute`] bounds an inline one.
    fn set_as_hunk(
        &mut self,
        refno: RefNo,
        name: &str,
        attr: &crate::record::template::TemplateAttr,
        value: &DescriptorValue,
    ) -> Result<(), TransactionError> {
        let refuse = |reason: &'static str| TransactionError::NotAHunk {
            name: name.to_string(),
            reason,
        };
        if attr.hash == e3d_attlib::db1_hash("NAME") {
            return Err(refuse(
                "NAME is the record's name and the NAME table's key; it is set inline",
            ));
        }
        if attr.wide.location.word_offset() != 0 {
            return Err(refuse("the attribute has an implicit slot, which E3D reads instead of the explicit stream"));
        }
        let count = match value {
            DescriptorValue::Text(text) => text.len(),
            DescriptorValue::RealArray(reals) => reals.len(),
            DescriptorValue::IntArray(ints) => ints.len(),
            DescriptorValue::TextList(items) => items.len(),
            _ => return Err(refuse(
                "only a text, a real array, an integer array or a string list is stored as a hunk",
            )),
        };
        if attr.logical_count != 0
            && count > attr.logical_count as usize
            && !matches!(value, DescriptorValue::TextList(_))
        {
            return Err(AttributeWriteError::TooManyElements {
                hash: attr.hash,
                count,
                max: attr.logical_count,
            }
            .into());
        }
        let format = self.text_format;
        let draft = self.draft_mut(refno, "set")?;
        match value {
            DescriptorValue::Text(text) => draft.set_text_hunk(attr.hash, text, format)?,
            DescriptorValue::RealArray(reals) => draft.set_real_array_hunk(attr.hash, reals)?,
            DescriptorValue::IntArray(ints) => draft.set_int_array_hunk(attr.hash, ints)?,
            DescriptorValue::TextList(items) => {
                draft.set_text_list_hunk(attr.hash, items, format)?
            }
            _ => unreachable!("the shape was checked above"),
        }
        Ok(())
    }

    /// A fresh `word1` in `word0`'s extent, past every one seen at open and
    /// every one handed out since.
    fn allocate(&mut self, word0: u32) -> Result<RefNo, TransactionError> {
        // A Multiwrite database numbers a new element in the bucket the
        // session claims at its first NEW, whatever extent the owner is in
        // (AF-60, AF-61, `docs/evidence/2026-12-07-b3-new-extent.md`).
        if self.multiwrite {
            if let Some(bucket) = self.allocator.session_bucket()? {
                return self.allocator.allocate(&mut self.engine, bucket);
            }
        }
        // Not Multiwrite, or no bucket table to read: the owner's extent, and
        // for the primary extent the first growing one (AF-10's reading, kept
        // where the bucket rule is not measured).
        let word0 = if word0 == self.engine.descriptor().primary_extent_ref {
            self.allocator.first_growing_extent().unwrap_or(word0)
        } else {
            word0
        };
        self.allocator.allocate(&mut self.engine, word0)
    }

    /// Insert a new element of `noun` under `owner`, built from the noun's
    /// default record and then handed to `build` for its values. The element
    /// is added to `owner`'s member list (unless `owner` is a reference-list
    /// noun, whose members `build` sets on the owner itself), and `name`, when
    /// given, is stored as its `NAME` and filed in the `NAME` table. Returns
    /// the refno it was given. An owner deleted in this transaction is refused
    /// at once (`OwnerDeleted`); one that is not in the base is found out at
    /// staging, when its member list is read (`NotFound`).
    pub fn insert(
        &mut self,
        owner: RefNo,
        noun: u32,
        name: Option<&str>,
        build: impl FnOnce(&mut RecordDraft, &NounTemplate) -> Result<(), TransactionError>,
    ) -> Result<RefNo, TransactionError> {
        self.protect_new_owner(owner)?;
        let template = self.insert_template(owner, noun)?;
        self.remember_allocation();
        let refno = self.allocate(owner.word0)?;
        self.insert_as(owner, refno, template, name, build)
    }

    /// [`Transaction::insert`] with the refno given instead of minted: for a
    /// rewrite or a migration that keeps its numbers. The refno must be in an
    /// extent of this database and must not be an element of the base or of
    /// this batch (`ForeignRefno`, `RefnoTaken`). Page 1's counters are
    /// raised past it at commit like past a minted one, and a later minted
    /// refno never takes it.
    pub fn insert_with_refno(
        &mut self,
        owner: RefNo,
        noun: u32,
        name: Option<&str>,
        refno: RefNo,
        build: impl FnOnce(&mut RecordDraft, &NounTemplate) -> Result<(), TransactionError>,
    ) -> Result<RefNo, TransactionError> {
        self.protect_new_owner(owner)?;
        let template = self.insert_template(owner, noun)?;
        self.reserve_refno(refno)?;
        self.insert_as(owner, refno, template, name, build)
    }

    /// Keep `refno` from being minted by this transaction, so that it can be
    /// given to [`Transaction::insert_with_refno`] later even when minted
    /// inserts come first. Refused as `insert_with_refno` refuses.
    pub fn reserve_refno(&mut self, refno: RefNo) -> Result<(), TransactionError> {
        let this = self.dbno();
        if refno.dbno() != this {
            return Err(TransactionError::ForeignRefno { refno, dbno: refno.dbno(), this });
        }
        if (refno.word1 as i32) < 0 {
            return Err(TransactionError::RefnoExhausted { word0: refno.word0 });
        }
        if self.is_known_refno(refno)? {
            return Err(TransactionError::RefnoTaken { refno });
        }
        self.allocator.reserve(refno);
        Ok(())
    }

    /// The storage shape of attribute `name` on `refno`'s noun, as
    /// [`Transaction::set`] would read a text for it.
    pub(crate) fn attribute_shape(
        &mut self,
        refno: RefNo,
        name: &str,
    ) -> Result<Option<crate::record::descriptor::StorageShape>, TransactionError> {
        let (_, attr) = self.resolve_attr_for_set(refno, name)?;
        Ok(crate::record::descriptor::StorageShape::of(attr.storage_type_code))
    }

    fn insert_template(&mut self, owner: RefNo, noun: u32) -> Result<NounTemplate, TransactionError> {
        let template = self
            .templates
            .template_for(noun)?
            .ok_or(TransactionError::NoTemplate { noun })?
            .clone();
        if matches!(self.writes.get(&owner), Some(ElementWrite::Delete(_))) {
            return Err(TransactionError::OwnerDeleted { owner });
        }
        Ok(template)
    }

    fn insert_as(
        &mut self,
        owner: RefNo,
        refno: RefNo,
        template: NounTemplate,
        name: Option<&str>,
        build: impl FnOnce(&mut RecordDraft, &NounTemplate) -> Result<(), TransactionError>,
    ) -> Result<RefNo, TransactionError> {
        // The record `4CEIL` starts from: chunk-1 defaults behind the header,
        // the wide flag, the chunk-2 explicit prefix seeded in order and then
        // `TYPEX` (`RecordDraft::from_template`); `build` then sets values on
        // top — the order E3D 3.1 itself writes.
        let mut draft = RecordDraft::from_template(refno, owner, &template)?;
        build(&mut draft, &template)?;
        if let Some(name) = name {
            self.set_name(&mut draft, &template, refno, None, name)?;
        }
        self.register(ElementWrite::Insert(draft));
        self.member_ops.push(MemberOp::Add {
            owner,
            member: refno,
            at: MemberPosition::Last,
            reference: false,
        });
        Ok(refno)
    }

    /// Move an element under another owner — what `INCLUDE` does in E3D: the
    /// record's owner word changes, the old owner's member list loses it, the
    /// new owner's gains it at `at`, and everything else in the record (its
    /// owner-relative `POS` / `ORI` included) is left exactly as stored. Both
    /// owners are rewritten in this session, so each one's primary element is
    /// refreshed in the claim tree by the staging path as for any update.
    ///
    /// Refused: a new owner that is a reference-list noun (`GROU`; its members
    /// are references, see [`Transaction::add_reference_member`]), one deleted
    /// in this transaction, one that is the element itself or sits beneath it,
    /// and an anchor that is not a member. Moving under the current owner is a
    /// [`Transaction::reorder`].
    pub fn move_to(
        &mut self,
        refno: RefNo,
        new_owner: RefNo,
        at: MemberPosition,
    ) -> Result<(), TransactionError> {
        self.draft_noun(refno, "moved")?; // exists, not deleted
        self.protect_edit(refno)?;
        self.protect_new_owner(new_owner)?;
        let old_owner = self
            .owner_of(refno)?
            .ok_or(TransactionError::NotFound { refno })?;
        if old_owner == new_owner {
            return self.reorder(refno, at);
        }
        if matches!(self.writes.get(&new_owner), Some(ElementWrite::Delete(_))) {
            return Err(TransactionError::OwnerDeleted { owner: new_owner });
        }
        let owner_noun = self.draft_noun(new_owner, "an owner")?;
        if self.member_list_is_referenced(owner_noun)? {
            return Err(TransactionError::OwnerIsReferenceList { owner: new_owner });
        }
        // The new owner must not be the element or anything beneath it.
        let mut cursor = Some(new_owner);
        let mut hops = 0;
        while let Some(at_ref) = cursor {
            if at_ref == refno {
                return Err(TransactionError::WouldOwnItself {
                    refno,
                    owner: new_owner,
                });
            }
            hops += 1;
            if hops > 10_000 {
                break; // a cycle already on disk is not this call's to diagnose
            }
            cursor = self.owner_of(at_ref)?.filter(|o| o.is_valid());
        }
        self.check_anchor(new_owner, Some(refno), at)?;
        // A change of owner can move an entire connected subtree.
        self.batch_checks.topology_change();
        self.draft_mut(refno, "moved")?.owner = new_owner;
        self.forget_reorder(refno);
        self.unlink_member(old_owner, refno, false);
        self.member_ops.push(MemberOp::Add {
            owner: new_owner,
            member: refno,
            at,
            reference: false,
        });
        Ok(())
    }

    /// Move an element within its owner's member list — E3D's `REORDER`. The
    /// owner is rewritten; the element's own record only when it is a carrier,
    /// whose `CACHID` E3D raises (the `write::cachid` module).
    pub fn reorder(&mut self, refno: RefNo, at: MemberPosition) -> Result<(), TransactionError> {
        self.draft_noun(refno, "reordered")?;
        self.protect_edit(refno)?;
        let owner = self
            .owner_of(refno)?
            .ok_or(TransactionError::NotFound { refno })?;
        if !owner.is_valid() {
            return Err(TransactionError::NotAMember {
                owner,
                member: refno,
            });
        }
        let owner_noun = self.draft_noun(owner, "an owner")?;
        if self.member_list_is_referenced(owner_noun)? {
            return Err(TransactionError::OwnerIsReferenceList { owner });
        }
        self.check_anchor(owner, Some(refno), at)?;
        self.member_ops.push(MemberOp::Add {
            owner,
            member: refno,
            at,
            reference: false,
        });
        if !matches!(self.writes.get(&refno), Some(ElementWrite::Insert(_)))
            && !self.reordered.contains(&refno)
        {
            self.reordered.push(refno);
        }
        Ok(())
    }

    /// Put `member` into the reference list of `group` (a `GROU`-like noun whose
    /// members are references, not children) at `at`, or move it there if the
    /// list already holds it. The member's own owner is untouched.
    pub fn add_reference_member(
        &mut self,
        group: RefNo,
        member: RefNo,
        at: MemberPosition,
    ) -> Result<(), TransactionError> {
        let group_noun = self.draft_noun(group, "a reference list")?;
        if !self.member_list_is_referenced(group_noun)? {
            return Err(TransactionError::NotAReferenceList { owner: group });
        }
        self.draft_noun(member, "referenced")?; // exists, not deleted
        self.check_anchor(group, Some(member), at)?;
        self.member_ops.push(MemberOp::Add {
            owner: group,
            member,
            at,
            reference: true,
        });
        Ok(())
    }

    /// Take `member` out of `group`'s reference list. Refused when the list does
    /// not hold it.
    pub fn remove_reference_member(
        &mut self,
        group: RefNo,
        member: RefNo,
    ) -> Result<(), TransactionError> {
        let group_noun = self.draft_noun(group, "a reference list")?;
        if !self.member_list_is_referenced(group_noun)? {
            return Err(TransactionError::NotAReferenceList { owner: group });
        }
        if !self.has_member(group, member)? {
            return Err(TransactionError::NotAMember {
                owner: group,
                member,
            });
        }
        self.unlink_member(group, member, true);
        Ok(())
    }

    /// A departing member can be the anchor of an earlier placement.
    /// Replay both edits in order, even if the member was only visiting.
    fn unlink_member(&mut self, owner: RefNo, member: RefNo, reference: bool) {
        self.member_ops.push(MemberOp::Remove {
            owner,
            member,
            reference,
        });
    }

    /// Edit an existing element. It is read from the base the first time it is
    /// named (or the pending draft is reused), handed to `edit`, and rewritten.
    pub fn update(
        &mut self,
        refno: RefNo,
        edit: impl FnOnce(&mut RecordDraft, &NounTemplate) -> Result<(), TransactionError>,
    ) -> Result<(), TransactionError> {
        let noun = self.draft_noun(refno, "updated")?;
        let template = self
            .templates
            .template_for(noun)?
            .ok_or(TransactionError::NoTemplate { noun })?
            .clone();
        // The public edit closure can replace a draft, including its noun.
        self.pending_refs.dirty.push(refno);
        let draft = self.draft_mut(refno, "updated")?;
        edit(draft, &template)
    }

    /// Rename an element: set its `NAME` attribute to `name` and file the
    /// `NAME`-table edit (withdrawing the old name's key first). A record and
    /// the table can never disagree about a name this way.
    pub fn rename(&mut self, refno: RefNo, name: &str) -> Result<(), TransactionError> {
        let noun = self.draft_noun(refno, "renamed")?;
        let template = self
            .templates
            .template_for(noun)?
            .ok_or(TransactionError::NoTemplate { noun })?
            .clone();
        self.set_name_to(refno, &template, Some(name))
    }

    /// Give `refno` the name `new` (or none): the record's `NAME` attribute and
    /// the `NAME` table together. The table edits are reckoned against the
    /// **base** — a key this transaction already queued for the element (an
    /// insert's name, an earlier rename) is withdrawn first, so renaming twice
    /// in one transaction files one net change, and renaming back to the
    /// stored name files none.
    fn set_name_to(
        &mut self,
        refno: RefNo,
        template: &NounTemplate,
        new: Option<&str>,
    ) -> Result<(), TransactionError> {
        let stored = self.stored_name(refno)?;
        let format = self.text_format;
        // Make sure the element is a pending draft carrying its base bytes.
        self.draft_mut(refno, "renamed")?;
        match self.writes.get_mut(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                let value = match new {
                    Some(name) => DescriptorValue::Text(name.to_string()),
                    None => DescriptorValue::Unset,
                };
                super::attr::set_attribute(
                    draft,
                    template,
                    e3d_attlib::db1_hash("NAME"),
                    &value,
                    format,
                )?;
            }
            _ => {
                return Err(TransactionError::Deleted {
                    refno,
                    what: "renamed",
                })
            }
        }
        // Whatever this transaction had queued for the element's name is
        // superseded: the record now says `new`, the table must say the same.
        self.forget_name_edits(refno);
        Self::file_name_edits(&mut self.names, refno, format, stored.as_deref(), new)?;
        Ok(())
    }

    /// Whether `attr` holds a value on `refno` as it stands — the pending
    /// draft's, else the base record's: an explicit field that is present, an
    /// implicit slot whose first word is neither an unset sentinel nor zero
    /// (an empty array or a zero scalar counts as unset here, which is the
    /// lenient reading a set-once rule wants). A packed bit is never "set".
    fn attribute_is_set(
        &mut self,
        refno: RefNo,
        attr: &crate::record::template::TemplateAttr,
    ) -> Result<bool, TransactionError> {
        let draft = match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => draft.clone(),
            Some(ElementWrite::Delete(_)) => {
                return Err(TransactionError::Deleted { refno, what: "set" })
            }
            None => {
                let view = self
                    .engine
                    .find_element(refno)?
                    .ok_or(TransactionError::NotFound { refno })?;
                RecordDraft::from_record_bytes(&view.raw_bytes)?
            }
        };
        Ok(self.widen_if_needed(draft)?.is_attribute_set(attr))
    }

    /// Delete an element and everything beneath it, as E3D's `DELETE` does
    /// (parity case `structure/delete-with-members`): every descendant loses
    /// its key and its `NAME` entry, and the element leaves its owner's member
    /// list. The members of a reference-list noun (`GROU`) are references, not
    /// descendants, and stay. Deleting a pending insert cancels it, whether
    /// it is the root or a descendant of the deleted subtree. A successful
    /// commit still spends the automatic IDs of cancelled inserts.
    ///
    /// What holds a deleted element by reference in this file goes with it, as
    /// E3D 3.1 does (parity cases `references/gpref-delete-target`,
    /// `grou-delete-member`): a `GPITEM` whose `GPREF` is a deleted element is
    /// deleted, and a deleted element leaves every `GROU` list that holds it.
    /// Holders in other databases are E3D's to change in their own files.
    pub fn delete(&mut self, refno: RefNo) -> Result<(), TransactionError> {
        self.protect_edit(refno)?;
        let mut gone = HashSet::from([refno]);
        let descendants = self.descendants_of(refno, &mut gone)?;
        let (items, listed) = self.held_by_reference(&gone)?;
        for (group, member) in listed {
            self.remove_reference_member(group, member)?;
        }
        self.delete_record(refno)?;
        for descendant in descendants {
            self.delete_record(descendant)?;
        }
        for item in items {
            if !matches!(self.writes.get(&item), Some(ElementWrite::Delete(_))) {
                self.delete(item)?;
            }
        }
        Ok(())
    }

    pub(super) fn require_no_group_dependents(
        &mut self,
        gone: &std::collections::BTreeSet<RefNo>,
    ) -> Result<(), TransactionError> {
        let (items, groups) = self.held_by_reference(&gone.iter().copied().collect())?;
        if let Some(&id) = items.first().or_else(|| groups.first().map(|pair| &pair.0)) {
            return Err(TransactionError::Parse { refno: id, detail: "equipment delete would modify a dependent group".into() });
        }
        Ok(())
    }

    /// The `GPITEM`s whose `GPREF` is one of `gone`, and the `(list, member)`
    /// pairs of reference lists that hold one of `gone` — as the batch stands,
    /// leaving out holders that are themselves in `gone`.
    #[allow(clippy::type_complexity)]
    fn held_by_reference(
        &mut self,
        gone: &HashSet<RefNo>,
    ) -> Result<(Vec<RefNo>, Vec<(RefNo, RefNo)>), TransactionError> {
        let gpitem = e3d_attlib::db1_hash("GPITEM");
        let gpref = e3d_attlib::db1_hash("GPREF");
        let index = self.secondary_index()?;
        let mut holders: Vec<RefNo> = gone
            .iter()
            .flat_map(|target| index.gpref.get(target).into_iter().flatten().copied())
            .collect();
        let mut lists = index.lists.clone();
        let pending = &mut self.pending_refs;
        while let Some(&id) = pending.dirty.last() {
            let (item, list) = match self.writes.get(&id) {
                Some(ElementWrite::Insert(d) | ElementWrite::Update(d)) => (
                    d.noun_hash == gpitem,
                    self.templates.template_for(d.noun_hash)?
                        .is_some_and(|t| t.member_list_kind == MemberListKind::Referenced),
                ),
                _ => (false, false),
            };
            if item {
                pending.items.insert(id);
            } else if !pending.items.is_empty() {
                pending.items.remove(&id);
            }
            if list {
                pending.lists.insert(id);
            } else if !pending.lists.is_empty() {
                pending.lists.remove(&id);
            }
            pending.dirty.pop();
        }
        holders.extend(pending.items.iter().copied());
        lists.extend(pending.lists.iter().copied());
        holders.sort_unstable();
        holders.dedup();
        lists.sort_unstable();
        lists.dedup();

        let mut items = Vec::new();
        for item in holders {
            if gone.contains(&item) || matches!(self.writes.get(&item), Some(ElementWrite::Delete(_))) {
                continue;
            }
            if self.read_reference_attr(item, gpref)?.is_some_and(|target| gone.contains(&target)) {
                items.push(item);
            }
        }
        let mut listed = Vec::new();
        for list in lists {
            if gone.contains(&list) || matches!(self.writes.get(&list), Some(ElementWrite::Delete(_))) {
                continue;
            }
            let noun = self.draft_noun(list, "read")?;
            if !self.member_list_is_referenced(noun)? {
                continue;
            }
            for member in self.members_after_batch(list)? {
                if gone.contains(&member) {
                    listed.push((list, member));
                }
            }
        }
        Ok((items, listed))
    }

    /// The base session's `GPREF` edges and reference-list elements, read once.
    fn secondary_index(&mut self) -> Result<&SecondaryIndex, TransactionError> {
        if self.secondary.is_none() {
            let mut index = SecondaryIndex::default();
            let mut view = crate::session::DbView::open_at(&self.path, SessionSelector::Exact(self.base_sesno))?;
            if let Ok(mut table) = crate::index::ReferenceTable::open(&mut view, e3d_attlib::db1_hash("GPREF")) {
                for entry in table.iter() {
                    let entry = entry.map_err(|e| TransactionError::Parse { refno: RefNo::new(0, 0), detail: format!("GPREF table: {e}") })?;
                    index.gpref.entry(entry.target).or_default().push(entry.referrer);
                }
            }
            let mut nouns: HashMap<u32, bool> = HashMap::new();
            let scanned: Vec<(RefNo, u32)> = self
                .engine
                .scan_elements(crate::engine::ScanTier::Header)?
                .map(|element| element.map(|element| (element.refno, element.noun_hash)))
                .collect::<Result<_, _>>()?;
            for (refno, noun) in scanned {
                let referenced = match nouns.get(&noun) {
                    Some(referenced) => *referenced,
                    None => {
                        let referenced = self.member_list_is_referenced(noun)?;
                        nouns.insert(noun, referenced);
                        referenced
                    }
                };
                if referenced {
                    index.lists.push(refno);
                }
            }
            self.secondary = Some(index);
        }
        Ok(self.secondary.as_ref().expect("just built"))
    }
    /// Everything beneath `refno`, parents before their members, not
    /// descending into a reference list. Sees pending additions and removals
    /// queued in `self.member_ops`, and skips nodes already marked deleted.
    fn descendants_of(
        &mut self,
        refno: RefNo,
        gone: &mut HashSet<RefNo>,
    ) -> Result<Vec<RefNo>, TransactionError> {
        let mut found = Vec::new();
        let mut stack = vec![refno];
        while let Some(at) = stack.pop() {
            let noun = self.draft_noun(at, "deleted")?;
            if self.member_list_is_referenced(noun)? {
                continue;
            }
            let members = self.members_after_batch(at)?;
            for member in members.iter().rev() {
                if !matches!(self.writes.get(member), Some(ElementWrite::Delete(_)))
                    && gone.insert(*member)
                {
                    found.push(*member);
                    stack.push(*member);
                }
            }
        }
        Ok(found)
    }

    fn delete_record(&mut self, refno: RefNo) -> Result<(), TransactionError> {
        let (owner, stored) = match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft)) => {
                let owner_before_cancel = draft.owner;
                if !cachid::is_carrier(draft.noun_hash)
                    && matches!(self.writes.get(&draft.owner), Some(ElementWrite::Insert(parent))
                        if parent.noun_hash == e3d_attlib::db1_hash("BRAN"))
                {
                    let branch = draft.owner;
                    self.mark_cancelled_owner(branch);
                }
                (owner_before_cancel, None)
            }
            pending => {
                let view = self
                    .engine
                    .find_element(refno)?
                    .ok_or(TransactionError::NotFound { refno })?;
                let parsed = crate::record::element::ParsedElement::parse_as(
                    &view.raw_bytes,
                    self.text_format,
                )
                .map_err(|detail| TransactionError::Parse { refno, detail })?;
                let owner = match pending {
                    Some(ElementWrite::Update(draft)) => draft.owner,
                    _ => parsed.owner,
                };
                (owner, Some(crate::element_name::stored_name(&parsed)))
            }
        };
        // Parents are deleted first and discard their entire child list.
        if !matches!(self.writes.get(&owner), Some(ElementWrite::Delete(_))) {
            self.unlink_member(owner, refno, false);
        }
        self.forget_reorder(refno);
        self.forget_name_edits(refno);
        self.discard_member_ops(refno);
        self.register(ElementWrite::Delete(refno));
        if let Some(old) = stored {
            Self::file_name_edits(
                &mut self.names,
                refno,
                self.text_format,
                old.as_deref(),
                None,
            )?;
        } else {
            self.mark_cancelled(refno);
            self.remember_spatial(refno);
            self.spatial_given.remove(&refno);
            self.spatial_fallback.remove(&refno);
            self.spatial_preserved.remove(&refno);
        }
        Ok(())
    }

    /// Stage the batch: everything but page 0 (and page 1, when the batch raises
    /// a bucket counter) is written and synced, and a [`StagedSession`] is
    /// returned for the commit. Owner member-list updates
    /// are resolved here and go out after the child inserts that name them — the
    /// order the primitive path writes in. On a database that moved on since
    /// the base this is the merge staging (module docs); a refno the committed
    /// session took is re-minted first, silently — [`Transaction::commit_reporting`]
    /// is the form that reports it.
    pub fn stage(
        self,
        request: &SessionRequest<'_>,
    ) -> Result<StagedSession, TransactionError> {
        self.stage_reporting(request).map(|(staged, _)| staged)
    }

    /// Stage the batch and return both the [`StagedSession`] and any refnos
    /// re-minted during merge staging against a newer committed session.
    pub fn stage_reporting(
        self,
        request: &SessionRequest<'_>,
    ) -> Result<(StagedSession, Vec<(RefNo, RefNo)>), TransactionError> {
        self.stage_with_vacant_references(request, &[])
    }

    /// Resolve ordered membership on the disposable replay used for a preview.
    pub(super) fn work_record(
        &mut self,
        id: RefNo,
    ) -> Result<Option<crate::record::element::ParsedElement>, TransactionError> {
        self.resolve_members()?;
        match self.writes.get(&id) {
            Some(ElementWrite::Delete(_)) => Ok(None),
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                let templates = std::rc::Rc::new(std::cell::RefCell::new(&mut *self.templates));
                let snapshot = super::spamap::Snapshot::from_engine(&mut self.engine, templates);
                snapshot.parsed(draft).map(Some).map_err(|_| TransactionError::Parse {
                    refno: id,
                    detail: "cannot decode pending element or its hunks".into(),
                })
            }
            None => {
                let root = self.engine.index_root();
                super::working::stored_record(&mut self.engine, root, id)
            }
        }
    }

    /// Inspect pending records in the same coordinate system used by the SPAMAP walk.
    pub(super) fn inspect_pending<T, E: From<TransactionError>>(
        &mut self,
        inspect: impl FnOnce(&dyn crate::spatial::SpatialState) -> Result<T, E>,
    ) -> Result<T, E> {
        self.resolve_members()?;
        let elements: Vec<_> = self.order.iter().map(|id| self.writes[id].clone()).collect();
        let templates = std::rc::Rc::new(std::cell::RefCell::new(&mut *self.templates));
        let snapshot = super::spamap::Snapshot::from_engine(&mut self.engine, templates);
        let view = super::spamap::EndState::new(&snapshot, None, &elements);
        inspect(&view)
    }

    /// Check the current owner of each requested reference under the write lock.
    /// A historical transaction or a concurrent writer can make the base stale.
    pub(super) fn stage_with_vacant_references(
        self,
        request: &SessionRequest<'_>,
        vacant: &[(RefNo, &'static str)],
    ) -> Result<(StagedSession, Vec<(RefNo, RefNo)>), TransactionError> {
        let mut prepared = self.into_prepared_batch()?;
        let mut reminted = Vec::new();
        let staged = Self::stage_batch(&mut prepared, request, &mut reminted, vacant)?;
        Ok((staged, reminted))
    }

    /// Stage and commit in one step — [`Transaction::commit_reporting`] without
    /// the report of what the commit did beyond writing.
    pub fn commit(self, request: &SessionRequest<'_>) -> Result<CommitReport, TransactionError> {
        self.commit_reporting(request).map(|commit| commit.report)
    }

    /// Stage and commit, and say what happened: whether the batch was written
    /// straight on top of the base or merged onto a newer session, which
    /// inserted refnos were re-minted because the committed sessions had taken
    /// them, and whether the staging had to be redone because another writer
    /// committed between it and the page-0 write ([`WriteError::Moved`] —
    /// retried once; a second `Moved` is returned).
    pub fn commit_reporting(
        self,
        request: &SessionRequest<'_>,
    ) -> Result<TransactionCommit, TransactionError> {
        self.commit_observed(request, |_| {})
    }

    /// [`Transaction::commit_reporting`] with a look at each staging before
    /// its page 0 is written — for a caller who wants to see the mid-state
    /// (`StagedSession::staged` has the session number and pages), or, in a
    /// test, to act as the other writer and provoke the `Moved` retry.
    pub fn commit_observed(
        self,
        request: &SessionRequest<'_>,
        mut observe: impl FnMut(&StagedSession),
    ) -> Result<TransactionCommit, TransactionError> {
        let mut prepared = self.into_prepared_batch()?;
        let base_sesno = prepared.base_sesno;
        let mut reminted: Vec<(RefNo, RefNo)> = Vec::new();
        let original_elements = prepared.elements.clone();
        let original_names = prepared.names.clone();
        let original_reordered = prepared.reordered.clone();
        let mut retried_after_move = false;
        let mut first = true;
        loop {
            if !std::mem::take(&mut first) {
                prepared.elements.clone_from(&original_elements);
                prepared.names.clone_from(&original_names);
                prepared.reordered.clone_from(&original_reordered);
            }
            reminted.clear();
            let staged = Self::stage_batch(&mut prepared, request, &mut reminted, &[])?;
            let latest = staged.previous().sesno;
            observe(&staged);
            let spatial = staged.spatial().clone();
            match staged.commit() {
                Ok(report) => {
                    return Ok(TransactionCommit {
                        report,
                        base_sesno,
                        merged_onto: (latest != base_sesno).then_some(latest),
                        reminted,
                        retried_after_move,
                        spatial,
                    })
                }
                // Another writer got its page 0 in between our staging and ours:
                // our staged pages are unreachable (and partly overwritten by
                // theirs — both stagings start at the same page), so stage
                // again on what is now the newest session. Once.
                Err(WriteError::Moved { .. }) if !retried_after_move => retried_after_move = true,
                Err(error) => return Err(error.into()),
            }
        }
    }

    // Keep provisional numbers stable while the work history is rebuilt.
    // Only the locked stage may remint them against current page 1.
    pub(super) fn pin_work_allocation(
        &mut self,
        seed: &std::sync::OnceLock<super::alloc::Allocator>,
    ) -> Result<(), TransactionError> {
        let initial = seed.get_or_init(|| self.allocator.clone());
        if initial.basis.index_session != self.base_sesno
            || initial.basis.index_root != self.engine.index_root()
        {
            return Err(TransactionError::Integrity {
                detail: "work allocation base changed".into(),
            });
        }
        self.allocator.clone_from(initial);
        Ok(())
    }

    pub(super) fn trace_work_operands(&mut self) {
        self.work_operands = Some(Vec::new());
    }

    pub(super) fn take_work_operands(&mut self) -> Vec<RefNo> {
        self.work_operands.take().unwrap_or_default()
    }

    pub(super) fn note_operand(&mut self, id: RefNo) {
        if let Some(operands) = &mut self.work_operands {
            operands.push(id);
        }
    }

    pub(super) fn pin_file_identity(&mut self, identity: String) {
        self.pinned_identity = Some(identity);
    }

    fn into_prepared_batch(mut self) -> Result<PreparedBatch<'a>, TransactionError> {
        self.resolve_members()?;
        // X5 V3b: even an elbow cancelled before SAVEWORK raises its new
        // branch. A surviving member already triggers the normal carrier pass.
        for owner in self.cancelled_member_owners {
            if let Some(ElementWrite::Insert(draft)) = self.writes.get_mut(&owner) {
                cachid::apply(draft, cachid::Trigger::CancelledMember);
            }
        }
        let Transaction {
            widen_compact_on_edit,
            pinned_identity,
            batch_checks,
            path,
            engine,
            templates,
            names,
            order,
            mut writes,
            allocator,
            base_sesno,
            on_clash,
            spatial_policy,
            spatial_given,
            spatial_fallback,
            spatial_preserved,
            catalogue,
            dictionary,
            reordered,
            multiwrite,
            ..
        } = self;
        let elements = order
            .iter()
            .map(|refno| {
                writes
                    .remove(refno)
                    .expect("every ordered refno has a write")
            })
            .collect();
        // Only cancelled inserts remain after draining the ordered writes.
        // A cancelled migration ID never came from the bucket.
        let reserved = allocator.into_reserved();
        let cancelled = writes.into_keys().filter(|r| !reserved.contains(r)).collect();
        Ok(PreparedBatch {
            widen_compact_on_edit,
            pinned_identity,
            batch_checks,
            path,
            cancelled,
            reserved,
            base_sesno,
            on_clash,
            spatial_policy,
            spatial_given: std::rc::Rc::new(spatial_given),
            spatial_fallback: std::rc::Rc::new(spatial_fallback),
            spatial_preserved,
            catalogue,
            templates,
            elements,
            names,
            base_engine: engine,
            dictionary,
            reordered,
            multiwrite,
        })
    }

    /// Recheck allocated IDs against the locked bucket page and latest
    /// session, then stage on the base or merge with the facade's [`OnClash`].
    fn stage_batch(
        prepared: &mut PreparedBatch<'a>,
        request: &SessionRequest<'_>,
        reminted: &mut Vec<(RefNo, RefNo)>,
        vacant: &[(RefNo, &'static str)],
    ) -> Result<StagedSession, TransactionError> {
        let file = if prepared.batch_checks.managed {
            super::PageFile::guarded(&prepared.path)?
        } else {
            let mut file = super::PageFile::open(&prepared.path)?;
            file.lock_for_write()?;
            file
        };
        Self::prepare_locked(prepared, request, reminted, vacant, file, None)
    }

    /// Stage a connection under the existing write guard, preserving ordinary merge and remint rules.
    pub(super) fn stage_connection(
        self,
        request: &SessionRequest<'_>,
        vacant: &[(RefNo, &'static str)],
        file: super::PageFile,
    ) -> Result<(StagedSession, Vec<(RefNo, RefNo)>), TransactionError> {
        let mut prepared = self.into_prepared_batch()?;
        let mut reminted = Vec::new();
        #[cfg(all(test, windows))]
        let file = super::project::connection_tests::interruption::append(file, prepared.base_engine.descriptor().db_mark);
        let staged = Self::prepare_locked(&mut prepared, request, &mut reminted, vacant, file, None)?;
        #[cfg(all(test, windows))]
        super::equipment::storage::synced_for_test("appended", Some(prepared.base_engine.descriptor().db_mark));
        Ok((staged, reminted))
    }

    /// A guarded edit must neither reacquire its own lock nor merge a stale preview.
    pub(super) fn stage_guarded(
        self,
        request: &SessionRequest<'_>,
        mut file: super::PageFile,
        translated_subes: Option<&[RefNo]>,
    ) -> Result<(StagedSession, Vec<(RefNo, RefNo)>), TransactionError> {
        let mut prepared = self.into_prepared_batch()?;
        let (_, _, _, current) = super::read_base(&mut file)?;
        if current.sesno != prepared.base_sesno || file.path() != prepared.path {
            return Err(WriteError::Moved {
                path: prepared.path.clone(),
                expected: prepared.base_engine.session().page.page,
                found: current.page.page,
            }.into());
        }
        let mut reminted = Vec::new();
        let staged = Self::prepare_locked(&mut prepared, request, &mut reminted, &[], file, translated_subes)?;
        Ok((staged, reminted))
    }

    fn prepare_locked(
        prepared: &mut PreparedBatch<'a>,
        request: &SessionRequest<'_>,
        reminted: &mut Vec<(RefNo, RefNo)>,
        vacant: &[(RefNo, &'static str)],
        mut file: super::PageFile,
        translated_subes: Option<&[RefNo]>,
    ) -> Result<StagedSession, TransactionError> {
        // Compare the handle that supplied the drafts, rather than opening
        // the path again and comparing the replacement to itself.
        let identity = |handle: &std::fs::File| {
            super::equipment::storage::file_id(handle)
                .map_err(|e| TransactionError::Integrity { detail: e.to_string() })
        };
        let actual = identity(file.handle())?;
        let opened = identity(prepared.base_engine.pages_mut().reader().primary_file())?;
        if opened != actual || prepared.pinned_identity.as_ref().is_some_and(|id| id != &actual) {
            return Err(TransactionError::Integrity {
                detail: "database identity changed since the transaction opened".into(),
            });
        }
        let (_, descriptor, _, pinned) = super::read_base(&mut file)?;
        let latest = pinned.sesno;
        let base = prepared.base_engine.session();
        if descriptor.db_mark != prepared.base_engine.descriptor().db_mark
            || descriptor.db_type_hash != prepared.base_engine.descriptor().db_type_hash
            || descriptor.page_size != prepared.base_engine.descriptor().page_size
            || descriptor.header_format != prepared.base_engine.descriptor().header_format
            || latest < prepared.base_sesno
            || (latest == prepared.base_sesno && &pinned != base)
        {
            return Err(TransactionError::Integrity {
                detail: "database header or base session changed without a valid successor".into(),
            });
        }
        if prepared.widen_compact_on_edit && latest != prepared.base_sesno {
            return Err(TransactionError::Integrity {
                detail: "fresh base required for compact record editing".into()
            });
        }
        // Under the sentinel lock no other writer moves page 1 before this
        // staging commits or rolls back.
        let physical = file.physical_page_count()?;
        let page1 = page1_if_present(physical, || file.read_page(1))?;
        let mut snapshot = if latest != prepared.base_sesno {
            Some(ReadOnlyEngine::open_at(&prepared.path, latest)?)
        } else {
            None
        };
        if let Some(current) = snapshot.as_mut() {
            // A higher number alone does not establish ancestry. A maintenance
            // rewrite can remove a session without changing the file ID.
            if identity(current.pages_mut().reader().primary_file())? != actual
                || current.session() != &pinned
            {
                return Err(TransactionError::Integrity {
                    detail: "database changed while opening the merge snapshot".into(),
                });
            }
            let (retained, _) = crate::session::resolve(
                current.pages_mut(),
                &descriptor,
                SessionSelector::Exact(prepared.base_sesno),
                &prepared.path,
            ).map_err(|error| TransactionError::Integrity {
                detail: format!("cannot verify transaction base in the current session chain: {error}"),
            })?;
            if &retained != base {
                return Err(TransactionError::Integrity {
                    detail: "transaction base changed in the current session chain".into(),
                });
            }
            prepared.batch_checks.confirm_standing(&mut prepared.base_engine, current)?;
        }
        let committed = snapshot.as_mut().unwrap_or(&mut prepared.base_engine);
        for &(refno, name) in vacant {
            Self::require_vacant_reference(committed, prepared.templates, refno, name)?;
        }
        Self::remint_taken_refnos(prepared, snapshot.as_mut(), page1.as_deref(), reminted)?;
        let mut rebased = if latest != prepared.base_sesno {
            let mut options = MergeOptions {
                templates: Some(&mut *prepared.templates),
                extract_flush: false,
                on_clash: prepared.on_clash,
            };
            let latest_engine = snapshot
                .as_mut()
                .expect("opened latest engine when latest != base_sesno");
            super::merge::prepare_merge_with(
                &mut prepared.base_engine,
                latest_engine,
                &prepared.elements,
                &prepared.names,
                &mut options,
            )
            .map_err(|error| match error {
                WriteError::MergeConflicts(c) => TransactionError::Conflicts(c),
                WriteError::MergeClashes(c) => TransactionError::Clashes(c),
                error => error.into(),
            })?
        } else {
            // Moved, not copied: a retry restores the batch from its own copy
            // (`commit_observed`), and nothing after this reads it.
            std::mem::take(&mut prepared.elements)
        };
        let issued: Vec<RefNo> = rebased
            .iter()
            .filter_map(|element| match element {
                ElementWrite::Insert(draft) => Some(draft.refno),
                _ => None,
            })
            .chain(prepared.cancelled.iter().copied())
            .collect();
        let pinned_engine = match snapshot.as_mut() {
            Some(latest_engine) => latest_engine,
            None => &mut prepared.base_engine,
        };
        let reference_guards = prepared.batch_checks.check_arrays(
            pinned_engine, prepared.templates, &rebased, reminted,
        )?;
        let mut raised = Self::cachid_carriers(
            pinned_engine,
            prepared.templates,
            prepared.dictionary,
            &rebased,
            &prepared.reordered,
        )?;
        // A translated EQUI changes every SUBE's world geometry while leaving
        // their local transforms intact. Combine with other causes exactly once.
        if let Some(subes) = translated_subes {
            raised.extend_from_slice(subes);
            raised.sort_unstable();
            raised.dedup();
        }
        Self::raise_cachid(
            pinned_engine, prepared.templates, &mut rebased, &raised,
            prepared.widen_compact_on_edit,
        )?;
        // A bucket the session opened, and the extents of given refnos page 1
        // does not list, get their entries; NXTBKT moves past the highest
        // (AF-60, docs/evidence/2026-12-07-b3-new-extent.md).
        let (page1, next_bucket) = match page1 {
            Some(page) => {
                let descriptor = pinned_engine.descriptor().clone();
                let added = if prepared.multiwrite {
                    super::bucket::new_buckets(&page, descriptor.primary_extent_ref, &issued)?
                } else {
                    Vec::new()
                };
                let next_bucket = added
                    .iter()
                    .map(|&w| super::bucket::bucket_number(w) + 1)
                    .max()
                    .map(|next| next.max(descriptor.session_page_no))
                    .filter(|&next| next != descriptor.session_page_no);
                (super::bucket::raised_page1(pinned_engine, &page, &issued, &added)?, next_bucket)
            }
            None => (None, None),
        };
        // Raw record placement writes a wide format word. Never allow
        // compact data to acquire that flag without physical conversion.
        for edit in &rebased {
            if let ElementWrite::Update(draft) = edit {
                if draft.implicit()[10] & crate::record::template::WIDE_LAYOUT_FLAG == 0 {
                    return Err(TransactionError::Integrity {
                        detail: format!("unconverted compact record {} would be published as wide", draft.refno),
                    });
                }
            }
        }
        let spatial_stage = super::spamap::SpatialStage {
            policy: prepared.spatial_policy,
            given: prepared.spatial_given.clone(),
            fallback: prepared.spatial_fallback.clone(),
            preserved: prepared.spatial_preserved.clone(),
            reminted: reminted.clone(),
            base_sesno: prepared.base_sesno,
            catalogue: prepared.catalogue.clone(),
        };
        let (latest_engine, base_engine) = match snapshot.as_mut() {
            Some(latest_engine) => (Some(latest_engine), Some(&mut prepared.base_engine)),
            None => (Some(&mut prepared.base_engine), None),
        };
        let mut staged = super::stage_session_locked(super::StageContext {
            request,
            elements: std::borrow::Cow::Owned(rebased),
            name_edits: &prepared.names,
            base_sesno: (latest != prepared.base_sesno).then_some(prepared.base_sesno),
            templates: Some(prepared.templates),
            spatial: Some(&spatial_stage),
            latest_engine,
            base_engine,
            file,
            expected: Some(pinned.page.page),
            page1,
            next_bucket,
            reordered: &prepared.reordered,
            equipment_translation: translated_subes.is_some(),
        })?;
        staged.reference_guards = reference_guards;
        Ok(staged)
    }

    /// The carriers whose `CACHID` this batch raises ([`cachid`]), judged
    /// against the committed state the batch lands on (`pinned`).
    fn cachid_carriers(
        base: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        dictionary: Option<&Dictionary>,
        elements: &[ElementWrite],
        reordered: &[RefNo],
    ) -> Result<Vec<RefNo>, TransactionError> {
        let changes_geometry = |hash: u32| dictionary.is_some_and(|d| d.changes_geometry(hash));
        let mut touched = Vec::with_capacity(elements.len());
        for element in elements {
            let (refno, noun_hash, owner, change) = match element {
                ElementWrite::Insert(draft) => (draft.refno, draft.noun_hash, draft.owner, cachid::Change::Inserted),
                ElementWrite::Delete(refno) => {
                    let Some(view) = base.find_element(*refno)? else { continue };
                    let header = view.header();
                    (*refno, header.noun_hash, header.owner, cachid::Change::Deleted)
                }
                ElementWrite::Update(draft) => {
                    let Some(view) = base.find_element(draft.refno)? else { continue };
                    let mut stored = RecordDraft::from_record_bytes(&view.raw_bytes)?;
                    if draft.implicit()[10] & crate::record::template::WIDE_LAYOUT_FLAG != 0 {
                        Self::normalize_old_draft(&mut stored, templates)?;
                    }
                    let template = templates.template_for(draft.noun_hash)?;
                    (draft.refno, draft.noun_hash, draft.owner, cachid::updated(template, changes_geometry, &stored, draft))
                }
            };
            touched.push(cachid::Touched { refno, noun_hash, owner, change });
        }
        for &refno in reordered {
            let Some(view) = base.find_element(refno)? else { continue };
            let header = view.header();
            touched.push(cachid::Touched { refno, noun_hash: header.noun_hash, owner: header.owner, change: cachid::Change::Reordered });
        }
        let mut read_error = None;
        let mut raised = cachid::carriers_to_raise(&touched, |refno| match base.find_element(refno) {
            Ok(found) => found.map(|view| (view.header().noun_hash, view.header().owner)),
            Err(error) => {
                read_error.get_or_insert(error);
                None
            }
        });
        if let Some(error) = read_error {
            return Err(error.into());
        }
        let mut walk_error: Option<TransactionError> = None;
        let below = cachid::relocated_subtree_carriers(&touched, |refno| {
            let found = (|| -> Result<Option<(u32, Vec<RefNo>)>, TransactionError> {
                let Some(view) = base.find_element(refno)? else { return Ok(None) };
                let stored = RecordDraft::from_record_bytes(&view.raw_bytes)?;
                let noun = view.header().noun_hash;
                let referenced = templates
                    .template_for(noun)?
                    .is_some_and(|template| template.member_list_kind == MemberListKind::Referenced);
                Ok(Some((noun, if referenced { Vec::new() } else { stored.members().to_vec() })))
            })();
            found.unwrap_or_else(|error| {
                walk_error.get_or_insert(error);
                None
            })
        });
        if let Some(error) = walk_error {
            return Err(error);
        }
        raised.extend(below);
        raised.sort_unstable_by_key(|refno| (refno.word0, refno.word1));
        raised.dedup();
        Ok(raised)
    }

    /// Raise each of `carriers` in the staged batch: in its draft when the
    /// batch writes it, else as a new update of the record `pinned` holds.
    fn raise_cachid(
        pinned: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        batch: &mut Vec<ElementWrite>,
        carriers: &[RefNo],
        widen: bool,
    ) -> Result<(), TransactionError> {
        if carriers.is_empty() {
            return Ok(());
        }
        let mut pending: HashSet<_> = carriers.iter().copied().collect();
        for write in batch.iter_mut() {
            match write {
                ElementWrite::Insert(draft) | ElementWrite::Update(draft) => {
                    if pending.remove(&draft.refno) {
                        cachid::apply(draft, cachid::Trigger::CarrierChange);
                    }
                }
                ElementWrite::Delete(refno) => {
                    pending.remove(refno);
                }
            }
        }
        for &carrier in carriers {
            if !pending.remove(&carrier) {
                continue;
            }
            let Some(view) = pinned.find_element(carrier)? else { continue };
            let mut draft = RecordDraft::from_record_bytes(&view.raw_bytes)?;
            if widen {
                Self::normalize_old_draft(&mut draft, templates)?;
            }
            cachid::apply(&mut draft, cachid::Trigger::CarrierChange);
            batch.push(ElementWrite::Update(draft));
        }
        Ok(())
    }

    /// Remint inserts already indexed by a newer session and automatic IDs
    /// below the locked bucket floor, even when page 0 did not move. Rewrite the
    /// batch to match: the record's own refno, every owner word and member
    /// list that named it, every `NAME` key filed for it, and every reference
    /// attribute in the batch (explicit type 4 / 8 / 16 / 17 fields, and the
    /// implicit slots the templates place) that pointed at it.
    fn remint_taken_refnos(
        prepared: &mut PreparedBatch<'a>,
        snapshot: Option<&mut ReadOnlyEngine>,
        page1: Option<&[u8]>,
        reminted: &mut Vec<(RefNo, RefNo)>,
    ) -> Result<(), TransactionError> {
        let inserted: Vec<RefNo> = prepared.elements
            .iter()
            .filter_map(|element| match element {
                ElementWrite::Insert(draft) => Some(draft.refno),
                _ => None,
            })
            .collect();
        if inserted.is_empty() {
            return Ok(());
        }
        let merging = snapshot.is_some();
        let latest = snapshot.unwrap_or(&mut prepared.base_engine);
        let mut allocator = super::alloc::Allocator::for_stage(latest, page1);
        let mut taken = Vec::new();
        for refno in &inserted {
            if (!prepared.reserved.contains(refno) && allocator.already_issued(*refno))
                || (merging && latest.find_element(*refno)?.is_some())
            {
                taken.push(*refno);
            }
        }
        if taken.is_empty() {
            return Ok(());
        }
        for &r in inserted.iter().chain(&prepared.cancelled).chain(&prepared.reserved) {
            allocator.reserve(r);
        }
        for old in taken {
            let new = allocator.allocate(latest, old.word0)?;
            Self::rename_refno(
                prepared.templates,
                &mut prepared.elements,
                &mut prepared.names,
                &mut prepared.reordered,
                old,
                new,
            )?;
            reminted.push((old, new));
        }
        Ok(())
    }

    /// Every mention of `old` in the batch becomes `new`.
    fn rename_refno(
        templates: &mut TemplateProvider,
        elements: &mut [ElementWrite],
        names: &mut [NamedEdit],
        reordered: &mut [RefNo],
        old: RefNo,
        new: RefNo,
    ) -> Result<(), TransactionError> {
        for element in elements.iter_mut() {
            let draft = match element {
                ElementWrite::Insert(draft) | ElementWrite::Update(draft) => draft,
                ElementWrite::Delete(_) => continue,
            };
            if draft.refno == old {
                draft.refno = new;
            }
            if draft.owner == old {
                draft.owner = new;
            }
            draft.replace_member(old, new);
            let template = templates.template_for(draft.noun_hash)?;
            draft.rewrite_references(template, old, new).map_err(|hash| TransactionError::Parse {
                refno: draft.refno,
                detail: format!("invalid reference layout for attribute {hash:#x} while reminting {old}"),
            })?;
        }
        for edit in names.iter_mut() {
            if edit.refno == old {
                edit.refno = new;
            }
        }
        for refno in reordered.iter_mut() {
            if *refno == old {
                *refno = new;
            }
        }
        Ok(())
    }

    /// Apply the queued owner member-list changes. Each owner is read (from the
    /// pending batch or the base) and updated in place; an owner touched only
    /// for membership becomes an update appended after the explicit writes.
    fn resolve_members(&mut self) -> Result<(), TransactionError> {
        if !self.cancelled_inserts.is_empty() {
            self.order.retain(|r| !self.cancelled_inserts.contains(r));
            self.cancelled_inserts.clear();
        }
        let ops = std::mem::take(&mut self.member_ops).ordered;
        let explicit = self.order.len();
        let mut removals = HashSet::new();
        let mut membership: HashMap<RefNo, HashSet<RefNo>> = HashMap::new();
        for op in ops.into_iter().flatten() {
            match op {
                MemberOp::Add { owner, member, at: MemberPosition::Last, reference } => {
                    if !owner.is_valid() { continue; }
                    if matches!(self.writes.get(&owner), Some(ElementWrite::Delete(_))) {
                        return Err(TransactionError::OwnerDeleted { owner });
                    }
                    let noun = self.draft_noun(owner, "an owner")?;
                    if !reference && self.member_list_is_referenced(noun)? { continue; }
                    let draft = self.draft_mut(owner, "an owner")?;
                    let members = membership.entry(owner).or_insert_with(|| draft.members().iter().copied().collect());
                    if members.insert(member) {
                        draft.push_member(member);
                    } else {
                        Self::place_member(draft, owner, member, MemberPosition::Last)?;
                    }
                }
                MemberOp::Add {
                    owner,
                    member,
                    at,
                    reference,
                } => {
                    membership.remove(&owner);
                    self.add_to_owner(owner, member, at, reference)?;
                }
                MemberOp::Remove {
                    owner,
                    member,
                    reference,
                } => {
                    membership.remove(&owner);
                    removals.insert(owner);
                    self.remove_from_owner(owner, member, reference)?;
                }
            }
        }

        // Only owners loaded here have no other edits. A whole chain of temporary
        // anchors can disappear, leaving the stored member list exactly as it was.
        for owner in &self.order[explicit..] {
            if !removals.contains(owner) {
                continue;
            }
            let Some(ElementWrite::Update(draft)) = self.writes.get(owner) else {
                continue;
            };
            let view = self
                .engine
                .find_element(*owner)?
                .ok_or(TransactionError::NotFound { refno: *owner })?;
            let base =
                crate::record::element::ParsedElement::parse_as(&view.raw_bytes, self.text_format)
                    .map_err(|detail| TransactionError::Parse {
                        refno: *owner,
                        detail,
                    })?;
            if draft.members() == base.members {
                self.writes.remove(owner);
                self.pending_refs.dirty.push(*owner);
            }
        }
        if !removals.is_empty() {
            self.order.retain(|id| self.writes.contains_key(id));
        }
        Ok(())
    }

    // --- internals ---

    /// The noun of an element, from the pending draft or the base record.
    pub(crate) fn draft_noun(&mut self, refno: RefNo, what: &'static str) -> Result<u32, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => Ok(draft.noun_hash),
            Some(ElementWrite::Delete(_)) => Err(TransactionError::Deleted { refno, what }),
            None => {
                let view = self
                    .engine
                    .find_element(refno)?
                    .ok_or(TransactionError::NotFound { refno })?;
                Ok(view.header().noun_hash)
            }
        }
    }

    /// Storage layout (`Wide` vs `Compact`) of an element in the pending draft or base record.
    pub fn layout_of(&mut self, refno: RefNo) -> Result<StorageLayout, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                let fw = draft.implicit.get(10).copied().unwrap_or(0);
                Ok(NounTemplate::layout_from_format_word(fw))
            }
            Some(ElementWrite::Delete(_)) => Err(TransactionError::Deleted {
                refno,
                what: "inspect layout",
            }),
            None => {
                let view = self
                    .engine
                    .find_element(refno)?
                    .ok_or(TransactionError::NotFound { refno })?;
                let parsed = crate::record::element::ParsedElement::parse_as(
                    &view.raw_bytes,
                    self.text_format,
                )
                .map_err(|detail| TransactionError::Parse { refno, detail })?;
                let fw = if parsed.implicit_data.len() >= 44 {
                    u32::from_be_bytes(parsed.implicit_data[40..44].try_into().unwrap())
                } else {
                    0
                };
                Ok(NounTemplate::layout_from_format_word(fw))
            }
        }
    }

    /// A mutable pending draft for `refno`: the one already in the batch, or the
    /// base record read into a new update.
    pub(crate) fn draft_mut(
        &mut self,
        refno: RefNo,
        what: &'static str,
    ) -> Result<&mut RecordDraft, TransactionError> {
        if matches!(self.writes.get(&refno), Some(ElementWrite::Delete(_))) {
            return Err(TransactionError::Deleted { refno, what });
        }
        self.remember_draft(refno);
        if !self.writes.contains_key(&refno) {
            let view = self
                .engine
                .find_element(refno)?
                .ok_or(TransactionError::NotFound { refno })?;
            let draft = RecordDraft::from_record_bytes(&view.raw_bytes)?;
            let draft = self.widen_if_needed(draft)?;
            self.register(ElementWrite::Update(draft));
        }
        match self.writes.get_mut(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => Ok(draft),
            _ => unreachable!("just ensured a non-delete draft for {refno}"),
        }
    }

    /// Register a write, keeping first-seen order and coalescing on refno.
    fn register(&mut self, write: ElementWrite) {
        let refno = match &write {
            ElementWrite::Insert(draft) | ElementWrite::Update(draft) => draft.refno,
            ElementWrite::Delete(refno) => *refno,
        };
        self.remember_draft(refno);
        if !self.writes.contains_key(&refno) {
            self.order.push(refno);
        }
        self.pending_refs.dirty.push(refno);
        self.writes.insert(refno, write);
    }

    /// Put `member` into `owner`'s member list at `at` — in the pending draft if
    /// the owner is in the batch, else in the base record read as an update. A
    /// reference-list owner (`GROU`) keeps the members the caller sets: a child
    /// insert (`reference == false`) does not touch its list, only
    /// [`Transaction::add_reference_member`] does.
    fn add_to_owner(
        &mut self,
        owner: RefNo,
        member: RefNo,
        at: MemberPosition,
        reference: bool,
    ) -> Result<(), TransactionError> {
        if !owner.is_valid() {
            return Ok(()); // the WORLD's owner is null; nothing owns it.
        }
        if matches!(self.writes.get(&owner), Some(ElementWrite::Delete(_))) {
            return Err(TransactionError::OwnerDeleted { owner });
        }
        let owner_noun = self.draft_noun(owner, "an owner")?;
        if !reference && self.member_list_is_referenced(owner_noun)? {
            return Ok(());
        }
        let draft = self.draft_mut(owner, "an owner")?;
        Self::place_member(draft, owner, member, at)
    }

    /// Remove `member` from `owner`'s member list, if the owner is not itself
    /// gone. A child-list owner loses a child (`reference == false`); a
    /// reference list loses a reference only when the caller asked for that.
    fn remove_from_owner(
        &mut self,
        owner: RefNo,
        member: RefNo,
        reference: bool,
    ) -> Result<(), TransactionError> {
        if !owner.is_valid() || matches!(self.writes.get(&owner), Some(ElementWrite::Delete(_))) {
            return Ok(());
        }
        if !self.writes.contains_key(&owner) && self.engine.find_element(owner)?.is_none() {
            return Ok(());
        }
        let owner_noun = self.draft_noun(owner, "an owner")?;
        if !reference && self.member_list_is_referenced(owner_noun)? {
            return Ok(());
        }
        let draft = self.draft_mut(owner, "an owner")?;
        draft.remove_member(member);
        Ok(())
    }

    /// Put `member` at `at` in `draft`'s list: appended first when it is not
    /// there, then moved — `move_member_after` is the one list edit `REORDER`
    /// makes, so `First` / `After` / `Before` all reduce to it.
    fn place_member(
        draft: &mut RecordDraft,
        owner: RefNo,
        member: RefNo,
        at: MemberPosition,
    ) -> Result<(), TransactionError> {
        if !draft.members().contains(&member) {
            draft.push_member(member);
        }
        let anchor = match at {
            MemberPosition::Last => {
                if draft.members().last() != Some(&member) {
                    draft.remove_member(member);
                    draft.push_member(member);
                }
                return Ok(());
            }
            MemberPosition::First => None,
            MemberPosition::After(anchor) => {
                if anchor == member {
                    return Ok(());
                }
                if !draft.members().contains(&anchor) {
                    return Err(TransactionError::AnchorNotAMember { owner, anchor });
                }
                Some(anchor)
            }
            MemberPosition::Before(anchor) => {
                if anchor == member {
                    return Ok(());
                }
                let members = draft.members();
                let Some(index) = members.iter().position(|m| *m == anchor) else {
                    return Err(TransactionError::AnchorNotAMember { owner, anchor });
                };
                // The member before the anchor, skipping the member itself
                // (which is being moved out of wherever it sits).
                members[..index]
                    .iter()
                    .rev()
                    .find(|m| **m != member)
                    .copied()
            }
        };
        draft.move_member_after(member, anchor);
        Ok(())
    }

    /// Check the anchor against the list at this point in the transaction.
    ///
    /// Pass `member = None` when validating an anchor before inserting a brand
    /// new element (so a caller-supplied `RefNo::new(0, 0)` cannot accidentally
    /// match `anchor == member`).
    pub(crate) fn check_anchor(
        &mut self,
        owner: RefNo,
        member: Option<RefNo>,
        at: MemberPosition,
    ) -> Result<(), TransactionError> {
        let anchor = match at {
            MemberPosition::After(anchor) | MemberPosition::Before(anchor) => anchor,
            MemberPosition::Last | MemberPosition::First => return Ok(()),
        };
        if member == Some(anchor) {
            return Ok(());
        }
        if self.has_member(owner, anchor)? {
            return Ok(());
        }
        Err(TransactionError::AnchorNotAMember { owner, anchor })
    }

    fn has_member(&mut self, owner: RefNo, member: RefNo) -> Result<bool, TransactionError> {
        for op in self.member_ops.for_owner(owner).rev() {
            match *op {
                MemberOp::Add {
                    owner: o,
                    member: m,
                    ..
                } if (o, m) == (owner, member) => return Ok(true),
                MemberOp::Remove {
                    owner: o,
                    member: m,
                    ..
                } if (o, m) == (owner, member) => return Ok(false),
                _ => {}
            }
        }
        Ok(self.members_of(owner)?.contains(&member))
    }

    /// `owner`'s members as they will stand after this batch: the member list
    /// the drafts and the base carry, replayed against pending `Add` and
    /// `Remove` ops in `member_ops`.
    pub(crate) fn members_after_batch(
        &mut self,
        owner: RefNo,
    ) -> Result<Vec<RefNo>, TransactionError> {
        let mut members = self.members_of(owner)?;
        let Some(indices) = self.member_ops.by_owner.get(&owner) else {
            return Ok(members);
        };
        // This view is for reachability, not final placement. Preserve first
        // occurrence and append re-added children after surviving members.
        if indices.len() > 16 {
            let mut live: HashMap<_, _> = members.iter().map(|&id| (id, None)).collect();
            let mut additions = Vec::new();
            for op in self.member_ops.for_owner(owner) {
                match *op {
                    MemberOp::Add { member, .. } => {
                        live.entry(member).or_insert_with(|| {
                            additions.push(member);
                            Some(additions.len() - 1)
                        });
                    }
                    MemberOp::Remove { member, .. } => {
                        live.remove(&member);
                    }
                }
            }
            members.retain(|id| live.get(id) == Some(&None));
            members.extend(additions.into_iter().enumerate().filter_map(|(i, id)| {
                (live.get(&id) == Some(&Some(i))).then_some(id)
            }));
        } else {
            for op in self.member_ops.for_owner(owner) {
                match *op {
                    MemberOp::Add { member, .. } if !members.contains(&member) => members.push(member),
                    MemberOp::Remove { member, .. } => members.retain(|m| *m != member),
                    _ => {}
                }
            }
        }
        Ok(members)
    }

    /// The owner an element has right now: the pending draft's, else the base
    /// record's. `None` when the element is nowhere.
    pub(crate) fn owner_of(&mut self, refno: RefNo) -> Result<Option<RefNo>, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                Ok(Some(draft.owner))
            }
            Some(ElementWrite::Delete(_)) => Ok(None),
            None => Ok(self
                .engine
                .find_element(refno)?
                .map(|view| view.header().owner)),
        }
    }

    /// The member list an element has right now: the pending draft's, else the
    /// base record's; empty when the element is nowhere.
    pub(crate) fn members_of(&mut self, refno: RefNo) -> Result<Vec<RefNo>, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                Ok(draft.members().to_vec())
            }
            Some(ElementWrite::Delete(_)) => Ok(Vec::new()),
            None => {
                let Some(view) = self.engine.find_element(refno)? else {
                    return Ok(Vec::new());
                };
                let parsed = crate::record::element::ParsedElement::parse_as(
                    &view.raw_bytes,
                    self.text_format,
                )
                .map_err(|detail| TransactionError::Parse { refno, detail })?;
                Ok(parsed.members)
            }
        }
    }

    /// Whether this transaction writes, inserts or deletes `refno`.
    pub(crate) fn has_pending_write(&self, refno: RefNo) -> bool {
        self.writes.contains_key(&refno)
    }

    /// The database file the transaction writes.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The session the transaction is relative to.
    pub(crate) fn base_session(&self) -> u32 {
        self.base_sesno
    }

    /// The noun hash an element has right now, pending or stored — what a
    /// group writer checks a caller's `GPWL` / `GPSET` claim against.
    pub fn noun_of(&mut self, refno: RefNo) -> Result<u32, TransactionError> {
        self.draft_noun(refno, "read")
    }

    /// Refuse unless `refno`'s noun is `expected` (a noun name like `"GPWL"`).
    ///
    /// The group writer's guard: a `GPSET` filed under something that is not a
    /// `GPWL` is invisible to E3D's secondary hierarchy, and nothing later in
    /// the write path complains.
    pub(crate) fn require_noun(
        &mut self,
        refno: RefNo,
        expected: &'static str,
        what: &'static str,
    ) -> Result<(), TransactionError> {
        let found = self.noun_of(refno)?;
        let wanted = e3d_attlib::db1_hash(expected);
        if found == wanted {
            return Ok(());
        }
        Err(TransactionError::NotAGroupContainer {
            refno,
            what,
            expected,
            found: format!("noun {found:#x}"),
        })
    }

    /// Read single-reference attribute `hash` of `refno` as it stands right now
    /// (pending draft if inserted/updated, otherwise the base record). Read-only:
    /// an untouched base element is parsed directly without calling [`Self::draft_mut`].
    pub(crate) fn read_reference_attr(
        &mut self,
        refno: RefNo,
        hash: u32,
    ) -> Result<Option<RefNo>, TransactionError> {
        match self.writes.get(&refno) {
            Some(ElementWrite::Insert(draft) | ElementWrite::Update(draft)) => {
                let template = self.templates.template_for(draft.noun_hash)?;
                Ok(match template {
                    Some(t) => super::attr::read_reference_attribute(draft, t, hash),
                    None => draft
                        .explicit_words(hash)
                        .and_then(|(_, words)| super::attr::refno_from_explicit_words(&words)),
                })
            }
            Some(ElementWrite::Delete(_)) => Ok(None),
            None => Self::committed_reference(&mut self.engine, self.templates, refno, hash),
        }
    }

    /// Absence of a target or a readable scalar descriptor is not evidence
    /// that a connection is free. Use the same check for the locked snapshot
    /// and for the last readable snapshot before a one-way fallback.
    pub(super) fn require_vacant_reference(
        engine: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        refno: RefNo,
        name: &'static str,
    ) -> Result<(), TransactionError> {
        let view = engine.find_element(refno)?.ok_or(TransactionError::NotFound { refno })?;
        let parsed = crate::record::element::ParsedElement::parse_as(&view.raw_bytes, engine.text_format())
            .map_err(|detail| TransactionError::Parse { refno, detail })?;
        let template = templates.template_for(parsed.noun_hash)?
            .ok_or(TransactionError::NoTemplate { noun: parsed.noun_hash })?;
        let existing = super::attr::checked_reference(&parsed, template, e3d_attlib::db1_hash(name))
            .map_err(|reason| TransactionError::Parse { refno, detail: format!("{name}: {reason}") })?;
        if let Some(existing) = existing {
            return Err(TransactionError::ReferenceOccupied { refno, name, existing });
        }
        Ok(())
    }

    fn committed_reference(
        engine: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        refno: RefNo,
        hash: u32,
    ) -> Result<Option<RefNo>, TransactionError> {
        let Some(view) = engine.find_element(refno)? else {
            return Ok(None);
        };
        let parsed =
            crate::record::element::ParsedElement::parse_as(&view.raw_bytes, engine.text_format())
                .map_err(|detail| TransactionError::Parse { refno, detail })?;
        let template = templates.template_for(parsed.noun_hash)?;
        Ok(super::attr::read_reference_from_parsed(
            &parsed, template, hash,
        ))
    }

    fn member_list_is_referenced(&mut self, noun: u32) -> Result<bool, TransactionError> {
        Ok(match self.templates.template_for(noun)? {
            Some(template) => template.member_list_kind == MemberListKind::Referenced,
            None => false,
        })
    }

    /// The name an element stores in the base session, if any.
    fn stored_name(&mut self, refno: RefNo) -> Result<Option<String>, TransactionError> {
        let Some(view) = self.engine.find_element(refno)? else {
            return Ok(None);
        };
        let parsed =
            crate::record::element::ParsedElement::parse_as(&view.raw_bytes, self.text_format)
                .map_err(|detail| TransactionError::Parse { refno, detail })?;
        Ok(crate::element_name::stored_name(&parsed))
    }

    /// Set `draft`'s `NAME` and file the table edits for an insert with a name.
    fn set_name(
        &mut self,
        draft: &mut RecordDraft,
        template: &NounTemplate,
        refno: RefNo,
        old: Option<&str>,
        name: &str,
    ) -> Result<(), TransactionError> {
        let format = self.text_format;
        super::attr::set_attribute(
            draft,
            template,
            e3d_attlib::db1_hash("NAME"),
            &DescriptorValue::Text(name.to_string()),
            format,
        )?;
        Self::file_name_edits(&mut self.names, refno, format, old, Some(name))
    }

    /// Withdraw `old`'s key and file `new`'s, skipping the no-op where they are
    /// equal.
    fn file_name_edits(
        names: &mut Vec<NamedEdit>,
        refno: RefNo,
        format: TextFormat,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<(), TransactionError> {
        if old == new {
            return Ok(());
        }
        if let Some(old) = old {
            let key = crate::index::named::encode_name_as(old, format).map_err(|source| {
                TransactionError::Name {
                    name: old.to_string(),
                    source,
                }
            })?;
            names.push(NamedEdit {
                key,
                refno,
                kind: NamedEditKind::Delete,
            });
        }
        if let Some(new) = new {
            let key = crate::index::named::encode_name_as(new, format).map_err(|source| {
                TransactionError::Name {
                    name: new.to_string(),
                    source,
                }
            })?;
            names.push(NamedEdit {
                key,
                refno,
                kind: NamedEditKind::Insert,
            });
        }
        Ok(())
    }
}

/// page 1，按文件页数判定有没有：只有一页的文件没有 page 1，返回 `None`，page 1 不动。
/// 页数说有、读却失败的是错误：当成没有 page 1，这一批的 bucket 计数不升、新 bucket 不登记，
/// E3D 之后会重发这些号，或在已有元素上重开 bucket。
fn page1_if_present(
    physical_pages: u32,
    read: impl FnOnce() -> Result<Vec<u8>, WriteError>,
) -> Result<Option<Vec<u8>>, WriteError> {
    if physical_pages < 2 {
        return Ok(None);
    }
    read().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_pending_name_handles_release_reuse_then_original_delete() {
        let e1 = RefNo::new(24384, 10);
        let e2 = RefNo::new(24384, 20);
        let fmt = TextFormat::Utf8;
        let mut names = Vec::new();

        // E1 originally named /A is renamed to /TEMP, freeing /A.
        Transaction::file_name_edits(&mut names, e1, fmt, Some("/A"), Some("/TEMP")).unwrap();
        assert_eq!(Transaction::resolve_pending_name(&names, fmt, "/A"), Some(None));
        assert_eq!(Transaction::resolve_pending_name(&names, fmt, "/TEMP"), Some(Some(e1)));

        // E2 claims /A.
        Transaction::file_name_edits(&mut names, e2, fmt, None, Some("/A")).unwrap();
        assert_eq!(Transaction::resolve_pending_name(&names, fmt, "/A"), Some(Some(e2)));

        // E1 is later deleted: re-filing E1's base Delete(/A) must not shadow active E2.
        names.retain(|edit| edit.refno != e1);
        Transaction::file_name_edits(&mut names, e1, fmt, Some("/A"), None).unwrap();
        assert_eq!(Transaction::resolve_pending_name(&names, fmt, "/A"), Some(Some(e2)));

        // Once E2 is also deleted, /A resolves to absent.
        names.retain(|edit| edit.refno != e2);
        assert_eq!(Transaction::resolve_pending_name(&names, fmt, "/A"), Some(None));
    }

    #[test]
    fn a_file_without_page_1_has_no_page_1_to_read() {
        let page1 = page1_if_present(1, || unreachable!("a one-page file has no page 1"));
        assert!(matches!(page1, Ok(None)));
    }

    #[test]
    fn a_page_1_that_cannot_be_read_is_an_error() {
        let failed = page1_if_present(2, || {
            Err(WriteError::io_page(Path::new("db"), 1, std::io::ErrorKind::UnexpectedEof.into()))
        });
        assert!(matches!(failed, Err(WriteError::IoPage { page_no: 1, .. })), "{failed:?}");
        assert!(matches!(page1_if_present(2, || Ok(vec![7])), Ok(Some(page)) if page == [7]));
    }
}
