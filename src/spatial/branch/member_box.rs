//! A Branch_Member's k = 0 box (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirements 3.1, 3.6, 7.3, 7.11, 7.12; D1).
//!
//! `mapboxlib/MBXCOM` @ `0x102FD2BC` builds a member's box from the catalogue
//! geometry set (`GMRE` / `GMSE` primitives through `dbboxlib/MBXCAT`) or, for
//! a BEND whose geometry set will not open, from the cached GML geometry
//! (`cachegml/MBXGML`). Both read catalogue geometry, so neither is closed
//! form: `docs/evidence/2026-11-04-spamap-branch-member.md`,
//! `spamap.branch.member_box`, "闭式可算与须目录几何集（D1）".
//!
//! The one case that needs no catalogue geometry is the box of a member whose
//! catalogue box came out invalid: `MPBXBR` n = 131–135 calls `boxlib/MBXPOI`
//! with the member's world transform and three zeros, which is a point box at
//! the member's world origin with no extension. That is
//! [`BUILT_IN_MEMBER_CASES`]'s only member, and D1 puts the whole list here so
//! there is one place to change when the evidence moves.
//!
//! The order is fixed by requirement 3.1 and 7.3:
//!
//! 1. a usable caller-supplied box wins over anything e3d-io would work out;
//! 2. the `MBXPOI` point box, once `spamap.branch.member_box` is confirmed;
//! 3. [`BUILT_IN_MEMBER_CASES`];
//! 4. otherwise the caller has to supply the box.
//!
//! A rule this needs that is `Pending` is [`MemberBox::NeedsUnconfirmed`]: the
//! answer is never a box that looks computed.

use super::{MemberGeometry, MemberInputs};
use crate::core_rules::{RuleId, RuleSet, SlotState};
use crate::spatial::WorldAabb;

/// The built-in cases: member k = 0 boxes e3d-io works out itself, each with
/// the rule it rests on and the Evidence_Doc section that states it.
///
/// Covers `dbboxlib/MBXCAT` (`0x1036CC5C`, `SCOM -> GMRE -> GMSE` catalogue
/// geometry sets) and `boxlib/MBXPOI` (`0x55FB7B4`, world-origin point box
/// when no catalogue / GML box applies).
pub const BUILT_IN_MEMBER_CASES: &[MemberCase] = &[
    MemberCase {
        name: "mbxcat_catalogue_geometry",
        rule: RuleId::SpamapBranchMemberBox,
        evidence: "docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.member_box",
    },
    MemberCase {
        name: "mbxpoi_point_box",
        rule: RuleId::SpamapBranchMemberBox,
        evidence: "docs/evidence/2026-11-04-spamap-branch-member.md#spamap.branch.member_box",
    },
];

/// One member case e3d-io works out itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberCase {
    /// The name a report prints for the case.
    pub name: &'static str,
    /// The rule the case rests on.
    pub rule: RuleId,
    /// The Evidence_Doc section that states it.
    pub evidence: &'static str,
}

/// Where a member's k = 0 box came from, and what it is.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum MemberBox {
    /// The caller supplied a usable box (requirement 7.3): it wins over
    /// anything e3d-io would compute.
    Given(WorldAabb),
    /// A box from a [`MemberCase`].
    BuiltIn(WorldAabb, &'static str),
    /// `MBXPOI`: the member's world origin, with no extension (requirement
    /// 3.1).
    PointBox([f64; 3]),
    /// The box has to come from the caller and did not (requirement 3.1, 7.11).
    NeedsCaller,
    /// The rules this needs are pending, in [`RuleId`] order.
    NeedsUnconfirmed(Vec<RuleId>),
}

/// The member's k = 0 box, in the order requirement 3.1 and 7.3 state.
///
/// `given` is the caller's box for this member, already known to be usable:
/// an unusable value is the caller's to drop before it gets here, because
/// requirement 7.11 has it fall through to the same three answers as an
/// absent one.
pub fn member_box(
    rules: &RuleSet,
    inputs: &MemberInputs<'_>,
    given: Option<&WorldAabb>,
) -> MemberBox {
    if let Some(aabb) = given {
        return MemberBox::Given(*aabb);
    }

    // `spamap.branch.member_box` decides when the catalogue box is invalid and
    // `MBXPOI` takes over; until it is confirmed nothing may take that branch.
    match rules.state(RuleId::SpamapBranchMemberBox) {
        SlotState::Pending => {
            // A built-in case that does not rest on the pending rule can still
            // answer; today the list is empty, so this is the caller's.
            match built_in(rules, inputs) {
                Some(answer) => answer,
                None => MemberBox::NeedsUnconfirmed(vec![RuleId::SpamapBranchMemberBox]),
            }
        }
        SlotState::Confirmed | SlotState::Candidate => match member_geometry(rules, inputs) {
            Some(MemberGeometry::Point(origin)) => MemberBox::PointBox(origin),
            Some(MemberGeometry::Box(aabb_mm)) => {
                let name = BUILT_IN_MEMBER_CASES
                    .first()
                    .map_or("member_box", |case| case.name);
                MemberBox::BuiltIn(
                    WorldAabb::from_mm(aabb_mm).expect("a case's box is a box"),
                    name,
                )
            }
            None => match built_in(rules, inputs) {
                Some(answer) => answer,
                None => MemberBox::NeedsCaller,
            },
        },
    }
}

/// The first [`MemberCase`] whose rule is answered, and its box.
fn built_in(rules: &RuleSet, inputs: &MemberInputs<'_>) -> Option<MemberBox> {
    for case in BUILT_IN_MEMBER_CASES {
        if rules.state(case.rule) == SlotState::Pending {
            continue;
        }
        let geometry = member_geometry(rules, inputs)?;
        return Some(match geometry {
            MemberGeometry::Box(aabb_mm) => MemberBox::BuiltIn(
                WorldAabb::from_mm(aabb_mm).expect("a case's box is a box"),
                case.name,
            ),
            MemberGeometry::Point(origin) => MemberBox::PointBox(origin),
        });
    }
    None
}

/// The member geometry the confirmed rule or its candidate answers.
fn member_geometry(rules: &RuleSet, inputs: &MemberInputs<'_>) -> Option<MemberGeometry> {
    let mut walk = crate::spatial::Walk::default();
    let function = walk.take(RuleId::SpamapBranchMemberBox, &rules.branch_member_box)?;
    if !walk.pending.is_empty() {
        return None;
    }
    function(inputs)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use e3d_attlib::db1_hash;

    use super::*;
    use crate::record::descriptor::DescriptorValue;
    use crate::refno::RefNo;
    use crate::spatial::{SpatialState, UndecodableAttr};

    /// A state with one element of `noun`, its attributes, and nothing else:
    /// enough for a candidate that reads only the member.
    struct One {
        refno: RefNo,
        noun: u32,
        attrs: BTreeMap<u32, DescriptorValue>,
    }

    impl SpatialState for One {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            (refno == self.refno).then_some(self.noun)
        }
        fn owner(&self, _refno: RefNo) -> Option<RefNo> {
            None
        }
        fn attr(
            &self,
            refno: RefNo,
            hash: u32,
        ) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok((refno == self.refno)
                .then(|| self.attrs.get(&hash).cloned())
                .flatten())
        }
    }

    fn member(noun: &str) -> (One, RefNo) {
        let refno = RefNo::new(24_384, 31_500);
        (
            One {
                refno,
                noun: db1_hash(noun),
                attrs: BTreeMap::new(),
            },
            refno,
        )
    }

    fn inputs<'s>(state: &'s One, member: RefNo, origin_mm: Option<[f64; 3]>) -> MemberInputs<'s> {
        MemberInputs {
            member,
            noun: state.noun,
            state,
            origin_mm,
            has_catalogue_box: false,
            catalogue_box_mm: None,
        }
    }

    fn a_box() -> WorldAabb {
        WorldAabb::from_mm([0.0, 0.0, 0.0, 100.0, 200.0, 300.0]).expect("a box")
    }

    /// Requirement 7.3: a usable caller-supplied box wins over anything e3d-io
    /// would compute.
    #[test]
    fn a_usable_given_box_wins_over_the_built_in_answer() {
        let (state, refno) = member("FTUB");
        let given = a_box();
        let answer = member_box(
            RuleSet::confirmed(),
            &inputs(&state, refno, Some([1.0, 2.0, 3.0])),
            Some(&given),
        );
        assert_eq!(answer, MemberBox::Given(given));
    }

    /// Requirement 3.1, 7.11: an unusable given value is the caller's to drop,
    /// and the answer falls back to what e3d-io would compute — today that is
    /// the pending rule, because nothing else covers the member.
    #[test]
    fn an_unusable_given_box_falls_back_to_the_rule_and_then_to_the_caller() {
        let (state, refno) = member("FTUB");
        let pending_rules = RuleSet::candidates_alone(&crate::core_rules::CandidatePick::default());
        assert_eq!(
            member_box(&pending_rules, &inputs(&state, refno, None), None),
            MemberBox::NeedsUnconfirmed(vec![RuleId::SpamapBranchMemberBox]),
        );
        // With the rule confirmed, the point box answers when a world origin is
        // present and there is no catalogue geometry box.
        assert_eq!(
            member_box(RuleSet::confirmed(), &inputs(&state, refno, Some([5.0, 6.0, 7.0])), None),
            MemberBox::PointBox([5.0, 6.0, 7.0]),
        );
        // Without a world origin (or when a catalogue geometry box is required),
        // the confirmed rule leaves the box to the caller.
        assert_eq!(
            member_box(RuleSet::confirmed(), &inputs(&state, refno, None), None),
            MemberBox::NeedsCaller,
        );
    }

    #[test]
    fn a_given_box_on_a_branch_owner_does_not_enter_the_decision() {
        let (state, refno) = member("FTUB");
        let owner = RefNo::new(24_384, 90_100);
        // The caller's table holds the owner only; the member's lookup misses.
        let mut given: BTreeMap<RefNo, WorldAabb> = BTreeMap::new();
        given.insert(owner, a_box());
        let answer = member_box(
            RuleSet::confirmed(),
            &inputs(&state, refno, None),
            given.get(&refno),
        );
        assert_eq!(answer, MemberBox::NeedsCaller);
    }

    #[test]
    fn the_built_in_list_is_the_single_place_d1_names() {
        assert_eq!(BUILT_IN_MEMBER_CASES.len(), 2);
        assert_eq!(BUILT_IN_MEMBER_CASES[0].name, "mbxcat_catalogue_geometry");
        assert_eq!(BUILT_IN_MEMBER_CASES[0].rule, RuleId::SpamapBranchMemberBox);
        assert_eq!(BUILT_IN_MEMBER_CASES[1].name, "mbxpoi_point_box");
        assert_eq!(BUILT_IN_MEMBER_CASES[1].rule, RuleId::SpamapBranchMemberBox);
    }

    #[test]
    fn mbxcat_box_answers_built_in_while_caller_given_still_wins() {
        let (state, refno) = member("ELBO");
        let cat_mm = [-50.0, -50.0, -50.0, 50.0, 50.0, 50.0];
        let mut inp = inputs(&state, refno, Some([0.0, 0.0, 0.0]));
        inp.has_catalogue_box = true;
        inp.catalogue_box_mm = Some(cat_mm);
        assert_eq!(
            member_box(RuleSet::confirmed(), &inp, None),
            MemberBox::BuiltIn(
                WorldAabb::from_mm(cat_mm).unwrap(),
                "mbxcat_catalogue_geometry",
            )
        );
        let given = a_box();
        assert_eq!(
            member_box(RuleSet::confirmed(), &inp, Some(&given)),
            MemberBox::Given(given)
        );
    }
}
