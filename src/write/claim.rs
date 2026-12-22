//! Which claim-tree edits a session's element writes imply
//! (`docs/plans/2026-09-20-dabacon-write-plan.md` §7 CLAIM; `core.dll`'s
//! `sub_5B0C760`, A3a.6).
//!
//! The claim tree keys **primary** elements — the ones whose noun template's
//! payload word 4 is set ([`crate::record::template::NounTemplate::is_primary`])
//! — to `(owner, session)`. `core.dll` keeps it in step with a save by diffing
//! the committed and new index and, for each element that changed, touching the
//! claim of its nearest primary: a new primary gets a claim `(0, new_session)`,
//! a deleted primary loses it, and a primary whose own record changed, or the
//! nearest primary above a non-primary that was written, has its session bumped
//! to the new one (`sub_5B059C0` walks the owner chain to the primary). A
//! primary whose record changed only in its member list (a child added,
//! removed, moved in or out, or reordered) keeps its session: E3D 3.1 does so
//! for NEW, DELETE, INCLUDE and REORDER, measured live
//! (`docs/evidence/2026-12-03-af2-claim-refresh.md`), although the decompiled
//! `sub_5B06C40` gate is noted as comparing the member list too
//! (`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md`).
//! Only an *existing* claim is bumped: a primary the tree has no claim for is
//! left alone (the claims manager's 534), which is why a non-primary touch
//! inserts nothing.
//!
//! Raising `CACHID` alone does not refresh a primary's claim session (AF-12
//! and AF-66, `docs/evidence/2026-12-07-b4-af66-claim.md`), so `plan_side_tables`
//! ignores `CACHID` when classifying an update as [`TouchKind::MembersOnly`].
//! `REORDER` explicitly refreshes the moved member's nearest primary via
//! `StageContext::reordered`, and reparenting a non-primary across primaries
//! refreshes both its old and new nearest primary via [`Touched::old_owner`].
//!
//! This module turns the elements a session writes into that set of edits. It
//! is given each written element's noun, owner and kind of write, and two lookups — whether a
//! noun is primary, and the noun/owner of an element it must walk up through —
//! so it needs neither the schema nor the file directly and is tested on
//! synthetic hierarchies.

use std::collections::BTreeMap;

use crate::refno::RefNo;

use super::claim_cow::{ClaimEdit, ClaimEditKind};

/// How an element was written this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchKind {
    Insert,
    /// An existing element whose own record content changed: its noun, owner,
    /// implicit words past the header, explicit attributes or hunks.
    Update,
    /// An existing element rewritten with nothing of its own changed: at most
    /// its member list differs (a child added, removed, moved in or out, or
    /// reordered).
    MembersOnly,
    /// An existing element rewritten solely to raise its `CACHID`: neither its
    /// claim-relevant own attributes nor its member list changed.
    CachidOnly,
    Delete,
}

/// One element a session wrote, with what its record states about itself.
#[derive(Debug, Clone, Copy)]
pub struct Touched {
    pub refno: RefNo,
    pub noun_hash: u32,
    pub owner: RefNo,
    /// When an existing element's owner changed in this batch, its previous
    /// owner so a reparented non-primary refreshes its old nearest primary too.
    pub old_owner: Option<RefNo>,
    pub kind: TouchKind,
}

/// What the claim of one primary should become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// A new primary: file `(0, session)`.
    Create,
    /// A deleted primary: withdraw its claim.
    Remove,
    /// An existing primary touched: bump its session (no-op if unclaimed).
    Refresh,
}

impl Op {
    /// Precedence when one primary is reached more than one way: a primary
    /// deleted outright wins over anything, and its own creation wins over a
    /// mere refresh reached through a descendant.
    fn rank(self) -> u8 {
        match self {
            Op::Remove => 2,
            Op::Create => 1,
            Op::Refresh => 0,
        }
    }
}

/// The claim edits `touched` implies for session `new_sesno`.
///
/// `is_primary(noun)` says whether a noun is a primary; a noun neither lookup
/// knows is treated as non-primary, so the walk climbs past it. `ancestor(ref)`
/// gives the noun and owner of an element not in `touched` — the file's view of
/// an owner the walk has to climb through; `None` ends the climb (the root, or
/// an owner the file does not hold). A repeated owner terminates that path.
pub fn plan_claim_edits(
    touched: &[Touched],
    new_sesno: u32,
    mut is_primary: impl FnMut(u32) -> bool,
    mut ancestor: impl FnMut(RefNo) -> Option<(u32, RefNo)>,
) -> Vec<ClaimEdit> {
    // What each written element states about itself, for the owner climb.
    let known: BTreeMap<(u32, u32), (u32, RefNo)> = touched
        .iter()
        .map(|t| ((t.refno.word0, t.refno.word1), (t.noun_hash, t.owner)))
        .collect();

    let mut ops: BTreeMap<(u32, u32), (RefNo, Op)> = BTreeMap::new();
    let mut record = |refno: RefNo, op: Op| {
        ops.entry((refno.word0, refno.word1))
            .and_modify(|(_, existing)| {
                if op.rank() > existing.rank() {
                    *existing = op;
                }
            })
            .or_insert((refno, op));
    };

    for t in touched {
        let itself_primary = is_primary(t.noun_hash);
        if itself_primary {
            match t.kind {
                TouchKind::Insert => record(t.refno, Op::Create),
                TouchKind::Delete => record(t.refno, Op::Remove),
                TouchKind::Update => record(t.refno, Op::Refresh),
                TouchKind::MembersOnly | TouchKind::CachidOnly => {}
            }
            continue;
        }
        // A CACHID-only raise on a relocated/redesigned non-primary carrier
        // never bumps its primary ancestor's claim (AF-12 / AF-24).
        if t.kind == TouchKind::CachidOnly {
            continue;
        }
        // A non-primary element bumps the session of its nearest primary
        // ancestor, and of its previous primary ancestor if reparented.
        if let Some(primary) = climb_to_primary(t.owner, &known, &mut is_primary, &mut ancestor) {
            record(primary, Op::Refresh);
        }
        if let Some(old_owner) = t.old_owner {
            let empty = BTreeMap::new();
            if let Some(primary) = climb_to_primary(old_owner, &empty, &mut is_primary, &mut ancestor) {
                record(primary, Op::Refresh);
            }
        }
    }

    ops.into_values()
        .map(|(refno, op)| ClaimEdit {
            refno,
            kind: match op {
                Op::Create => ClaimEditKind::Set { owner: 0, session: new_sesno },
                Op::Refresh => ClaimEditKind::Refresh { session: new_sesno },
                Op::Remove => ClaimEditKind::Remove,
            },
        })
        .collect()
}

/// Return the nearest primary in this view of the owner chain.
fn climb_to_primary(
    start: RefNo,
    known: &BTreeMap<(u32, u32), (u32, RefNo)>,
    is_primary: &mut impl FnMut(u32) -> bool,
    ancestor: &mut impl FnMut(RefNo) -> Option<(u32, RefNo)>,
) -> Option<RefNo> {
    let mut current = start;
    let mut visited = std::collections::HashSet::new();
    while current.is_valid() && visited.insert(current) {
        let (noun, owner) = known
            .get(&(current.word0, current.word1))
            .copied()
            .or_else(|| ancestor(current))?;
        if is_primary(noun) {
            return Some(current);
        }
        current = owner;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const ZONE: u32 = 1;
    const BOX: u32 = 2;
    const SITE: u32 = 3;
    const GROU: u32 = 4;

    fn is_primary(noun: u32) -> bool {
        // ZONE and SITE are primary; BOX and GROU are not.
        noun == ZONE || noun == SITE
    }

    fn r(w1: u32) -> RefNo {
        RefNo::new(100, w1)
    }

    #[test]
    fn a_new_primary_gets_a_claim_and_a_new_box_bumps_its_zone() {
        // ZONE 10 is inserted (a new primary), BOX 11 under it is inserted too.
        let touched = vec![
            Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::Insert },
            Touched { refno: r(11), noun_hash: BOX, owner: r(10), old_owner: None, kind: TouchKind::Insert },
        ];
        let edits = plan_claim_edits(&touched, 7, is_primary, |_| None);
        // ZONE 10: created. BOX 11: not a key; its primary is ZONE 10, already
        // Create, so no separate refresh.
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].refno, r(10));
        assert_eq!(edits[0].kind, ClaimEditKind::Set { owner: 0, session: 7 });
    }

    #[test]
    fn a_box_under_an_existing_zone_bumps_the_zone_only() {
        // BOX 11 inserted under ZONE 10 which is not itself in the batch; the
        // file says 10 is a ZONE owned by SITE 1.
        let touched = vec![Touched { refno: r(11), noun_hash: BOX, owner: r(10), old_owner: None, kind: TouchKind::Insert }];
        let file: HashMap<(u32, u32), (u32, RefNo)> = HashMap::from([((100, 10), (ZONE, r(1)))]);
        let edits = plan_claim_edits(&touched, 9, is_primary, |ref_| file.get(&(ref_.word0, ref_.word1)).copied());
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 9 } }]);
    }

    #[test]
    fn a_non_primary_climbs_more_than_one_owner() {
        // GROU 12 under GROU 13 under ZONE 10: climbs two owners to the ZONE.
        let touched = vec![Touched { refno: r(12), noun_hash: GROU, owner: r(13), old_owner: None, kind: TouchKind::Insert }];
        let file: HashMap<(u32, u32), (u32, RefNo)> =
            HashMap::from([((100, 13), (GROU, r(10))), ((100, 10), (ZONE, r(1)))]);
        let edits = plan_claim_edits(&touched, 5, is_primary, |ref_| file.get(&(ref_.word0, ref_.word1)).copied());
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 5 } }]);
    }

    #[test]
    fn deleting_a_primary_removes_it_and_a_child_delete_does_not_resurrect_a_refresh() {
        // ZONE 10 deleted, and its BOX 11 deleted with it: the ZONE's Remove
        // wins over the refresh the child would ask for.
        let touched = vec![
            Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::Delete },
            Touched { refno: r(11), noun_hash: BOX, owner: r(10), old_owner: None, kind: TouchKind::Delete },
        ];
        let edits = plan_claim_edits(&touched, 8, is_primary, |_| None);
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Remove }]);
    }

    #[test]
    fn updating_a_primary_refreshes_it() {
        let touched = vec![Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::Update }];
        let edits = plan_claim_edits(&touched, 4, is_primary, |_| None);
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 4 } }]);
    }

    #[test]
    fn a_non_primary_with_no_primary_ancestor_contributes_nothing() {
        // A GROU whose owner chain never reaches a primary (owner not found).
        let touched = vec![Touched { refno: r(12), noun_hash: GROU, owner: r(99), old_owner: None, kind: TouchKind::Insert }];
        let edits = plan_claim_edits(&touched, 1, is_primary, |_| None);
        assert!(edits.is_empty());
    }

    #[test]
    fn a_primary_whose_only_change_is_its_member_list_gets_no_claim_edit() {
        // ZONE 10 is created under SITE 1, whose record is rewritten only to
        // list it: the SITE keeps its session.
        let touched = vec![
            Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::Insert },
            Touched { refno: r(1), noun_hash: SITE, owner: r(0), old_owner: None, kind: TouchKind::MembersOnly },
        ];
        let edits = plan_claim_edits(&touched, 7, is_primary, |_| None);
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Set { owner: 0, session: 7 } }]);
    }

    #[test]
    fn a_moved_primary_is_refreshed_and_neither_owner_is() {
        // ZONE 10 moves from SITE 1 to SITE 2: its own owner changed, the
        // SITEs' records only in their member lists.
        let touched = vec![
            Touched { refno: r(1), noun_hash: SITE, owner: r(0), old_owner: None, kind: TouchKind::MembersOnly },
            Touched { refno: r(2), noun_hash: SITE, owner: r(0), old_owner: None, kind: TouchKind::MembersOnly },
            Touched { refno: r(10), noun_hash: ZONE, owner: r(2), old_owner: Some(r(1)), kind: TouchKind::Update },
        ];
        let edits = plan_claim_edits(&touched, 6, is_primary, |_| None);
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 6 } }]);
    }

    #[test]
    fn moving_a_non_primary_between_primaries_refreshes_both_primaries() {
        let touched = vec![
            Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::MembersOnly },
            Touched { refno: r(20), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::MembersOnly },
            Touched { refno: r(11), noun_hash: BOX, owner: r(20), old_owner: Some(r(10)), kind: TouchKind::Update },
        ];
        let file: HashMap<(u32, u32), (u32, RefNo)> = HashMap::from([
            ((100, 10), (ZONE, r(1))),
            ((100, 20), (ZONE, r(1))),
        ]);
        let edits = plan_claim_edits(&touched, 6, is_primary, |ref_| file.get(&(ref_.word0, ref_.word1)).copied());
        assert_eq!(
            edits,
            vec![
                ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 6 } },
                ClaimEdit { refno: r(20), kind: ClaimEditKind::Refresh { session: 6 } },
            ]
        );
    }

    #[test]
    fn a_non_primary_child_still_refreshes_a_primary_whose_only_change_is_its_members() {
        // BOX 11 is created under ZONE 10, which is rewritten only to list it:
        // the BOX's change still reaches the ZONE.
        let touched = vec![
            Touched { refno: r(11), noun_hash: BOX, owner: r(10), old_owner: None, kind: TouchKind::Insert },
            Touched { refno: r(10), noun_hash: ZONE, owner: r(1), old_owner: None, kind: TouchKind::MembersOnly },
        ];
        let edits = plan_claim_edits(&touched, 3, is_primary, |_| None);
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 3 } }]);
    }

    #[test]
    fn a_cachid_only_non_primary_carrier_never_refreshes_its_primary_owner() {
        const TREAD: u32 = 0x0028_E8CF;
        const STRFLT: u32 = 0x1018_8200;
        let is_primary_with_strflt = |noun: u32| is_primary(noun) || noun == STRFLT;
        let tread = Touched { refno: r(12), noun_hash: TREAD, owner: r(10), old_owner: None, kind: TouchKind::CachidOnly };
        let file: HashMap<(u32, u32), (u32, RefNo)> = HashMap::from([((100, 10), (STRFLT, r(1)))]);
        let edits = plan_claim_edits(&[tread], 9, is_primary_with_strflt, |ref_| file.get(&(ref_.word0, ref_.word1)).copied());
        assert!(edits.is_empty());
        // A non-primary MembersOnly write (e.g. GROU reference-list edit) still refreshes its primary.
        let grou = Touched { refno: r(13), noun_hash: GROU, owner: r(10), old_owner: None, kind: TouchKind::MembersOnly };
        let edits = plan_claim_edits(&[grou], 9, is_primary_with_strflt, |ref_| file.get(&(ref_.word0, ref_.word1)).copied());
        assert_eq!(edits, vec![ClaimEdit { refno: r(10), kind: ClaimEditKind::Refresh { session: 9 } }]);
    }

    #[test]
    fn a_long_path_still_reaches_the_primary() {
        let changed = Touched {
            refno: r(512),
            noun_hash: BOX,
            owner: r(1),
            old_owner: Some(r(1001)),
            kind: TouchKind::Update,
        };
        let parents = |id: RefNo| match id.word1 {
            1..=300 | 1001..=1300 => Some((GROU, r(id.word1 + 1))),
            301 | 1301 => Some((ZONE, r(0))),
            _ => None,
        };
        let edits = plan_claim_edits(&[changed], 42, is_primary, parents);
        assert_eq!(
            edits,
            vec![
                ClaimEdit { refno: r(301), kind: ClaimEditKind::Refresh { session: 42 } },
                ClaimEdit { refno: r(1301), kind: ClaimEditKind::Refresh { session: 42 } },
            ]
        );
    }

    #[test]
    fn cyclic_owners_do_not_hide_an_independent_claim() {
        let changed = Touched {
            refno: r(12),
            noun_hash: BOX,
            owner: r(1),
            old_owner: Some(r(3)),
            kind: TouchKind::Update,
        };
        let parents = |id: RefNo| match id.word1 {
            1 => Some((GROU, r(2))),
            2 => Some((GROU, r(1))),
            3 => Some((ZONE, r(0))),
            _ => None,
        };
        let edits = plan_claim_edits(&[changed], 42, is_primary, parents);
        assert_eq!(edits, [ClaimEdit { refno: r(3), kind: ClaimEditKind::Refresh { session: 42 } }]);
    }
}
