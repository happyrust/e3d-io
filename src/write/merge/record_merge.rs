//! Attribute-level three-way merge for element records (`RecordDraft`).

use std::collections::HashSet;

use crate::refno::RefNo;

use super::super::record::{
    order_like_committed, rebuild_explicit_stream, RecordDraft, RecordEncodeError, HEADER_WORDS, MAX_INLINE_DATA_WORDS, SET_TYPE_CODE,
};

/// Result of a single-pass three-way record merge: either the rebased draft
/// (with no clashes when `collect_clashes` was requested) or the detected
/// [`ClashSite`] list when `collect_clashes` is true and clashes exist.
pub(crate) enum ThreeWayOutcome {
    Merged(RecordDraft),
    Clashes(Vec<ClashSite>),
}

/// Attribute-level three-way merge (`docs/plans/2026-09-20-dabacon-write-path-algorithms.md`
/// A3b): rebase the writer's change onto the committed record.
///
/// `base` is the record the writer opened, `latest` the committed one, and
/// `working` the writer's edited record. The result starts from `latest` and
/// takes only what the writer actually changed (`base` → `working`): an
/// implicit word, an explicit attribute or a member the writer left as it was
/// keeps `latest`'s value, so a change to one attribute and a change to
/// another compose. Where both changed the same thing the writer wins — the
/// A3b rule for a plain `SAVEWORK` (extract flush gives the committed side:
/// [`MergeMode::ExtractFlush`] through [`three_way_with_mode`]).
///
/// The member merge is A3b.4's ([`merge_members`]): `latest`'s member list
/// with the writer's own adds, removes and moves — what [`member_list_diff`]
/// finds between `base` and `working` — replayed onto it in order, an added
/// or moved member landing right after the nearest member that precedes it
/// in the writer's list and still survives in the merged one, the "preceding
/// shared sibling" anchor `sub_5B20CA0` uses. Members the writer did not
/// touch keep the committed order, so two writers adding members to one
/// owner both land, and a member both sides moved sits where the writer put
/// it. This is [`three_way_with`] at [`MemberMerge::MemberByMember`]; a noun
/// whose member list is a reference list takes [`MemberMerge::WholeList`].
pub fn three_way(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
) -> Result<RecordDraft, RecordEncodeError> {
    three_way_with(base, latest, working, MemberMerge::MemberByMember)
}

/// How a three-way merge reconciles an element's member list — the two arms
/// of `core.dll`'s `sub_5B224B0` on the noun's member-list `kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberMerge {
    /// `kind != 2`: replay the writer's adds, removes and moves onto the
    /// committed list, each after its preceding shared sibling
    /// (`sub_5B20CA0`, [`merge_members`]). The default, and what every noun
    /// whose members are its own children gets.
    #[default]
    MemberByMember,
    /// `kind == 2`: the list is one attribute. If the writer changed it at
    /// all, the writer's whole list replaces the committed one
    /// (`sub_5B1F660`), so adds and removes the committed side made
    /// meanwhile are lost — the same "writer wins" a clash on any other
    /// attribute gets; if the writer left it alone, the committed list
    /// stands. This is the arm for nouns whose members are references to
    /// elements owned elsewhere — `GROU`, and `MDB`/`USLI` in the system
    /// database ([`crate::record::template::MemberListKind::Referenced`]).
    WholeList,
}

/// Which way a same-thing clash breaks in a three-way merge — the plain
/// `SAVEWORK` the corpus is written by, or the extract-flush variant.
///
/// Both compose changes to different attributes the same way; they differ only
/// when the writer and the committed session changed the *same* attribute,
/// owner, or whole member list relative to the base:
///
/// * [`PlainSaveWork`](MergeMode::PlainSaveWork) — `core.dll`'s `a6 = 0`
///   `SAVEWORK` — lets the writer's value win (`sub_5B0D950` writes the working
///   value with no base↔latest check; A3b.2).
/// * [`ExtractFlush`](MergeMode::ExtractFlush) — the fourth claims-manager slot
///   (`DXSWK2`, extract flush) — keeps the committed value: `sub_5B0D950`,
///   `sub_5B1F660` and `sub_5B211C0` each first compare base↔latest and, when
///   the committed session changed it too, skip the writer's change. Flushing
///   an extract back to the master must not clobber what the master gained
///   meanwhile, so on a clash the master (latest) wins.
///
/// No installed database is an extract, so this is exercised by constructed
/// three-view scenarios rather than against E3D-written extract data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MergeMode {
    /// The writer wins a clash (plain `SAVEWORK`).
    #[default]
    PlainSaveWork,
    /// The committed side wins a clash (extract flush, the fourth slot).
    ExtractFlush,
}

/// [`three_way`] with the member-list arm chosen by the caller, who knows the
/// noun's [`MemberListKind`](crate::record::template::MemberListKind). The
/// clash tie-break is plain `SAVEWORK` ([`MergeMode::PlainSaveWork`]).
pub fn three_way_with(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
) -> Result<RecordDraft, RecordEncodeError> {
    three_way_with_mode(base, latest, working, member_merge, MergeMode::PlainSaveWork)
}

/// Where a member element stands in the two committed views a merge consults
/// — what `sub_5B20CA0` looks up about a member the writer added (`st 1`)
/// before it lets the addition through.
///
/// The lookups are `4GTE` on the member itself in the base and in the latest
/// session, and its `OWNREF` where it is indexed; an element the session
/// does not index (`4GTE` error 10) reads as owner `(0, 0)`. Whether the
/// addition goes through is [`MemberStanding::blocks_addition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberStanding {
    /// The member's owner in the base session; `None` when the base session
    /// does not index the element.
    pub base_owner: Option<RefNo>,
    /// The member's owner in the latest session; `None` when the latest
    /// session does not index the element.
    pub latest_owner: Option<RefNo>,
}

impl MemberStanding {
    /// Whether `sub_5B20CA0` leaves the writer's addition of this member out
    /// of the merged list.
    ///
    /// Under plain `SAVEWORK` a member the base session indexes and the latest
    /// does not — the committed side deleted the element — is not added. Under
    /// extract flush (the fourth slot, `a13`) the test is the member's
    /// `OWNREF` in base against latest, an unindexed element reading as
    /// `(0, 0)`: a member the committed side re-parented (or deleted, or
    /// created) since the base is not added, so the list agrees with the
    /// owner `sub_5B211C0` keeps for it. Neither test looks at the writer's
    /// own view.
    pub fn blocks_addition(self, mode: MergeMode) -> bool {
        match mode {
            MergeMode::PlainSaveWork => self.base_owner.is_some() && self.latest_owner.is_none(),
            MergeMode::ExtractFlush => {
                let unindexed = RefNo::new(0, 0);
                self.base_owner.unwrap_or(unindexed) != self.latest_owner.unwrap_or(unindexed)
            }
        }
    }
}

/// [`three_way_with`] with the clash tie-break chosen too: [`MergeMode`] says
/// whether the writer or the committed side wins where both changed the same
/// attribute, owner or whole member list relative to `base`.
///
/// Nothing is known here about where the member elements themselves stand, so
/// every member the writer added is let through; [`three_way_with_standing`]
/// takes that knowledge.
pub fn three_way_with_mode(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
    mode: MergeMode,
) -> Result<RecordDraft, RecordEncodeError> {
    three_way_with_standing(base, latest, working, member_merge, mode, |_| None)
}

/// [`three_way_with_mode`] told, through `standing`, where each member element
/// stands in the base and latest sessions, so a member the writer added can be
/// gated the way `sub_5B20CA0` gates it before inserting (`st 1`): not added
/// when the committed side deleted the element, nor — under extract flush —
/// when it changed the element's owner ([`MemberStanding::blocks_addition`]).
/// `standing` answering `None` for a member means nothing is known about it
/// and it is added. Only the member-by-member arm consults it; a whole
/// reference list is one attribute and carries no such gate.
pub fn three_way_with_standing(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
    mode: MergeMode,
    mut standing: impl FnMut(RefNo) -> Option<MemberStanding>,
) -> Result<RecordDraft, RecordEncodeError> {
    match three_way_single_pass::<RecordEncodeError>(
        base,
        latest,
        working,
        member_merge,
        mode,
        false,
        true,
        |member| Ok(standing(member)),
    )? {
        ThreeWayOutcome::Merged(draft) => Ok(draft),
        ThreeWayOutcome::Clashes(_) => unreachable!("collect_clashes is false"),
    }
}

/// One place a three-way merge has to break a tie: something both the writer
/// and the committed session changed, relative to the base, on one element.
/// [`MergeMode`] says which side [`three_way_with_mode`] takes; a caller who
/// would rather not have the tie broken for them asks [`three_way_clashes`]
/// first and refuses the merge when it names anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClashSite {
    /// An implicit word, by its index in the region (header included); the
    /// noun's template says which attribute's slot it belongs to.
    ImplicitWord(usize),
    /// An explicit attribute, by hash: set, changed or removed on both sides
    /// to different ends.
    ExplicitAttribute(u32),
    /// Both sides moved the element (to different owners).
    Owner,
    /// Both sides changed a reference list (one attribute under
    /// [`MemberMerge::WholeList`]) to different lists.
    MemberList,
}

/// What both the writer and the committed session changed on one element, to
/// different values — the ties [`three_way_with_mode`] would break by
/// [`MergeMode`]. Two sides making the *same* change is not a clash, nor is a
/// member-by-member list, whose adds, removes and moves compose
/// ([`merge_members`]); only a reference list ([`MemberMerge::WholeList`]),
/// which is one attribute, clashes as a whole.
pub fn three_way_clashes(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
) -> Vec<ClashSite> {
    match three_way_single_pass::<RecordEncodeError>(
        base,
        latest,
        working,
        member_merge,
        MergeMode::PlainSaveWork,
        true,
        false,
        |_| Ok(None),
    ) {
        Ok(ThreeWayOutcome::Clashes(clashes)) => clashes,
        Ok(ThreeWayOutcome::Merged(_)) | Err(_) => Vec::new(),
    }
}

/// Single-pass three-way reconciliation and clash scan on a record.
///
/// Parses explicit streams and runs `merge_set_field` (`UDASTB`) once per field.
/// When `collect_clashes` is true and any [`ClashSite`] is found (or when
/// `build_draft` is false), stops before resolving member standing or building
/// the output [`RecordDraft`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn three_way_merge_and_clashes<E>(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
    mode: MergeMode,
    collect_clashes: bool,
    mut standing: impl FnMut(RefNo) -> Result<Option<MemberStanding>, E>,
) -> Result<ThreeWayOutcome, E>
where
    E: From<RecordEncodeError>,
{
    three_way_single_pass(
        base,
        latest,
        working,
        member_merge,
        mode,
        collect_clashes,
        true,
        &mut standing,
    )
}

#[allow(clippy::too_many_arguments)]
fn three_way_single_pass<E>(
    base: &RecordDraft,
    latest: &RecordDraft,
    working: &RecordDraft,
    member_merge: MemberMerge,
    mode: MergeMode,
    collect_clashes: bool,
    build_draft: bool,
    mut standing: impl FnMut(RefNo) -> Result<Option<MemberStanding>, E>,
) -> Result<ThreeWayOutcome, E>
where
    E: From<RecordEncodeError>,
{
    let flush = mode == MergeMode::ExtractFlush;
    let mut clashes = Vec::new();

    let mut implicit = if build_draft {
        latest.implicit.clone()
    } else {
        Vec::new()
    };
    let common = latest
        .implicit
        .len()
        .min(base.implicit.len())
        .min(working.implicit.len());
    for index in HEADER_WORDS..common {
        let (b, l, w) = (
            base.implicit[index],
            latest.implicit[index],
            working.implicit[index],
        );
        let writer_changed = w != b;
        let latest_changed = l != b;
        if collect_clashes && writer_changed && latest_changed && l != w {
            clashes.push(ClashSite::ImplicitWord(index));
        }
        if build_draft && writer_changed && !(flush && latest_changed) {
            implicit[index] = w;
        }
    }

    let base_fields = base.parse_explicit_fields();
    let working_fields = working.parse_explicit_fields();
    let latest_fields = latest.parse_explicit_fields();
    let mut merged_fields = if build_draft {
        latest_fields.clone()
    } else {
        Vec::new()
    };

    fn value_of(fields: &[(u32, u16, Vec<u32>)], hash: u32) -> Option<(u16, &[u32])> {
        fields
            .iter()
            .find(|f| f.0 == hash)
            .map(|f| (f.1, f.2.as_slice()))
    }

    let mut touched: Vec<u32> = base_fields
        .iter()
        .map(|f| f.0)
        .chain(working_fields.iter().map(|f| f.0))
        .collect();
    touched.sort_unstable();
    touched.dedup();

    for hash in touched {
        let in_base = value_of(&base_fields, hash);
        let in_working = value_of(&working_fields, hash);
        if in_base == in_working {
            continue;
        }
        let in_latest = value_of(&latest_fields, hash);
        let latest_changed = in_latest != in_base;
        let clashing = latest_changed && in_latest != in_working;

        let all_type_18 = [&in_base, &in_latest, &in_working]
            .into_iter()
            .flatten()
            .all(|v| v.0 == SET_TYPE_CODE);

        let needs_set_merge = all_type_18 && latest_changed && ((collect_clashes && clashing) || (build_draft && !flush));
        let set_merged = if needs_set_merge {
            let empty: &[u32] = &[];
            let base_data = in_base.map_or(empty, |v| v.1);
            let latest_data = in_latest.map_or(empty, |v| v.1);
            let working_data = in_working.map_or(empty, |v| v.1);
            merge_set_field(base_data, latest_data, working_data)
        } else {
            None
        };

        if collect_clashes && clashing && set_merged.is_none() {
            clashes.push(ClashSite::ExplicitAttribute(hash));
        }

        if !build_draft || (flush && latest_changed) {
            continue;
        }

        if let Some(merged) = set_merged {
            if merged.len() > MAX_INLINE_DATA_WORDS {
                return Err(RecordEncodeError::ExplicitTooLong {
                    hash,
                    words: merged.len(),
                    max: MAX_INLINE_DATA_WORDS,
                }.into());
            }
            if merged.is_empty() {
                merged_fields.retain(|f| f.0 != hash);
            } else {
                match merged_fields.iter_mut().find(|f| f.0 == hash) {
                    Some(slot) => {
                        slot.1 = SET_TYPE_CODE;
                        slot.2 = merged;
                    }
                    None => merged_fields.push((hash, SET_TYPE_CODE, merged)),
                }
            }
            continue;
        }

        match in_working {
            Some((type_code, data)) => match merged_fields.iter_mut().find(|f| f.0 == hash) {
                Some(slot) => {
                    slot.1 = type_code;
                    slot.2 = data.to_vec();
                }
                None => merged_fields.push((hash, type_code, data.to_vec())),
            },
            None => merged_fields.retain(|f| f.0 != hash),
        }
    }

    if collect_clashes
        && working.owner != base.owner
        && latest.owner != base.owner
        && latest.owner != working.owner
    {
        clashes.push(ClashSite::Owner);
    }

    if collect_clashes
        && member_merge == MemberMerge::WholeList
        && working.members != base.members
        && latest.members != base.members
        && latest.members != working.members
    {
        clashes.push(ClashSite::MemberList);
    }

    if !build_draft || (collect_clashes && !clashes.is_empty()) {
        return Ok(ThreeWayOutcome::Clashes(clashes));
    }

    // The committed record a merged write replaces is latest's.
    order_like_committed(&latest.committed, &mut merged_fields);
    let explicit_stream = rebuild_explicit_stream(&merged_fields);
    let members = match member_merge {
        MemberMerge::MemberByMember => {
            let mut blocked = HashSet::new();
            for edit in member_list_diff(&base.members, &working.members) {
                if let MemberEdit::Added { member, .. } = edit {
                    if standing(member)?.is_some_and(|s| s.blocks_addition(mode)) {
                        blocked.insert(member);
                    }
                }
            }
            merge_members_with(&base.members, &latest.members, &working.members, |member| {
                blocked.contains(&member)
            })
        }
        MemberMerge::WholeList if working.members != base.members => {
            if flush && latest.members != base.members {
                latest.members.clone()
            } else {
                working.members.clone()
            }
        }
        MemberMerge::WholeList => latest.members.clone(),
    };

    let owner = if working.owner != base.owner && !(flush && latest.owner != base.owner) {
        working.owner
    } else {
        latest.owner
    };

    let mut merged = RecordDraft::new(
        working.refno,
        latest.noun_hash,
        owner,
        implicit,
        members,
        explicit_stream,
    )?;
    merged.committed = latest.committed.clone();
    for (source, fields) in [(working, &working_fields), (latest, &latest_fields)] {
        for pending in &source.hunks {
            let taken = value_of(&merged_fields, pending.hash) == value_of(fields, pending.hash);
            if taken && !merged.hunks.iter().any(|hunk| hunk.hash == pending.hash) {
                merged.hunks.push(pending.clone());
            }
        }
    }
    Ok(ThreeWayOutcome::Merged(merged))
}

/// One step of the ordered member-list diff `sub_5B1FF60` yields between a
/// writer's base list and its working list — what the writer did to one
/// member. `at` is the member's position in the working list, which is where
/// [`merge_members`] takes its anchor from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberEdit {
    /// `st 1`: in the working list, not in the base one — the writer added it.
    Added { member: RefNo, at: usize },
    /// `st 3`: in the base list, not in the working one — the writer removed
    /// it.
    Removed { member: RefNo },
    /// `st 2`: in both lists at different places — the writer moved it.
    Moved { member: RefNo, at: usize },
}

/// `sub_5B1FF60`: walk the writer's base and working member lists together
/// and say, member by member, what the writer added, removed and moved.
///
/// Two cursors advance in step while the lists agree. A base member missing
/// from the working list is a removal, a working member missing from the base
/// list an addition. When both lists hold the members under the cursors but
/// in different places, one of them moved, and `core.dll` picks which by
/// distance: the base member's displacement (its working position against
/// the base cursor) against the working member's (its base position against
/// the working cursor). The further-displaced one is the move — a base member
/// is deferred until the working cursor reaches it, a working member is
/// emitted at once — so `[p q r s]` → `[q r s p]` is one move of `p`, not
/// three. A move is emitted where the working cursor stands, so the edits
/// come out in the writer's order and a moved member's anchor is the member
/// before it in the writer's list.
pub fn member_list_diff(base: &[RefNo], working: &[RefNo]) -> Vec<MemberEdit> {
    let position_in = |list: &[RefNo], member: RefNo| list.iter().position(|m| *m == member);
    let mut edits = Vec::new();
    let mut emitted: Vec<RefNo> = Vec::new();
    let mut deferred: Vec<RefNo> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < base.len() && j < working.len() {
        let (a, b) = (base[i], working[j]);
        if a == b {
            i += 1;
            j += 1;
            continue;
        }
        let Some(a_in_working) = position_in(working, a) else {
            edits.push(MemberEdit::Removed { member: a });
            i += 1;
            continue;
        };
        let Some(b_in_base) = position_in(base, b) else {
            edits.push(MemberEdit::Added { member: b, at: j });
            j += 1;
            continue;
        };
        if emitted.contains(&a) {
            i += 1;
            continue;
        }
        if let Some(slot) = deferred.iter().position(|m| *m == b) {
            deferred.swap_remove(slot);
            emitted.push(b);
            edits.push(MemberEdit::Moved { member: b, at: j });
            j += 1;
            continue;
        }
        if a_in_working.abs_diff(i) > b_in_base.abs_diff(j) {
            deferred.push(a);
            i += 1;
        } else {
            emitted.push(b);
            edits.push(MemberEdit::Moved { member: b, at: j });
            j += 1;
        }
    }
    for &a in &base[i..] {
        if !emitted.contains(&a) && position_in(working, a).is_none() {
            edits.push(MemberEdit::Removed { member: a });
        }
    }
    for (offset, &b) in working[j..].iter().enumerate() {
        let at = j + offset;
        if deferred.contains(&b) || position_in(base, b).is_some() {
            edits.push(MemberEdit::Moved { member: b, at });
        } else {
            edits.push(MemberEdit::Added { member: b, at });
        }
    }
    edits
}

/// A3b.4's member merge, `sub_5B20CA0`: the committed (`latest`) member list
/// with the writer's edits — [`member_list_diff`] of `base` against
/// `working` — replayed onto it in order.
///
/// A removal takes the member out of the list if it is still there. An
/// addition goes in right after its anchor, the nearest member before it in
/// the writer's list that the merged list holds (the preceding shared
/// sibling), or at the front when none does; a member already present is
/// left alone. A move takes the member out of wherever the committed list
/// has it and puts it back after the same kind of anchor, so a member both
/// sides moved ends up where the writer put it, and a move whose anchor the
/// committed side removed falls back to the sibling before that. A moved
/// member the committed side took out of the list is not put back — the
/// writer only moved it, the other side removed it (inferred; `sub_5B21C10`
/// looks the member up in the merged table before it shifts anything).
/// Members the writer did not touch keep the committed order, so the
/// committed side's own adds, removes and moves survive.
///
/// Every addition is let through; [`merge_members_with`] takes the gate
/// `sub_5B20CA0` puts before one.
pub fn merge_members(base: &[RefNo], latest: &[RefNo], working: &[RefNo]) -> Vec<RefNo> {
    merge_members_with(base, latest, working, |_| false)
}

/// [`merge_members`] with `sub_5B20CA0`'s gate on each addition (`st 1`):
/// before a member the writer added is looked for in the merged list and
/// inserted, `blocked(member)` is asked, and a blocked member is left out —
/// `core.dll` asks it of where the member element itself stands in the base
/// and latest sessions ([`MemberStanding::blocks_addition`]). Removals and
/// moves carry no gate.
pub fn merge_members_with(
    base: &[RefNo],
    latest: &[RefNo],
    working: &[RefNo],
    mut blocked: impl FnMut(RefNo) -> bool,
) -> Vec<RefNo> {
    let mut merged = latest.to_vec();
    for edit in member_list_diff(base, working) {
        match edit {
            MemberEdit::Removed { member } => merged.retain(|m| *m != member),
            MemberEdit::Added { member, at } => {
                if blocked(member) {
                    continue;
                }
                if !merged.contains(&member) {
                    let slot = anchor_slot(&merged, working, at);
                    merged.insert(slot, member);
                }
            }
            MemberEdit::Moved { member, at } => {
                if let Some(current) = merged.iter().position(|m| *m == member) {
                    merged.remove(current);
                    let slot = anchor_slot(&merged, working, at);
                    merged.insert(slot, member);
                }
            }
        }
    }
    merged
}

/// Where the member at `at` in the writer's list lands in `merged`: right
/// after the nearest member before it in the writer's list that `merged`
/// holds, or at the front when none does.
fn anchor_slot(merged: &[RefNo], working: &[RefNo], at: usize) -> usize {
    working[..at]
        .iter()
        .rev()
        .find_map(|earlier| merged.iter().position(|m| m == earlier))
        .map_or(0, |anchor| anchor + 1)
}

/// An absent set has no words. A stored set starts with its entry count.
/// Each entry includes its own length, its key and the full indexed payload.
pub(crate) fn set_records(data: &[u32]) -> Option<Vec<&[u32]>> {
    let Some((&count, mut rest)) = data.split_first() else {
        return Some(Vec::new());
    };
    if count == 0 || count as usize > rest.len() / 2 {
        return None;
    }
    let mut records = Vec::new();
    let mut keys = HashSet::new();
    for _ in 0..count {
        let len = *rest.first()? as usize;
        let (record, tail) = rest.split_at_checked(len)?;
        let key = *record.get(1)?;
        if key == crate::index::named::SENTINEL_WORD || !keys.insert(key) {
            return None;
        }
        records.push(record);
        rest = tail;
    }
    rest.is_empty().then_some(records)
}

/// Remove only unchanged base entries the writer dropped. Keep committed
/// order and append new writer entries unless the committed side owns the key.
fn merge_set_field(base: &[u32], latest: &[u32], working: &[u32]) -> Option<Vec<u32>> {
    let base: HashSet<_> = set_records(base)?.into_iter().collect();
    let latest = set_records(latest)?;
    let working = set_records(working)?;
    let retained: HashSet<_> = working.iter().copied().collect();
    let mut keys = HashSet::new();
    let mut merged = vec![0];
    for record in latest {
        if !base.contains(record) || retained.contains(record) {
            keys.insert(record[1]);
            merged.extend_from_slice(record);
        }
    }
    for record in working {
        if !base.contains(record) && keys.insert(record[1]) {
            merged.extend_from_slice(record);
        }
    }
    if keys.is_empty() {
        merged.clear();
    } else {
        merged[0] = keys.len() as u32;
    }
    Some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn implicit(attrs: &[u32]) -> Vec<u32> {
        let mut words = vec![0u32; HEADER_WORDS];
        words.extend_from_slice(attrs);
        words
    }

    #[test]
    fn three_way_composes_disjoint_changes_and_prefers_the_writer_on_a_clash() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let explicit = |hash: u32, value: u32| {
            let mut s = Vec::new();
            s.extend_from_slice(&hash.to_be_bytes());
            s.extend_from_slice(&((0x0C00u32 << 16) | 1).to_be_bytes());
            s.extend_from_slice(&value.to_be_bytes());
            s
        };

        let base = RecordDraft::new(refno, 0x861E0, owner, implicit(&[10, 20, 30]), vec![], explicit(0xAA, 1)).unwrap();
        let mut latest_words = implicit(&[10, 20, 30]);
        latest_words[12] = 120;
        let mut latest_stream = explicit(0xAA, 2);
        latest_stream.extend_from_slice(&explicit(0xBB, 9));
        let latest = RecordDraft::new(refno, 0x861E0, owner, latest_words, vec![], latest_stream).unwrap();
        let mut working_words = implicit(&[10, 20, 30]);
        working_words[13] = 130;
        let working = RecordDraft::new(refno, 0x861E0, owner, working_words, vec![], explicit(0xAA, 7)).unwrap();

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.implicit()[11], 10, "unchanged word keeps base/latest");
        assert_eq!(merged.implicit()[12], 120, "committed-only change kept");
        assert_eq!(merged.implicit()[13], 130, "writer-only change applied");

        let fields = merged.parse_explicit_fields();
        let value = |hash: u32| fields.iter().find(|f| f.0 == hash).map(|f| f.2[0]);
        assert_eq!(value(0xAA), Some(7), "both changed 0xAA: the writer wins");
        assert_eq!(value(0xBB), Some(9), "committed-only attribute is kept");

        assert_eq!(
            three_way_clashes(&base, &latest, &working, MemberMerge::MemberByMember),
            vec![ClashSite::ExplicitAttribute(0xAA)]
        );
    }

    #[test]
    fn the_clash_scan_names_what_both_sides_changed_differently() {
        let refno = RefNo::new(1, 10);
        let (a, b, c, d) = (RefNo::new(1, 2), RefNo::new(1, 3), RefNo::new(1, 4), RefNo::new(1, 5));
        let draft = |owner: RefNo, words: &[u32], members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(words), members, vec![]).unwrap()
        };
        let base = draft(RefNo::new(1, 1), &[10, 20, 30, 40], vec![a, b]);
        let latest = draft(RefNo::new(1, 7), &[11, 22, 33, 40], vec![a, b, c]);
        let working = draft(RefNo::new(1, 8), &[12, 22, 30, 44], vec![a, b, d]);
        assert_eq!(
            three_way_clashes(&base, &latest, &working, MemberMerge::MemberByMember),
            vec![ClashSite::ImplicitWord(11), ClashSite::Owner],
            "word 11 and the owner; the same change, the one-sided changes and the composable list are not clashes"
        );
        assert_eq!(
            three_way_clashes(&base, &latest, &working, MemberMerge::WholeList),
            vec![ClashSite::ImplicitWord(11), ClashSite::Owner, ClashSite::MemberList],
            "a reference list both sides changed is one more clash"
        );
        let same = draft(RefNo::new(1, 7), &[10, 20, 30, 40], vec![a, b, c]);
        assert_eq!(three_way_clashes(&base, &latest, &same, MemberMerge::WholeList), vec![]);
        let explicit = |hash: u32, value: u32| {
            let mut s = Vec::new();
            s.extend_from_slice(&hash.to_be_bytes());
            s.extend_from_slice(&((0x0C00u32 << 16) | 1).to_be_bytes());
            s.extend_from_slice(&value.to_be_bytes());
            s
        };
        let owner = RefNo::new(1, 1);
        let base = RecordDraft::new(refno, 0x861E0, owner, implicit(&[]), vec![], explicit(0xAA, 1)).unwrap();
        let mut latest_stream = explicit(0xAA, 2);
        latest_stream.extend_from_slice(&explicit(0xBB, 9));
        let latest = RecordDraft::new(refno, 0x861E0, owner, implicit(&[]), vec![], latest_stream).unwrap();
        let working = RecordDraft::new(refno, 0x861E0, owner, implicit(&[]), vec![], vec![]).unwrap();
        assert_eq!(
            three_way_clashes(&base, &latest, &working, MemberMerge::MemberByMember),
            vec![ClashSite::ExplicitAttribute(0xAA)]
        );
    }

    #[test]
    fn extract_flush_keeps_the_committed_value_on_a_clash() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let explicit = |hash: u32, value: u32| {
            let mut s = Vec::new();
            s.extend_from_slice(&hash.to_be_bytes());
            s.extend_from_slice(&((0x0C00u32 << 16) | 1).to_be_bytes());
            s.extend_from_slice(&value.to_be_bytes());
            s
        };
        let base = RecordDraft::new(refno, 0x861E0, owner, implicit(&[10, 20, 30]), vec![], explicit(0xAA, 1)).unwrap();
        let mut latest_words = implicit(&[10, 20, 30]);
        latest_words[12] = 120;
        let latest = RecordDraft::new(refno, 0x861E0, owner, latest_words, vec![], explicit(0xAA, 2)).unwrap();
        let mut working_words = implicit(&[10, 20, 30]);
        working_words[12] = 121;
        working_words[13] = 130;
        let working = RecordDraft::new(refno, 0x861E0, owner, working_words, vec![], explicit(0xAA, 7)).unwrap();

        let merged = three_way_with_mode(&base, &latest, &working, MemberMerge::MemberByMember, MergeMode::ExtractFlush).unwrap();
        assert_eq!(merged.implicit()[12], 120, "both changed word 12: extract flush keeps the committed value");
        assert_eq!(merged.implicit()[13], 130, "the disjoint writer change still composes");
        let fields = merged.parse_explicit_fields();
        assert_eq!(
            fields.iter().find(|f| f.0 == 0xAA).map(|f| f.2[0]),
            Some(2),
            "both changed 0xAA: extract flush keeps the committed value"
        );
    }

    #[test]
    fn extract_flush_keeps_the_committed_owner_and_whole_list() {
        let refno = RefNo::new(1, 10);
        let m = |n| RefNo::new(1, n);
        let draft = |owner: RefNo, members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };
        let base = draft(m(1), vec![m(5), m(6)]);
        let latest = draft(m(2), vec![m(5), m(6), m(7)]);
        let working = draft(m(3), vec![m(5), m(8)]);

        let flushed = three_way_with_mode(&base, &latest, &working, MemberMerge::WholeList, MergeMode::ExtractFlush).unwrap();
        assert_eq!(flushed.owner, m(2), "both moved owner: extract flush keeps the committed owner");
        assert_eq!(flushed.members(), &[m(5), m(6), m(7)], "both changed the reference list: committed list kept");

        let plain = three_way_with(&base, &latest, &working, MemberMerge::WholeList).unwrap();
        assert_eq!(plain.owner, m(3), "plain SAVEWORK: the writer's owner wins");
        assert_eq!(plain.members(), &[m(5), m(8)], "plain SAVEWORK: the writer's whole list wins");

        let latest_untouched = draft(m(1), vec![m(5), m(6)]);
        let flushed2 = three_way_with_mode(&base, &latest_untouched, &working, MemberMerge::WholeList, MergeMode::ExtractFlush).unwrap();
        assert_eq!(flushed2.owner, m(3), "no committed owner change: the writer's owner applies");
        assert_eq!(flushed2.members(), &[m(5), m(8)], "no committed list change: the writer's list applies");
    }

    #[test]
    fn three_way_anchors_added_members_and_honours_removals() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let m = |n| RefNo::new(1, n);
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };

        let base = draft(vec![m(1), m(2), m(3)]);
        let latest = draft(vec![m(1), m(90), m(2), m(3)]);
        let mut working = draft(vec![m(1), m(2), m(20), m(3)]);
        working.remove_member(m(3));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(
            merged.members(),
            &[m(1), m(90), m(2), m(20)],
            "committed insert kept, writer insert anchored after b, writer delete honoured"
        );
    }

    #[test]
    fn an_added_member_is_gated_on_where_it_stands_in_base_and_latest() {
        let m = |n| RefNo::new(1, n);
        let (kept, deleted, moved, fresh) = (m(20), m(21), m(22), m(23));
        let owner_p = m(1);
        let owner_q = m(2);
        let standing_of = |member: RefNo| -> Option<MemberStanding> {
            match member {
                x if x == kept => Some(MemberStanding { base_owner: Some(owner_p), latest_owner: Some(owner_p) }),
                x if x == deleted => Some(MemberStanding { base_owner: Some(owner_p), latest_owner: None }),
                x if x == moved => Some(MemberStanding { base_owner: Some(owner_p), latest_owner: Some(owner_q) }),
                _ => None,
            }
        };

        assert!(!standing_of(kept).unwrap().blocks_addition(MergeMode::PlainSaveWork));
        assert!(!standing_of(kept).unwrap().blocks_addition(MergeMode::ExtractFlush));
        assert!(standing_of(deleted).unwrap().blocks_addition(MergeMode::PlainSaveWork), "deleted under me: not added");
        assert!(standing_of(deleted).unwrap().blocks_addition(MergeMode::ExtractFlush), "deleted reads as owner (0,0) ≠ P");
        assert!(!standing_of(moved).unwrap().blocks_addition(MergeMode::PlainSaveWork), "plain SAVEWORK does not look at OWNREF");
        assert!(standing_of(moved).unwrap().blocks_addition(MergeMode::ExtractFlush), "extract flush: owner P ≠ Q, not added");
        let unindexed = MemberStanding { base_owner: None, latest_owner: None };
        assert!(!unindexed.blocks_addition(MergeMode::ExtractFlush));
        let created = MemberStanding { base_owner: None, latest_owner: Some(owner_q) };
        assert!(created.blocks_addition(MergeMode::ExtractFlush));
        assert!(!created.blocks_addition(MergeMode::PlainSaveWork));

        let (a, b) = (m(1), m(2));
        let base = [a, b];
        let latest = [a, b];
        let working = [a, kept, deleted, moved, fresh];
        let plain = merge_members_with(&base, &latest, &working, |member| {
            standing_of(member).is_some_and(|s| s.blocks_addition(MergeMode::PlainSaveWork))
        });
        assert_eq!(plain, vec![a, kept, moved, fresh], "plain: the deleted member stays out, b removed, the rest anchored in order");
        let flushed = merge_members_with(&base, &latest, &working, |member| {
            standing_of(member).is_some_and(|s| s.blocks_addition(MergeMode::ExtractFlush))
        });
        assert_eq!(flushed, vec![a, kept, fresh], "extract flush: the re-parented member stays out too");
        assert_eq!(merge_members(&base, &latest, &working), vec![a, kept, deleted, moved, fresh], "ungated: everything in");

        let c = moved;
        let reordered = merge_members_with(&[a, b, c], &[a, b, c], &[c, a, b], |member| {
            assert_ne!(member, c, "moves are not asked about");
            standing_of(member).is_some_and(|s| s.blocks_addition(MergeMode::ExtractFlush))
        });
        assert_eq!(reordered, vec![c, a, b]);

        let refno = RefNo::new(1, 10);
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner_p, implicit(&[0]), members, vec![]).unwrap()
        };
        let (base_d, latest_d, working_d) = (draft(vec![a, b]), draft(vec![a, b]), draft(vec![a, b, deleted, moved]));
        let plain = three_way_with_standing(&base_d, &latest_d, &working_d, MemberMerge::MemberByMember, MergeMode::PlainSaveWork, standing_of).unwrap();
        assert_eq!(plain.members(), &[a, b, moved]);
        let flushed = three_way_with_standing(&base_d, &latest_d, &working_d, MemberMerge::MemberByMember, MergeMode::ExtractFlush, standing_of).unwrap();
        assert_eq!(flushed.members(), &[a, b]);
        let whole = three_way_with_standing(&base_d, &latest_d, &working_d, MemberMerge::WholeList, MergeMode::ExtractFlush, standing_of).unwrap();
        assert_eq!(whole.members(), &[a, b, deleted, moved]);
        let ungated = three_way_with_mode(&base_d, &latest_d, &working_d, MemberMerge::MemberByMember, MergeMode::ExtractFlush).unwrap();
        assert_eq!(ungated.members(), &[a, b, deleted, moved]);
    }

    #[test]
    fn member_list_diff_classifies_adds_removes_and_moves() {
        let m = |n| RefNo::new(1, n);
        let (p, q, r, s, x) = (m(1), m(2), m(3), m(4), m(9));

        assert_eq!(
            member_list_diff(&[p, q, r, s], &[q, r, s, p]),
            vec![MemberEdit::Moved { member: p, at: 3 }]
        );
        assert_eq!(
            member_list_diff(&[p, q, r, s], &[r, p, q, s]),
            vec![MemberEdit::Moved { member: r, at: 0 }]
        );
        assert_eq!(
            member_list_diff(&[p, q, r], &[r, q, p]),
            vec![MemberEdit::Moved { member: r, at: 0 }, MemberEdit::Moved { member: p, at: 2 }]
        );
        assert_eq!(
            member_list_diff(&[p, q, r], &[p, x, r]),
            vec![MemberEdit::Removed { member: q }, MemberEdit::Added { member: x, at: 1 }]
        );
        assert!(member_list_diff(&[p, q], &[p, q]).is_empty());
    }

    #[test]
    fn three_way_reorders_a_moved_member_after_its_anchor() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let m = |n| RefNo::new(1, n);
        let (a, b, c, d, x) = (m(1), m(2), m(3), m(4), m(90));
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };

        let base = draft(vec![a, b, c, d]);
        let latest = draft(vec![a, x, b, c, d]);
        let mut working = base.clone();
        assert!(working.move_member_after(d, Some(a)));
        assert_eq!(working.members(), &[a, d, b, c]);

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.members(), &[a, d, x, b, c], "d follows its anchor a; X keeps its committed place");
    }

    #[test]
    fn three_way_lets_the_writer_place_a_member_both_sides_moved() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let m = |n| RefNo::new(1, n);
        let (a, b, c, d) = (m(1), m(2), m(3), m(4));
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };

        let base = draft(vec![a, b, c, d]);
        let latest = draft(vec![d, a, b, c]);
        let working = draft(vec![a, b, d, c]);

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.members(), &[a, b, d, c], "the writer's placement of d wins");
    }

    #[test]
    fn three_way_move_falls_back_to_the_previous_shared_sibling() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let m = |n| RefNo::new(1, n);
        let (a, b, c, d) = (m(1), m(2), m(3), m(4));
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };

        let base = draft(vec![a, b, c, d]);
        let latest = draft(vec![a, b, d]);
        let working = draft(vec![b, c, a, d]);
        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.members(), &[b, a, d], "anchor c is gone, a falls back behind b");

        let base = draft(vec![a, b, c]);
        let latest = draft(vec![a, b]);
        let working = draft(vec![c, a, b]);
        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.members(), &[a, b], "a move does not resurrect a member the other side removed");
    }

    #[test]
    fn three_way_whole_list_takes_the_writers_list_when_it_changed() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let m = |n| RefNo::new(1, n);
        let (a, b, c, d) = (m(1), m(2), m(3), m(4));
        let draft = |members: Vec<RefNo>| {
            RecordDraft::new(refno, 0x861E0, owner, implicit(&[0]), members, vec![]).unwrap()
        };

        let base = draft(vec![a, b]);
        let latest = draft(vec![a, b, c]);
        let working = draft(vec![a, b, d]);
        let whole = three_way_with(&base, &latest, &working, MemberMerge::WholeList).unwrap();
        assert_eq!(whole.members(), &[a, b, d], "the writer's list replaces the committed one; c is lost");
        let by_member = three_way_with(&base, &latest, &working, MemberMerge::MemberByMember).unwrap();
        assert_eq!(
            by_member.members(),
            &[a, b, d, c],
            "member by member, both additions land — the writer's right after its anchor b"
        );

        let untouched = three_way_with(&base, &latest, &base, MemberMerge::WholeList).unwrap();
        assert_eq!(untouched.members(), &[a, b, c], "an unchanged list keeps the committed side's additions");
    }

    #[test]
    fn three_way_carries_a_pending_hunk_with_its_field() {
        let refno = RefNo::new(1, 10);
        let owner = RefNo::new(1, 1);
        let base = RecordDraft::new(refno, 0x861E0, owner, implicit(&[10]), vec![], vec![]).unwrap();
        let latest = base.clone();
        let mut working = base.clone();
        working.set_int_array_hunk(0xA1, &[4, 5, 6]).unwrap();

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.pending_hunks(), working.pending_hunks());
        assert_eq!(merged.hunk_ref(0xA1).unwrap().words, 3);
        assert!(!merged.content_eq(&latest), "a new hunk value is a change");
        assert!(merged.content_eq(&working));

        let mut latest_changed = base.clone();
        latest_changed.set_explicit_words(0xA1, 0x1C00, vec![1, 9]);
        let merged = three_way_with_mode(&base, &latest_changed, &working, MemberMerge::MemberByMember, MergeMode::ExtractFlush).unwrap();
        assert!(merged.pending_hunks().is_empty());
        assert_eq!(merged.explicit_words(0xA1), Some((0x1C00, vec![1, 9])));
    }

    fn r(key: u32, payload: u32) -> [u32; 4] {
        [4, key, payload, 0]
    }

    fn set_draft(records: Option<&[u32]>) -> RecordDraft {
        let mut draft =
            RecordDraft::new(RefNo::new(1, 10), 0x861E0, RefNo::new(1, 1), implicit(&[10]), vec![], vec![]).unwrap();
        if let Some(data) = records {
            let mut stored = vec![(data.len() / 4) as u32];
            stored.extend_from_slice(data);
            draft.set_explicit_words(0xDA, SET_TYPE_CODE, stored);
        }
        draft
    }

    fn set_data(draft: &RecordDraft) -> Option<Vec<u32>> {
        draft.explicit_words(0xDA).map(|(_, data)| {
            assert_eq!(data[0] as usize * 4 + 1, data.len());
            data[1..].to_vec()
        })
    }

    #[test]
    fn set_field_disjoint_adds_compose() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let working = set_draft(Some(&[r(1, 10), r(3, 30)].concat()));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(
            set_data(&merged),
            Some([r(1, 10), r(2, 20), r(3, 30)].concat()),
            "committed order, then the writer's own additions"
        );
    }

    #[test]
    fn set_field_deletes_on_both_sides_intersect() {
        let base = set_draft(Some(&[r(1, 10), r(2, 20), r(3, 30)].concat()));
        let latest = set_draft(Some(&[r(2, 20), r(3, 30)].concat()));
        let working = set_draft(Some(&[r(1, 10), r(3, 30)].concat()));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some(r(3, 30).to_vec()), "only the record both sides kept stays");
    }

    #[test]
    fn set_field_writer_delete_beats_committed_keep() {
        let base = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20), r(3, 30)].concat()));
        let working = set_draft(Some(&r(2, 20)));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some([r(2, 20), r(3, 30)].concat()));
    }

    #[test]
    fn set_field_same_key_add_committed_wins() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(9, 100)].concat()));
        let working = set_draft(Some(&[r(1, 10), r(9, 200)].concat()));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some([r(1, 10), r(9, 100)].concat()));
    }

    #[test]
    fn set_field_payload_edit_is_remove_and_add() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let working = set_draft(Some(&r(1, 99)));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(
            set_data(&merged),
            Some([r(2, 20), r(1, 99)].concat()),
            "the stale base copy drops, the edited record lands on its key"
        );
    }

    #[test]
    fn set_field_last_payload_word_participates_in_the_match() {
        let base = set_draft(Some(&[4, 7, 55, 0xAAAA]));
        let latest = set_draft(Some(&[[4, 7, 55, 0xAAAA], r(2, 20)].concat()));
        let working = set_draft(Some(&[4, 7, 55, 0xBBBB]));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(
            set_data(&merged),
            Some([r(2, 20), [4, 7, 55, 0xBBBB]].concat()),
            "the final word belongs to the indexed value"
        );
    }

    #[test]
    fn set_field_committed_field_delete_drops_base_records() {
        let base = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let latest = set_draft(None);
        let working = set_draft(Some(&[r(1, 10), r(3, 30)].concat()));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some(r(3, 30).to_vec()));
    }

    #[test]
    fn set_field_writer_field_delete_keeps_committed_adds() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let working = set_draft(None);

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some(r(2, 20).to_vec()));
    }

    #[test]
    fn set_field_empty_merge_drops_the_field() {
        let base = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let latest = set_draft(Some(&r(1, 10)));
        let working = set_draft(Some(&r(2, 20)));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), None, "an empty set stores no field");
    }

    #[test]
    fn set_field_unparseable_data_falls_back_to_the_writer() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let mut working = set_draft(Some(&r(1, 10)));
        working.set_explicit_words(0xDA, SET_TYPE_CODE, vec![0]);

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(merged.explicit_words(0xDA), Some((SET_TYPE_CODE, vec![0])));
    }

    #[test]
    fn set_field_single_sided_change_takes_the_writer() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = base.clone();
        let working = set_draft(Some(&[r(1, 10), r(9, 90)].concat()));

        let merged = three_way(&base, &latest, &working).unwrap();
        assert_eq!(set_data(&merged), Some([r(1, 10), r(9, 90)].concat()));
    }

    #[test]
    fn set_field_extract_flush_keeps_the_committed_side() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let working = set_draft(Some(&[r(1, 10), r(3, 30)].concat()));

        let merged = three_way_with_mode(&base, &latest, &working, MemberMerge::MemberByMember, MergeMode::ExtractFlush).unwrap();
        assert_eq!(set_data(&merged), Some([r(1, 10), r(2, 20)].concat()));
    }

    #[test]
    fn set_merge_cannot_wrap_the_inline_field_length() {
        let base = set_draft(None);
        let populated = |key: u32| {
            let mut draft = base.clone();
            let mut data = vec![1, 32768, key];
            data.resize(32769, 7);
            draft.set_explicit_words(0xDA, SET_TYPE_CODE, data);
            draft
        };
        let result = three_way(&base, &populated(1), &populated(2));
        assert!(matches!(result, Err(RecordEncodeError::ExplicitTooLong {
            hash: 0xDA, words: 65537, max: 65535,
        })));
    }

    #[test]
    fn set_field_mergeable_does_not_clash() {
        let base = set_draft(Some(&r(1, 10)));
        let latest = set_draft(Some(&[r(1, 10), r(2, 20)].concat()));
        let working = set_draft(Some(&[r(1, 10), r(3, 30)].concat()));

        let clashes = three_way_clashes(&base, &latest, &working, MemberMerge::MemberByMember);
        assert!(!clashes.iter().any(|c| matches!(c, ClashSite::ExplicitAttribute(0xDA))));

        let mut bad = set_draft(Some(&r(1, 10)));
        bad.set_explicit_words(0xDA, SET_TYPE_CODE, vec![5, 1]);
        let clashes = three_way_clashes(&base, &latest, &bad, MemberMerge::MemberByMember);
        assert!(clashes.iter().any(|c| matches!(c, ClashSite::ExplicitAttribute(0xDA))));
    }
}
