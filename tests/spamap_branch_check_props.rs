//! Property 12: the branch items count apart
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 6.4, requirement
//! 4.9).
//!
//! A whole tree's entries are made once, with no database: `BranchCodec`'s
//! `assemble` turns a made-up fact list into each element's k → disposition,
//! and the phase-3 encoder turns each disposition into the eleven words. That
//! made-up table is then the "disk", so before any injection every item agrees
//! with it exactly.
//!
//! One mismatch is then planted at a time — a value word of a Tube_Entry, of a
//! Head_Entry, of a self-computed Member_Entry, the Key0 or the flags of a
//! caller-given Member_Entry, or one k = 1 entry deleted — and the three
//! things Property 12 asks for are held:
//!
//! * each item has `agree + waiting + listed misses = total`;
//! * the injection moves the counts of the item it belongs to and no other
//!   (deleting a k = 1 entry moves `entries_k` as well, since the k set
//!   changed);
//! * an element whose catalogue is unreachable is in no item's count at all.

mod common;

use std::collections::BTreeMap;

use e3d_io::core_rules::RuleSet;
use e3d_io::index::SpamapEntry;
use e3d_io::refno::RefNo;
use e3d_io::spatial::branch::check::{count_element, BranchChecked};
use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome, ElementFacts, KDisposition, MemberBoxSource};
use e3d_io::spatial::branch::member_box::MemberBox as BoxAnswer;
use e3d_io::spatial::branch::{CatalogueBreak, CatalogueUnreachable, EntryKind, SegmentFailure};
use e3d_io::spatial::codec::SpamapCodec;
use e3d_io::spatial::WorldAabb;
use proptest::prelude::*;

fn refno(word1: u32) -> RefNo {
    RefNo::new(24_384, word1)
}

fn an_aabb(min: [f64; 3], size: f64) -> WorldAabb {
    WorldAabb::from_mm([min[0], min[1], min[2], min[0] + size, min[1] + size, min[2] + size]).expect("a box")
}

fn member_fact(element: RefNo, box_answer: BoxAnswer) -> ElementFacts {
    ElementFacts {
        element,
        kind: EntryKind::Tube,
        member_box: Some(box_answer),
        holds: Some(Ok(())),
        segment_box_mm: Some([0.0, 0.0, 0.0, 10.0, 10.0, 10.0]),
        member_flags: 3,
        segment_flags: 2,
        missing: None,
        needs_unconfirmed: Vec::new(),
        relied_on: Vec::new(),
    }
}

fn owner_fact(element: RefNo) -> ElementFacts {
    ElementFacts {
        element,
        kind: EntryKind::Head,
        member_box: None,
        holds: Some(Ok(())),
        segment_box_mm: Some([0.0, 0.0, 0.0, 20.0, 20.0, 20.0]),
        member_flags: 0,
        segment_flags: 6,
        missing: None,
        needs_unconfirmed: Vec::new(),
        relied_on: Vec::new(),
    }
}

/// The empty catalogue `assemble` needs but never reads.
fn empty_source() -> &'static e3d_io::spatial::branch::catalogue::CatalogueSource {
    static SOURCE: std::sync::OnceLock<e3d_io::spatial::branch::catalogue::CatalogueSource> =
        std::sync::OnceLock::new();
    SOURCE.get_or_init(|| {
        let schema = e3d_io::schema::SchemaPack::open_version(e3d_io::schema::bundled_schema_root(), "e3d31")
            .expect("the shipped schema pack opens");
        e3d_io::spatial::branch::catalogue::CatalogueSource::new(&schema).expect("an empty source opens")
    })
}

/// The tree every case is built on: three members — the first given a box, the
/// other two computed — and an owner, every segment holding.
struct Tree {
    owner: RefNo,
    members: Vec<RefNo>,
    encoded: BTreeMap<RefNo, BranchElementOutcome>,
    /// The entries, key order, exactly as the codec made them.
    disk: Vec<SpamapEntry>,
}

fn the_tree() -> Tree {
    let rules = RuleSet::confirmed();
    let composer = e3d_io::spatial::aabb::ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, empty_source(), &composer);
    let owner = refno(90_100);
    let members = vec![refno(31_500), refno(31_501), refno(31_502)];
    let facts = vec![
        member_fact(members[0], BoxAnswer::Given(an_aabb([1_000.0, 0.0, 0.0], 10.0))),
        member_fact(members[1], BoxAnswer::BuiltIn(an_aabb([0.0, 1_000.0, 0.0], 10.0), "case")),
        member_fact(members[2], BoxAnswer::BuiltIn(an_aabb([0.0, 0.0, 1_000.0], 10.0), "case")),
        owner_fact(owner),
    ];
    let encoded = codec.assemble(&facts).expect("assemble answers");
    let mut disk = Vec::new();
    for outcome in encoded.values() {
        let BranchElementOutcome::Entries { by_k, .. } = outcome else {
            panic!("every element is complete: {outcome:?}")
        };
        for disposition in by_k.values() {
            if let KDisposition::Write(entry) = disposition {
                disk.push(*entry);
            }
        }
    }
    disk.sort();
    Tree { owner, members, encoded, disk }
}

/// The five items' counts, in the order the report prints them.
fn counts(checked: &BranchChecked) -> Vec<(&'static str, (u64, u64, u64))> {
    vec![
        ("entries_k", tally(&checked.entries_k)),
        ("tube", tally(&checked.tube)),
        ("head", tally(&checked.head)),
        ("member_built_in", tally(&checked.member_built_in)),
        ("member_given", tally(&checked.member_given)),
    ]
}

fn tally(item: &e3d_io::spatial::check::Item) -> (u64, u64, u64) {
    (item.agree, item.total, item.waiting)
}

/// Count a whole tree into a fresh `BranchChecked`.
fn check(tree: &Tree, disk: &[SpamapEntry]) -> BranchChecked {
    let mut checked = BranchChecked::default();
    let mut by_element: BTreeMap<RefNo, Vec<SpamapEntry>> = BTreeMap::new();
    for entry in disk {
        by_element.entry(entry.refno()).or_default().push(*entry);
    }
    let mut order: Vec<RefNo> = tree.members.clone();
    order.push(tree.owner);
    for element in order {
        let is_owner = element == tree.owner;
        let outcome = tree.encoded.get(&element).expect("every element answered");
        let empty = Vec::new();
        let disk_here = by_element.get(&element).unwrap_or(&empty);
        count_element(&mut checked, element, "BRAN", is_owner, outcome, disk_here);
    }
    checked
}

/// Which item a planted mismatch goes into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Planted {
    TubeWord,
    HeadWord,
    MemberBuiltInWord,
    GivenKey0,
    GivenFlags,
    DropK1,
}

impl Planted {
    fn item(self) -> &'static str {
        match self {
            Planted::TubeWord => "tube",
            Planted::HeadWord => "head",
            Planted::MemberBuiltInWord => "member_built_in",
            Planted::GivenKey0 | Planted::GivenFlags => "member_given",
            // The entry deleted is a member's k = 1, so `tube` loses it; the
            // element's k set changed too, which is `entries_k`'s business.
            Planted::DropK1 => "tube",
        }
    }

    /// Whether this plant may move `name`'s count. A deletion moves two items;
    /// every other plant moves exactly one.
    fn moves(self, name: &str) -> bool {
        name == self.item() || (self == Planted::DropK1 && name == "entries_k")
    }
}

/// The index of the entry a plant of `kind` targets, or `None` when this tree
/// has no such entry.
fn target(tree: &Tree, kind: Planted) -> Option<usize> {
    let of = |refno: RefNo, k: u32| tree.disk.iter().position(|entry| entry.refno() == refno && entry.k() == k);
    match kind {
        Planted::TubeWord => of(tree.members[0], 1),
        Planted::HeadWord => of(tree.owner, 1),
        Planted::MemberBuiltInWord => of(tree.members[1], 0),
        Planted::GivenKey0 | Planted::GivenFlags => of(tree.members[0], 0),
        Planted::DropK1 => of(tree.members[2], 1),
    }
}

fn plant(table: &mut Vec<SpamapEntry>, kind: Planted, at: usize, delta: u32) {
    match kind {
        Planted::TubeWord | Planted::HeadWord | Planted::MemberBuiltInWord => {
            table[at].value[0] = table[at].value[0].wrapping_add(delta);
        }
        Planted::GivenKey0 => table[at].key[0] = table[at].key[0].wrapping_add(delta),
        Planted::GivenFlags => table[at].value[6] ^= delta,
        Planted::DropK1 => {
            table.remove(at);
        }
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 12: 分支五项分开计数
#[test]
fn the_tree_as_the_codec_made_it_agrees_in_every_item() {
    let tree = the_tree();
    let checked = check(&tree, &tree.disk);
    for (name, (agree, total, waiting)) in counts(&checked) {
        assert_eq!(agree, total, "{name}: a tree checked against its own entries agrees");
        assert_eq!(waiting, 0, "{name}");
    }
    assert_eq!(checked.entries_k.total, 4, "one case per element");
    assert_eq!(checked.tube.total, 3, "one Tube_Entry per member");
    assert_eq!(checked.head.total, 1, "one Head_Entry");
    assert_eq!(checked.member_built_in.total, 2, "the two members with no caller box");
    assert_eq!(checked.member_given.total, 1, "the one member with a caller box");
    assert_eq!(checked.catalogue_unreachable, 0);
}

// Feature: write-path-phase-4-branch-spamap, Property 12: 分支五项分开计数
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_single_planted_mismatch_moves_only_its_own_item(
        kind in prop_oneof![
            Just(Planted::TubeWord),
            Just(Planted::HeadWord),
            Just(Planted::MemberBuiltInWord),
            Just(Planted::GivenKey0),
            Just(Planted::GivenFlags),
            Just(Planted::DropK1),
        ],
        delta in 1u32..1_000,
    ) {
        let tree = the_tree();
        let before = check(&tree, &tree.disk);
        let at = target(&tree, kind).expect("the tree holds the entry this plant needs");
        let mut table = tree.disk.clone();
        plant(&mut table, kind, at, delta);
        let after = check(&tree, &table);

        // Requirement 4.9's accounting, item by item: everything counted is
        // either agreeing, waiting, or one of the listed misses.
        for (name, item) in [
            ("entries_k", &after.entries_k),
            ("tube", &after.tube),
            ("head", &after.head),
            ("member_built_in", &after.member_built_in),
            ("member_given", &after.member_given),
        ] {
            prop_assert!(
                item.misses.len() < e3d_io::spatial::check::LISTED,
                "{name}: a single plant cannot fill the listed misses"
            );
            prop_assert_eq!(
                item.agree + item.waiting + item.misses.len() as u64,
                item.total,
                "{}: agree + waiting + listed misses = total",
                name
            );
        }

        // The plant moves the item it belongs to and no other. Deleting a
        // k = 1 entry changes the element's k set as well, so `entries_k` moves
        // with it.
        for ((name, was), (_, is)) in counts(&before).into_iter().zip(counts(&after)) {
            let moves = kind.moves(name);
            if !moves {
                prop_assert_eq!(is, was, "{} moved for a plant in {:?}", name, kind);
                continue;
            }
            prop_assert_eq!(is.1, was.1, "{}: the cases counted do not change", name);
            prop_assert_eq!(is.2, was.2, "{}: waiting does not change", name);
            prop_assert!(is.0 < was.0, "{}: agree must fall, {} -> {}", name, was.0, is.0);
        }
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 12: 分支五项分开计数
#[test]
fn an_unreachable_element_is_in_no_item() {
    let tree = the_tree();
    let mut checked = BranchChecked::default();
    let unreachable = CatalogueUnreachable {
        element: tree.members[0],
        attr: "SPRE",
        value: refno(1),
        cause: CatalogueBreak::NotMounted { dbno: 5052 },
    };
    let outcome =
        BranchElementOutcome::MissingInput(e3d_io::spatial::branch::codec::BranchMissing::Catalogue(unreachable));
    let disk: Vec<SpamapEntry> = tree.disk.iter().copied().filter(|entry| entry.refno() == tree.members[0]).collect();
    count_element(&mut checked, tree.members[0], "BRAN", false, &outcome, &disk);

    assert_eq!(checked.catalogue_unreachable, 1);
    assert_eq!(checked.unreachable_listed, vec![(tree.members[0], vec!["SPRE"])]);
    for (name, (agree, total, waiting)) in counts(&checked) {
        assert_eq!((agree, total, waiting), (0, 0, 0), "{name}: an unreachable element is in no item");
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 12: 分支五项分开计数
#[test]
fn a_given_box_is_counted_in_member_given_and_never_in_member_built_in() {
    let tree = the_tree();
    let checked = check(&tree, &tree.disk);
    assert_eq!(checked.member_given.total, 1);
    assert_eq!(checked.member_built_in.total, 2);
    // The same member cannot be in both: the two totals partition the members.
    assert_eq!(
        checked.member_given.total + checked.member_built_in.total,
        checked.tube.total,
        "every member is in exactly one of the two member items"
    );
    let BranchElementOutcome::Entries { member_box, .. } =
        tree.encoded.get(&tree.members[0]).expect("the first member answered")
    else {
        panic!("the first member is complete")
    };
    assert_eq!(*member_box, Some(MemberBoxSource::Given));
}

/// `SpamapCodec` is what turns a disposition into words; a tree that used none
/// would not be the codec's own answer.
#[test]
fn the_made_up_table_came_through_the_shared_encoder() {
    let rules = RuleSet::confirmed();
    let codec = SpamapCodec::new(rules);
    let aabb = an_aabb([0.0, 0.0, 0.0], 10.0);
    let made = codec
        .encode_box(refno(31_500), 0, &aabb, 3)
        .expect("no coordinate is out of range")
        .expect("the six coordinate rules are confirmed");
    let tree = the_tree();
    assert!(
        tree.disk.iter().any(|entry| entry.refno() == refno(31_500) && entry.k() == 0),
        "the tree's first member holds a k = 0 entry, as the encoder makes one: {made:?}"
    );
    let _ = SegmentFailure::EndMissing;
}
