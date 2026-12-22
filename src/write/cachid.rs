//! The `CACHID` counter E3D 3.1 keeps on carrier elements
//! (`docs/evidence/2026-12-04-cachid.md`, the rule as revised after the live
//! scenarios j to p).
//!
//! A carrier is an element of one of [`CARRIER_NOUNS`], the nouns 3.1 was seen
//! to keep the value on. `STRU` lists `CACHID` in its template, but 3.1 leaves
//! it alone (scenario p), so it is not one. In one session a carrier is raised
//! at most once by this writer. A missing value becomes 1. Native empty BRAN
//! values can differ (issue #35); do not infer a reset from a TPOS edit.
//! A carrier is raised when, below it with no nearer
//! carrier in between, an element that is not itself a carrier
//!
//! - is inserted or deleted;
//! - moves in or out, which raises both the carrier it left and the one it
//!   joined (scenario l);
//! - has its implicit region past the header, `DESP`, `CREF` or `UNIPAR`
//!   changed;
//!
//! and when the carrier's own `DESP` or `UNIPAR` changes (measured on `SCTN`),
//! or, given E3D's dictionary, any attribute of its own with `DCHC` 4 (`NUMB`
//! on an EQUI, measured live; `NAME`, `DESC`, `PURP` and `BUIL` have `DCHC` 0
//! and leave it). `POS` and `ORI` have `DCHC` 3 and are not taken as a
//! trigger; that is inferred, not measured.
//! A carrier that changes its place in a member list, moved to another owner
//! or reordered within its own, is raised itself (parity cases
//! `structure/move-primary` and `structure/reorder`); a reordered element that
//! is not a carrier raises its nearest carrier, as a reordered FTUB raised its
//! BRAN and a reordered BOX its EQUI (parity cases `branch/mid-reorder` and
//! `structure/reorder-box`, AF-14).

//! Inserting a carrier is no trigger for the carrier above it (scenarios o and
//! o2); deleting or moving one is taken to be the same, which is inferred. A
//! new carrier with something inserted under it in the same session is so born
//! with 1 (scenario m). `NAME`, `DESC` and every other explicit attribute are
//! no trigger, nor is a rewrite that changes only a member list, and the raise
//! itself is none, so nested carriers do not cascade.
//!
//! An element that changes its place in a member list also raises every
//! carrier in the subtree beneath it, and a `STRU` that does so is raised
//! itself although it is no carrier otherwise (parity cases
//! `structure/move-stru` and `structure/reorder-stru`: the STRU, its SCTNs
//! and its PNODs got `CACHID` 1, its FRMW nothing). A new `SCTN` is born with
//! 1 (parity case `create/sctn`), where a new EQUI or SUBE is not.
//! For an empty BRAN, the first computed head tube initializes the cache,
//! including when the tube appears in a later session (X5). Only the branch
//! geometry pass can distinguish it from a copied fallback.
//!
//! Not modelled: the carrier's own implicit change (scenario n raised the EQUI
//! it moved, but E3D also rewrote the BOX below it, so the cause is not known),
//! `BRAN` `LCHKDA` (inconsistent in the corpus), the raises the corpus cannot
//! explain (§3.5), and the carriers the corpus shows contradicting each other
//! when only a child carrier's `CACHID` moved (§3.4).

use std::collections::{BTreeMap, HashMap, HashSet};

use e3d_attlib::db1_hash;

use crate::record::template::NounTemplate;
use crate::refno::RefNo;

use super::record::{RecordDraft, HEADER_WORDS};

/// The attribute hash of `CACHID`.
pub(crate) const CACHID: u32 = 0x03BF_50D7;

/// The field type word every `CACHID` E3D 3.1 writes carries.
const CACHID_TYPE_CODE: u16 = 0x0C00;

/// The nouns whose elements carry the counter.
pub(crate) const CARRIER_NOUNS: [&str; 19] = [
    "BRAN", "EQUI", "FLOOR", "GENPRI", "GENSEC", "GWALL", "HANDRA", "HANG", "PANE", "PNOD", "SCTN", "STRFLT",
    "SUBE", "SUBS", "TMPL", "TREAD", "TRNCUR", "TRNPRI", "WALL",
];

/// The nouns raised when an element of theirs moves or is reordered, though
/// they are no carrier for a change below them.
const RAISED_BY_ITS_OWN_PLACE: [&str; 1] = ["STRU"];

/// The carriers a new element of theirs is born raised on.
const BORN_RAISED: [&str; 1] = ["SCTN"];

pub(crate) fn is_carrier(noun: u32) -> bool {
    static HASHES: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    HASHES.get_or_init(|| CARRIER_NOUNS.iter().map(|name| db1_hash(name)).collect()).contains(&noun)
}

/// How a session wrote an element, as far as `CACHID` is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Inserted,
    Deleted,
    /// An existing element rewritten.
    Updated {
        /// The owner it had before, when it moved.
        moved_from: Option<RefNo>,
        /// Its implicit region past the header, `DESP`, `CREF` or `UNIPAR`
        /// changed.
        geometry: bool,
        /// Its `DESP` or `UNIPAR` changed, or another attribute of its own the
        /// dictionary gives `DCHC` 4. Raises the element itself when it is a
        /// carrier.
        design: bool,
    },
    /// Moved within its owner's member list (`REORDER`); the record itself
    /// may be untouched.
    Reordered,
}

/// One element a session wrote.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Touched {
    pub refno: RefNo,
    pub noun_hash: u32,
    /// The owner as written; for a deleted element, the one it had.
    pub owner: RefNo,
    pub change: Change,
}

/// What rewriting `stored` as `now` changed. `template` places `DESP` and
/// `UNIPAR` in the implicit region when it gives them a slot there.
pub(crate) fn updated(
    template: Option<&NounTemplate>,
    changes_geometry: impl Fn(u32) -> bool,
    stored: &RecordDraft,
    now: &RecordDraft,
) -> Change {
    let differs_hash = |hash: u32| attr_words(template, stored, hash) != attr_words(template, now, hash);
    let differs = |name: &str| differs_hash(db1_hash(name));
    let design = differs("DESP")
        || differs("UNIPAR")
        || template.is_some_and(|template| {
            template.attrs.iter().any(|attr| attr.hash != CACHID && changes_geometry(attr.hash) && differs_hash(attr.hash))
        });
    Change::Updated {
        moved_from: (stored.owner != now.owner).then_some(stored.owner),
        geometry: stored.implicit().get(HEADER_WORDS..) != now.implicit().get(HEADER_WORDS..)
            || design
            || differs("CREF"),
        design,
    }
}

fn attr_words(template: Option<&NounTemplate>, draft: &RecordDraft, hash: u32) -> Option<Vec<u32>> {
    let slot = template
        .and_then(|template| template.attrs.iter().find(|attr| attr.hash == hash))
        .map(|attr| (attr.wide.location.word_offset() as usize, attr.wide.storage_words as usize))
        .filter(|(offset, _)| *offset != 0);
    match slot {
        Some((offset, width)) => draft.implicit_words_at(offset, width),
        None => draft.explicit_words(hash).map(|(_, data)| data),
    }
}

/// The carriers `touched` raises, each once, in refno order. `ancestor(refno)`
/// gives the noun and owner of an element `touched` does not hold; `None` ends
/// the climb.
pub(crate) fn carriers_to_raise(
    touched: &[Touched],
    mut ancestor: impl FnMut(RefNo) -> Option<(u32, RefNo)>,
) -> Vec<RefNo> {
    let known: BTreeMap<(u32, u32), (u32, RefNo)> =
        touched.iter().map(|t| (key(t.refno), (t.noun_hash, t.owner))).collect();
    let mut raised = BTreeMap::new();
    // Siblings share their climb: a batch of n inserts under one owner reads
    // the owner chain once, not n times.
    let mut memo: HashMap<(u32, u32), Option<RefNo>> = HashMap::new();
    for t in touched {
        let carrier = is_carrier(t.noun_hash);
        if t.change == Change::Inserted && BORN_RAISED.iter().any(|name| db1_hash(name) == t.noun_hash) {
            raised.insert(key(t.refno), t.refno);
        }
        let starts = match t.change {
            Change::Inserted | Change::Deleted if !carrier => [Some(t.owner), None],
            Change::Updated { moved_from, geometry, .. } if !carrier => {
                [(moved_from.is_some() || geometry).then_some(t.owner), moved_from]
            }
            // A reordered member raises the carrier whose member list it moved in
            // (parity cases branch/mid-reorder and structure/reorder-box, AF-14).
            Change::Reordered if !carrier => [Some(t.owner), None],

            Change::Updated { design: true, .. } | Change::Updated { moved_from: Some(_), .. } | Change::Reordered => {
                raised.insert(key(t.refno), t.refno);
                [None, None]
            }
            _ => [None, None],
        };
        for start in starts.into_iter().flatten() {
            if let Some(found) = nearest_carrier(start, &known, &mut ancestor, &mut memo) {
                raised.insert(key(found), found);
            }
        }
    }
    raised.into_values().collect()
}

/// The elements a move, a reorder or a design change in `touched` raises
/// beyond the ones [`carriers_to_raise`] names: each relocated `STRU`, and
/// every carrier at or beneath an element that was relocated or had an
/// attribute of its own with `DCHC` 4 changed (`ISPE` on a ZONE raised all
/// 500 SCTN and 248 PNOD beneath it, parity case
/// `references/ispe-populated-zone`; that a carrier's own such change raises
/// the carriers beneath it too is inferred). `members(refno)` gives an
/// element's noun and the members to descend into (none for a reference
/// list); `None` skips it.
pub(crate) fn relocated_subtree_carriers(
    touched: &[Touched],
    mut members: impl FnMut(RefNo) -> Option<(u32, Vec<RefNo>)>,
) -> Vec<RefNo> {
    let mut raised = BTreeMap::new();
    let mut visited = HashSet::new();
    for t in touched {
        let relocated = matches!(t.change, Change::Updated { moved_from: Some(_), .. } | Change::Reordered);
        let redesigned = matches!(t.change, Change::Updated { design: true, .. });
        if !relocated && !redesigned {
            continue;
        }
        if relocated && RAISED_BY_ITS_OWN_PLACE.iter().any(|name| db1_hash(name) == t.noun_hash) {
            raised.insert(key(t.refno), t.refno);
        }
        let mut stack = vec![t.refno];
        while let Some(at) = stack.pop() {
            if !visited.insert(at) {
                continue;
            }
            let Some((noun, below)) = members(at) else { continue };
            if is_carrier(noun) {
                raised.insert(key(at), at);
            }
            stack.extend(below.into_iter().rev());
        }
    }
    raised.into_values().collect()
}

/// `start` or the first of its owners that is a carrier.
fn nearest_carrier(
    start: RefNo,
    known: &BTreeMap<(u32, u32), (u32, RefNo)>,
    ancestor: &mut impl FnMut(RefNo) -> Option<(u32, RefNo)>,
    memo: &mut HashMap<(u32, u32), Option<RefNo>>,
) -> Option<RefNo> {
    let mut climbed = Vec::new();
    let mut at = start;
    let mut found = None;
    while at.is_valid() {
        // A second visit before this walk resolves the entry is an owner cycle.
        match memo.entry(key(at)) {
            std::collections::hash_map::Entry::Occupied(entry) => {
                found = *entry.get();
                break;
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(None);
            }
        }
        climbed.push(key(at));
        let (noun, owner) = match known.get(&key(at)) {
            Some(found) => *found,
            None => match ancestor(at) {
                Some(found) => found,
                None => break,
            },
        };
        if is_carrier(noun) {
            found = Some(at);
            break;
        }
        at = owner;
    }
    // Every element on the way up has the same nearest carrier.
    for step in climbed {
        memo.insert(step, found);
    }
    found
}

/// The transaction deduplicates carrier changes on the rebased graph. The
/// other two observations may coincide and must never increment a prior value.
#[derive(Clone, Copy)]
pub(crate) enum Trigger {
    CarrierChange,
    CancelledMember,
    FirstHeadTube,
}

pub(crate) fn apply(draft: &mut RecordDraft, trigger: Trigger) {
    let current = draft.explicit_words(CACHID);
    if matches!(trigger, Trigger::CancelledMember | Trigger::FirstHeadTube)
        && (draft.noun_hash != db1_hash("BRAN") || !draft.members().is_empty() || current.is_some())
    {
        return;
    }
    let (type_code, next) = match current {
        Some((type_code, words)) => (type_code, words.first().map_or(1, |n| n.wrapping_add(1))),
        None => (CACHID_TYPE_CODE, 1),
    };
    draft.set_explicit_words(CACHID, type_code, vec![next]);
}

fn key(refno: RefNo) -> (u32, u32) {
    (refno.word0, refno.word1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(word1: u32) -> RefNo {
        RefNo::new(1, word1)
    }

    /// ZONE 1 holds EQUI 2, EQUI 8 and STRU 9. EQUI 2 holds SUBE 3 (holding
    /// BOX 4), FRMW 5 (holding BOX 6) and BOX 7.
    fn hierarchy(refno: RefNo) -> Option<(u32, RefNo)> {
        let (noun, owner) = match refno.word1 {
            1 => ("ZONE", RefNo::new(0, 0)),
            2 | 8 => ("EQUI", r(1)),
            3 => ("SUBE", r(2)),
            4 => ("BOX", r(3)),
            5 => ("FRMW", r(2)),
            6 => ("BOX", r(5)),
            7 => ("BOX", r(2)),
            9 => ("STRU", r(1)),
            _ => return None,
        };
        Some((db1_hash(noun), owner))
    }

    fn touch(refno: RefNo, change: Change) -> Touched {
        let (noun_hash, owner) = hierarchy(refno).expect("in the hierarchy");
        Touched { refno, noun_hash, owner, change }
    }

    fn new(refno: RefNo, noun: &str, owner: RefNo) -> Touched {
        Touched { refno, noun_hash: db1_hash(noun), owner, change: Change::Inserted }
    }

    const EDITED: Change = Change::Updated { moved_from: None, geometry: true, design: false };
    const RENAMED: Change = Change::Updated { moved_from: None, geometry: false, design: false };

    fn raised(touched: &[Touched]) -> Vec<RefNo> {
        carriers_to_raise(touched, hierarchy)
    }

    #[test]
    fn a_deep_owner_path_does_not_cache_a_missing_carrier() {
        let changes = [
            new(r(20_000), "BOX", r(1)),
            new(r(20_001), "BOX", r(10_000)),
        ];
        let raised = carriers_to_raise(&changes, |id| match id.word1 {
            1..=10_000 => Some((db1_hash("FRMW"), r(id.word1 + 1))),
            10_001 => Some((db1_hash("EQUI"), RefNo::new(0, 0))),
            _ => None,
        });
        assert_eq!(raised, [r(10_001)]);
    }

    #[test]
    fn an_owner_cycle_does_not_hide_an_unrelated_carrier() {
        let changes = [new(r(5), "BOX", r(1)), new(r(6), "BOX", r(3))];
        let raised = carriers_to_raise(&changes, |id| match id.word1 {
            1 => Some((db1_hash("FRMW"), r(2))),
            2 => Some((db1_hash("FRMW"), r(1))),
            3 => Some((db1_hash("EQUI"), RefNo::new(0, 0))),
            _ => None,
        });
        assert_eq!(raised, [r(3)]);
    }

    #[test]
    fn moving_a_wide_structure_reaches_the_last_carrier() {
        let root = r(1);
        let moved = Touched {
            refno: root,
            noun_hash: db1_hash("STRU"),
            owner: r(2),
            change: Change::Reordered,
        };
        let raised = relocated_subtree_carriers(&[moved], |id| {
            if id == root {
                Some((db1_hash("STRU"), (10..=10_010).map(r).collect()))
            } else {
                Some((db1_hash("SCTN"), vec![]))
            }
        });
        assert_eq!(raised.len(), 10_002);
        assert!(raised.contains(&r(10_010)));
    }

    #[test]
    fn overlapping_relocations_visit_each_carrier_once_even_with_a_cycle() {
        let changes = [r(1), r(2)].map(|refno| Touched {
            refno,
            noun_hash: db1_hash("SCTN"),
            owner: r(3),
            change: Change::Reordered,
        });
        let mut visits = 0;
        let raised = relocated_subtree_carriers(&changes, |id| {
            visits += 1;
            assert!(visits < 5, "cycle or repeated traversal");
            Some((db1_hash("SCTN"), vec![if id == r(1) { r(2) } else { r(1) }]))
        });
        assert_eq!(raised, vec![r(1), r(2)]);
    }

    #[test]
    fn an_insert_or_a_delete_raises_the_nearest_carrier() {
        assert_eq!(raised(&[new(r(20), "BOX", r(2))]), [r(2)]);
        assert_eq!(raised(&[touch(r(7), Change::Deleted)]), [r(2)]);
    }

    #[test]
    fn a_move_raises_the_carrier_left_and_the_one_joined() {
        let moved = Touched {
            owner: r(8),
            change: Change::Updated { moved_from: Some(r(2)), geometry: false, design: false },
            ..touch(r(7), RENAMED)
        };
        assert_eq!(raised(&[moved]), [r(2), r(8)]);
    }

    #[test]
    fn a_geometry_change_raises_and_a_name_change_does_not() {
        assert_eq!(raised(&[touch(r(7), EDITED)]), [r(2)]);
        assert_eq!(raised(&[touch(r(7), RENAMED)]), []);
    }

    #[test]
    fn many_touches_below_a_carrier_raise_it_once() {
        let touched = [new(r(20), "BOX", r(2)), touch(r(7), EDITED), touch(r(6), Change::Deleted)];
        assert_eq!(raised(&touched), [r(2)]);
    }

    #[test]
    fn only_the_nearest_carrier_is_raised() {
        assert_eq!(raised(&[touch(r(4), EDITED)]), [r(3)]);
    }

    #[test]
    fn a_non_carrier_in_between_does_not_matter() {
        assert_eq!(raised(&[touch(r(6), EDITED)]), [r(2)]);
    }

    #[test]
    fn a_new_carrier_raises_nothing_above_it_and_is_raised_by_its_own_child() {
        assert_eq!(raised(&[new(r(20), "SUBE", r(2))]), []);
        assert_eq!(raised(&[new(r(20), "SUBE", r(2)), new(r(21), "BOX", r(20))]), [r(20)]);
    }

    #[test]
    fn a_carrier_raises_itself_on_its_design_parameters_and_its_place() {
        let design = Change::Updated { moved_from: None, geometry: true, design: true };
        assert_eq!(raised(&[touch(r(2), design)]), [r(2)]);
        let moved = Change::Updated { moved_from: Some(r(1)), geometry: false, design: false };
        assert_eq!(raised(&[touch(r(2), moved)]), [r(2)]);
        assert_eq!(raised(&[touch(r(2), Change::Reordered)]), [r(2)]);
        let renamed = Change::Updated { moved_from: None, geometry: false, design: false };
        assert_eq!(raised(&[touch(r(2), renamed)]), []);
    }

    #[test]
    fn a_reordered_non_carrier_raises_its_nearest_carrier() {
        assert_eq!(raised(&[touch(r(7), Change::Reordered)]), [r(2)]);
        assert_eq!(raised(&[touch(r(9), Change::Reordered)]), []);
    }


    #[test]
    fn a_stru_is_no_carrier() {
        assert_eq!(raised(&[new(r(20), "FRMW", r(9))]), []);
    }

    #[test]
    fn a_new_sctn_is_born_raised_and_a_new_equi_is_not() {
        assert_eq!(raised(&[new(r(20), "SCTN", r(5))]), [r(20)]);
        assert_eq!(raised(&[new(r(20), "EQUI", r(1))]), []);
    }

    /// STRU 9 holds FRMW 10, which holds SCTN 11 (holding SNOD 12) and PNOD 13.
    fn structure(refno: RefNo) -> Option<(u32, Vec<RefNo>)> {
        let (noun, members): (&str, Vec<RefNo>) = match refno.word1 {
            9 => ("STRU", vec![r(10)]),
            10 => ("FRMW", vec![r(11), r(13)]),
            11 => ("SCTN", vec![r(12)]),
            12 => ("SNOD", vec![]),
            13 => ("PNOD", vec![]),
            _ => return None,
        };
        Some((db1_hash(noun), members))
    }

    #[test]
    fn a_relocated_stru_raises_itself_and_every_carrier_beneath_it() {
        let stru = |change| Touched { refno: r(9), noun_hash: db1_hash("STRU"), owner: r(1), change };
        let moved = Change::Updated { moved_from: Some(r(30)), geometry: false, design: false };
        for change in [moved, Change::Reordered] {
            assert_eq!(relocated_subtree_carriers(&[stru(change)], structure), [r(9), r(11), r(13)]);
        }
        assert_eq!(relocated_subtree_carriers(&[stru(RENAMED)], structure), []);
        let frmw = Touched { refno: r(10), noun_hash: db1_hash("FRMW"), owner: r(9), change: Change::Reordered };
        assert_eq!(relocated_subtree_carriers(&[frmw], structure), [r(11), r(13)]);
    }

    #[test]
    fn a_design_change_raises_every_carrier_beneath_and_no_stru() {
        let redesigned = Change::Updated { moved_from: None, geometry: true, design: true };
        let stru = Touched { refno: r(9), noun_hash: db1_hash("STRU"), owner: r(1), change: redesigned };
        assert_eq!(relocated_subtree_carriers(&[stru], structure), [r(11), r(13)], "the STRU itself is raised only by its place");
        let geometry_only = Change::Updated { moved_from: None, geometry: true, design: false };
        let stru = Touched { refno: r(9), noun_hash: db1_hash("STRU"), owner: r(1), change: geometry_only };
        assert_eq!(relocated_subtree_carriers(&[stru], structure), []);
    }

    fn draft(owner: RefNo, fields: &[(&str, &[u32])]) -> RecordDraft {
        let mut draft = RecordDraft::new(r(7), db1_hash("BOX"), owner, vec![0; HEADER_WORDS + 2], Vec::new(), Vec::new())
            .expect("draft");
        for (name, words) in fields {
            draft.set_explicit_words(db1_hash(name), CACHID_TYPE_CODE, words.to_vec());
        }
        draft
    }

    #[test]
    fn name_and_desc_are_no_change_that_counts() {
        let stored = draft(r(2), &[("NAME", &[1])]);
        let now = draft(r(2), &[("NAME", &[2]), ("DESC", &[3])]);
        assert_eq!(updated(None, |_| false, &stored, &now), RENAMED);
    }

    #[test]
    fn desp_unipar_cref_and_the_implicit_region_count() {
        let design = Change::Updated { moved_from: None, geometry: true, design: true };
        for name in ["DESP", "UNIPAR"] {
            assert_eq!(updated(None, |_| false, &draft(r(2), &[(name, &[1])]), &draft(r(2), &[(name, &[2])])), design, "{name}");
        }
        assert_eq!(updated(None, |_| false, &draft(r(2), &[("CREF", &[1, 2])]), &draft(r(2), &[("CREF", &[1, 3])])), EDITED);
        let stored = draft(r(2), &[]);
        let mut now = stored.clone();
        *now.implicit_word_mut(HEADER_WORDS).expect("in range") = 5;
        assert_eq!(updated(None, |_| false, &stored, &now), EDITED);
    }

    #[test]
    fn an_owner_change_is_a_move() {
        let change = updated(None, |_| false, &draft(r(2), &[]), &draft(r(8), &[]));
        assert_eq!(change, Change::Updated { moved_from: Some(r(2)), geometry: false, design: false });
    }

    #[test]
    fn empty_branch_triggers_only_fill_a_missing_cache() {
        for initial in [None, Some(1), Some(3), Some(22_862_713)] {
            let mut branch = draft(r(1), &[("NAME", &[1])]);
            branch.noun_hash = db1_hash("BRAN");
            if let Some(n) = initial {
                branch.set_explicit_words(CACHID, CACHID_TYPE_CODE, vec![n]);
            }
            apply(&mut branch, Trigger::CancelledMember);
            apply(&mut branch, Trigger::FirstHeadTube);
            let value = initial.unwrap_or(1);
            assert_eq!(branch.explicit_words(CACHID), Some((CACHID_TYPE_CODE, vec![value])));
            apply(&mut branch, Trigger::CarrierChange);
            apply(&mut branch, Trigger::FirstHeadTube);
            assert_eq!(branch.explicit_words(CACHID), Some((CACHID_TYPE_CODE, vec![value + 1])));
        }
    }

    #[test]
    fn an_absent_value_becomes_one_at_the_end() {
        let mut carrier = draft(r(1), &[("NAME", &[1])]);
        apply(&mut carrier, Trigger::CarrierChange);
        let fields = carrier.parse_explicit_fields();
        assert_eq!(fields.last(), Some(&(CACHID, 0x0C00, vec![1])));
        assert_eq!(fields.len(), 2);
    }

    #[test]
    fn a_value_is_raised_where_it_stands() {
        let mut carrier = draft(r(1), &[("CACHID", &[174]), ("NAME", &[1])]);
        apply(&mut carrier, Trigger::CarrierChange);
        let fields: Vec<(u32, Vec<u32>)> =
            carrier.parse_explicit_fields().into_iter().map(|(hash, _, data)| (hash, data)).collect();
        assert_eq!(fields, [(CACHID, vec![175]), (db1_hash("NAME"), vec![1])]);
    }
}
