//! Multi-write merge — the conflict scan and three-way rebase of a save
//! (`docs/plans/2026-09-20-dabacon-write-path-algorithms.md` §2 阶段 3, A3a).

pub mod record_merge;

use std::collections::{HashMap, HashSet};

use crate::index::{IndexCandidate, IndexCursor, IndexDiff, NamedKey};
use crate::record::template::{MemberListKind, TemplateProvider};
use crate::refno::RefNo;
use crate::ReadOnlyEngine;

use self::record_merge::{
    member_list_diff, three_way_merge_and_clashes, ClashSite, MemberEdit, MemberMerge,
    MemberStanding, MergeMode, ThreeWayOutcome,
};
use super::{
    CommitReport, ElementWrite, NamedEdit, NamedEditKind, RecordDraft, SessionRequest,
    StagedSession, WriteError,
};

/// Elements deleted or touched since `base` in the `latest` session.
#[derive(Default)]
pub(crate) struct CommittedDiff {
    deleted: HashSet<RefNo>,
    changed: HashSet<RefNo>,
}

/// Minimal read seam for scanning conflicts and rebasing updates between
/// `base` and `latest` sessions without coupling merge logic to file paths.
pub(crate) trait MergeSource {
    fn diff_from(&mut self, base: &Self) -> Result<CommittedDiff, WriteError>;
    fn contains_element(&mut self, refno: RefNo) -> Result<bool, WriteError>;
    fn lookup_name(&mut self, key: &NamedKey) -> Result<Option<RefNo>, WriteError>;
    fn find_draft(&mut self, refno: RefNo) -> Result<Option<RecordDraft>, WriteError>;
    fn element_owner(&mut self, refno: RefNo) -> Result<Option<RefNo>, WriteError> {
        Ok(self.find_draft(refno)?.map(|draft| draft.owner))
    }
}

impl MergeSource for ReadOnlyEngine {
    fn diff_from(&mut self, base: &Self) -> Result<CommittedDiff, WriteError> {
        let base_root = base.index_root();
        let latest_root = self.index_root();
        let committed = IndexDiff::new(self.pages_mut(), base_root, latest_root)
            .finish()
            .map_err(|e| other(e.to_string()))?;
        let mut diff = CommittedDiff::default();
        for item in &committed.changes {
            match item {
                IndexCandidate::Deleted { refno, .. } => {
                    diff.deleted.insert(*refno);
                }
                IndexCandidate::Inserted { refno, .. } | IndexCandidate::Modified { refno, .. } => {
                    diff.changed.insert(*refno);
                }
            }
        }
        Ok(diff)
    }

    fn contains_element(&mut self, refno: RefNo) -> Result<bool, WriteError> {
        let root = self.index_root();
        let found = IndexCursor::at_root(self.pages_mut(), root)
            .seek(refno)
            .map_err(|e| other(e.to_string()))?;
        Ok(found.found.is_some())
    }

    fn lookup_name(&mut self, key: &NamedKey) -> Result<Option<RefNo>, WriteError> {
        let Some(mut table) = self.name_table() else {
            return Ok(None);
        };
        table.lookup(key).map_err(|e| other(e.to_string()))
    }

    fn find_draft(&mut self, refno: RefNo) -> Result<Option<RecordDraft>, WriteError> {
        let Some(view) = self.find_element(refno)? else {
            return Ok(None);
        };
        Ok(Some(RecordDraft::from_record_bytes(&view.raw_bytes)?))
    }

    fn element_owner(&mut self, refno: RefNo) -> Result<Option<RefNo>, WriteError> {
        Ok(self.find_element(refno)?.map(|view| view.header().owner))
    }
}

/// What a merge does where the writer and the committed session changed the
/// **same** attribute, owner or reference list of one element to different
/// ends (a change to different attributes, or to a member-by-member list,
/// composes and is no clash).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnClash {
    /// Break the tie by [`MergeMode`]: the writer's value under plain
    /// `SAVEWORK`, the committed one under extract flush — what `core.dll`
    /// does, silently. The default at this level.
    #[default]
    WriterWins,
    /// Refuse the whole merge with the list of clashes
    /// ([`WriteError::MergeClashes`]) and write nothing, so the caller can
    /// look at what the other side did and decide. The
    /// [`Transaction`](super::Transaction) facade's default.
    Refuse,
}

/// What a merge may consult beyond the file itself.
#[derive(Default)]
pub struct MergeOptions<'a> {
    /// The schema templates for the database's type (`desvir.dat` for a
    /// DESIGN database), used to tell a noun whose member list is a reference
    /// list ([`MemberListKind::Referenced`]) — merged whole — from one whose
    /// members are its children — merged member by member, and to keep the
    /// keyed tables (`TYPEX`, the reverse-reference tables) in step with what
    /// is written ([`super::WriteOptions`]). `None` merges every noun member
    /// by member and carries the tables over untouched.
    pub templates: Option<&'a mut TemplateProvider>,
    /// Break a same-attribute clash the extract-flush way — the committed
    /// (latest) side wins — rather than the plain `SAVEWORK` way where the
    /// writer wins ([`MergeMode`]). This is `core.dll`'s fourth claims-manager
    /// slot (`DXSWK2`): flushing an extract back to the master keeps what the
    /// master gained since the extract was taken. `false` is plain `SAVEWORK`.
    pub extract_flush: bool,
    /// Whether a same-attribute clash is broken ([`OnClash::WriterWins`], by
    /// `extract_flush`) or refused ([`OnClash::Refuse`]).
    pub on_clash: OnClash,
}

/// One thing both the writer and the committed session changed on one
/// element, to different ends — what [`OnClash::Refuse`] refuses a merge over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeClash {
    pub refno: RefNo,
    pub site: ClashSite,
    /// The attribute's hash: the explicit field's, or — with the templates at
    /// hand — the attribute whose implicit slot holds the clashing word.
    pub attribute: Option<u32>,
    pub detail: String,
}

impl MergeClash {
    pub(crate) fn summary(clashes: &[MergeClash]) -> String {
        clashes
            .iter()
            .map(|c| c.detail.clone())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl MergeOptions<'_> {
    /// The member-list arm for an element of `noun_hash`: whole-list only when
    /// the templates are at hand and say the noun's members are references;
    /// a noun the templates do not know merges member by member.
    fn member_merge_for(&mut self, noun_hash: u32) -> Result<MemberMerge, WriteError> {
        let Some(templates) = self.templates.as_deref_mut() else {
            return Ok(MemberMerge::MemberByMember);
        };
        let kind = templates
            .template_for(noun_hash)?
            .map_or(MemberListKind::Unknown, |template| {
                template.member_list_kind
            });
        Ok(if kind == MemberListKind::Referenced {
            MemberMerge::WholeList
        } else {
            MemberMerge::MemberByMember
        })
    }

    /// A [`MergeClash`] for `site` on `refno` of `noun_hash`, the attribute
    /// named where the templates can name it.
    fn describe_clash(
        &mut self,
        refno: RefNo,
        noun_hash: u32,
        site: ClashSite,
    ) -> Result<MergeClash, WriteError> {
        let attribute = match site {
            ClashSite::ExplicitAttribute(hash) => Some(hash),
            ClashSite::ImplicitWord(index) => match self.templates.as_deref_mut() {
                Some(templates) => templates.template_for(noun_hash)?.and_then(|template| {
                    template
                        .attrs
                        .iter()
                        .find(|attr| {
                            let offset = attr.wide.location.word_offset() as usize;
                            offset != 0
                                && (offset..offset + attr.wide.storage_words as usize)
                                    .contains(&index)
                        })
                        .map(|attr| attr.hash)
                }),
                None => None,
            },
            ClashSite::Owner | ClashSite::MemberList => None,
        };
        let name = attribute.map(|hash| {
            e3d_attlib::lookup_system_name(hash)
                .map(str::to_string)
                .or_else(|| e3d_attlib::db1_dehash(hash))
                .unwrap_or_else(|| format!("{hash:#x}"))
        });
        let detail = match (site, &name) {
            (ClashSite::Owner, _) => format!(
                "{refno}: moved here and moved in the committed session, to different owners"
            ),
            (ClashSite::MemberList, _) => {
                format!("{refno}: its reference list was changed here and in the committed session")
            }
            (ClashSite::ImplicitWord(index), None) => {
                format!(
                    "{refno}: implicit word {index} was changed here and in the committed session"
                )
            }
            (_, Some(name)) => {
                format!("{refno}: {name} was changed here and in the committed session")
            }
            (ClashSite::ExplicitAttribute(hash), None) => {
                format!(
                    "{refno}: attribute {hash:#x} was changed here and in the committed session"
                )
            }
        };
        Ok(MergeClash {
            refno,
            site,
            attribute,
            detail,
        })
    }
}

/// `core.dll`'s conflict codes, from message group 43 (`460 + code`).
pub mod code {
    /// A name the writer takes is already given to another element.
    pub const NAME_TAKEN: u32 = 561;
    /// An element the writer changed was deleted by the committed session.
    pub const CHANGED_UNDER_DELETE: u32 = 562;
    /// An element the writer deleted was changed by the committed session.
    pub const DELETED_UNDER_CHANGE: u32 = 590;
}

/// One reason a merge was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeConflict {
    /// A `core.dll` code (561/562/590), or 0 for the overlap this crate cannot
    /// yet merge.
    pub code: u32,
    pub refno: Option<RefNo>,
    pub name: Option<String>,
    pub detail: String,
}

impl MergeConflict {
    pub(crate) fn summary(conflicts: &[MergeConflict]) -> String {
        conflicts
            .iter()
            .map(|c| c.detail.clone())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Which elements the writer's edits touch, classified.
#[derive(Default)]
struct WorkingChanges {
    inserted: HashSet<RefNo>,
    modified: HashSet<RefNo>,
    deleted: HashSet<RefNo>,
}

impl WorkingChanges {
    fn of(elements: &[ElementWrite]) -> Self {
        let mut out = Self::default();
        for element in elements {
            match element {
                ElementWrite::Insert(draft) => out.inserted.insert(draft.refno),
                ElementWrite::Update(draft) => out.modified.insert(draft.refno),
                ElementWrite::Delete(refno) => out.deleted.insert(*refno),
            };
        }
        out
    }
}

/// Merge the writer's edits onto the file's latest session, refusing on a
/// conflict with what was committed since `base_sesno`.
///
/// `elements` and `name_edits` are the writer's changes relative to the base
/// session (the one they opened at). On a clean merge they are written on top
/// of the latest session, exactly as [`write_element_session`] writes a plain
/// change, with the session's `BASESN` set to `base_sesno`.
///
/// This is [`write_merge_session_with`] at [`MergeOptions::default`]: every
/// noun's member list merges member by member.
///
/// As with [`write_element_session`], the refnos are the caller's and page 1's
/// bucket counters are left as they are; a [`Transaction`] raises them.
///
/// [`write_element_session`]: super::write_element_session
/// [`Transaction`]: super::Transaction
pub fn write_merge_session(
    path: impl AsRef<std::path::Path>,
    request: &SessionRequest<'_>,
    base_sesno: u32,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
) -> Result<CommitReport, WriteError> {
    write_merge_session_with(
        path,
        request,
        base_sesno,
        elements,
        name_edits,
        MergeOptions::default(),
    )
}

/// [`write_merge_session`] with [`MergeOptions`]: hand it the schema's
/// templates and a noun whose members are references (`GROU`) has its list
/// merged whole, the way `core.dll` does.
pub fn write_merge_session_with(
    path: impl AsRef<std::path::Path>,
    request: &SessionRequest<'_>,
    base_sesno: u32,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: MergeOptions<'_>,
) -> Result<CommitReport, WriteError> {
    stage_merge_session_with(path, request, base_sesno, elements, name_edits, options)?.commit()
}

/// The two-phase form of [`write_merge_session_with`]: the conflict scan, the
/// clash scan ([`OnClash`]), the rebase, and the staging of every page but
/// page 0 — leaving the commit to [`StagedSession::commit`], which refuses
/// ([`WriteError::Moved`]) if yet another session was committed meanwhile.
/// Nothing is written when a conflict or a refused clash comes back.
pub fn stage_merge_session_with(
    path: impl AsRef<std::path::Path>,
    request: &SessionRequest<'_>,
    base_sesno: u32,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: MergeOptions<'_>,
) -> Result<StagedSession, WriteError> {
    let mut file = super::PageFile::open(path.as_ref())?;
    file.lock_for_write()?;
    let (_, _, _, latest) = super::read_base(&mut file)?;
    let mut options = options;
    let rebased = prepare_merge(
        path.as_ref(),
        base_sesno,
        latest.sesno,
        elements,
        name_edits,
        &mut options,
    )?;
    super::stage_session_locked(super::StageContext {
        request,
        elements: &rebased,
        name_edits,
        base_sesno: Some(base_sesno),
        templates: options.templates,
        spatial: None,
        file,
        expected: Some(latest.page.page),
        page1: None,
    })
}

/// Scan and rebase against the same session fixed by the caller's write lock.
pub(crate) fn prepare_merge(
    path: &std::path::Path,
    base_sesno: u32,
    latest_sesno: u32,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: &mut MergeOptions<'_>,
) -> Result<Vec<ElementWrite>, WriteError> {
    let mut base = ReadOnlyEngine::open_at(path, base_sesno)?;
    let mut latest = ReadOnlyEngine::open_at(path, latest_sesno)?;
    prepare_merge_with(&mut base, &mut latest, elements, name_edits, options)
}

/// Scan conflicts and rebase updates against already-opened `base` and `latest`
/// views.
pub(crate) fn prepare_merge_with<S: MergeSource>(
    base: &mut S,
    latest: &mut S,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
    options: &mut MergeOptions<'_>,
) -> Result<Vec<ElementWrite>, WriteError> {
    let conflicts = scan_conflicts(base, latest, elements, name_edits)?;
    if !conflicts.is_empty() {
        return Err(WriteError::MergeConflicts(conflicts));
    }
    rebase_updates(base, latest, elements, options)
}

/// Rebase each of the writer's element updates onto the committed record, so a
/// change composes with what was committed since the base rather than
/// overwriting it. Inserts and deletes pass through unchanged.
fn rebase_updates<S: MergeSource>(
    base: &mut S,
    latest: &mut S,
    elements: &[ElementWrite],
    options: &mut MergeOptions<'_>,
) -> Result<Vec<ElementWrite>, WriteError> {
    let mode = if options.extract_flush {
        MergeMode::ExtractFlush
    } else {
        MergeMode::PlainSaveWork
    };
    let collect_clashes = options.on_clash == OnClash::Refuse;
    let mut out = Vec::with_capacity(elements.len());
    let mut re_parented: Vec<(RefNo, RefNo)> = Vec::new();
    let mut clashes: Vec<MergeClash> = Vec::new();

    for element in elements {
        match element {
            ElementWrite::Update(working) => {
                let base_draft = base.find_draft(working.refno)?;
                let latest_draft = latest.find_draft(working.refno)?;
                match (base_draft, latest_draft) {
                    (Some(base_draft), Some(latest_draft)) => {
                        let member_merge = options.member_merge_for(latest_draft.noun_hash)?;
                        let mut standing_cache: Option<HashMap<RefNo, MemberStanding>> = None;
                        let outcome = three_way_merge_and_clashes::<WriteError>(
                            &base_draft,
                            &latest_draft,
                            working,
                            member_merge,
                            mode,
                            collect_clashes,
                            |member| {
                                if standing_cache.is_none() {
                                    standing_cache = Some(member_standing(
                                        base,
                                        latest,
                                        base_draft.members(),
                                        working.members(),
                                    )?);
                                }
                                Ok(standing_cache
                                    .as_ref()
                                    .and_then(|map| map.get(&member).copied()))
                            },
                        )?;

                        match outcome {
                            ThreeWayOutcome::Clashes(sites) => {
                                for site in sites {
                                    clashes.push(options.describe_clash(
                                        working.refno,
                                        latest_draft.noun_hash,
                                        site,
                                    )?);
                                }
                            }
                            ThreeWayOutcome::Merged(merged) => {
                                let writer_moved = working.owner != base_draft.owner;
                                if writer_moved
                                    && merged.owner == working.owner
                                    && merged.owner != latest_draft.owner
                                {
                                    re_parented.push((working.refno, latest_draft.owner));
                                }
                                if !merged.content_eq(&latest_draft) {
                                    out.push(ElementWrite::Update(merged));
                                }
                            }
                        }
                    }
                    _ => out.push(ElementWrite::Update(working.clone())),
                }
            }
            other => out.push(other.clone()),
        }
    }
    if !clashes.is_empty() {
        return Err(WriteError::MergeClashes(clashes));
    }
    for (member, committed_owner) in re_parented {
        detach_from_committed_owner(&mut out, latest, committed_owner, member)?;
    }
    Ok(out)
}

/// `sub_5B211C0`'s member-list fix-up for an element the merge re-parents: on
/// the owner the *committed* record names (`4GTE` it in the merged state),
/// locate the element in its member list (`4FA` with `FIRST`) and delete that
/// entry.
fn detach_from_committed_owner<S: MergeSource>(
    out: &mut Vec<ElementWrite>,
    latest: &mut S,
    committed_owner: RefNo,
    member: RefNo,
) -> Result<(), WriteError> {
    for element in out.iter_mut() {
        match element {
            ElementWrite::Update(draft) | ElementWrite::Insert(draft)
                if draft.refno == committed_owner =>
            {
                draft.remove_member(member);
                return Ok(());
            }
            ElementWrite::Delete(refno) if *refno == committed_owner => return Ok(()),
            _ => {}
        }
    }
    let Some(mut draft) = latest.find_draft(committed_owner)? else {
        return Ok(());
    };
    if draft.remove_member(member) {
        out.push(ElementWrite::Update(draft));
    }
    Ok(())
}

/// Where each member the writer added to a list stands in the base and latest
/// sessions, keyed by member.
fn member_standing<S: MergeSource>(
    base: &mut S,
    latest: &mut S,
    base_members: &[RefNo],
    working_members: &[RefNo],
) -> Result<HashMap<RefNo, MemberStanding>, WriteError> {
    let mut out = HashMap::new();
    for edit in member_list_diff(base_members, working_members) {
        let MemberEdit::Added { member, .. } = edit else {
            continue;
        };
        let standing = MemberStanding {
            base_owner: base.element_owner(member)?,
            latest_owner: latest.element_owner(member)?,
        };
        out.insert(member, standing);
    }
    Ok(out)
}

/// The three-view conflict scan comparing base↔latest against the writer's edits.
fn scan_conflicts<S: MergeSource>(
    base: &S,
    latest: &mut S,
    elements: &[ElementWrite],
    name_edits: &[NamedEdit],
) -> Result<Vec<MergeConflict>, WriteError> {
    let working = WorkingChanges::of(elements);
    let committed = latest.diff_from(base)?;
    let theirs_deleted = committed.deleted;
    let theirs_changed = committed.changed;

    let mut conflicts = Vec::new();

    for refno in &working.modified {
        if theirs_deleted.contains(refno) {
            conflicts.push(MergeConflict {
                code: code::CHANGED_UNDER_DELETE,
                refno: Some(*refno),
                name: None,
                detail: format!(
                    "562: {refno} was changed here but deleted in the committed session"
                ),
            });
        }
    }
    for refno in &working.deleted {
        if theirs_changed.contains(refno) {
            conflicts.push(MergeConflict {
                code: code::DELETED_UNDER_CHANGE,
                refno: Some(*refno),
                name: None,
                detail: format!(
                    "590: {refno} was deleted here but changed in the committed session"
                ),
            });
        }
    }
    for refno in &working.inserted {
        if latest.contains_element(*refno)? {
            conflicts.push(MergeConflict {
                code: code::DELETED_UNDER_CHANGE,
                refno: Some(*refno),
                name: None,
                detail: format!(
                    "590: {refno} was inserted here but the committed session already has it"
                ),
            });
        }
    }

    if name_edits.iter().any(|e| e.kind == NamedEditKind::Insert) {
        for edit in name_edits {
            if edit.kind != NamedEditKind::Insert {
                continue;
            }
            if let Some(existing) = latest.lookup_name(&edit.key)? {
                if existing != edit.refno {
                    conflicts.push(MergeConflict {
                        code: code::NAME_TAKEN,
                        refno: Some(existing),
                        name: Some(edit.key.text()),
                        detail: format!(
                            "561: the name {:?} is already taken by {existing} in the committed session",
                            edit.key.text()
                        ),
                    });
                }
            }
        }
    }

    Ok(conflicts)
}

/// Wrap a lower layer's error string as a crate error, then a write error.
fn other(detail: String) -> WriteError {
    WriteError::from(crate::error::E3dReaderError::Other(detail))
}

#[cfg(test)]
mod tests {
    use super::super::record::SET_TYPE_CODE;
    use super::*;

    #[derive(Default)]
    struct MemoryMergeSource {
        elements: HashMap<RefNo, RecordDraft>,
        names: HashMap<String, RefNo>,
    }

    impl MemoryMergeSource {
        fn insert(&mut self, draft: RecordDraft) {
            self.elements.insert(draft.refno, draft);
        }

        fn insert_name(&mut self, name: &str, refno: RefNo) {
            self.names.insert(name.to_string(), refno);
        }
    }

    impl MergeSource for MemoryMergeSource {
        fn diff_from(&mut self, base: &Self) -> Result<CommittedDiff, WriteError> {
            let mut diff = CommittedDiff::default();
            for (&refno, draft) in &self.elements {
                match base.elements.get(&refno) {
                    None => {
                        diff.changed.insert(refno);
                    }
                    Some(prev) if !draft.content_eq(prev) => {
                        diff.changed.insert(refno);
                    }
                    Some(_) => {}
                }
            }
            for &refno in base.elements.keys() {
                if !self.elements.contains_key(&refno) {
                    diff.deleted.insert(refno);
                }
            }
            Ok(diff)
        }

        fn contains_element(&mut self, refno: RefNo) -> Result<bool, WriteError> {
            Ok(self.elements.contains_key(&refno))
        }

        fn lookup_name(&mut self, key: &NamedKey) -> Result<Option<RefNo>, WriteError> {
            Ok(self.names.get(&key.text()).copied())
        }

        fn find_draft(&mut self, refno: RefNo) -> Result<Option<RecordDraft>, WriteError> {
            Ok(self.elements.get(&refno).cloned())
        }
    }

    fn draft(refno: RefNo, owner: RefNo, attrs: &[u32], members: Vec<RefNo>) -> RecordDraft {
        let mut implicit = vec![0u32; 11];
        implicit.extend_from_slice(attrs);
        RecordDraft::new(refno, 0x861E0, owner, implicit, members, vec![]).unwrap()
    }

    #[test]
    fn memory_merge_reports_561_562_and_590_conflicts() {
        let (r1, r2, r3, owner) = (
            RefNo::new(1, 10),
            RefNo::new(1, 20),
            RefNo::new(1, 30),
            RefNo::new(1, 1),
        );
        let mut base = MemoryMergeSource::default();
        base.insert(draft(r1, owner, &[10], vec![]));
        base.insert(draft(r2, owner, &[20], vec![]));

        let mut latest = MemoryMergeSource::default();
        // r1 deleted, r2 changed, r3 inserted and named "/TAKEN"
        latest.insert(draft(r2, owner, &[22], vec![]));
        latest.insert(draft(r3, owner, &[30], vec![]));
        latest.insert_name("/TAKEN", r3);

        let working = [
            ElementWrite::Update(draft(r1, owner, &[11], vec![])),
            ElementWrite::Delete(r2),
            ElementWrite::Insert(draft(r3, owner, &[31], vec![])),
        ];
        let name_edits = [NamedEdit {
            refno: RefNo::new(1, 99),
            key: crate::index::encode_name("/TAKEN"),
            kind: NamedEditKind::Insert,
        }];
        let mut opts = MergeOptions::default();
        let err = prepare_merge_with(&mut base, &mut latest, &working, &name_edits, &mut opts)
            .unwrap_err();
        let WriteError::MergeConflicts(conflicts) = err else {
            panic!("expected MergeConflicts, got {err:?}");
        };
        let codes: Vec<u32> = conflicts.iter().map(|c| c.code).collect();
        assert!(codes.contains(&code::CHANGED_UNDER_DELETE));
        assert!(codes.contains(&code::DELETED_UNDER_CHANGE));
        assert!(codes.contains(&code::NAME_TAKEN));
    }

    #[test]
    fn memory_merge_handles_clash_modes_udastb_standing_reparent_and_convergence() {
        let (r_clash, r_reparent, old_owner, new_owner, deleted_child) = (
            RefNo::new(1, 10),
            RefNo::new(1, 11),
            RefNo::new(1, 2),
            RefNo::new(1, 3),
            RefNo::new(1, 50),
        );

        let mut base = MemoryMergeSource::default();
        let mut d_clash_base = draft(r_clash, old_owner, &[10, 20], vec![]);
        d_clash_base.set_explicit_words(0xDA, SET_TYPE_CODE, vec![4, 1, 100, 0]);
        base.insert(d_clash_base.clone());
        base.insert(draft(r_reparent, old_owner, &[1], vec![]));
        base.insert(draft(old_owner, RefNo::new(1, 1), &[0], vec![r_reparent]));
        base.insert(draft(deleted_child, old_owner, &[0], vec![]));

        let mut latest = MemoryMergeSource::default();
        let mut d_clash_latest = draft(r_clash, old_owner, &[11, 20], vec![]);
        d_clash_latest.set_explicit_words(
            0xDA,
            SET_TYPE_CODE,
            vec![4, 1, 100, 0, 4, 2, 200, 0],
        );
        latest.insert(d_clash_latest);
        latest.insert(draft(r_reparent, old_owner, &[2], vec![]));
        latest.insert(draft(old_owner, RefNo::new(1, 1), &[0], vec![r_reparent]));
        // deleted_child is absent from latest

        let mut d_clash_working = draft(r_clash, old_owner, &[12, 20], vec![deleted_child]);
        d_clash_working.set_explicit_words(
            0xDA,
            SET_TYPE_CODE,
            vec![4, 1, 100, 0, 4, 3, 300, 0],
        );
        let d_reparent_working = draft(r_reparent, new_owner, &[1], vec![]);

        // OnClash::Refuse catches implicit word 11 clash, while UDASTB does not clash.
        let mut refuse_opts = MergeOptions {
            on_clash: OnClash::Refuse,
            ..MergeOptions::default()
        };
        let err = prepare_merge_with(
            &mut base,
            &mut latest,
            &[
                ElementWrite::Update(d_clash_working.clone()),
                ElementWrite::Update(d_reparent_working.clone()),
            ],
            &[],
            &mut refuse_opts,
        )
        .unwrap_err();
        let WriteError::MergeClashes(clashes) = err else {
            panic!("expected MergeClashes, got {err:?}");
        };
        assert_eq!(clashes.len(), 1);
        assert_eq!(clashes[0].site, ClashSite::ImplicitWord(11));

        // WriterWins reconciles UDASTB, blocks deleted_child, and detaches r_reparent from old_owner.
        let mut win_opts = MergeOptions::default();
        let updates = prepare_merge_with(
            &mut base,
            &mut latest,
            &[
                ElementWrite::Update(d_clash_working.clone()),
                ElementWrite::Update(d_reparent_working.clone()),
            ],
            &[],
            &mut win_opts,
        )
        .unwrap();
        let merged_clash = updates
            .iter()
            .find_map(|w| match w {
                ElementWrite::Update(d) if d.refno == r_clash => Some(d),
                _ => None,
            })
            .unwrap();
        assert_eq!(merged_clash.implicit()[11], 12);
        assert!(merged_clash.members().is_empty(), "deleted_child is blocked");
        assert_eq!(
            merged_clash.explicit_words(0xDA).map(|(_, d)| d),
            Some(vec![4, 1, 100, 0, 4, 2, 200, 0, 4, 3, 300, 0])
        );
        let detached_owner = updates
            .iter()
            .find_map(|w| match w {
                ElementWrite::Update(d) if d.refno == old_owner => Some(d),
                _ => None,
            })
            .unwrap();
        assert!(detached_owner.members().is_empty());

        // Convergence: extract_flush where working matches latest emits 0 updates.
        let mut flush_opts = MergeOptions {
            extract_flush: true,
            ..MergeOptions::default()
        };
        let converged = prepare_merge_with(
            &mut base,
            &mut latest,
            &[ElementWrite::Update(draft(r_reparent, old_owner, &[2], vec![]))],
            &[],
            &mut flush_opts,
        )
        .unwrap();
        assert!(converged.is_empty());
    }
}
