//! Codec_Check's branch items (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirement 4.9, and Properties 11–12's counting half).
//!
//! Five items, counted apart so a miss on one is no miss on another:
//!
//! - `entries_k`: a branch element's entry count and k — the k set the codec
//!   gives against the k set on disk.
//! - `tube`: each member's Tube_Entry (k = 1), eleven words against eleven.
//! - `head`: the Branch_Owner's Head_Entry (k = 1), the same way.
//! - `member_built_in`: each member whose k = 0 box e3d-io works out itself
//!   (requirement 4.7), eleven words against eleven.
//! - `member_given`: each member whose k = 0 box has to come from the caller
//!   (requirement 4.8), encoded from the six value words already on disk —
//!   decoded by `spamap.word_sign` and divided by ten to millimetres. The box
//!   is then E3D's own, so what this item holds is the rest of the entry: its
//!   Key0 and its Spatial_Flags.
//!
//! Beside them, `catalogue_unreachable`: the elements whose catalogue
//! reference does not resolve, and the attribute that broke. Those elements
//! are counted in no item at all (requirement 4.9's last sentence).
//!
//! A tree is walked twice. The first walk gives the caller's boxes for nobody,
//! which is the only way a member that needs one is recognised
//! ([`BranchMissing::MemberBoxNeeded`]); the second gives exactly those
//! members the boxes their k = 0 entries already hold, which is what
//! `member_given` counts. Both walks read the same state, so the second
//! differs from the first only for the members it was given boxes for.

use std::collections::{BTreeMap, BTreeSet};

use super::codec::{BranchCodec, BranchCodecError, BranchElementOutcome, BranchMissing, KDisposition};
use super::{BranchGeometryError, EntryKind};
use crate::index::SpamapEntry;
use crate::refno::RefNo;
use crate::spatial::check::{Item, Unmade};
use crate::spatial::codec::SpamapCodec;
use crate::spatial::rules::records_its_members;
use crate::spatial::{SpatialState, WorldAabb};

/// How many catalogue-unreachable elements a report lists in full.
pub const LISTED_UNREACHABLE: usize = 100;

/// The reason every branch item carries when no catalogue is mounted
/// (requirement 4.9, `design.md`'s `--catalogue` paragraph).
pub const NO_CATALOGUE: &str = "no catalogue is mounted";

/// The branch items of one database (requirement 4.9).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BranchChecked {
    pub entries_k: Item,
    pub tube: Item,
    pub head: Item,
    pub member_built_in: Item,
    pub member_given: Item,
    /// Elements whose catalogue reference does not resolve; counted in no
    /// item.
    pub catalogue_unreachable: u64,
    /// The first [`LISTED_UNREACHABLE`] of them, by refno ascending, each with
    /// the reference attribute that broke.
    pub unreachable_listed: Vec<(RefNo, Vec<&'static str>)>,
}

impl BranchChecked {
    fn unreachable(&mut self, refno: RefNo, attr: &'static str) {
        self.catalogue_unreachable += 1;
        self.unreachable_listed.push((refno, vec![attr]));
    }
}

/// The branch items over `elements`, the elements of the session `table`
/// belongs to.
///
/// `branch` is `None` when no catalogue is mounted: every branch element is
/// then `waiting`, with [`NO_CATALOGUE`] as its reason, and the elements
/// themselves still come from the member lists — structure needs no catalogue.
pub fn check_branches(
    elements: &[RefNo],
    table: &[SpamapEntry],
    state: &dyn SpatialState,
    codec: &SpamapCodec<'_>,
    branch: Option<&BranchCodec<'_>>,
    authored: &dyn Fn(RefNo) -> bool,
    excluded: &dyn Fn(RefNo) -> bool,
) -> BranchChecked {
    let mut stored: BTreeMap<RefNo, Vec<SpamapEntry>> = BTreeMap::new();
    for entry in table {
        stored.entry(entry.refno()).or_default().push(*entry);
    }
    let mut owners: Vec<RefNo> = elements
        .iter()
        .copied()
        .filter(|refno| authored(*refno) && !excluded(*refno))
        .filter(|refno| state.noun(*refno).is_some_and(records_its_members))
        .collect();
    owners.sort_unstable();
    owners.dedup();

    let mut checked = BranchChecked::default();
    for owner in owners {
        match branch {
            Some(branch) => check_tree(&mut checked, &owner, state, codec, branch, &stored),
            None => count_uncatalogued(&mut checked, &owner, state, &stored),
        }
    }
    checked.unreachable_listed.sort_by_key(|(refno, _)| (refno.word0, refno.word1));
    checked.unreachable_listed.truncate(LISTED_UNREACHABLE);
    checked
}

/// One tree, walked twice: without caller boxes, then with the ones the
/// members that need them get from disk.
fn check_tree(
    checked: &mut BranchChecked,
    owner: &RefNo,
    state: &dyn SpatialState,
    codec: &SpamapCodec<'_>,
    branch: &BranchCodec<'_>,
    stored: &BTreeMap<RefNo, Vec<SpamapEntry>>,
) {
    let bare = match branch.encode_tree(state, *owner, &|_| None) {
        Ok(encoded) => encoded,
        Err(error) => {
            record_tree_error(checked, *owner, &error);
            return;
        }
    };
    let needs_given: BTreeSet<RefNo> = bare
        .elements
        .iter()
        .filter(|(_, outcome)| matches!(outcome, BranchElementOutcome::MissingInput(BranchMissing::MemberBoxNeeded)))
        .map(|(refno, _)| *refno)
        .collect();
    let answered = if needs_given.is_empty() {
        bare
    } else {
        let given = |refno: RefNo| -> Option<WorldAabb> {
            if !needs_given.contains(&refno) {
                return None;
            }
            stored.get(&refno)?.iter().find(|entry| entry.k() == 0).and_then(|entry| box_of(codec, entry))
        };
        match branch.encode_tree(state, *owner, &given) {
            Ok(encoded) => encoded,
            // The second walk cannot be worse than the first: it only adds
            // inputs. If it refuses, the first walk's answer is the honest one.
            Err(_) => bare,
        }
    };

    for element in &answered.order {
        let noun = noun_name(state, *element);
        let disk: Vec<SpamapEntry> = stored.get(element).cloned().unwrap_or_default();
        let is_owner = answered.order.last() == Some(element);
        let Some(outcome) = answered.elements.get(element) else { continue };
        count_element(checked, *element, &noun, is_owner, outcome, &disk);
    }
}

/// One element of a tree, counted in the item its outcome belongs to.
///
/// Public so Property 12 can drive the five items from a made-up outcome and a
/// made-up table: what is being counted is the codec's answer against the
/// disk, not how either was reached.
pub fn count_element(
    checked: &mut BranchChecked,
    element: RefNo,
    noun: &str,
    is_owner: bool,
    outcome: &BranchElementOutcome,
    disk: &[SpamapEntry],
) {
    let disk = disk.to_vec();
    match outcome {
        BranchElementOutcome::Entries { by_k, member_box, .. } => {
            let made: Vec<u32> = by_k
                .iter()
                .filter_map(|(&k, disposition)| {
                    matches!(disposition, KDisposition::Write(_)).then_some(k)
                })
                .collect();
            let mut on_disk: Vec<u32> = disk.iter().map(SpamapEntry::k).collect();
            on_disk.sort_unstable();
            checked.entries_k.count(Some(noun), Ok((made == on_disk, made)), || disk.clone());
            if is_owner {
                count_one(&mut checked.head, noun, by_k, 1, &disk);
            } else {
                count_one(&mut checked.tube, noun, by_k, 1, &disk);
                if matches!(member_box, Some(super::codec::MemberBoxSource::Given)) {
                    count_one(&mut checked.member_given, noun, by_k, 0, &disk);
                } else {
                    count_one(&mut checked.member_built_in, noun, by_k, 0, &disk);
                }
            }
        }
        BranchElementOutcome::NeedsUnconfirmed(ids) => {
            let pending = Err(Unmade::Pending(ids.clone()));
            checked.entries_k.count(Some(noun), pending.clone(), || disk.clone());
            let item = if is_owner { &mut checked.head } else { &mut checked.tube };
            item.count(Some(noun), pending.clone(), || disk.clone());
            // A member's k = 0 case waits too. Which of the two member items
            // it belongs to is what the member-box rule decides, so until that
            // rule answers it is counted on the side e3d-io would work out
            // itself, never as a caller box nobody supplied.
            if !is_owner {
                checked.member_built_in.count(Some(noun), pending, || disk.clone());
            }
        }
        // Requirement 4.9's last sentence: an element whose catalogue is
        // unreachable is in no item, only in the unreachable list.
        BranchElementOutcome::MissingInput(BranchMissing::Catalogue(unreachable)) => {
            checked.unreachable(element, unreachable.attr);
        }
        BranchElementOutcome::MissingInput(missing) => {
            let why = Err(Unmade::Missing(describe(missing)));
            checked.entries_k.count(Some(noun), why.clone(), || disk.clone());
            let item = if is_owner { &mut checked.head } else { &mut checked.tube };
            item.count(Some(noun), why.clone(), || disk.clone());
            if !is_owner {
                checked.member_built_in.count(Some(noun), why, || disk.clone());
            }
        }
    }
}

/// A tree that could not be walked at all: an unreachable catalogue is the
/// owner's, and anything else is counted as a miss with the walk's reason.
fn record_tree_error(checked: &mut BranchChecked, owner: RefNo, error: &BranchCodecError) {
    match error {
        BranchCodecError::Geometry(BranchGeometryError::Catalogue(unreachable)) => {
            checked.unreachable(owner, unreachable.attr);
        }
        other => {
            let why = other.to_string();
            checked.entries_k.count(None, Err(Unmade::Other(why.clone())), Vec::new);
            checked.head.count(None, Err(Unmade::Other(why)), Vec::new);
        }
    }
}

/// A tree walked with no catalogue: every element waits, by structure alone.
///
/// Which of the two member items a k = 0 case belongs to is exactly what a
/// catalogue decides (D1), so without one the case is counted in
/// `member_built_in` — the side e3d-io would work out itself — and
/// `member_given` stays empty: no caller box was supplied, and none can be
/// said to be needed.
fn count_uncatalogued(
    checked: &mut BranchChecked,
    owner: &RefNo,
    state: &dyn SpatialState,
    stored: &BTreeMap<RefNo, Vec<SpamapEntry>>,
) {
    let mut order: Vec<(RefNo, EntryKind)> =
        state.members(*owner).unwrap_or_default().into_iter().rev().map(|member| (member, EntryKind::Tube)).collect();
    order.push((*owner, EntryKind::Head));
    for (element, kind) in order {
        let noun = noun_name(state, element);
        let disk: Vec<SpamapEntry> = stored.get(&element).cloned().unwrap_or_default();
        let waiting = || Err(Unmade::Missing(NO_CATALOGUE.to_owned()));
        checked.entries_k.count(Some(&noun), waiting(), || disk.clone());
        let item = match kind {
            EntryKind::Head => &mut checked.head,
            _ => &mut checked.tube,
        };
        item.count(Some(&noun), waiting(), || disk.clone());
        if kind != EntryKind::Head {
            checked.member_built_in.count(Some(&noun), waiting(), || disk.clone());
        }
    }
}

/// One k of one element, eleven words against eleven.
fn count_one(item: &mut Item, noun: &str, by_k: &BTreeMap<u32, KDisposition>, k: u32, disk: &[SpamapEntry]) {
    let made = match by_k.get(&k) {
        Some(KDisposition::Write(entry)) => Some(*entry),
        _ => None,
    };
    let on_disk = disk.iter().find(|entry| entry.k() == k).copied();
    let words: Vec<u32> =
        made.map(|entry| entry.key.iter().chain(entry.value.iter()).copied().collect()).unwrap_or_default();
    item.count(Some(noun), Ok((made == on_disk, words)), || disk.to_vec());
}

/// The six value words of a stored entry as a box in millimetres: decoded by
/// `spamap.word_sign`, then divided by ten (requirement 4.8).
fn box_of(codec: &SpamapCodec<'_>, entry: &SpamapEntry) -> Option<WorldAabb> {
    let words = codec.decode_words(&entry.aabb_words()).ok()?;
    WorldAabb::from_mm(words.map(|word| word as f64 / 10.0)).ok()
}

fn noun_name(state: &dyn SpatialState, refno: RefNo) -> String {
    match state.noun(refno) {
        Some(noun) => e3d_attlib::db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
        None => "(no element)".to_owned(),
    }
}

fn describe(missing: &BranchMissing) -> String {
    match missing {
        BranchMissing::NoCatalogue => NO_CATALOGUE.to_owned(),
        BranchMissing::Catalogue(unreachable) => unreachable.to_string(),
        BranchMissing::MemberBoxNeeded => "the member box must come from the caller".to_owned(),
        BranchMissing::Unreadable(why) => why.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_starts_empty() {
        let checked = BranchChecked::default();
        for item in [&checked.entries_k, &checked.tube, &checked.head, &checked.member_built_in, &checked.member_given]
        {
            assert_eq!((item.agree, item.total, item.waiting), (0, 0, 0));
        }
        assert_eq!(checked.catalogue_unreachable, 0);
        assert!(checked.unreachable_listed.is_empty());
    }

    #[test]
    fn an_unreachable_element_is_counted_apart_from_every_item() {
        let mut checked = BranchChecked::default();
        checked.unreachable(RefNo::new(24_384, 7), "SPRE");
        assert_eq!(checked.catalogue_unreachable, 1);
        assert_eq!(checked.unreachable_listed, vec![(RefNo::new(24_384, 7), vec!["SPRE"])]);
        // Requirement 4.9's last sentence: it is in no item's total.
        for item in [&checked.entries_k, &checked.tube, &checked.head, &checked.member_built_in, &checked.member_given]
        {
            assert_eq!(item.total, 0);
        }
    }
}
