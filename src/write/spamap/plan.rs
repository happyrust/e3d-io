use super::{EndState, SpatialStage};
use crate::core_rules::{self, BranchChange, BranchRow, DescendantKind, RuleSet, Scope, Trigger};
use crate::index::SpamapEntry;
use crate::refno::RefNo;
use crate::spatial::aabb::{AabbOutcome, BuiltInAabb, ChainComposer};
use crate::spatial::branch::codec::{
    BranchCodec, BranchCodecError, BranchElementOutcome, BranchEncoded, BranchMissing,
    KDisposition, MemberBoxSource,
};
use crate::spatial::branch::{BranchGeometryError, EntryKind};
use crate::spatial::codec::{Encoded, SpamapCodec};
use crate::spatial::{
    AabbSource, ElementSpatial, MissingAabb, MissingReason, RecomputeCause, SpatialError,
    SpatialPolicy, SpatialReport, SpatialState, WorldAabb,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub(crate) struct SpamapEditSet {
    pub(crate) deletes: BTreeSet<[u32; 4]>,
    pub(crate) inserts: BTreeMap<[u32; 4], [u32; 7]>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct SpamapPlan {
    pub(crate) edits: SpamapEditSet,
    pub(crate) report: SpatialReport,
}
#[derive(Default)]
pub(crate) struct RecordPatches {
    slots: Vec<RecordItemPatch>,
    new_head_tubes: Vec<RefNo>,
}

struct RecordItemPatch {
    refno: RefNo,
    key0: u32,
    k: u32,
}

trait RecomputeView: SpatialState {
    fn previous_state(&self) -> &dyn SpatialState;
    fn drafts(&self) -> &BTreeMap<RefNo, Option<super::super::RecordDraft>>;
    fn inserted(&self, r: RefNo) -> bool;
    fn old_record(&self, r: RefNo) -> Option<super::super::RecordDraft>;
    fn final_record(&self, r: RefNo) -> Option<super::super::RecordDraft>;
    fn changed_attrs(
        &self,
        r: RefNo,
        old: &super::super::RecordDraft,
        new: &super::super::RecordDraft,
    ) -> Vec<u32>;
    fn children(&self, r: RefNo, deleted: bool) -> Vec<RefNo>;
}
impl RecomputeView for EndState<'_, '_> {
    fn previous_state(&self) -> &dyn SpatialState {
        self.previous
    }
    fn drafts(&self) -> &BTreeMap<RefNo, Option<super::super::RecordDraft>> {
        &self.drafts
    }
    fn inserted(&self, r: RefNo) -> bool {
        self.inserted.contains(&r)
    }
    fn old_record(&self, r: RefNo) -> Option<super::super::RecordDraft> {
        self.previous.record(r).ok().flatten()
    }
    fn final_record(&self, r: RefNo) -> Option<super::super::RecordDraft> {
        self.record(r).ok().flatten()
    }
    fn changed_attrs(
        &self,
        r: RefNo,
        old: &super::super::RecordDraft,
        new: &super::super::RecordDraft,
    ) -> Vec<u32> {
        self.changed_attrs_for(r, old, new)
    }
    fn children(&self, r: RefNo, deleted: bool) -> Vec<RefNo> {
        self.children(r, deleted)
    }
}

#[derive(Debug, Clone, Default)]
struct RecomputeTarget {
    causes: Vec<RecomputeCause>,
    branch_kinds: BTreeSet<EntryKind>,
}

#[derive(Debug, Clone, Default)]
struct RecomputePlan {
    targets: BTreeMap<RefNo, RecomputeTarget>,
}

fn geometric(noun: u32) -> bool {
    matches!(crate::spatial::rules::imap_of(noun), 1 | 5 | 7)
}
fn add_cause(targets: &mut BTreeMap<RefNo, RecomputeTarget>, r: RefNo, cause: RecomputeCause) {
    let causes = &mut targets.entry(r).or_default().causes;
    if !causes.contains(&cause) {
        causes.push(cause);
    }
}
fn descendants(
    end: &impl RecomputeView,
    ancestor: RefNo,
    kind: DescendantKind,
    deleted: bool,
    cause: RecomputeCause,
    targets: &mut BTreeMap<RefNo, RecomputeTarget>,
) {
    if !deleted
        && !end
            .noun(ancestor)
            .is_some_and(crate::spatial::rules::mpbox_walks_below)
    {
        return;
    }
    let mut stack: Vec<_> = end
        .children(ancestor, deleted)
        .into_iter()
        .map(|r| (r, 1))
        .collect();
    let mut seen = HashSet::from([ancestor]);
    while let Some((r, depth)) = stack.pop() {
        if !seen.insert(r) {
            continue;
        }
        if deleted
            || (end.noun(r).is_some_and(geometric) && core_rules::descendants_included(kind, depth))
        {
            add_cause(targets, r, cause.clone());
        }
        if deleted
            || end
                .noun(r)
                .is_some_and(crate::spatial::rules::mpbox_walks_below)
        {
            stack.extend(end.children(r, deleted).into_iter().map(|r| (r, depth + 1)));
        }
    }
}
fn first_non3(state: &dyn SpatialState, r: RefNo) -> Option<RefNo> {
    let mut at = state.owner(r);
    let mut seen = HashSet::new();
    while let Some(r) = at {
        if !seen.insert(r) {
            return None;
        }
        let noun = state.noun(r)?;
        if crate::spatial::rules::imap_of(noun) != 3 {
            return geometric(noun).then_some(r);
        }
        at = state.owner(r);
    }
    None
}

fn is_branch_owner(state: &dyn SpatialState, r: RefNo) -> bool {
    state
        .noun(r)
        .is_some_and(crate::spatial::rules::records_its_members)
}

fn is_non_break_atta(state: &dyn SpatialState, r: RefNo) -> bool {
    crate::spatial::branch::codec::is_non_break_atta(state, r)
}

/// Headward neighbour along `state.members(owner)`: `MPBXBR` walks tail-to-head
/// (`members.iter().rev()`), so `members[0]` is nearest the head and
/// `members[idx - 1 ..= 0]` are headward of `members[idx]`. Skips non-break
/// `ATTA`s per requirement 5.1 (W-Q2-A).
fn headward_chain_neighbour(state: &dyn SpatialState, owner: RefNo, at: RefNo) -> Option<RefNo> {
    let members = state.members(owner)?;
    let idx = members.iter().position(|&m| m == at)?;
    members[..idx]
        .iter()
        .rev()
        .copied()
        .find(|&m| !is_non_break_atta(state, m))
}

fn detect_reordered(end: &impl RecomputeView) -> BTreeSet<RefNo> {
    let mut reordered = BTreeSet::new();
    for (&r, draft) in end.drafts() {
        if let (Some(draft), Some(old)) = (draft, end.old_record(r)) {
            let members: HashSet<_> = draft.members().iter().copied().collect();
            let shared: HashSet<_> = old
                .members()
                .iter()
                .copied()
                .filter(|m| members.contains(m))
                .collect();
            let before: Vec<_> = old
                .members()
                .iter()
                .filter(|m| shared.contains(m))
                .copied()
                .collect();
            let after: Vec<_> = draft
                .members()
                .iter()
                .filter(|m| shared.contains(m))
                .copied()
                .collect();
            for (a, b) in before.iter().zip(&after) {
                if a != b {
                    reordered.insert(*a);
                    reordered.insert(*b);
                }
            }
        }
    }
    reordered
}

fn collect_branch_owners_below(end: &impl RecomputeView, ancestor: RefNo) -> Vec<RefNo> {
    if !end
        .noun(ancestor)
        .is_some_and(crate::spatial::rules::mpbox_walks_below)
    {
        return Vec::new();
    }
    let mut owners = Vec::new();
    let mut stack: Vec<RefNo> = end.children(ancestor, false);
    let mut seen = HashSet::from([ancestor]);
    while let Some(r) = stack.pop() {
        if !seen.insert(r) {
            continue;
        }
        if is_branch_owner(end, r) {
            owners.push(r);
        } else if end
            .noun(r)
            .is_some_and(crate::spatial::rules::mpbox_walks_below)
        {
            stack.extend(end.children(r, false));
        }
    }
    owners.sort();
    owners
}

fn collect_recompute(
    end: &impl RecomputeView,
    preserved: &HashSet<RefNo>,
    row_of: impl Fn(u32, BranchChange) -> BranchRow,
) -> RecomputePlan {
    let mut targets: BTreeMap<RefNo, RecomputeTarget> = BTreeMap::new();
    let reordered = detect_reordered(end);
    let touched: BTreeSet<RefNo> = end
        .drafts()
        .keys()
        .chain(reordered.iter())
        .copied()
        .collect();

    let pos_hash = e3d_attlib::db1_hash("POS");
    let ori_hash = e3d_attlib::db1_hash("ORI");
    let cref_hash = e3d_attlib::db1_hash("CREF");
    // `(owner, at, change, in_previous_state)`
    let mut events: Vec<(RefNo, RefNo, BranchChange, bool)> = Vec::new();

    for r in touched {
        let old = end.old_record(r);
        let new = end.final_record(r);
        let deleted = end.drafts().get(&r).is_some_and(Option::is_none);
        let branch_deleted = deleted || new.is_none();
        if deleted {
            add_cause(&mut targets, r, RecomputeCause::Deleted);
            descendants(
                end,
                r,
                DescendantKind::Move,
                true,
                RecomputeCause::AncestorDeleted(r),
                &mut targets,
            );
        }
        let inserted = end.inserted(r);
        let moved = old
            .as_ref()
            .zip(new.as_ref())
            .is_some_and(|(a, b)| a.owner != b.owner);
        let noun = new
            .as_ref()
            .or(old.as_ref())
            .map(|d| d.noun_hash)
            .unwrap_or(0);
        let changed: Vec<_> = old
            .as_ref()
            .zip(new.as_ref())
            .map(|(a, b)| end.changed_attrs(r, a, b))
            .unwrap_or_default()
            .into_iter()
            .filter(|h| core_rules::recompute_row(noun, *h) != Trigger::DoesNotTrigger)
            .collect();
        let order =
            reordered.contains(&r) && core_rules::member_order_row(noun) != Trigger::DoesNotTrigger;
        if preserved.contains(&r)
            && !deleted
            && new.is_some()
            && !inserted
            && !moved
            && !order
            && changed.iter().all(|&h| h == cref_hash)
        {
            continue;
        }

        // Clauses ①–⑦
        let new_owner = new.as_ref().map(|d| d.owner).filter(|o| o.is_valid());
        let in_branch_tree =
            is_branch_owner(end, r) || new_owner.is_some_and(|o| is_branch_owner(end, o));
        if !in_branch_tree && geometric(noun) {
            if inserted {
                add_cause(&mut targets, r, RecomputeCause::Inserted);
            }
            if !changed.is_empty() {
                add_cause(&mut targets, r, RecomputeCause::OwnAttrs(changed.clone()));
            }
            if moved {
                add_cause(&mut targets, r, RecomputeCause::OwnerChanged);
            }
            if order {
                add_cause(&mut targets, r, RecomputeCause::MemberOrder);
            }
        }
        if moved {
            descendants(
                end,
                r,
                DescendantKind::Move,
                false,
                RecomputeCause::AncestorOwner(r),
                &mut targets,
            );
        }
        if order {
            descendants(
                end,
                r,
                DescendantKind::Move,
                false,
                RecomputeCause::AncestorMemberOrder(r),
                &mut targets,
            );
        }
        if !changed.is_empty() {
            let kind = if changed.contains(&ori_hash) {
                DescendantKind::Ori
            } else {
                DescendantKind::Pos
            };
            descendants(
                end,
                r,
                kind,
                false,
                RecomputeCause::AncestorAttrs {
                    ancestor: r,
                    attrs: changed.clone(),
                },
                &mut targets,
            );
        }
        if crate::spatial::rules::imap_of(noun) == 3
            && (inserted || moved || order || !changed.is_empty() || new.is_none())
        {
            if new.is_some() {
                if let Some(a) = first_non3(end, r) {
                    add_cause(&mut targets, a, RecomputeCause::Imap3Member(r));
                }
            }
            if moved || new.is_none() {
                if let Some(a) = first_non3(end.previous_state(), r) {
                    add_cause(&mut targets, a, RecomputeCause::Imap3Member(r));
                }
            }
        }

        // Clause ⑧ classification
        let old_owner = old.as_ref().map(|d| d.owner).filter(|o| o.is_valid());
        let branch_moved = !inserted && !branch_deleted && old_owner != new_owner;
        if branch_deleted {
            if let Some(prev_owner) = old_owner.filter(|&o| is_branch_owner(end.previous_state(), o))
            {
                events.push((prev_owner, r, BranchChange::MemberDeleted, true));
            }
            continue;
        }
        if branch_moved {
            if let Some(prev_owner) = old_owner.filter(|&o| is_branch_owner(end.previous_state(), o))
            {
                events.push((prev_owner, r, BranchChange::MovedOut, true));
            }
        }
        if is_branch_owner(end, r) {
            if inserted
                || branch_moved
                || changed.contains(&pos_hash)
                || changed.contains(&ori_hash)
            {
                events.push((r, r, BranchChange::OwnerPose, false));
            }
            for &attr in &changed {
                if attr != pos_hash && attr != ori_hash {
                    events.push((r, r, BranchChange::OwnerAttr { attr }, false));
                }
            }
        } else if let Some(owner) = new_owner.filter(|&o| is_branch_owner(end, o)) {
            if inserted {
                events.push((owner, r, BranchChange::MemberInserted, false));
            } else if branch_moved {
                events.push((owner, r, BranchChange::MovedIn, false));
            }
            if reordered.contains(&r) {
                events.push((owner, r, BranchChange::MemberReordered, false));
            }
            if !inserted {
                for &attr in &changed {
                    events.push((owner, r, BranchChange::MemberAttr { attr }, false));
                }
            }
        } else if branch_moved || changed.contains(&pos_hash) || changed.contains(&ori_hash) {
            for branch_owner in collect_branch_owners_below(end, r) {
                events.push((branch_owner, r, BranchChange::AncestorPose, false));
            }
        }
    }

    // Any surviving `Branch_Element` already reached by clauses ①–⑦ gets its
    // full `EntryKind` set before clause ⑧ causes are appended.
    let existing_keys: Vec<RefNo> = targets.keys().copied().collect();
    for r in existing_keys {
        if is_branch_owner(end, r) {
            targets
                .entry(r)
                .or_default()
                .branch_kinds
                .insert(EntryKind::Head);
        } else if end.owner(r).is_some_and(|o| is_branch_owner(end, o)) {
            let kinds = &mut targets.entry(r).or_default().branch_kinds;
            kinds.insert(EntryKind::Member);
            kinds.insert(EntryKind::Tube);
        }
    }

    // Expand clause ⑧ scopes directly into `targets`.
    let mut cause_kinds: BTreeMap<(RefNo, usize), (BranchChange, RefNo, BTreeSet<EntryKind>)> =
        BTreeMap::new();
    for (event_idx, (owner, at, change, in_prev)) in events.into_iter().enumerate() {
        if !is_branch_owner(end, owner) {
            continue;
        }
        let Some(owner_noun) = end.noun(owner) else {
            continue;
        };
        let row = row_of(owner_noun, change);
        let state_for_neighbour: &dyn SpatialState = if in_prev {
            end.previous_state()
        } else {
            end
        };

        let mut record_target = |target: RefNo, kind: EntryKind| {
            let valid_in_end = match kind {
                EntryKind::Head => target == owner && is_branch_owner(end, target),
                EntryKind::Member | EntryKind::Tube => end.owner(target) == Some(owner),
            };
            if !valid_in_end {
                return;
            }
            targets.entry(target).or_default().branch_kinds.insert(kind);
            cause_kinds
                .entry((target, event_idx))
                .or_insert_with(|| (change, at, BTreeSet::new()))
                .2
                .insert(kind);
        };

        for (kind, (trigger, scopes)) in [
            (EntryKind::Member, row.member),
            (EntryKind::Tube, row.tube),
            (EntryKind::Head, row.head),
        ] {
            if trigger == Trigger::DoesNotTrigger {
                continue;
            }
            for scope in scopes {
                match scope {
                    Scope::Itself => {
                        if kind == EntryKind::Head {
                            if at == owner {
                                record_target(owner, EntryKind::Head);
                            }
                        } else if !in_prev && at != owner {
                            record_target(at, kind);
                        }
                    }
                    Scope::HeadwardNeighbour => {
                        if kind != EntryKind::Head {
                            if let Some(neighbour) =
                                headward_chain_neighbour(state_for_neighbour, owner, at)
                            {
                                record_target(neighbour, kind);
                            }
                        }
                    }
                    Scope::OwnerHead => {
                        if kind == EntryKind::Head {
                            record_target(owner, EntryKind::Head);
                        }
                    }
                    Scope::WholeTree => {
                        if kind == EntryKind::Head {
                            record_target(owner, EntryKind::Head);
                        } else if let Some(members) = end.members(owner) {
                            for m in members {
                                record_target(m, kind);
                            }
                        }
                    }
                }
            }
        }
    }

    for ((target, _), (change, at, kinds)) in cause_kinds {
        add_cause(
            &mut targets,
            target,
            RecomputeCause::Branch {
                change,
                at,
                kinds: kinds.into_iter().collect(),
            },
        );
    }

    RecomputePlan { targets }
}

fn classify_unused_given_aabb<S: RecomputeView>(
    end: &S,
    written: RefNo,
    targets: &BTreeMap<RefNo, RecomputeTarget>,
    is_blocked: impl FnOnce() -> bool,
) -> (bool, bool) {
    let owner_branch = is_branch_owner(end, written);
    let unused = if owner_branch {
        true
    } else if end.owner(written).is_some_and(|o| is_branch_owner(end, o)) {
        !targets
            .get(&written)
            .is_some_and(|t| t.branch_kinds.contains(&EntryKind::Member))
            || is_blocked()
    } else {
        !targets.contains_key(&written)
    };
    (unused, owner_branch)
}

fn is_branch_element_in_transition_kind<S: RecomputeView>(
    end: &S,
    r: RefNo,
    has_branch_kinds: bool,
) -> bool {
    let prev_state = end.previous_state();
    has_branch_kinds
        || is_branch_owner(end, r)
        || end.owner(r).is_some_and(|o| is_branch_owner(end, o))
        || is_branch_owner(prev_state, r)
        || prev_state.owner(r).is_some_and(|o| is_branch_owner(prev_state, o))
}

#[cfg(test)]
fn is_branch_element_in_transition<S: RecomputeView>(
    end: &S,
    r: RefNo,
    targets: &BTreeMap<RefNo, RecomputeTarget>,
) -> bool {
    is_branch_element_in_transition_kind(
        end,
        r,
        targets.get(&r).is_some_and(|t| !t.branch_kinds.is_empty()),
    )
}

/// The plan and the record patches it needs, read off `end` alone; the
/// patches go onto the batch with [`apply_record_item_patches`] once `end`
/// (which holds its own copy of every draft) is gone.
pub(crate) fn plan_with_patches(
    stage: &SpatialStage,
    end: &EndState<'_, '_>,
    read_old_spamap: impl FnOnce() -> Result<Option<Vec<SpamapEntry>>, SpatialError>,
) -> Result<(SpamapPlan, RecordPatches), super::super::WriteError> {
    Ok(plan_stage(stage, end, &stage.reminted, read_old_spamap)?)
}

pub(crate) fn apply_record_item_patches(
    path: &std::path::Path,
    previous: &super::Snapshot<'_>,
    elements: &mut Vec<super::super::ElementWrite>,
    shared: &super::end_state::Templates<'_>,
    patches: &RecordPatches,
) -> Result<(), super::super::WriteError> {
    if patches.slots.is_empty() && patches.new_head_tubes.is_empty() {
        return Ok(());
    }
    let text = previous.text_format();
    let hash = crate::index::SPAMAP_NAME_HASH;
    let mut positions: HashMap<_, _> = elements
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, e)| match e {
            super::super::ElementWrite::Insert(d) | super::super::ElementWrite::Update(d) => {
                Some((d.refno, i))
            }
            super::super::ElementWrite::Delete(_) => None,
        })
        .collect();
    for refno in &patches.new_head_tubes {
        if let super::super::ElementWrite::Insert(draft) | super::super::ElementWrite::Update(draft) =
            &mut elements[positions[refno]]
        {
            use super::super::cachid;
            cachid::apply(draft, cachid::Trigger::FirstHeadTube);
        }
    }
    for patch in &patches.slots {
        let position = match positions.get(&patch.refno).copied() {
            Some(position) => position,
            None => {
                let draft = previous
                    .record(patch.refno)
                    .map_err(|detail| super::super::WriteError::Io {
                        path: path.to_path_buf(),
                        source: std::io::Error::other(detail),
                    })?
                    .ok_or_else(|| super::super::WriteError::Io {
                        path: path.to_path_buf(),
                        source: std::io::Error::other("missing record for SPAMAP patch"),
                    })?;
                let has_spamap = shared
                    .borrow_mut()
                    .template_for(draft.noun_hash)?
                    .is_some_and(|t| t.attrs.iter().any(|a| a.hash == hash));
                if !has_spamap {
                    continue;
                }
                elements.push(super::super::ElementWrite::Update(draft));
                let idx = elements.len() - 1;
                positions.insert(patch.refno, idx);
                idx
            }
        };
        let (super::super::ElementWrite::Insert(draft)
        | super::super::ElementWrite::Update(draft)) = &mut elements[position]
        else {
            unreachable!()
        };
        let mut provider = shared.borrow_mut();
        let template =
            provider
                .template_for(draft.noun_hash)?
                .ok_or_else(|| super::super::WriteError::Io {
                    path: path.to_path_buf(),
                    source: std::io::Error::other("missing SPAMAP template"),
                })?;
        let Some(attr) = template.attrs.iter().find(|a| a.hash == hash) else {
            continue;
        };
        let k = patch.k as usize;
        let max_slots = if attr.wide.location.word_offset() != 0 {
            attr.wide.storage_words as usize
        } else if attr.logical_count != 0 {
            attr.logical_count as usize
        } else {
            1024
        };
        if k >= max_slots {
            return Err(SpatialError::UndecodableAttr {
                refno: patch.refno,
                name: format!("SPAMAP k={} exceeds slot capacity ({max_slots})", patch.k),
                hash,
            }
            .into());
        }
        let mut slots = draft.read_word_array(attr);
        slots.resize(
            slots.len().max(k + 1),
            super::super::attr::UNSET_WORD,
        );
        slots[k] = patch.key0;
        super::super::attr::set_attribute(
            draft,
            template,
            hash,
            &crate::record::descriptor::DescriptorValue::RawWords(slots),
            text,
        )
        .map_err(|error| SpatialError::UndecodableAttr {
            refno: patch.refno,
            name: error.to_string(),
            hash,
        })?;
    }
    Ok(())
}

fn encode_fallback_entries(
    codec: &SpamapCodec<'_>,
    r: RefNo,
    entries: &[super::SpamapFallback],
) -> Result<Result<Vec<SpamapEntry>, MissingReason>, SpatialError> {
    let mut encoded = Vec::with_capacity(entries.len());
    for fb in entries {
        match codec.encode_box(r, fb.k, &fb.aabb, fb.flags).map_err(codec_error)? {
            Ok(entry) => encoded.push(entry),
            Err(rules) => {
                return Ok(Err(MissingReason::Unconfirmed(
                    rules.into_iter().map(|id| id.name()).collect(),
                )));
            }
        }
    }
    encoded.sort_unstable();
    Ok(Ok(encoded))
}

fn emit_spamap_diffs(
    r: RefNo,
    exists: bool,
    is_branch: bool,
    old: &[SpamapEntry],
    target: &[SpamapEntry],
    result: &mut SpamapPlan,
    record_items: &mut Vec<RecordItemPatch>,
) {
    // A same-key changed value must be withdrawn before insertion (529 preserves an existing value).
    if old.len() != target.len() || old.iter().any(|e| !target.contains(e)) {
        for e in old {
            result.edits.deletes.insert(e.key);
        }
        for e in target {
            result.edits.inserts.insert(e.key, e.value);
        }
    }
    for e in target {
        if !old
            .iter()
            .any(|o| o.key[3] == e.key[3] && o.key[0] == e.key[0])
        {
            record_items.push(RecordItemPatch {
                refno: r,
                key0: e.key[0],
                k: e.key[3],
            });
        }
    }
    for e in old {
        if !target.iter().any(|new| new.key[3] == e.key[3])
            && (!target.is_empty() || (exists && (is_branch || e.key[3] >= 1)))
        {
            record_items.push(RecordItemPatch {
                refno: r,
                key0: crate::write::attr::UNSET_WORD,
                k: e.key[3],
            });
        }
    }
}

fn plan_stage(
    stage: &SpatialStage,
    end: &EndState<'_, '_>,
    remint: &[(RefNo, RefNo)],
    read_old_spamap: impl FnOnce() -> Result<Option<Vec<SpamapEntry>>, SpatialError>,
) -> Result<(SpamapPlan, RecordPatches), SpatialError> {
    let mut result = SpamapPlan {
        report: stage.report(),
        ..SpamapPlan::default()
    };
    let mut patches = RecordPatches::default();
    if stage.policy == SpatialPolicy::Off {
        return Ok((result, patches));
    }
    let remint: HashMap<_, _> = remint.iter().copied().collect();
    let remint_rev: HashMap<RefNo, RefNo> =
        remint.iter().map(|(&given, &written)| (written, given)).collect();
    let preserved_written: HashSet<RefNo> = stage
        .preserved
        .iter()
        .map(|&r| *remint.get(&r).unwrap_or(&r))
        .collect();
    let recompute = collect_recompute(end, &preserved_written, core_rules::branch_recompute_row);
    let previous_entries = if recompute.targets.is_empty() && stage.fallback.is_empty() {
        None
    } else {
        read_old_spamap()?
    };
    for &given in stage.given.keys() {
        let written = *remint.get(&given).unwrap_or(&given);
        let (unused, owner_branch) = classify_unused_given_aabb(end, written, &recompute.targets, || {
            end.blocking_ancestor(written).is_some()
        });
        if unused {
            result.report.unused_aabb.push(given);
            if owner_branch {
                result.report.unused_branch_owners.insert(given);
            }
        }
    }
    result.report.unused_aabb.sort();
    let codec = SpamapCodec::new(RuleSet::confirmed());
    let composer = ChainComposer::new(RuleSet::confirmed());
    let built_in = BuiltInAabb::new(RuleSet::confirmed(), &composer);
    let design_geometry = stage.catalogue.as_deref().map(|catalogue| {
        crate::spatial::branch::geometry::BranchGeometry::new(RuleSet::confirmed(), catalogue, &composer)
    });
    let mut old_by_refno: HashMap<RefNo, Vec<SpamapEntry>> = HashMap::new();
    for entry in previous_entries.unwrap_or_default() {
        old_by_refno.entry(entry.refno()).or_default().push(entry);
    }

    // Group surviving, unblocked `Branch_Element`s in `recompute.targets` by
    // their `Branch_Owner` so each touched `Branch_Tree` is encoded at most once.
    let mut surviving_branch_target: BTreeMap<RefNo, (RefNo, BTreeSet<EntryKind>)> =
        BTreeMap::new();
    let mut trees_to_encode: BTreeMap<RefNo, BTreeMap<RefNo, BTreeSet<EntryKind>>> =
        BTreeMap::new();
    for (&r, target_entry) in &recompute.targets {
        if target_entry.branch_kinds.is_empty()
            || end.noun(r).is_none()
            || end.blocking_ancestor(r).is_some()
        {
            continue;
        }
        let branch_owner = if is_branch_owner(end, r) {
            Some(r)
        } else {
            end.owner(r).filter(|&o| is_branch_owner(end, o))
        };
        if let Some(owner) = branch_owner {
            surviving_branch_target.insert(r, (owner, target_entry.branch_kinds.clone()));
            trees_to_encode
                .entry(owner)
                .or_default()
                .insert(r, target_entry.branch_kinds.clone());
        }
    }

    let mut encoded_trees: BTreeMap<RefNo, BranchEncoded> = BTreeMap::new();
    let mut tree_level_missing: BTreeMap<RefNo, MissingReason> = BTreeMap::new();
    if !trees_to_encode.is_empty() {
        if let Some(catalogue) = stage.catalogue.as_deref() {
            let branch_codec = BranchCodec::new(RuleSet::confirmed(), catalogue, &composer);
            for (&owner, tree_targets) in &trees_to_encode {
                let needs_k0 = |member: RefNo| -> bool {
                    !is_branch_owner(end, member)
                        && tree_targets
                            .get(&member)
                            .is_some_and(|k| k.contains(&EntryKind::Member))
                };
                let given_fn = |member: RefNo| -> Option<WorldAabb> {
                    if end.given_invalidated(member) {
                        return None;
                    }
                    let given_key = remint_rev.get(&member).copied().unwrap_or(member);
                    stage.given.get(&given_key).copied()
                };
                let fallback_fn = |member: RefNo| -> Option<WorldAabb> {
                    if end.given_invalidated(member) {
                        return None;
                    }
                    let given_key = remint_rev.get(&member).copied().unwrap_or(member);
                    stage
                        .fallback
                        .get(&given_key)?
                        .iter()
                        .find(|entry| entry.k == 0)
                        .map(|entry| entry.aabb)
                };
                match branch_codec.encode_tree_with(
                    end,
                    owner,
                    crate::spatial::branch::codec::MemberBoxPolicy::ForTargets {
                        needs_k0: &needs_k0,
                        given: &given_fn,
                        fallback: Some(&fallback_fn),
                    },
                ) {
                    Ok(encoded) => {
                        encoded_trees.insert(owner, encoded);
                    }
                    Err(BranchCodecError::Codec(err)) => return Err(codec_error(err)),
                    Err(BranchCodecError::Geometry(BranchGeometryError::Undecodable(e))) => {
                        return Err(spatial_attr(e))
                    }
                    Err(BranchCodecError::Geometry(BranchGeometryError::Catalogue(u))) => {
                        tree_level_missing.insert(
                            owner,
                            MissingReason::CatalogueUnreachable {
                                attr: u.attr,
                                value: u.value,
                                cause: u.cause,
                            },
                        );
                    }
                    Err(BranchCodecError::Geometry(BranchGeometryError::Unevaluable {
                        at,
                        attr,
                        text,
                    })) => {
                        tree_level_missing
                            .insert(owner, MissingReason::Unevaluable { at, attr, text });
                    }
                    Err(BranchCodecError::Geometry(BranchGeometryError::NeedsUnconfirmed(
                        rules,
                    ))) => {
                        tree_level_missing.insert(
                            owner,
                            MissingReason::Unconfirmed(rules.iter().map(|id| id.name()).collect()),
                        );
                    }
                    Err(BranchCodecError::Geometry(_)) => {
                        tree_level_missing.insert(
                            owner,
                            MissingReason::MissingInput("branch tree cannot be walked"),
                        );
                    }
                }
            }
        }
    }

    let mut missing = Vec::new();
    let mut handled_fallback: HashSet<RefNo> = HashSet::new();
    for (r, target_entry) in recompute.targets {
        let causes = target_entry.causes;
        let given_as = remint_rev.get(&r).copied();
        let lookup_key = given_as.unwrap_or(r);
        let given = stage.given.get(&lookup_key);
        let fallback_raw = stage.fallback.get(&lookup_key);
        let fallback_invalidated = fallback_raw.is_some() && end.given_invalidated(r);
        let fallback = fallback_raw.filter(|_| !fallback_invalidated);
        if fallback_raw.is_some() {
            handled_fallback.insert(r);
        }
        let old = old_by_refno.remove(&r).unwrap_or_default();
        let mut target = Vec::new();
        let mut source = AabbSource::None;
        let mut reasons = Vec::new();
        let exists = end.noun(r).is_some();
        let blocker = exists.then(|| end.blocking_ancestor(r)).flatten();
        let mut is_surviving_branch = false;

        if let Some(ancestor) = blocker {
            if end.base.is_some_and(|base| {
                base.noun(ancestor).is_some() && end.previous.noun(ancestor).is_none()
            }) {
                result.report.unreachable.push((r, ancestor));
            }
        } else if let Some((owner, kinds)) = surviving_branch_target.get(&r) {
            is_surviving_branch = true;
            if stage.catalogue.is_none() {
                reasons.push(MissingReason::NoCatalogue);
            } else if let Some(reason) = tree_level_missing.get(owner) {
                reasons.push(reason.clone());
            } else if let Some(encoded) = encoded_trees.get(owner) {
                match encoded.elements.get(&r) {
                    Some(BranchElementOutcome::Entries {
                        by_k, member_box, ..
                    }) => {
                        // Retain any `old` entry whose `k` is not in `kinds`.
                        for existing in &old {
                            let k_recomputed = match existing.k() {
                                0 => kinds.contains(&EntryKind::Member),
                                1 => {
                                    kinds.contains(&EntryKind::Tube)
                                        || kinds.contains(&EntryKind::Head)
                                }
                                _ => false,
                            };
                            if !k_recomputed {
                                target.push(*existing);
                            }
                        }
                        if kinds.contains(&EntryKind::Member) {
                            if let Some(KDisposition::Write(entry)) = by_k.get(&0) {
                                target.push(*entry);
                            }
                        }
                        if kinds.contains(&EntryKind::Tube) || kinds.contains(&EntryKind::Head) {
                            if let Some(KDisposition::Write(entry)) = by_k.get(&1) {
                                target.push(*entry);
                                // An empty BRAN can first acquire a tube in a later session
                                // (for example when HSTU is set after the endpoints).
                                if kinds.contains(&EntryKind::Head)
                                    && end.drafts.contains_key(&r)
                                    && !old.iter().any(|entry| entry.k() == 1)
                                    && fallback_raw.is_none()
                                {
                                    patches.new_head_tubes.push(r);
                                }
                            }
                        }
                        target.sort_unstable();
                        source = if is_branch_owner(end, r) {
                            if target.is_empty() {
                                AabbSource::None
                            } else {
                                AabbSource::BuiltIn
                            }
                        } else if kinds.contains(&EntryKind::Member) {
                            match member_box {
                                Some(MemberBoxSource::Given) => AabbSource::Given,
                                Some(_) => AabbSource::BuiltIn,
                                None => AabbSource::None,
                            }
                        } else if target.iter().any(|e| e.k() == 1) {
                            AabbSource::BuiltIn
                        } else {
                            AabbSource::None
                        };
                    }
                    Some(BranchElementOutcome::NeedsUnconfirmed(rules)) => {
                        reasons.push(MissingReason::Unconfirmed(
                            rules.iter().map(|id| id.name()).collect(),
                        ));
                    }
                    Some(BranchElementOutcome::MissingInput(bm)) => match bm {
                        BranchMissing::NoCatalogue => reasons.push(MissingReason::NoCatalogue),
                        BranchMissing::Catalogue(u) => {
                            reasons.push(MissingReason::CatalogueUnreachable {
                                attr: u.attr,
                                value: u.value,
                                cause: u.cause.clone(),
                            });
                        }
                        BranchMissing::MemberBoxNeeded => {
                            if given.is_some() && end.given_invalidated(r) {
                                reasons.push(MissingReason::Invalidated);
                            }
                            reasons.push(MissingReason::MemberBoxNeeded);
                        }
                        BranchMissing::Unreadable(text) => {
                            reasons.push(MissingReason::Unevaluable {
                                at: r,
                                attr: String::new(),
                                text: text.clone(),
                            });
                        }
                    },
                    None => {
                        reasons.push(MissingReason::MissingInput(
                            "element absent from its branch tree",
                        ));
                    }
                }
            }
            if !reasons.is_empty() {
                if let Some(fb_entries) = fallback {
                    reasons.clear();
                    target.clear();
                    match encode_fallback_entries(&codec, r, fb_entries)? {
                        Ok(entries) => {
                            source = if entries.is_empty() {
                                AabbSource::None
                            } else {
                                AabbSource::Given
                            };
                            target = entries;
                        }
                        Err(reason) => reasons.push(reason),
                    }
                } else if fallback_invalidated && !reasons.contains(&MissingReason::Invalidated) {
                    reasons.insert(0, MissingReason::Invalidated);
                }
            }
        } else if exists
            && end.noun(r).is_some_and(geometric)
            // `spamap.coverage`: a box type 1 element whose SPRE gives no
            // geometry set has no box in E3D either; MBXGO only removes its entries.
            && crate::spatial::rules::coverage_by_imap(r, end).map_err(spatial_attr)? != Some(false)
        {
            let invalidated = given.is_some() && end.given_invalidated(r);
            let mut catalogue_entry = None;
            let box_value = if let Some(aabb) = given.filter(|_| !invalidated) {
                source = AabbSource::Given;
                Some(*aabb)
            } else {
                match built_in.compute(end, r).map_err(spatial_attr)? {
                    AabbOutcome::Aabb(aabb) => {
                        source = AabbSource::BuiltIn;
                        Some(aabb)
                    }
                    AabbOutcome::NeedsUnconfirmed(rules) => {
                        reasons.push(MissingReason::Unconfirmed(
                            rules.iter().map(|r| r.name()).collect(),
                        ));
                        None
                    }
                    AabbOutcome::MissingInput(input) if input == crate::spatial::aabb::CATALOGUE_GEOMETRY => {
                        // BOXELE box type 24 with a catalogue: MBXCAT, as for a
                        // branch member, with the element's own OBST bit.
                        match design_geometry.as_ref() {
                            None => reasons.push(MissingReason::NoCatalogue),
                            Some(geometry) => match geometry.design_element_box(end, r) {
                                Ok(Some((aabb_mm, flags))) => {
                                    let aabb = WorldAabb::from_mm(aabb_mm)
                                        .map_err(|_| SpatialError::InvalidAabb { refno: r, axis: crate::spatial::Axis::X })?;
                                    match codec.encode_box(r, 0, &aabb, flags).map_err(codec_error)? {
                                        Ok(entry) => {
                                            source = AabbSource::BuiltIn;
                                            catalogue_entry = Some(entry);
                                        }
                                        Err(rules) => reasons.push(MissingReason::Unconfirmed(
                                            rules.iter().map(|r| r.name()).collect(),
                                        )),
                                    }
                                }
                                Ok(None) => reasons.push(MissingReason::MissingInput("the flags of the element's owner chain")),
                                Err(BranchGeometryError::Undecodable(e)) => return Err(spatial_attr(e)),
                                Err(BranchGeometryError::Catalogue(u)) => reasons.push(MissingReason::CatalogueUnreachable {
                                    attr: u.attr,
                                    value: u.value,
                                    cause: u.cause,
                                }),
                                Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
                                    reasons.push(MissingReason::Unevaluable { at, attr, text })
                                }
                                Err(BranchGeometryError::NeedsUnconfirmed(rules)) => reasons.push(MissingReason::Unconfirmed(
                                    rules.iter().map(|r| r.name()).collect(),
                                )),
                                Err(BranchGeometryError::NoWorld { .. }) => {}
                                Err(_) => reasons.push(MissingReason::MissingInput(input)),
                            },
                        }
                        None
                    }
                    AabbOutcome::MissingInput(input) if input == crate::spatial::aabb::SECTION_PROFILE => {
                        // BOXELE box type 1 with a catalogue profile: MBXSTL
                        // sweeps the SPRO outlines, members merged as usual.
                        match design_geometry.as_ref() {
                            None => reasons.push(MissingReason::NoCatalogue),
                            Some(geometry) => match geometry.design_section_box(end, r, &built_in) {
                                Ok((AabbOutcome::Aabb(aabb), Some(flags))) => {
                                    match codec.encode_box(r, 0, &aabb, flags).map_err(codec_error)? {
                                        Ok(entry) => {
                                            source = AabbSource::BuiltIn;
                                            catalogue_entry = Some(entry);
                                        }
                                        Err(rules) => reasons.push(MissingReason::Unconfirmed(
                                            rules.iter().map(|r| r.name()).collect(),
                                        )),
                                    }
                                }
                                Ok((AabbOutcome::Aabb(_), None)) => {
                                    reasons.push(MissingReason::MissingInput("the flags of the element's owner chain or members"))
                                }
                                Ok((AabbOutcome::NeedsUnconfirmed(rules), _)) => reasons.push(MissingReason::Unconfirmed(
                                    rules.iter().map(|r| r.name()).collect(),
                                )),
                                Ok((AabbOutcome::MissingInput(missing), _)) => reasons.push(MissingReason::MissingInput(missing)),
                                Ok((AabbOutcome::NoWorld, _)) => {}
                                Ok((AabbOutcome::NotBuiltIn, _)) => reasons.push(MissingReason::NoValue),
                                Err(BranchGeometryError::Undecodable(e)) => return Err(spatial_attr(e)),
                                Err(BranchGeometryError::Catalogue(u)) => reasons.push(MissingReason::CatalogueUnreachable {
                                    attr: u.attr,
                                    value: u.value,
                                    cause: u.cause,
                                }),
                                Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
                                    reasons.push(MissingReason::Unevaluable { at, attr, text })
                                }
                                Err(BranchGeometryError::NeedsUnconfirmed(rules)) => reasons.push(MissingReason::Unconfirmed(
                                    rules.iter().map(|r| r.name()).collect(),
                                )),
                                Err(BranchGeometryError::NoWorld { .. }) => {}
                                Err(_) => reasons.push(MissingReason::MissingInput(input)),
                            },
                        }
                        None
                    }
                    AabbOutcome::MissingInput(input) => {
                        reasons.push(MissingReason::MissingInput(input));
                        None
                    }
                    AabbOutcome::NoWorld => None,
                    AabbOutcome::NotBuiltIn => {
                        reasons.push(MissingReason::NoValue);
                        None
                    }
                }
            };
            let catalogue_recomputed = catalogue_entry.is_some();
            if let Some(entry) = catalogue_entry.take() {
                target = vec![entry];
            }
            if invalidated && box_value.is_none() && !catalogue_recomputed {
                reasons.insert(0, MissingReason::Invalidated);
            }
            if let Some(aabb) = box_value {
                match codec.encode(r, end, &aabb).map_err(codec_error)? {
                    Encoded::Entries { entries, .. } => target = entries,
                    Encoded::NeedsUnconfirmed(rules) => reasons.push(MissingReason::Unconfirmed(
                        rules.iter().map(|r| r.name()).collect(),
                    )),
                    Encoded::MissingInput(input) => {
                        reasons.push(MissingReason::MissingInput(input))
                    }
                }
            }
            if !reasons.is_empty() && given.is_none() {
                if let Some(fb_entries) = fallback {
                    let flags_name = crate::core_rules::RuleId::SpamapFlags.name();
                    let only_flags = matches!(
                        reasons.as_slice(),
                        [MissingReason::Unconfirmed(u)] if u.as_slice() == [flags_name]
                    );
                    if let (Some(computed), true) = (box_value, only_flags && fb_entries.len() == 1 && fb_entries[0].k == 0) {
                        reasons.clear();
                        match codec
                            .encode_box(r, 0, &computed, fb_entries[0].flags)
                            .map_err(codec_error)?
                        {
                            Ok(entry) => {
                                source = AabbSource::BuiltIn;
                                target = vec![entry];
                            }
                            Err(rules) => reasons.push(MissingReason::Unconfirmed(
                                rules.into_iter().map(|id| id.name()).collect(),
                            )),
                        }
                    } else {
                        reasons.clear();
                        match encode_fallback_entries(&codec, r, fb_entries)? {
                            Ok(entries) => {
                                source = if entries.is_empty() {
                                    AabbSource::None
                                } else {
                                    AabbSource::Given
                                };
                                target = entries;
                            }
                            Err(reason) => reasons.push(reason),
                        }
                    }
                } else if fallback_invalidated && !reasons.contains(&MissingReason::Invalidated) {
                    reasons.insert(0, MissingReason::Invalidated);
                }
            }
        } else if exists {
            if fallback_invalidated {
                reasons.push(MissingReason::Invalidated);
            } else if let Some(fb_entries) = fallback.filter(|entries| !entries.is_empty()) {
                match encode_fallback_entries(&codec, r, fb_entries)? {
                    Ok(entries) => {
                        source = AabbSource::Given;
                        target = entries;
                    }
                    Err(reason) => reasons.push(reason),
                }
            }
        }
        if !reasons.is_empty() {
            missing.push(MissingAabb {
                refno: r,
                given_as,
                reasons,
            });
        }
        emit_spamap_diffs(
            r,
            exists,
            is_surviving_branch,
            &old,
            &target,
            &mut result,
            &mut patches.slots,
        );
        let is_in_transition = is_branch_element_in_transition_kind(
            end,
            r,
            !target_entry.branch_kinds.is_empty(),
        );
        if is_in_transition {
            result.report.branch_elements.insert(r);
        }
        result.report.elements.insert(
            r,
            ElementSpatial {
                given_as,
                causes,
                aabb: source,
                registered: target
                    .iter()
                    .filter(|e| !old.contains(e))
                    .copied()
                    .collect(),
                removed: old
                    .iter()
                    .filter(|e| !target.contains(e))
                    .copied()
                    .collect(),
            },
        );
    }
    let mut extra_fallbacks: Vec<(RefNo, Option<RefNo>, &[super::SpamapFallback])> = stage
        .fallback
        .iter()
        .filter_map(|(&given_ref, entries)| {
            let written = *remint.get(&given_ref).unwrap_or(&given_ref);
            if entries.is_empty()
                || handled_fallback.contains(&written)
                || end.noun(written).is_none()
                || end.blocking_ancestor(written).is_some()
            {
                return None;
            }
            let given_as = remint_rev.get(&written).copied();
            Some((written, given_as, entries.as_slice()))
        })
        .collect();
    extra_fallbacks.sort_by_key(|(r, _, _)| (r.word0, r.word1));
    for (r, given_as, fb_entries) in extra_fallbacks {
        let old = old_by_refno.remove(&r).unwrap_or_default();
        let mut target = Vec::new();
        let mut source = AabbSource::None;
        let mut reasons = Vec::new();
        if end.given_invalidated(r) {
            reasons.push(MissingReason::Invalidated);
        } else {
            match encode_fallback_entries(&codec, r, fb_entries)? {
                Ok(entries) => {
                    if !entries.is_empty() {
                        source = AabbSource::Given;
                    }
                    target = entries;
                }
                Err(reason) => reasons.push(reason),
            }
        }
        if !reasons.is_empty() {
            missing.push(MissingAabb {
                refno: r,
                given_as,
                reasons,
            });
        }
        let is_branch = is_branch_owner(end, r)
            || end.owner(r).is_some_and(|o| is_branch_owner(end, o));
        emit_spamap_diffs(
            r,
            true,
            is_branch,
            &old,
            &target,
            &mut result,
            &mut patches.slots,
        );
        let causes = if end.inserted(r) {
            vec![RecomputeCause::Inserted]
        } else {
            vec![RecomputeCause::OwnAttrs(Vec::new())]
        };
        result.report.elements.insert(
            r,
            ElementSpatial {
                given_as,
                causes,
                aabb: source,
                registered: target
                    .iter()
                    .filter(|e| !old.contains(e))
                    .copied()
                    .collect(),
                removed: old
                    .iter()
                    .filter(|e| !target.contains(e))
                    .copied()
                    .collect(),
            },
        );
    }
    end.previous.check_reads()?;
    if let Some(base) = end.base {
        base.check_reads()?;
    }
    if !missing.is_empty() {
        missing.sort_by_key(|m| (m.refno.word0, m.refno.word1));
        if stage.policy == SpatialPolicy::Require {
            return Err(SpatialError::MissingAabb(missing));
        }
        result.report.skipped = missing;
    }
    Ok((result, patches))
}
fn spatial_attr(e: crate::spatial::UndecodableAttr) -> SpatialError {
    SpatialError::UndecodableAttr {
        refno: e.refno,
        name: e.name,
        hash: e.hash,
    }
}
fn codec_error(error: crate::spatial::codec::CodecError) -> SpatialError {
    match error {
        crate::spatial::codec::CodecError::Undecodable(e) => spatial_attr(e),
        crate::spatial::codec::CodecError::OutOfRange {
            refno,
            axis,
            value_mm,
            range,
        } => SpatialError::OutOfRange {
            refno,
            axis,
            value_mm,
            range,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::RecordDraft;
    use super::*;
    use crate::record::descriptor::DescriptorValue;
    use crate::spatial::UndecodableAttr;
    use proptest::prelude::*;

    #[derive(Default)]
    struct Tree(BTreeMap<RefNo, RecordDraft>);
    impl SpatialState for Tree {
        fn noun(&self, r: RefNo) -> Option<u32> {
            self.0.get(&r).map(|d| d.noun_hash)
        }
        fn owner(&self, r: RefNo) -> Option<RefNo> {
            self.0.get(&r).map(|d| d.owner).filter(|r| r.is_valid())
        }
        fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
            self.0.get(&r).map(|d| d.members().to_vec())
        }
        fn attr(&self, _: RefNo, _: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(None)
        }
    }
    struct Model {
        old: Tree,
        final_tree: Tree,
        edits: BTreeMap<RefNo, Option<RecordDraft>>,
        inserted: RefNo,
    }
    impl SpatialState for Model {
        fn noun(&self, r: RefNo) -> Option<u32> {
            self.final_tree.noun(r)
        }
        fn owner(&self, r: RefNo) -> Option<RefNo> {
            self.final_tree.owner(r)
        }
        fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
            self.final_tree.members(r)
        }
        fn attr(&self, _: RefNo, _: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(None)
        }
    }
    impl RecomputeView for Model {
        fn previous_state(&self) -> &dyn SpatialState {
            &self.old
        }
        fn drafts(&self) -> &BTreeMap<RefNo, Option<RecordDraft>> {
            &self.edits
        }
        fn inserted(&self, r: RefNo) -> bool {
            r == self.inserted
        }
        fn old_record(&self, r: RefNo) -> Option<RecordDraft> {
            self.old.0.get(&r).cloned()
        }
        fn final_record(&self, r: RefNo) -> Option<RecordDraft> {
            self.final_tree.0.get(&r).cloned()
        }
        fn changed_attrs(&self, _r: RefNo, a: &RecordDraft, b: &RecordDraft) -> Vec<u32> {
            if a.implicit()[11] == b.implicit()[11] {
                vec![]
            } else {
                vec![e3d_attlib::db1_hash(
                    if geometric(b.noun_hash) || crate::spatial::rules::imap_of(b.noun_hash) == 3 {
                        "XLEN"
                    } else {
                        "POS"
                    },
                )]
            }
        }
        fn children(&self, r: RefNo, deleted: bool) -> Vec<RefNo> {
            let mut result = self
                .final_tree
                .0
                .iter()
                .filter(|(_, d)| d.owner == r)
                .map(|(r, _)| *r)
                .collect::<Vec<_>>();
            if deleted {
                result.extend(
                    self.old
                        .0
                        .iter()
                        .filter(|(child, d)| !self.final_tree.0.contains_key(child) && d.owner == r)
                        .map(|(r, _)| *r),
                );
            }
            result
        }
    }
    fn r(n: usize) -> RefNo {
        RefNo::new(1, n as u32 + 1)
    }
    fn draft(n: usize, noun: &str, owner: RefNo) -> RecordDraft {
        RecordDraft::new(
            r(n),
            e3d_attlib::db1_hash(noun),
            owner,
            vec![0; 12],
            vec![],
            vec![],
        )
        .unwrap()
    }
    fn thread_members(tree: &mut Tree, reverse: bool) {
        let children = tree
            .0
            .iter()
            .map(|(r, d)| (d.owner, *r))
            .collect::<Vec<_>>();
        for d in tree.0.values_mut() {
            let mut members = children
                .iter()
                .filter(|(owner, _)| *owner == d.refno)
                .map(|(_, r)| *r)
                .collect::<Vec<_>>();
            if reverse {
                members.reverse();
            }
            for member in members {
                d.push_member(member);
            }
        }
    }
    // Direct set definition: examine every possible target and each changed
    // ancestor, independently of the production traversal/queue implementation.
    fn reference(model: &Model) -> BTreeSet<RefNo> {
        let mut result = BTreeSet::new();
        let mut moved = BTreeSet::new();
        let mut attrs = BTreeSet::new();
        let mut order = BTreeSet::new();
        let deleted = model
            .old
            .0
            .keys()
            .filter(|r| !model.final_tree.0.contains_key(r))
            .copied()
            .collect::<BTreeSet<_>>();
        for (&id, new) in &model.final_tree.0 {
            if let Some(old) = model.old.0.get(&id) {
                if old.owner != new.owner {
                    moved.insert(id);
                }
                if old.implicit()[11] != new.implicit()[11] {
                    attrs.insert(id);
                }
            }
        }
        for (&id, new) in &model.final_tree.0 {
            if let Some(old) = model.old.0.get(&id) {
                let before = old
                    .members()
                    .iter()
                    .filter(|r| new.members().contains(r))
                    .collect::<Vec<_>>();
                let after = new
                    .members()
                    .iter()
                    .filter(|r| old.members().contains(r))
                    .collect::<Vec<_>>();
                for member in &before {
                    if before.iter().position(|r| r == member)
                        != after.iter().position(|r| r == member)
                    {
                        order.insert(**member);
                    }
                }
            }
        }
        for (&id, new) in &model.final_tree.0 {
            let in_branch = crate::spatial::rules::records_its_members(new.noun_hash)
                || model
                    .final_tree
                    .0
                    .get(&new.owner)
                    .is_some_and(|o| crate::spatial::rules::records_its_members(o.noun_hash));
            if !in_branch
                && geometric(new.noun_hash)
                && (id == model.inserted
                    || attrs.contains(&id)
                    || order.contains(&id)
                    || moved.contains(&id))
            {
                result.insert(id);
            }
            let mut at = Some(new.owner);
            let mut traversable = true;
            while let Some(ancestor) = at {
                if deleted.contains(&ancestor) {
                    result.insert(id);
                }
                let node = model
                    .final_tree
                    .0
                    .get(&ancestor)
                    .or_else(|| model.old.0.get(&ancestor));
                let Some(node) = node else { break };
                traversable &= crate::spatial::rules::mpbox_walks_below(node.noun_hash);
                if geometric(new.noun_hash)
                    && traversable
                    && (moved.contains(&ancestor)
                        || order.contains(&ancestor)
                        || attrs.contains(&ancestor))
                {
                    result.insert(id);
                }
                at = node.owner.is_valid().then_some(node.owner);
            }
        }
        result.extend(&deleted);
        // Deleted descendants still have a previous owner chain.
        for &id in &deleted {
            let mut at = model.old.owner(id);
            while let Some(parent) = at {
                if deleted.contains(&parent) {
                    result.insert(id);
                }
                at = model.old.owner(parent);
            }
        }
        for id in model
            .old
            .0
            .keys()
            .chain(model.final_tree.0.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let noun = model.noun(id).or_else(|| model.old.noun(id)).unwrap();
            if crate::spatial::rules::imap_of(noun) != 3 {
                continue;
            }
            if id != model.inserted
                && !deleted.contains(&id)
                && !moved.contains(&id)
                && !attrs.contains(&id)
                && !order.contains(&id)
            {
                continue;
            }
            for state in [&model.final_tree as &dyn SpatialState, &model.old] {
                if std::ptr::eq(state, &model.old as &dyn SpatialState)
                    && !deleted.contains(&id)
                    && !moved.contains(&id)
                {
                    continue;
                }
                let mut at = state.owner(id);
                while let Some(parent) = at {
                    let Some(noun) = state.noun(parent) else {
                        break;
                    };
                    if crate::spatial::rules::imap_of(noun) != 3 {
                        if geometric(noun) {
                            result.insert(parent);
                        }
                        break;
                    }
                    at = state.owner(parent);
                }
            }
        }
        result
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn recompute_matches_all_seven_clauses(nodes in prop::collection::vec((any::<u8>(), 0u8..5, any::<bool>(), any::<bool>()), 3..18), reverse in any::<bool>()) {
            let mut old=Tree::default(); old.0.insert(r(0),draft(0,"WORL",RefNo::new(0,0)));
            for (i,(parent,noun,_,_)) in nodes.iter().enumerate() {
                let index=i+1;
                old.0.insert(r(index),draft(index,["ZONE","EQUI","BOX","NBOX","BRAN"][*noun as usize],r(*parent as usize%index)));
            }
            thread_members(&mut old,false);
            let mut final_tree=Tree::default();
            for (&id,d) in &old.0 {
                let index=id.word1 as usize-1;
                if index>0 && nodes[index-1].3 { continue; }
                let mut new=d.clone();
                for member in d.members() { new.remove_member(*member); }
                if index>0 && nodes[index-1].2 { *new.implicit_word_mut(11).unwrap()=1; }
                // Reparent selected elements without introducing cycles.
                if index>1 && nodes[index-1].0%3==0 { new.owner=r(0); }
                final_tree.0.insert(id,new);
            }
            let inserted=r(nodes.len()+1);
            final_tree.0.insert(inserted,draft(nodes.len()+1,"NBOX",r(1)));
            thread_members(&mut final_tree,reverse);
            let mut edits=BTreeMap::new();
            for (&id,d) in &old.0 {
                match final_tree.0.get(&id) {
                    Some(new) if !d.content_eq(new) => { edits.insert(id,Some(new.clone())); }
                    None => { edits.insert(id,None); }
                    _ => {},
                }
            }
            edits.insert(inserted,Some(final_tree.0[&inserted].clone()));
            let model=Model { old,final_tree,edits,inserted };
            let no_branch_events = |_: u32, _: BranchChange| BranchRow {
                member: (Trigger::DoesNotTrigger, vec![]),
                tube: (Trigger::DoesNotTrigger, vec![]),
                head: (Trigger::DoesNotTrigger, vec![]),
            };
            let empty_preserved = HashSet::new();
            prop_assert_eq!(
                collect_recompute(&model, &empty_preserved, no_branch_events)
                    .targets
                    .into_keys()
                    .collect::<BTreeSet<_>>(),
                reference(&model)
            );
        }
    }

    // --- Property 13: Recompute_Set ⑧ model (256 cases) ---

    struct BranchModel {
        old: Tree,
        final_tree: Tree,
        edits: BTreeMap<RefNo, Option<RecordDraft>>,
        inserted: BTreeSet<RefNo>,
        changed_by_ref: BTreeMap<RefNo, Vec<u32>>,
        spkbrk_true: BTreeSet<RefNo>,
    }

    impl SpatialState for BranchModel {
        fn noun(&self, r: RefNo) -> Option<u32> {
            self.final_tree.noun(r)
        }
        fn owner(&self, r: RefNo) -> Option<RefNo> {
            self.final_tree.owner(r)
        }
        fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
            self.final_tree.members(r)
        }
        fn attr(&self, r: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            if hash == e3d_attlib::db1_hash("SPKBRK") {
                return Ok(Some(DescriptorValue::Bool(self.spkbrk_true.contains(&r))));
            }
            Ok(None)
        }
    }

    struct OldBranchView<'a> {
        tree: &'a Tree,
        spkbrk_true: &'a BTreeSet<RefNo>,
    }

    impl SpatialState for OldBranchView<'_> {
        fn noun(&self, r: RefNo) -> Option<u32> {
            self.tree.noun(r)
        }
        fn owner(&self, r: RefNo) -> Option<RefNo> {
            self.tree.owner(r)
        }
        fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
            self.tree.members(r)
        }
        fn attr(&self, r: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            if hash == e3d_attlib::db1_hash("SPKBRK") {
                return Ok(Some(DescriptorValue::Bool(self.spkbrk_true.contains(&r))));
            }
            Ok(None)
        }
    }

    struct BranchModelWrapper<'a>(&'a BranchModel, OldBranchView<'a>);

    impl SpatialState for BranchModelWrapper<'_> {
        fn noun(&self, r: RefNo) -> Option<u32> {
            self.0.noun(r)
        }
        fn owner(&self, r: RefNo) -> Option<RefNo> {
            self.0.owner(r)
        }
        fn members(&self, r: RefNo) -> Option<Vec<RefNo>> {
            self.0.members(r)
        }
        fn attr(&self, r: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            self.0.attr(r, hash)
        }
    }

    impl RecomputeView for BranchModelWrapper<'_> {
        fn previous_state(&self) -> &dyn SpatialState {
            &self.1
        }
        fn drafts(&self) -> &BTreeMap<RefNo, Option<RecordDraft>> {
            &self.0.edits
        }
        fn inserted(&self, r: RefNo) -> bool {
            self.0.inserted.contains(&r)
        }
        fn old_record(&self, r: RefNo) -> Option<RecordDraft> {
            self.0.old.0.get(&r).cloned()
        }
        fn final_record(&self, r: RefNo) -> Option<RecordDraft> {
            self.0.final_tree.0.get(&r).cloned()
        }
        fn changed_attrs(&self, _r: RefNo, _a: &RecordDraft, b: &RecordDraft) -> Vec<u32> {
            self.0.changed_by_ref.get(&b.refno).cloned().unwrap_or_default()
        }
        fn children(&self, r: RefNo, deleted: bool) -> Vec<RefNo> {
            let mut out: Vec<RefNo> = self
                .0
                .final_tree
                .0
                .iter()
                .filter(|(_, d)| d.owner == r)
                .map(|(id, _)| *id)
                .collect();
            if deleted {
                out.extend(
                    self.0
                        .old
                        .0
                        .iter()
                        .filter(|(id, d)| !self.0.final_tree.0.contains_key(id) && d.owner == r)
                        .map(|(id, _)| *id),
                );
            }
            out
        }
    }

    fn decode_cell(code: u8) -> (Trigger, Vec<Scope>) {
        match code % 7 {
            0 => (Trigger::DoesNotTrigger, vec![]),
            1 => (Trigger::Triggers, vec![Scope::Itself]),
            2 => (Trigger::Triggers, vec![Scope::HeadwardNeighbour]),
            3 => (Trigger::Triggers, vec![Scope::Itself, Scope::HeadwardNeighbour]),
            4 => (Trigger::Triggers, vec![Scope::OwnerHead]),
            5 => (Trigger::Triggers, vec![Scope::WholeTree]),
            _ => (Trigger::Unconfirmed, vec![Scope::WholeTree]),
        }
    }

    fn change_slot(change: BranchChange) -> usize {
        match change {
            BranchChange::MemberAttr { .. } => 0,
            BranchChange::OwnerAttr { .. } => 1,
            BranchChange::MemberInserted => 2,
            BranchChange::MemberDeleted => 3,
            BranchChange::MemberReordered => 4,
            BranchChange::MovedIn => 5,
            BranchChange::MovedOut => 6,
            BranchChange::OwnerPose => 7,
            BranchChange::AncestorPose => 8,
        }
    }

    // Feature: write-path-phase-4-branch-spamap, Property 13: Recompute_Set ⑧ 模型
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn branch_recompute_matches_direct_requirement_5_6_reference(
            tree_specs in prop::collection::vec(
                (0usize..5, prop::collection::vec((0usize..4, any::<bool>()), 1..=5)),
                1..=4,
            ),
            op_kind in 0u8..9,
            target_tree in 0usize..4,
            target_member in 0usize..5,
            row_codes in prop::collection::vec((0u8..7, 0u8..7, 0u8..7), 9),
        ) {
            let owner_nouns = ["BRAN", "HANG", "LUG", "SUPC", "TRUNNI"];
            let member_nouns = ["FTUB", "ELBO", "ATTA", "PCLA"];

            let mut old = Tree::default();
            let mut spkbrk_true = BTreeSet::new();
            let world = r(0);
            let zone = r(1);
            let other_zone = r(2);
            old.0.insert(world, draft(0, "WORL", RefNo::new(0, 0)));
            old.0.insert(zone, draft(1, "ZONE", world));
            old.0.insert(other_zone, draft(2, "ZONE", world));

            let mut next_id = 3usize;
            let mut owners = Vec::new();
            let mut members_per_tree: Vec<Vec<RefNo>> = Vec::new();
            for (o_kind, m_specs) in &tree_specs {
                let o_ref = r(next_id);
                old.0.insert(o_ref, draft(next_id, owner_nouns[*o_kind], zone));
                next_id += 1;
                let mut m_refs = Vec::new();
                for &(m_kind, is_break) in m_specs {
                    let m_ref = r(next_id);
                    old.0.insert(m_ref, draft(next_id, member_nouns[m_kind], o_ref));
                    if is_break {
                        spkbrk_true.insert(m_ref);
                    }
                    m_refs.push(m_ref);
                    next_id += 1;
                }
                owners.push(o_ref);
                members_per_tree.push(m_refs);
            }
            let loose_member = r(next_id);
            old.0.insert(loose_member, draft(next_id, "ELBO", other_zone));
            next_id += 1;
            thread_members(&mut old, false);

            let mut final_tree = Tree(old.0.clone());
            let mut edits: BTreeMap<RefNo, Option<RecordDraft>> = BTreeMap::new();
            let mut inserted = BTreeSet::new();
            let mut changed_by_ref: BTreeMap<RefNo, Vec<u32>> = BTreeMap::new();

            let t_idx = target_tree % owners.len();
            let owner = owners[t_idx];
            let m_list = &members_per_tree[t_idx];
            let m_idx = target_member % m_list.len();
            let member = m_list[m_idx];

            match op_kind {
                // 0: MemberAttr (`SPRE` — does not make non-geometric ATTA trigger ①–⑦, or `LSTU`)
                0 => {
                    let d = final_tree.0.get(&member).unwrap().clone();
                    edits.insert(member, Some(d));
                    changed_by_ref.insert(member, vec![e3d_attlib::db1_hash("SPRE")]);
                }
                // 1: OwnerAttr (`HPOS`)
                1 => {
                    let d = final_tree.0.get(&owner).unwrap().clone();
                    edits.insert(owner, Some(d));
                    changed_by_ref.insert(owner, vec![e3d_attlib::db1_hash("HPOS")]);
                }
                // 2: MemberInserted
                2 => {
                    let new_m = r(next_id);
                    let d = draft(next_id, "ELBO", owner);
                    final_tree.0.insert(new_m, d.clone());
                    final_tree.0.get_mut(&owner).unwrap().push_member(new_m);
                    inserted.insert(new_m);
                    edits.insert(new_m, Some(d));
                    edits.insert(owner, Some(final_tree.0[&owner].clone()));
                }
                // 3: MemberDeleted
                3 => {
                    final_tree.0.remove(&member);
                    final_tree.0.get_mut(&owner).unwrap().remove_member(member);
                    edits.insert(member, None);
                    edits.insert(owner, Some(final_tree.0[&owner].clone()));
                }
                // 4: MemberReordered (reverse owner's member list when >= 2)
                4 => {
                    let cur: Vec<RefNo> = final_tree.0[&owner].members().to_vec();
                    let d = final_tree.0.get_mut(&owner).unwrap();
                    for &m in &cur {
                        d.remove_member(m);
                    }
                    for &m in cur.iter().rev() {
                        d.push_member(m);
                    }
                    edits.insert(owner, Some(d.clone()));
                }
                // 5: MovedIn (`loose_member` moved from `other_zone` into `owner`)
                5 => {
                    final_tree.0.get_mut(&other_zone).unwrap().remove_member(loose_member);
                    final_tree.0.get_mut(&loose_member).unwrap().owner = owner;
                    final_tree.0.get_mut(&owner).unwrap().push_member(loose_member);
                    edits.insert(other_zone, Some(final_tree.0[&other_zone].clone()));
                    edits.insert(loose_member, Some(final_tree.0[&loose_member].clone()));
                    edits.insert(owner, Some(final_tree.0[&owner].clone()));
                }
                // 6: MovedOut (`member` moved from `owner` to `other_zone`)
                6 => {
                    final_tree.0.get_mut(&owner).unwrap().remove_member(member);
                    final_tree.0.get_mut(&member).unwrap().owner = other_zone;
                    final_tree.0.get_mut(&other_zone).unwrap().push_member(member);
                    edits.insert(owner, Some(final_tree.0[&owner].clone()));
                    edits.insert(member, Some(final_tree.0[&member].clone()));
                    edits.insert(other_zone, Some(final_tree.0[&other_zone].clone()));
                }
                // 7: OwnerPose (`POS` on `owner`)
                7 => {
                    let d = final_tree.0.get(&owner).unwrap().clone();
                    edits.insert(owner, Some(d));
                    changed_by_ref.insert(owner, vec![e3d_attlib::db1_hash("POS")]);
                }
                // 8: AncestorPose (`POS` on `zone`)
                _ => {
                    let d = final_tree.0.get(&zone).unwrap().clone();
                    edits.insert(zone, Some(d));
                    changed_by_ref.insert(zone, vec![e3d_attlib::db1_hash("POS")]);
                }
            }

            let row_fn = |_owner_noun: u32, change: BranchChange| -> BranchRow {
                let (m, t, h) = row_codes[change_slot(change)];
                BranchRow {
                    member: decode_cell(m),
                    tube: decode_cell(t),
                    head: decode_cell(h),
                }
            };

            let bm = BranchModel {
                old,
                final_tree,
                edits,
                inserted,
                changed_by_ref,
                spkbrk_true,
            };
            let wrapper = BranchModelWrapper(
                &bm,
                OldBranchView {
                    tree: &bm.old,
                    spkbrk_true: &bm.spkbrk_true,
                },
            );
            let empty_preserved = HashSet::new();
            let base_keys: BTreeSet<RefNo> = collect_recompute(&wrapper, &empty_preserved, |_, _| BranchRow {
                member: (Trigger::DoesNotTrigger, vec![]),
                tube: (Trigger::DoesNotTrigger, vec![]),
                head: (Trigger::DoesNotTrigger, vec![]),
            })
            .targets
            .into_keys()
            .collect();
            let got: BTreeMap<RefNo, BTreeSet<EntryKind>> =
                collect_recompute(&wrapper, &empty_preserved, row_fn)
                .targets
                .into_iter()
                .filter(|(_, t)| !t.branch_kinds.is_empty())
                .map(|(r_id, t)| (r_id, t.branch_kinds))
                .collect();

            // Direct reference translation of Requirement 5.6:
            let mut expected: BTreeMap<RefNo, BTreeSet<EntryKind>> = BTreeMap::new();
            let add_ref = |map: &mut BTreeMap<RefNo, BTreeSet<EntryKind>>, o: RefNo, target: RefNo, kind: EntryKind| {
                let ok = match kind {
                    EntryKind::Head => target == o && is_branch_owner(&wrapper, target),
                    EntryKind::Member | EntryKind::Tube => wrapper.owner(target) == Some(o),
                };
                if ok {
                    map.entry(target).or_default().insert(kind);
                }
            };
            let expand_ref = |map: &mut BTreeMap<RefNo, BTreeSet<EntryKind>>,
                              o: RefNo,
                              at: RefNo,
                              change: BranchChange,
                              in_prev: bool| {
                let Some(o_noun) = wrapper.noun(o) else { return };
                let row = row_fn(o_noun, change);
                let neigh_state: &dyn SpatialState = if in_prev { wrapper.previous_state() } else { &wrapper };
                for (kind, (trig, scopes)) in [
                    (EntryKind::Member, row.member),
                    (EntryKind::Tube, row.tube),
                    (EntryKind::Head, row.head),
                ] {
                    if trig == Trigger::DoesNotTrigger {
                        continue;
                    }
                    for sc in scopes {
                        match sc {
                            Scope::Itself => {
                                if kind == EntryKind::Head && at == o {
                                    add_ref(map, o, o, EntryKind::Head);
                                } else if kind != EntryKind::Head && !in_prev && at != o {
                                    add_ref(map, o, at, kind);
                                }
                            }
                            Scope::HeadwardNeighbour => {
                                if kind != EntryKind::Head {
                                    if let Some(mems) = neigh_state.members(o) {
                                        if let Some(pos) = mems.iter().position(|&x| x == at) {
                                            if let Some(&nb) = mems[..pos]
                                                .iter()
                                                .rev()
                                                .find(|&&x| {
                                                    !(neigh_state.noun(x) == Some(e3d_attlib::db1_hash("ATTA"))
                                                        && !bm.spkbrk_true.contains(&x))
                                                })
                                            {
                                                add_ref(map, o, nb, kind);
                                            }
                                        }
                                    }
                                }
                            }
                            Scope::OwnerHead => {
                                if kind == EntryKind::Head {
                                    add_ref(map, o, o, EntryKind::Head);
                                }
                            }
                            Scope::WholeTree => {
                                if kind == EntryKind::Head {
                                    add_ref(map, o, o, EntryKind::Head);
                                } else if let Some(mems) = wrapper.members(o) {
                                    for m in mems {
                                        add_ref(map, o, m, kind);
                                    }
                                }
                            }
                        }
                    }
                }
            };

            match op_kind {
                0 => expand_ref(&mut expected, owner, member, BranchChange::MemberAttr { attr: e3d_attlib::db1_hash("SPRE") }, false),
                1 => expand_ref(&mut expected, owner, owner, BranchChange::OwnerAttr { attr: e3d_attlib::db1_hash("HPOS") }, false),
                2 => {
                    let new_m = *bm.inserted.iter().next().unwrap();
                    expand_ref(&mut expected, owner, new_m, BranchChange::MemberInserted, false);
                }
                3 => expand_ref(&mut expected, owner, member, BranchChange::MemberDeleted, true),
                4 => {
                    let cur = bm.old.0[&owner].members();
                    if cur.len() >= 2 {
                        for (i, &m) in cur.iter().enumerate() {
                            if cur[cur.len() - 1 - i] != m {
                                expand_ref(&mut expected, owner, m, BranchChange::MemberReordered, false);
                            }
                        }
                    }
                }
                5 => expand_ref(&mut expected, owner, loose_member, BranchChange::MovedIn, false),
                6 => expand_ref(&mut expected, owner, member, BranchChange::MovedOut, true),
                7 => expand_ref(&mut expected, owner, owner, BranchChange::OwnerPose, false),
                _ => {
                    for &o in &owners {
                        expand_ref(&mut expected, o, zone, BranchChange::AncestorPose, false);
                    }
                }
            }
            for r_id in base_keys {
                if is_branch_owner(&wrapper, r_id) {
                    expected.entry(r_id).or_default().insert(EntryKind::Head);
                } else if wrapper.owner(r_id).is_some_and(|o| is_branch_owner(&wrapper, o)) {
                    let e = expected.entry(r_id).or_default();
                    e.insert(EntryKind::Member);
                    e.insert(EntryKind::Tube);
                }
            }

            prop_assert_eq!(got, expected);
        }
    }

    #[test]
    fn report_populates_branch_elements_and_unused_branch_owners() {
        let owner_ref = RefNo::new(1, 10);
        let member_ref = RefNo::new(1, 11);
        let moved_member_ref = RefNo::new(1, 13);
        let plain_box = RefNo::new(1, 12);

        let mk = |refno, noun_name, owner, members| {
            let mut d = RecordDraft::new(
                refno,
                e3d_attlib::db1_hash(noun_name),
                owner,
                vec![0; 11],
                members,
                vec![],
            )
            .unwrap();
            d.implicit[10] |= crate::record::template::WIDE_LAYOUT_FLAG;
            d
        };

        let mut old_tree = Tree::default();
        old_tree.0.insert(owner_ref, mk(owner_ref, "BRAN", RefNo::new(1, 1), vec![member_ref]));
        old_tree.0.insert(moved_member_ref, mk(moved_member_ref, "ELBO", owner_ref, vec![]));

        let mut final_tree = Tree::default();
        final_tree.0.insert(owner_ref, mk(owner_ref, "BRAN", RefNo::new(1, 1), vec![member_ref]));
        final_tree.0.insert(member_ref, mk(member_ref, "ELBO", owner_ref, vec![]));
        final_tree.0.insert(moved_member_ref, mk(moved_member_ref, "ELBO", RefNo::new(1, 1), vec![]));
        final_tree.0.insert(plain_box, mk(plain_box, "BOX", RefNo::new(1, 1), vec![]));

        let model = Model {
            old: old_tree,
            final_tree,
            edits: BTreeMap::new(),
            inserted: RefNo::new(0, 0),
        };

        let mut targets: BTreeMap<RefNo, RecomputeTarget> = BTreeMap::new();
        targets.insert(
            plain_box,
            RecomputeTarget {
                causes: vec![RecomputeCause::Inserted],
                branch_kinds: BTreeSet::new(),
            },
        );
        targets.insert(
            owner_ref,
            RecomputeTarget {
                causes: Vec::new(),
                branch_kinds: BTreeSet::from([EntryKind::Head]),
            },
        );
        targets.insert(
            member_ref,
            RecomputeTarget {
                causes: Vec::new(),
                branch_kinds: BTreeSet::from([EntryKind::Member, EntryKind::Tube]),
            },
        );

        let (unused, is_owner_unused) =
            classify_unused_given_aabb(&model, owner_ref, &targets, || false);
        assert!(unused && is_owner_unused);
        let (unused_box, is_owner_box) =
            classify_unused_given_aabb(&model, plain_box, &targets, || false);
        assert!(!unused_box && !is_owner_box);

        assert!(is_branch_element_in_transition(&model, owner_ref, &targets));
        assert!(is_branch_element_in_transition(&model, member_ref, &targets));
        assert!(is_branch_element_in_transition(&model, moved_member_ref, &targets));
        assert!(!is_branch_element_in_transition(&model, plain_box, &targets));
    }

    #[test]
    fn preserved_cref_only_branch_member_does_not_cascade_to_branch_or_neighbour() {
        let mut tree = Tree::default();
        let zone = r(0);
        let bran = r(1);
        let prev_elbo = r(2);
        let tee = r(3);
        let mut tee_after = draft(3, "TEE", bran);
        tee_after.owner = bran;
        let mut bran_draft = draft(1, "BRAN", zone);
        bran_draft.push_member(prev_elbo);
        bran_draft.push_member(tee);

        tree.0.insert(zone, draft(0, "ZONE", RefNo::new(0, 0)));
        tree.0.insert(bran, bran_draft);
        tree.0.insert(prev_elbo, draft(2, "ELBO", bran));
        tree.0.insert(tee, draft(3, "TEE", bran));

        let mut edits = BTreeMap::new();
        edits.insert(tee, Some(tee_after));

        let mut changed_by_ref = BTreeMap::new();
        changed_by_ref.insert(tee, vec![e3d_attlib::db1_hash("CREF")]);

        let bm = BranchModel {
            old: Tree(tree.0.clone()),
            final_tree: tree,
            edits,
            inserted: BTreeSet::new(),
            changed_by_ref,
            spkbrk_true: BTreeSet::new(),
        };
        let wrapper = BranchModelWrapper(
            &bm,
            OldBranchView {
                tree: &bm.old,
                spkbrk_true: &bm.spkbrk_true,
            },
        );

        let preserved = HashSet::from([tee]);
        let suppressed = collect_recompute(&wrapper, &preserved, core_rules::branch_recompute_row);
        assert!(
            suppressed.targets.is_empty(),
            "CREF-only preserved TEE must not pull BRAN or neighbour into targets: {:?}",
            suppressed.targets
        );

        let mut bm_with_pos = bm;
        bm_with_pos.changed_by_ref.insert(
            tee,
            vec![e3d_attlib::db1_hash("CREF"), e3d_attlib::db1_hash("POS")],
        );
        let wrapper_with_pos = BranchModelWrapper(
            &bm_with_pos,
            OldBranchView {
                tree: &bm_with_pos.old,
                spkbrk_true: &bm_with_pos.spkbrk_true,
            },
        );
        let recomputed =
            collect_recompute(&wrapper_with_pos, &preserved, core_rules::branch_recompute_row);
        assert!(recomputed.targets.contains_key(&bran));
        assert!(recomputed.targets.contains_key(&tee));
    }
}
