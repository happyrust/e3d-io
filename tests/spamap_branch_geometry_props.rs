//! Property 1, 2 and 4 of the branch read side
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 4.7):
//!
//! * **Property 1** — a P point's direction is a unit vector, and two calls
//!   with the same input answer bit for bit the same (requirement 2.1).
//! * **Property 2** — the segment sequence is in `MPBXBR`'s order, each
//!   element's role matches its segment kind, an owner with no members has
//!   exactly one Head segment, and every segment either holds or names one of
//!   the confirmed failures (requirements 2.2, 2.3).
//! * **Property 4** — an error is the whole answer: no partial P point and no
//!   partial segment list (requirements 2.5, 2.6, 2.7).
//!
//! The tree shapes are synthetic ([`common::branch_state`]) because no test can
//! write 0–12 members into a sample database. The catalogue references are
//! real: every member's `SPRE` is taken from the pinned snapshot, so the
//! arithmetic under test is the real evaluator over the real catalogue.
//!
//! The rule slots are all pending, so `segments` refuses today. Property 2's
//! order and role half is answered by `walk_order`, which is structure and
//! needs no rule; the same assertion is written twice — once against
//! `RuleSet::confirmed()` and once against `RuleSet::candidates()` — so that
//! filling a slot later cannot change which rule names come back without this
//! test noticing.

mod common;

use std::cell::RefCell;

use e3d_io::core_rules::{CandidatePick, RuleId, RuleSet};
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::record::template::TemplateProvider;
use e3d_io::refno::RefNo;
use e3d_io::spatial::aabb::{ChainComposer, FrameComposer};
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::branch::geometry::BranchGeometry;
use e3d_io::spatial::branch::{BranchGeometryError, EntryKind};
use e3d_io::spatial::SpatialState;
use proptest::prelude::*;

use common::branch_state::{BranchTree, Pose};
use common::catalogue;

/// The owner every synthetic tree hangs its Branch_Owner under.
const OWNER: RefNo = RefNo::new(24_384, 90_100);
/// The members a synthetic tree gives it.
const MEMBERS: [RefNo; 12] = [
    RefNo::new(24_384, 90_101),
    RefNo::new(24_384, 90_102),
    RefNo::new(24_384, 90_103),
    RefNo::new(24_384, 90_104),
    RefNo::new(24_384, 90_105),
    RefNo::new(24_384, 90_106),
    RefNo::new(24_384, 90_107),
    RefNo::new(24_384, 90_108),
    RefNo::new(24_384, 90_109),
    RefNo::new(24_384, 90_110),
    RefNo::new(24_384, 90_111),
    RefNo::new(24_384, 90_112),
];

/// The branch rules `segments` needs, in [`RuleId`] order. Filling one of them
/// must not reorder this list, so it is written out here rather than read back
/// from the reader.
const SEGMENT_RULES: [RuleId; 8] = [
    RuleId::SpamapBranchWalk,
    RuleId::SpamapBranchMemberBox,
    RuleId::SpamapBranchTubeSpec,
    RuleId::SpamapBranchTubeBox,
    RuleId::SpamapBranchTubeCondition,
    RuleId::SpamapBranchConnect,
    RuleId::SpamapBranchAttaBreak,
    RuleId::SpamapBranchHngtVariants,
];

/// A pose anywhere in a 100 m box, turned anywhere about z.
fn pose() -> impl Strategy<Value = Pose> {
    (
        -50_000i32..50_000,
        -50_000i32..50_000,
        -50_000i32..50_000,
        -180i32..180,
    )
        .prop_map(|(x, y, z, turn)| {
            Pose::at([f64::from(x), f64::from(y), f64::from(z)], f64::from(turn))
        })
}

/// A tree with 0–12 members of the pinned member's noun, all pointing at the
/// same real spec reference.
fn tree_with_members(count: usize, spec: RefNo, site: Pose, zone: Pose, owner: Pose) -> BranchTree {
    let mut tree = BranchTree::with_owners(site, zone).owner(OWNER, "BRAN", owner);
    for (at, member) in MEMBERS.iter().enumerate().take(count) {
        // Alternate the two nouns the corpus uses under a branch, so the tree
        // holds both a plain component and an attachment.
        let noun = if at % 3 == 2 { "ATTA" } else { "FTUB" };
        tree = tree.member(*member, noun, OWNER, spec, 1, 2);
    }
    tree
}

// --- Property 1 ------------------------------------------------------------

/// A run of poses: the shape Property 1 varies.
///
/// A case carries a run of frames rather than one because mounting the
/// catalogue dominates a single frame's cost, and the property is about frames.
fn poses() -> impl Strategy<Value = Vec<Pose>> {
    prop::collection::vec(pose(), 1..=8)
}

/// How many points of a member's set a case reads. The corpus test in
/// `tests/spamap_branch_geometry_real.rs` walks every point of the set; this
/// one walks enough of it to see a direction go wrong without paying for the
/// whole set on every frame.
const POINTS_PER_CASE: usize = 8;

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    /// Every P point the pinned catalogue answers has a unit direction, and two
    /// calls answer the same bits.
    #[test]
    fn a_ppoint_direction_is_a_unit_vector_and_the_answer_is_deterministic(
        frames in poses(),
    ) {
        let Some(state) = catalogue::pinned_state() else { return Ok(()) };
        let Some(source) = catalogue::source() else { return Ok(()) };
        let templates = catalogue::templates();
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &source, &composer).with_templates(&templates);

        let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, _| true) else {
            return Ok(());
        };
        prop_assume!(!pinned.numbers.is_empty());
        let numbers: Vec<i32> = pinned.numbers.iter().copied().take(POINTS_PER_CASE).collect();

        let mut resolved = 0usize;
        for (at, frame) in frames.iter().enumerate() {
            let next = frames.get(at + 1).copied().unwrap_or(Pose::ORIGIN);
            let tree = tree_with_members(1, pinned.spec, *frame, next, *frame);
            for number in &numbers {
                let Ok(point) = reader.p_point(&tree, MEMBERS[0], *number) else {
                    // A point whose formula this environment cannot work out is
                    // requirement 2.6's answer, and the error tests below pin
                    // it. The property is about the points that do resolve.
                    continue;
                };
                resolved += 1;
                let length = (point.direction[0] * point.direction[0]
                    + point.direction[1] * point.direction[1]
                    + point.direction[2] * point.direction[2])
                    .sqrt();
                prop_assert!(
                    (length - 1.0).abs() <= 1e-6,
                    "{}: |{length} − 1| > 1e-6 for direction {:?}",
                    point.catalogue,
                    point.direction
                );

                let again = reader
                    .p_point(&tree, MEMBERS[0], *number)
                    .expect("a second call with the same input answers the same way");
                prop_assert_eq!(again.number, point.number);
                prop_assert_eq!(again.catalogue, point.catalogue);
                prop_assert_eq!(
                    again.position_mm.map(f64::to_bits),
                    point.position_mm.map(f64::to_bits)
                );
                prop_assert_eq!(
                    again.direction.map(f64::to_bits),
                    point.direction.map(f64::to_bits)
                );
                prop_assert_eq!(again.bore_mm.to_bits(), point.bore_mm.to_bits());
            }
        }
        prop_assert!(resolved > 0, "at least one point of the set resolves");
    }
}

/// A member's two ends: the same two assertions, once the rule that says which
/// two points they are is confirmed. Today it is not, so the call is a refusal
/// — and a refusal is a whole answer, not one P point.
#[test]
fn member_ends_is_all_or_nothing() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer).with_templates(&templates);

    let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, _| true) else {
        return;
    };
    let tree = tree_with_members(
        1,
        pinned.spec,
        Pose::at([1000.0, 2000.0, 3000.0], 30.0),
        Pose::at([-500.0, 250.0, 0.0], -15.0),
        Pose::at([100.0, 0.0, -100.0], 90.0),
    );
    match reader.member_ends(&tree, MEMBERS[0]) {
        Ok(ends) => {
            assert_eq!(ends.member, MEMBERS[0]);
            for point in &ends.ends {
                let length = (point.direction[0] * point.direction[0]
                    + point.direction[1] * point.direction[1]
                    + point.direction[2] * point.direction[2])
                    .sqrt();
                assert!((length - 1.0).abs() <= 1e-6, "|{length} − 1| > 1e-6");
            }
        }
        Err(BranchGeometryError::NeedsUnconfirmed(pending)) => {
            let expected: Vec<RuleId> = [
                RuleId::SpamapBranchMemberBox,
                RuleId::SpamapBranchHngtVariants,
            ]
            .into_iter()
            .filter(|id| rules.state(*id) == e3d_io::core_rules::SlotState::Pending)
            .collect();
            assert_eq!(pending, expected);
        }
        Err(other) => panic!("unexpected refusal: {other}"),
    }
}

// --- Property 2 ------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// The sequence is the members from the last to the first and then the
    /// owner's head, and each element's role matches its kind.
    #[test]
    fn the_sequence_is_tail_first_and_the_head_is_last(count in 0usize..=12) {
        let tree = tree_with_members(count, RefNo::new(13_244, 48_289), Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);
        let Some(source) = catalogue::source() else { return Ok(()) };
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &source, &composer);

        let order = reader.walk_order(&tree, OWNER).expect("a Branch_Owner lists its members");
        prop_assert_eq!(order.len(), count + 1);

        let members = tree.members_of(OWNER);
        prop_assert_eq!(members.len(), count);
        for (at, (element, kind)) in order.iter().take(count).enumerate() {
            prop_assert_eq!(*element, members[count - 1 - at], "member {} is out of order", at);
            prop_assert_eq!(*kind, EntryKind::Tube);
            prop_assert_eq!(
                SpatialState::owner(&tree, *element),
                Some(OWNER),
                "a Tube segment belongs to a member"
            );
        }
        let (head, kind) = order.last().copied().expect("the head is always there");
        prop_assert_eq!(head, OWNER);
        prop_assert_eq!(kind, EntryKind::Head);
        prop_assert_eq!(kind.k(), 1);
        prop_assert_eq!(EntryKind::Tube.k(), 1);
        prop_assert_eq!(EntryKind::Member.k(), 0);

        let expected_pending: Vec<RuleId> = SEGMENT_RULES
            .iter()
            .copied()
            .filter(|id| rules.state(*id) == e3d_io::core_rules::SlotState::Pending)
            .collect();
        if !expected_pending.is_empty() {
            match reader.segments(&tree, OWNER) {
                Err(BranchGeometryError::NeedsUnconfirmed(pending)) => {
                    prop_assert_eq!(pending, expected_pending);
                }
                other => prop_assert!(false, "unexpected answer: {other:?}"),
            }
        } else if count == 0 {
            let segments = reader.segments(&tree, OWNER).expect("empty owner walks its head");
            prop_assert_eq!(segments.len(), 1);
            prop_assert_eq!(segments[0].element, OWNER);
            prop_assert_eq!(segments[0].kind, EntryKind::Head);
        } else {
            // `13_244/48_289` is an `SVER` decoy, not a piping `SPCO`, so
            // `segments` refuses the whole tree cleanly without partial output.
            match reader.segments(&tree, OWNER) {
                Err(BranchGeometryError::Catalogue(_) | BranchGeometryError::Unevaluable { .. }) => {}
                other => prop_assert!(false, "unexpected answer: {other:?}"),
            }
        }
    }

    /// An owner with no members has exactly one segment, its own head — the
    /// requirement 2.3 case, asserted on its own rather than as count = 0 above.
    #[test]
    fn an_owner_with_no_members_has_exactly_one_head(site in pose(), zone in pose(), owner in pose()) {
        let tree = BranchTree::with_owners(site, zone).owner(OWNER, "BRAN", owner);
        let Some(source) = catalogue::source() else { return Ok(()) };
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &source, &composer);

        let order = reader.walk_order(&tree, OWNER).expect("walk");
        prop_assert_eq!(order.len(), 1);
        prop_assert_eq!(order[0], (OWNER, EntryKind::Head));
    }

    /// The same rule names come back from the candidate set as from the
    /// confirmed one, so filling a slot later cannot change a refusal quietly.
    #[test]
    fn the_refusal_names_the_same_rules_under_both_rule_sets(count in 0usize..=12) {
        let tree = tree_with_members(count, RefNo::new(13_244, 48_289), Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);
        let Some(source) = catalogue::source() else { return Ok(()) };
        let confirmed = RuleSet::confirmed();
        let composer = ChainComposer::new(confirmed);
        let pick = CandidatePick::default();
        let alone = RuleSet::candidates_alone(&pick);
        let from_alone = BranchGeometry::new(&alone, &source, &composer)
            .segments(&tree, OWNER)
            .expect_err("no candidate answers a branch rule when nothing is confirmed");
        let names = |error: &BranchGeometryError| match error {
            BranchGeometryError::NeedsUnconfirmed(rules) => rules.clone(),
            other => panic!("unexpected refusal: {other}"),
        };
        prop_assert_eq!(names(&from_alone), SEGMENT_RULES.to_vec());

        let expected_pending: Vec<RuleId> = SEGMENT_RULES
            .iter()
            .copied()
            .filter(|id| confirmed.state(*id) == e3d_io::core_rules::SlotState::Pending)
            .collect();
        if !expected_pending.is_empty() {
            let from_confirmed = BranchGeometry::new(confirmed, &source, &composer)
                .segments(&tree, OWNER)
                .expect_err("some branch rules are still pending");
            let candidates = RuleSet::candidates(&pick);
            let from_candidates = BranchGeometry::new(&candidates, &source, &composer)
                .segments(&tree, OWNER)
                .expect_err("default pick leaves pending slots pending");
            prop_assert_eq!(names(&from_confirmed), names(&from_candidates));
            prop_assert_eq!(names(&from_confirmed), expected_pending);
        }
    }
}

// --- Property 4 ------------------------------------------------------------

/// A reader over the pinned catalogue, with its design side able to name
/// attributes.
fn pinned_reader<'r>(
    rules: &'r RuleSet,
    source: &'r CatalogueSource,
    composer: &'r dyn FrameComposer,
    templates: &'r RefCell<TemplateProvider>,
) -> BranchGeometry<'r> {
    BranchGeometry::new(rules, source, composer).with_templates(templates)
}

#[test]
fn a_reference_into_an_unmounted_database_is_a_refusal_that_names_it() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, _| true) else {
        return;
    };
    // `word0` 7320 is database 7320, which nobody mounts here.
    let elsewhere = RefNo::new(7320, 12_345);
    let tree = tree_with_members(1, pinned.spec, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN)
        .with_spec(MEMBERS[0], elsewhere);

    let error = reader
        .p_point(&tree, MEMBERS[0], 1)
        .expect_err("an unmounted database is not an answer");
    match error {
        BranchGeometryError::Catalogue(breakage) => {
            assert_eq!(breakage.element, MEMBERS[0]);
            assert_eq!(breakage.attr, "SPRE");
            assert_eq!(breakage.value, elsewhere);
            assert_eq!(
                breakage.cause,
                e3d_io::spatial::branch::CatalogueBreak::NotMounted { dbno: 7320 }
            );
        }
        other => panic!("unexpected refusal: {other}"),
    }

    // The same call through `segments` refuses the whole tree.
    assert!(matches!(
        reader.segments(&tree, OWNER),
        Err(BranchGeometryError::NeedsUnconfirmed(_) | BranchGeometryError::Catalogue(_))
    ));
}

#[test]
fn a_reference_to_an_absent_element_is_a_refusal_that_names_it() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, _| true) else {
        return;
    };
    // Database 5052 is mounted; this refno is not in it.
    let absent = RefNo::new(13_244, 0x7FFF_FFF0);
    let tree = tree_with_members(1, pinned.spec, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN)
        .with_spec(MEMBERS[0], absent);

    match reader.p_point(&tree, MEMBERS[0], 1) {
        Err(BranchGeometryError::Catalogue(breakage)) => {
            assert_eq!(breakage.attr, "SPRE");
            assert_eq!(breakage.value, absent);
            assert_eq!(
                breakage.cause,
                e3d_io::spatial::branch::CatalogueBreak::NoSuchElement { refno: absent }
            );
        }
        other => panic!("unexpected answer: {other:?}"),
    }
}

#[test]
fn a_chain_that_breaks_at_its_first_hop_is_a_refusal_that_names_the_attribute() {
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    // A member with no `SPRE` at all: the chain breaks on its own first hop.
    let tree = BranchTree::with_owners(Pose::ORIGIN, Pose::ORIGIN)
        .owner(OWNER, "BRAN", Pose::ORIGIN)
        .member(MEMBERS[0], "FTUB", OWNER, RefNo::new(13_244, 48_289), 1, 2)
        .with_attribute(
            MEMBERS[0],
            "SPRE",
            e3d_io::record::descriptor::DescriptorValue::Unset,
        );

    match reader.p_point(&tree, MEMBERS[0], 1) {
        Err(BranchGeometryError::Catalogue(breakage)) => {
            assert_eq!(breakage.element, MEMBERS[0]);
            assert_eq!(breakage.attr, "SPRE");
            assert!(matches!(
                breakage.cause,
                e3d_io::spatial::branch::CatalogueBreak::BrokenLink { at, attr }
                    if at == MEMBERS[0] && attr == "SPRE"
            ));
        }
        other => panic!("unexpected answer: {other:?}"),
    }
}

#[test]
fn a_point_the_set_does_not_hold_is_a_refusal_and_not_a_guess() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, _| true) else {
        return;
    };
    let missing = pinned
        .numbers
        .iter()
        .max()
        .copied()
        .unwrap_or(0)
        .saturating_add(1000);
    let tree = tree_with_members(1, pinned.spec, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);

    match reader.p_point(&tree, MEMBERS[0], missing) {
        Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
            assert_ne!(at, RefNo::new(0, 0), "the refusal names the point set");
            assert_eq!(attr, format!("NUMB={missing}"));
            assert!(!text.is_empty(), "the refusal says what the set does hold");
        }
        other => panic!("unexpected answer: {other:?}"),
    }
}

/// A point whose `PBOR` is a formula this environment cannot work out is a
/// refusal, not a P point with a zero bore (requirement 2.6).
///
/// The corpus writes the bore as `PARAM 1` (`src/db_param_env.rs`'s header
/// measures 115 of them), and `PARAM n` asks the catalogue component's `PARA`.
/// A component with no `PARA` therefore cannot answer, and the point it defines
/// used to come back as a whole P point whose `bore_mm` was 0 — a diameter a
/// writer would have handed to a TubeSpec. The component here is a real one
/// from `ams5052_0001` (`13244/51037`, a `CATE` with no `PARA`) whose `PTAX`
/// point carries exactly that formula, so the input is the corpus' own.
#[test]
fn a_point_whose_bore_formula_does_not_resolve_is_a_refusal_and_not_a_zero() {
    let Some(source) = catalogue::source() else {
        return;
    };
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    // `CATE 13244/51037` in `ams5052_0001`: a point set of `PTAX#1` and
    // `PTCA#30`, no `PARA`, and `PBOR = PARAM 1` on the `PTAX`.
    let spec = RefNo::new(13_244, 51_037);
    let boreless = RefNo::new(13_244, 51_050);
    let tree = tree_with_members(1, spec, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);

    match reader.p_point(&tree, MEMBERS[0], 1) {
        Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
            assert_eq!(at, boreless, "the refusal names the point element");
            assert_eq!(attr, "PBOR", "the refusal names the attribute");
            assert!(
                text.contains("PARAM 1"),
                "the refusal prints the formula E3D would: {text}"
            );
        }
        other => panic!("a bore formula that does not resolve answered {other:?}"),
    }

    // The whole set refuses too: one unresolvable point is not dropped from a
    // partial answer.
    assert!(
        matches!(
            reader.p_points(&tree, MEMBERS[0]),
            Err(BranchGeometryError::Unevaluable { attr, .. }) if attr == "PBOR"
        ),
        "the whole point set refuses with the same attribute"
    );

    // A point of the same component whose bore *does* resolve still answers,
    // so the refusal is about the formula and not about the component.
    let point = reader
        .p_point(&tree, MEMBERS[0], 30)
        .expect("the PTCA point of the same set resolves");
    assert_eq!(point.bore_mm.to_bits(), 0.0f64.to_bits());
}

/// A point whose position needs the tube's outside diameter is a refusal when
/// the design side cannot reach the tube, not a point placed with a stand-in
/// (requirement 2.6).
///
/// `ATTRIB RPRO PLOD` reads the design table's `PLOD` row, and that row is
/// `( ATTRIB POD )`: the leave tube's outside diameter, found by walking the
/// design element's `LSTU` or `COMPRE` to a catalogue component. When the walk
/// breaks, `POD` answers 0 and the environment keeps the miss. That 0 is E3D's
/// own answer for a catalogue outside the MDB. A design side that reads one
/// database cannot follow the `LSTU` out of it, so here the 0 would be this
/// reader's reach passed off as E3D's value, and the point would land on the
/// member's origin.
///
/// The component is the corpus' own: `SCOM /AN02-12.300` (`15512/4390`) of the
/// MDS support catalogue `acp7320_0001`, where 2 604 point formulas name
/// `RPRO PLOD`. Its point 10 (`15512/23009`) is
/// `PDIS = ( 0.5 * ATTRIB RPRO PLOD )`; its point 1 (`15512/23005`) is
/// `PDIS = 0` with `PBOR = PARAM 1`, and asks for no tube.
///
/// The member's `LSTU` is the one thing the design side has to hold, and the
/// tree is synthetic, so the test gives it one: a reference into a catalogue
/// database, which is where every real member's leave tube lives.
#[test]
fn a_point_that_needs_an_unreachable_tube_is_a_refusal_and_not_a_stand_in() {
    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    if common::missing(&[ACP7320, common::ATTLIB, common::DESVIR]) {
        return;
    }
    let schema = e3d_io::schema::SchemaPack::open_version(e3d_io::schema::bundled_schema_root(), "e3d31")
        .expect("the shipped schema pack opens");
    let mut source = CatalogueSource::new(&schema).expect("the source opens");
    source
        .mount(std::path::Path::new(ACP7320))
        .expect("the MDS support catalogue mounts");
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    let component = RefNo::new(15_512, 4_390);
    let needs_the_tube = RefNo::new(15_512, 23_009);
    let leave_tube = RefNo::new(13_244, 48_289);
    let bare = tree_with_members(1, component, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);
    let tree = bare
        .clone()
        .with_attribute(MEMBERS[0], "LSTU", DescriptorValue::RefNo(leave_tube));

    match reader.p_point(&tree, MEMBERS[0], 10) {
        Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
            assert_eq!(at, needs_the_tube, "the refusal names the point element");
            assert_eq!(attr, "PDIS", "the refusal names the attribute");
            assert!(
                text.contains("POD") && text.contains("LSTU") && text.contains(&leave_tube.to_string()),
                "the refusal says what could not be read and where the walk stopped: {text}"
            );
        }
        other => panic!("a point that needs the tube answered {other:?}"),
    }

    // A member with no leave tube at all is refused as well. That miss is
    // decided inside the design database, but the stand-in for it is E3D's
    // answer only for the nouns `db_param_env` has measured, and a branch
    // holds others.
    match reader.p_point(&bare, MEMBERS[0], 10) {
        Err(BranchGeometryError::Unevaluable { at, attr, text }) => {
            assert_eq!((at, attr.as_str()), (needs_the_tube, "PDIS"));
            assert!(text.contains("POD"), "{text}");
        }
        other => panic!("a point that needs the tube answered {other:?}"),
    }

    // A point of the same set that asks for no tube still answers, so the
    // refusal is about the formula and not about the component.
    let point = reader
        .p_point(&tree, MEMBERS[0], 1)
        .expect("point 1 asks for no tube");
    assert_eq!(point.bore_mm.to_bits(), 300.0f64.to_bits(), "PBOR = PARAM 1 of PARA [300, 324, ...]");
}

#[test]
fn a_point_whose_leave_tube_resolves_through_mounted_catalogue_evaluates_pod() {
    const ACP7320: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001";
    let ams5052 = std::path::Path::new(common::catalogue::AMS_DIR).join("ams5052_0001");
    if common::missing(&[ACP7320, &ams5052.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
        return;
    }
    let schema = e3d_io::schema::SchemaPack::open_version(e3d_io::schema::bundled_schema_root(), "e3d31")
        .expect("the shipped schema pack opens");
    let mut source = CatalogueSource::new(&schema).expect("the source opens");
    source
        .mount(std::path::Path::new(ACP7320))
        .expect("the MDS support catalogue mounts");
    source
        .mount(&ams5052)
        .expect("ams5052 mounts so LSTU resolves");
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    // `13244/108774` in `ams5052_0001` has `PARA[2] = 21.3` mm, so
    // `SCOM /AN02-12.300` point 10 (`PDIS = 0.5 * ATTRIB RPRO PLOD`) resolves
    // across `StateDesignHost::with_catalogue` to `10.65` mm (`[-10.65, 0, 0]`).
    let component = RefNo::new(15_512, 4_390);
    let leave_tube = RefNo::new(13_244, 108_774);
    let tree = tree_with_members(1, component, Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN)
        .with_attribute(MEMBERS[0], "LSTU", DescriptorValue::RefNo(leave_tube));

    let p10 = reader
        .p_point(&tree, MEMBERS[0], 10)
        .expect("mounted leave_tube resolves POD without stand-in miss");
    let dist = (p10.position_mm[0].powi(2)
        + p10.position_mm[1].powi(2)
        + p10.position_mm[2].powi(2))
    .sqrt();
    assert!(
        (dist - 10.65).abs() < 1e-6,
        "expected PDIS = 0.5 * 21.3 = 10.65 mm, got {dist} ({:?})",
        p10.position_mm
    );
}

#[test]
fn ptmi_point_resolves_cartesian_position_and_paxi_direction() {
    let Some(source) = catalogue::source() else {
        return;
    };
    let ams7999 = common::write_fixture::copy_source(common::corpus::AMS7999);
    if common::missing(&[&ams7999.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
        return;
    }
    let attlib = e3d_attlib::AttlibData::parse_file(common::ATTLIB).expect("attlib parses");
    let state_templates =
        TemplateProvider::open(common::DESVIR, Some(0x000B_0692)).expect("desvir opens");
    let state = e3d_io::spatial::state::ReadState::open(
        &ams7999,
        e3d_io::session::SessionSelector::Latest,
        attlib,
        state_templates,
    )
    .expect("ams7999 opens");
    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = pinned_reader(rules, &source, &composer, &templates);

    // `24383/73933` (`TEE` in `ams7999_0001`) has a `PTMI` point (`13245/519885`
    // in `ams5053_0001`) whose template carries `PX`, `PY`, `PZ` and `PAXI`.
    let points = reader
        .p_points(&state, RefNo::new(24_383, 73_933))
        .expect("PTMI point resolves PX/PY/PZ and PAXI direction");
    assert!(!points.is_empty());
    for pt in &points {
        let len = (pt.direction[0].powi(2)
            + pt.direction[1].powi(2)
            + pt.direction[2].powi(2))
        .sqrt();
        assert!((len - 1.0).abs() < 1e-6, "unit direction on {:?}", pt);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// A caller that asks about the wrong element gets the role refusal, and
    /// never a P point: requirement 2.7.
    #[test]
    fn a_non_member_is_refused_and_a_non_owner_is_refused(
        count in 0usize..=12,
        noun in prop::sample::select(vec!["BOX", "SITE", "ZONE", "FTUB", "ATTA"]),
    ) {
        let tree = tree_with_members(count, RefNo::new(13_244, 48_289), Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN);
        let Some(source) = catalogue::source() else { return Ok(()) };
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &source, &composer);

        // The SITE has no Branch_Owner over it, so it is not a member.
        let stray_refno = RefNo::new(24_384, 90_900);
        let stray = tree
            .clone()
            .member(
                stray_refno,
                noun,
                common::branch_state::SITE,
                RefNo::new(13_244, 48_289),
                1,
                2,
            );
        match reader.p_point(&stray, stray_refno, 1) {
            Err(BranchGeometryError::NotBranchMember { refno, noun: seen }) => {
                prop_assert_eq!(refno, stray_refno);
                prop_assert_eq!(seen, e3d_attlib::db1_hash(noun));
            }
            other => prop_assert!(false, "unexpected answer: {other:?}"),
        }

        // A member is not a Branch_Owner, so its segments are refused.
        if count > 0 {
            match reader.segments(&tree, MEMBERS[0]) {
                Err(BranchGeometryError::NotBranchOwner { refno, noun: seen }) => {
                    prop_assert_eq!(refno, MEMBERS[0]);
                    prop_assert_eq!(seen, tree.noun_of(MEMBERS[0]).expect("the member exists"));
                }
                other => prop_assert!(false, "unexpected answer: {other:?}"),
            }
        }
    }

    /// A state that cannot list an owner's members refuses the walk rather than
    /// returning the head alone: half a tree is not an answer (requirement 2.2).
    #[test]
    fn an_owner_whose_members_cannot_be_listed_is_refused(count in 0usize..=12) {
        let tree = tree_with_members(count, RefNo::new(13_244, 48_289), Pose::ORIGIN, Pose::ORIGIN, Pose::ORIGIN)
            .unlisted(OWNER);
        let Some(source) = catalogue::source() else { return Ok(()) };
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let reader = BranchGeometry::new(rules, &source, &composer);

        match reader.walk_order(&tree, OWNER) {
            Err(BranchGeometryError::MembersUnlisted { refno }) => prop_assert_eq!(refno, OWNER),
            other => prop_assert!(false, "unexpected answer: {other:?}"),
        }
    }
}
