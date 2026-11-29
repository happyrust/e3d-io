//! Property 9: one catalogue break takes its element and the neighbour that
//! reads its P point (`.kiro/specs/write-path-phase-4-branch-spamap`,
//! requirement 3.9, `design.md`'s Property 9).
//!
//! The tree is synthetic ([`common::branch_state`]) and every member's `SPRE`
//! is a reference the pinned catalogue really resolves, so the baseline is a
//! tree with no break at all. One member's reference is then made unreachable
//! in each of the three ways `CatalogueBreak` names — a database nobody
//! mounted, a mounted database that does not hold the element, and a mount
//! taken away — and the answer is held to three things:
//!
//! * the elements that answer `MissingInput(Catalogue)` are exactly the broken
//!   element and the one neighbour after it in `MPBXBR`'s order, the element
//!   whose segment reads the broken element's `P_Point` as its previous point;
//! * each of them names the same missing input — the reference attribute, the
//!   value and the break — and never `NeedsUnconfirmed`, never a partial k set;
//! * every other element of the tree answers in `T′` what it answered in `T`.
//!
//! The baseline's own answers are `NeedsUnconfirmed`: the segment half of the
//! codec refuses until `spamap.branch.tube_condition` is confirmed, so the
//! "complete entries" half of Property 9 is what the module tests in
//! `src/spatial/branch/codec.rs` pin from a made-up fact list
//! (`a_catalogue_break_takes_only_its_heir`, and the property test
//! `a_break_takes_its_element_and_one_neighbour`). What this file adds is the
//! same scope measured through `encode_tree` over a real catalogue.

mod common;

use std::path::Path;

use e3d_io::core_rules::RuleSet;
use e3d_io::refno::RefNo;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::aabb::ChainComposer;
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::branch::codec::{
    BranchCodec, BranchElementOutcome, BranchEncoded, BranchMissing,
};
use e3d_io::spatial::branch::{CatalogueBreak, CatalogueUnreachable};
use e3d_io::spatial::state::ReadState;

use common::branch_state::{BranchTree, Pose};
use common::catalogue;

/// The Branch_Owner every synthetic tree hangs its members under.
const OWNER: RefNo = RefNo::new(24_384, 90_100);

/// The members a synthetic tree gives it, in file order.
const MEMBERS: [RefNo; 4] = [
    RefNo::new(24_384, 90_101),
    RefNo::new(24_384, 90_102),
    RefNo::new(24_384, 90_103),
    RefNo::new(24_384, 90_104),
];

/// A database number nobody mounts: `word0` 7320 is not one of the four the
/// fixture set mounts, so a reference into it is `NotMounted`.
const UNMOUNTED: RefNo = RefNo::new(7320, 12_345);

/// The four catalogues the fixture set names, in mount order.
const MOUNTED_DBS: [&str; 4] = [
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams7351_0001",
];

/// The design-side state and the catalogue a case reads, or `None` after the
/// fixtures reported themselves absent.
struct Fixture {
    state: ReadState,
    source: CatalogueSource,
}

fn fixture() -> Option<Fixture> {
    let state = catalogue::pinned_state()?;
    let source = catalogue::source()?;
    Some(Fixture { state, source })
}

/// A member's spec, point numbers and the tree they build.
struct Pinned {
    spec: RefNo,
    arri: i32,
    leav: i32,
    tree: BranchTree,
}

/// A tree of `specs.len()` members, each pointed at the spec and point numbers
/// it names, in file order.
fn tree_with(specs: &[(RefNo, i32, i32)]) -> BranchTree {
    let mut tree =
        BranchTree::with_owners(Pose::ORIGIN, Pose::ORIGIN).owner(OWNER, "BRAN", Pose::ORIGIN);
    for (member, (spec, arri, leav)) in MEMBERS.iter().zip(specs) {
        tree = tree.member(*member, "FTUB", OWNER, *spec, *arri, *leav);
    }
    tree
}

/// A tree of four members whose `SPRE` really resolves, or `None` when the
/// fixtures are absent or hold no such member.
///
/// `want` filters on the member's spec, so a case can ask for one in a
/// particular database as easily as for any.
fn pinned_tree(fixture: &Fixture, want: impl Fn(RefNo) -> bool) -> Option<Pinned> {
    let pinned = catalogue::pinned_member(&fixture.state, &fixture.source, |_, _, spec| {
        want(spec) && !catalogue::point_set(&fixture.source, spec).0.is_empty()
    })?;
    let arri = pinned.arri.unwrap_or(1);
    let leav = pinned.leav.unwrap_or(2);
    let specs = vec![(pinned.spec, arri, leav); MEMBERS.len()];
    Some(Pinned {
        spec: pinned.spec,
        arri,
        leav,
        tree: tree_with(&specs),
    })
}

fn encode(tree: &BranchTree, source: &CatalogueSource) -> BranchEncoded {
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let templates = catalogue::templates();
    let codec = BranchCodec::new(rules, source, &composer).with_templates(&templates);
    let given_box = e3d_io::spatial::WorldAabb::from_mm([0.0, 0.0, 0.0, 100.0, 100.0, 100.0])
        .expect("a valid box");
    codec
        .encode_tree(tree, OWNER, &|_| Some(given_box))
        .expect("the tree walks")
}

/// The elements that answer `MissingInput(Catalogue)`, in the tree's order.
fn broken_elements(encoded: &BranchEncoded) -> Vec<RefNo> {
    encoded
        .order
        .iter()
        .copied()
        .filter(|element| {
            matches!(
                encoded.elements.get(element),
                Some(BranchElementOutcome::MissingInput(
                    BranchMissing::Catalogue(_)
                ))
            )
        })
        .collect()
}

/// The element one step after `element` in `MPBXBR`'s order: the one whose
/// segment reads `element`'s `P_Point` as its previous point.
fn heir_of(encoded: &BranchEncoded, element: RefNo) -> Option<RefNo> {
    let at = encoded
        .order
        .iter()
        .position(|candidate| *candidate == element)
        .expect("the element is in the tree's order");
    encoded.order.get(at + 1).copied()
}

/// Property 9's three clauses, for one planted break: the scope, the answer,
/// and the rest of the tree untouched.
fn assert_one_break(
    before: &BranchEncoded,
    after: &BranchEncoded,
    broken: RefNo,
    expected: &CatalogueUnreachable,
) {
    let mut affected = broken_elements(after);
    affected.sort_unstable();
    let mut want = vec![broken];
    if let Some(heir) = heir_of(after, broken) {
        want.push(heir);
    }
    want.sort_unstable();
    assert_eq!(
        affected, want,
        "the break takes exactly {broken} and the neighbour that reads its P_Point"
    );

    for element in &want {
        match after.elements.get(element) {
            Some(BranchElementOutcome::MissingInput(BranchMissing::Catalogue(unreachable))) => {
                assert_eq!(
                    unreachable, expected,
                    "{element}: the missing input names the reference that broke"
                );
            }
            other => panic!("{element}: expected the catalogue break, got {other:?}"),
        }
    }

    for element in &after.order {
        if want.contains(element) {
            continue;
        }
        assert_eq!(
            after.elements.get(element),
            before.elements.get(element),
            "{element} must answer in T′ what it answered in T"
        );
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 9: 单个目录断点只影响
// 它与用到它 P 点的邻元素
#[test]
fn a_reference_into_a_database_nobody_mounted_takes_one_element_and_one_neighbour() {
    let Some(fixture) = fixture() else { return };
    let Some(pinned) = pinned_tree(&fixture, |_| true) else {
        return;
    };
    let before = encode(&pinned.tree, &fixture.source);
    assert!(
        broken_elements(&before).is_empty(),
        "the baseline tree is reachable: {:?}",
        broken_elements(&before)
    );

    // The second member's spec reference moves to a database nobody mounts.
    let tree = pinned.tree.clone().with_spec(MEMBERS[1], UNMOUNTED);
    let after = encode(&tree, &fixture.source);

    let expected = CatalogueUnreachable {
        element: MEMBERS[1],
        attr: "SPRE",
        value: UNMOUNTED,
        cause: CatalogueBreak::NotMounted { dbno: 7320 },
    };
    assert_one_break(&before, &after, MEMBERS[1], &expected);

    // The break is one hop, not the whole tail: the order is tail first, so
    // the members before MEMBERS[1] in file order are untouched.
    assert!(
        after
            .order
            .iter()
            .position(|element| *element == MEMBERS[1])
            == Some(2),
        "the order is tail first: {:?}",
        after.order
    );
    for element in [MEMBERS[2], MEMBERS[3], OWNER] {
        assert!(
            !broken_elements(&after).contains(&element),
            "{element} does not read the broken element's P_Point"
        );
    }
}

#[test]
fn a_reference_to_an_element_its_database_does_not_hold_takes_the_same_scope() {
    let Some(fixture) = fixture() else { return };
    let Some(pinned) = pinned_tree(&fixture, |_| true) else {
        return;
    };
    let before = encode(&pinned.tree, &fixture.source);

    // Database 5052 is mounted; this refno is not in it.
    let absent = RefNo::new(13_244, 0x7FFF_FFF0);
    let tree = pinned.tree.clone().with_spec(MEMBERS[2], absent);
    let after = encode(&tree, &fixture.source);

    let expected = CatalogueUnreachable {
        element: MEMBERS[2],
        attr: "SPRE",
        value: absent,
        cause: CatalogueBreak::NoSuchElement { refno: absent },
    };
    assert_one_break(&before, &after, MEMBERS[2], &expected);
}

#[test]
fn taking_a_mount_away_takes_the_same_scope_as_a_reference_into_it() {
    let Some(fixture) = fixture() else { return };
    // One member whose spec sits in 5053, and three whose spec sits in another
    // mounted database: taking 5053 away is a break at one element, not four.
    let Some(odd) = pinned_tree(&fixture, |spec| spec.dbno() == 5053) else {
        return;
    };
    let Some(common) = pinned_tree(&fixture, |spec| spec.dbno() == 5052) else {
        return;
    };
    // The first member reaches 5053; the other three reach 5052, which stays
    // mounted, so taking 5053 away is a break at one element rather than four.
    let mut specs = vec![(odd.spec, odd.arri, odd.leav)];
    specs.extend(std::iter::repeat_n(
        (common.spec, common.arri, common.leav),
        MEMBERS.len() - 1,
    ));
    let tree = tree_with(&specs);
    let before = encode(&tree, &fixture.source);
    assert!(
        broken_elements(&before).is_empty(),
        "the baseline tree is reachable: {:?}",
        broken_elements(&before)
    );

    // The same four databases minus 5053: the mount is taken away rather than
    // the reference moved.
    let schema = SchemaPack::open_version(bundled_schema_root(), "e3d31")
        .expect("the shipped schema pack opens");
    let mut partial = CatalogueSource::new(&schema).expect("a source from the shipped pack");
    for name in MOUNTED_DBS.iter().filter(|name| **name != "ams5053_0001") {
        partial
            .mount(Path::new(catalogue::AMS_DIR).join(name))
            .expect("the named catalogue mounts");
    }
    assert_eq!(partial.mounts().len(), MOUNTED_DBS.len() - 1);

    let after = encode(&tree, &partial);
    let expected = CatalogueUnreachable {
        element: MEMBERS[0],
        attr: "SPRE",
        value: odd.spec,
        cause: CatalogueBreak::NotMounted { dbno: 5053 },
    };
    assert_one_break(&before, &after, MEMBERS[0], &expected);
    let _ = (odd.arri, odd.leav);
}

#[test]
fn the_baseline_answers_every_element_before_any_break_is_planted() {
    let Some(fixture) = fixture() else { return };
    let Some(pinned) = pinned_tree(&fixture, |_| true) else {
        return;
    };
    let encoded = encode(&pinned.tree, &fixture.source);

    // Requirement 3.11 and the walk's order, held on a tree no break touches.
    assert_eq!(encoded.order.len(), MEMBERS.len() + 1);
    assert_eq!(encoded.order.last(), Some(&OWNER));
    let mut tail_first: Vec<RefNo> = MEMBERS.iter().rev().copied().collect();
    tail_first.push(OWNER);
    assert_eq!(encoded.order, tail_first);

    // Every element answers exactly one of the three ways, and none of them is
    // a partial k set: the answer is the whole element's.
    for element in &encoded.order {
        match encoded
            .elements
            .get(element)
            .expect("every element answered")
        {
            BranchElementOutcome::Entries { by_k, .. } => {
                let expected = if *element == OWNER { 1 } else { 2 };
                assert_eq!(by_k.len(), expected, "{element}: a partial k set");
            }
            BranchElementOutcome::NeedsUnconfirmed(ids) => {
                assert!(!ids.is_empty(), "{element}: an empty pending list");
            }
            BranchElementOutcome::MissingInput(missing) => {
                panic!("{element}: no break is planted, yet the answer is {missing:?}");
            }
            // `BranchElementOutcome` is `#[non_exhaustive]`: a variant added
            // later is a new answer, not a passing one.
            other => panic!("{element}: unexpected answer {other:?}"),
        }
    }
}
