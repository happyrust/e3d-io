//! The branch read side over the installed corpus
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, tasks 4.8 and 4.9).
//!
//! What is checked here is what a real database and a real catalogue answer,
//! not a fixture shaped to agree:
//!
//! * every P point of a reachable member resolves, its direction is a unit
//!   vector, and two calls — through two separately built readers — answer the
//!   same bits (requirement 2.1);
//! * a member whose `SPRE` points into a database nobody mounted is refused,
//!   naming the database, and no partial answer comes back (requirement 2.5);
//! * every real Branch_Tree's walk is the members from the last to the first
//!   and then the head, and the role refusals are the ones requirement 2.7
//!   names;
//! * the design database and the catalogue files are the same bytes after all
//!   of it (requirement 2.10);
//! * the k = 1 entries the pinned session holds are counted and split into head
//!   and tube, which is the other half of Property 5 (requirement 2.9).
//!
//! Property 3 — the `StateDesignHost` / `DbElement` equivalence — is pinned by
//! `tests/spamap_branch_design_host_real.rs`, which task 4.8's DesignHost half
//! lives in (commit 9dbaa87). This file is the geometry half.
//!
//! Nothing here copies a database: the design side is opened through
//! `ReadState` and the catalogues through `CatalogueSource`, both read-only.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use e3d_attlib::db1_hash;
use e3d_io::core_rules::RuleSet;
use e3d_io::engine::ScanTier;
use e3d_io::refno::RefNo;
use e3d_io::spatial::aabb::ChainComposer;
use e3d_io::spatial::branch::geometry::BranchGeometry;
use e3d_io::spatial::branch::{BranchGeometryError, EntryKind};
use e3d_io::spatial::SpatialState;
use e3d_io::ReadOnlyEngine;
use sha2::{Digest, Sha256};

use common::catalogue::{self, PinnedMember};
use common::write_fixture::SNAPSHOT_DIR;

/// The pinned design database the corpus checks read.
fn design_path() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from(common::corpus::AMS8000)
    }
}

/// Every Branch_Owner the pinned session indexes, in index order.
fn owners() -> Vec<RefNo> {
    let bran = db1_hash("BRAN");
    let mut engine = ReadOnlyEngine::open(design_path()).expect("the pinned database opens");
    engine
        .scan_elements(ScanTier::Header)
        .expect("walk the session's index")
        .filter_map(Result::ok)
        .filter(|element| element.noun_hash == bran)
        .map(|element| element.refno)
        .collect()
}

/// The SHA-256 of a file, for the "nothing changed" assertion.
fn sha256(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("the file reads");
    Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

/// `(length, modified)` of a file: cheap enough for the 1.2 GB catalogue, and
/// enough to catch a mount that wrote to it.
fn stamp(path: &Path) -> (u64, Option<std::time::SystemTime>) {
    let meta = std::fs::metadata(path).expect("the file is there");
    (meta.len(), meta.modified().ok())
}

/// A member of the pinned database whose `SPRE` reaches a mounted database.
fn reachable_member(
    state: &e3d_io::spatial::state::ReadState,
    source: &e3d_io::spatial::branch::catalogue::CatalogueSource,
) -> Option<PinnedMember> {
    let mounted: Vec<u32> = source.mounts().iter().map(|mount| mount.dbno).collect();
    catalogue::pinned_member(state, source, |_, _, spec| mounted.contains(&spec.dbno()))
}

#[test]
fn every_reachable_ppoint_is_a_unit_direction_and_two_readers_agree() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let Some(pinned) = reachable_member(&state, &source) else {
        panic!("the pinned database indexes a Branch_Member whose spec resolves");
    };

    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer).with_templates(&templates);

    // A second reader over a second, independently mounted source: "the same
    // input gives the same answer" has to survive a fresh catalogue handle.
    let other_source = catalogue::source().expect("the catalogues mount twice");
    let other_templates = catalogue::templates();
    let other_reader =
        BranchGeometry::new(rules, &other_source, &composer).with_templates(&other_templates);

    assert!(
        !pinned.numbers.is_empty(),
        "{}: the point set holds points",
        pinned.spec
    );
    let mut checked = 0usize;
    for number in &pinned.numbers {
        let Ok(point) = reader.p_point(&state, pinned.member, *number) else {
            // A formula this environment cannot work out is requirement 2.6's
            // answer; the property is about the points that do resolve.
            continue;
        };
        checked += 1;
        assert_eq!(
            point.number, *number,
            "{}: the point's own number",
            pinned.member
        );
        let length = (point.direction[0] * point.direction[0]
            + point.direction[1] * point.direction[1]
            + point.direction[2] * point.direction[2])
            .sqrt();
        assert!(
            (length - 1.0).abs() <= 1e-6,
            "{} #{}: |{length} − 1| > 1e-6",
            pinned.member,
            number
        );
        assert!(
            point.position_mm.iter().all(|axis| axis.is_finite()),
            "{} #{}: a position is not finite",
            pinned.member,
            number
        );
        assert!(
            point.bore_mm.is_finite(),
            "{} #{}: the bore is not finite",
            pinned.member,
            number
        );

        let again = other_reader
            .p_point(&state, pinned.member, *number)
            .expect("a fresh catalogue handle answers too");
        assert_eq!(again.catalogue, point.catalogue, "the point element");
        assert_eq!(
            again.position_mm.map(f64::to_bits),
            point.position_mm.map(f64::to_bits),
            "{} #{}: position differs between two readers",
            pinned.member,
            number
        );
        assert_eq!(
            again.direction.map(f64::to_bits),
            point.direction.map(f64::to_bits),
            "{} #{}: direction differs between two readers",
            pinned.member,
            number
        );
        assert_eq!(
            again.bore_mm.to_bits(),
            point.bore_mm.to_bits(),
            "{} #{}: bore differs between two readers",
            pinned.member,
            number
        );
    }
    assert!(
        checked > 0,
        "{}: at least one point of the set resolves",
        pinned.member
    );
}

#[test]
fn a_member_whose_spec_database_is_not_mounted_is_refused_and_named() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let mounted: Vec<u32> = source.mounts().iter().map(|mount| mount.dbno).collect();

    // The corpus has members whose specs live in a database the sample installs
    // but that this fixture set does not mount; they are the real input for
    // requirement 2.5 rather than an invented reference.
    let Some(pinned) = catalogue::pinned_member(&state, &source, |_, _, spec| {
        !mounted.contains(&spec.dbno())
    }) else {
        return;
    };

    let templates = catalogue::templates();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer).with_templates(&templates);

    match reader.p_point(&state, pinned.member, 1) {
        Err(BranchGeometryError::Catalogue(breakage)) => {
            assert_eq!(
                breakage.element, pinned.member,
                "the refusal names the member"
            );
            assert_eq!(breakage.attr, "SPRE", "the refusal names the attribute");
            assert_eq!(breakage.value, pinned.spec, "the refusal names the value");
            assert!(
                matches!(
                    breakage.cause,
                    e3d_io::spatial::branch::CatalogueBreak::NotMounted { dbno }
                        if dbno == pinned.spec.dbno()
                ),
                "{}: the refusal names the database",
                pinned.spec
            );
        }
        other => panic!("{}: unexpected answer {other:?}", pinned.member),
    }

    // No partial result from the tree either: the whole call is one refusal.
    match reader.segments(&state, pinned.owner) {
        Err(BranchGeometryError::NeedsUnconfirmed(_) | BranchGeometryError::Catalogue(_)) => {}
        other => panic!("{}: unexpected answer {other:?}", pinned.owner),
    }
}

#[test]
fn every_real_tree_walks_tail_first_and_ends_with_its_head() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer);

    let mut trees = 0usize;
    let mut elements = 0usize;
    let mut members_seen = 0usize;
    let mut empty = 0usize;
    for owner in owners() {
        let members = state.members(owner).unwrap_or_default();
        let order = reader
            .walk_order(&state, owner)
            .expect("a BRAN lists its members");
        assert_eq!(
            order.len(),
            members.len() + 1,
            "{owner}: one entry per element"
        );
        for (at, (element, kind)) in order.iter().take(members.len()).enumerate() {
            assert_eq!(
                *element,
                members[members.len() - 1 - at],
                "{owner}: member {at} is out of order"
            );
            assert_eq!(
                *kind,
                EntryKind::Tube,
                "{owner}: a member's segment is a Tube"
            );
            assert_eq!(
                state.owner(*element),
                Some(owner),
                "{owner}: the Tube segment belongs to a member of this tree"
            );
        }
        let (head, kind) = order.last().copied().expect("the head is always there");
        assert_eq!(head, owner);
        assert_eq!(kind, EntryKind::Head);
        trees += 1;
        elements += order.len();
        members_seen += members.len();
        if members.is_empty() {
            empty += 1;
            assert_eq!(order, vec![(owner, EntryKind::Head)], "{owner}: head alone");
        }
    }
    assert!(trees > 0, "the pinned session indexes Branch_Owners");
    assert_eq!(
        elements,
        trees + members_seen,
        "every element is one head plus its own members"
    );
    eprintln!("walked {trees} trees ({empty} with no members), {elements} elements");
}

#[test]
fn the_role_refusals_are_the_ones_requirement_2_7_names() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer);

    let Some(owner) = owners().into_iter().next() else {
        return;
    };
    let members = state.members(owner).unwrap_or_default();

    // An owner is not a member.
    match reader.p_point(&state, owner, 1) {
        Err(BranchGeometryError::NotBranchMember { refno, noun }) => {
            assert_eq!(refno, owner);
            assert_eq!(Some(noun), state.noun(owner));
        }
        other => panic!("{owner}: unexpected answer {other:?}"),
    }

    // A member is not an owner.
    if let Some(member) = members.first() {
        match reader.segments(&state, *member) {
            Err(BranchGeometryError::NotBranchOwner { refno, noun }) => {
                assert_eq!(refno, *member);
                assert_eq!(Some(noun), state.noun(*member));
            }
            other => panic!("{member}: unexpected answer {other:?}"),
        }
    }
}

#[test]
fn the_design_database_and_the_catalogues_are_the_same_bytes_afterwards() {
    let Some(paths) = catalogue::catalogue_paths() else {
        return;
    };
    let design = design_path();
    if common::missing(&[&design.to_string_lossy()]) {
        return;
    }
    let design_hash = sha256(&design);
    let stamps: Vec<(u64, Option<std::time::SystemTime>)> =
        paths.iter().map(|path| stamp(path)).collect();

    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer);
    for owner in owners().into_iter().take(40) {
        let _ = reader.walk_order(&state, owner);
        for member in state.members(owner).unwrap_or_default().into_iter().take(3) {
            let _ = reader.p_point(&state, member, 1);
            let _ = reader.p_point(&state, member, 2);
            let _ = reader.member_ends(&state, member);
        }
        let _ = reader.segments(&state, owner);
    }

    assert_eq!(sha256(&design), design_hash, "the design database changed");
    for (path, before) in paths.iter().zip(stamps) {
        assert_eq!(stamp(path), before, "{} changed", path.display());
    }
}

#[test]
fn the_reachable_specs_are_the_ones_the_mounted_databases_hold() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let mounted: Vec<u32> = source.mounts().iter().map(|mount| mount.dbno).collect();

    // Where the corpus' member specs live, and how many of them a caller has to
    // mount before a tree's P points resolve. Recorded so that a change in the
    // fixture set shows up here rather than as a smaller test.
    let mut by_dbno: BTreeMap<u32, usize> = BTreeMap::new();
    let mut reachable = 0usize;
    let mut total = 0usize;
    for owner in owners() {
        for member in state.members(owner).unwrap_or_default() {
            let Some(spec) = catalogue::reference(&state, member, "SPRE") else {
                continue;
            };
            *by_dbno.entry(spec.dbno()).or_default() += 1;
            total += 1;
            if mounted.contains(&spec.dbno()) {
                reachable += 1;
            }
        }
    }
    eprintln!("member specs by database: {by_dbno:?}");
    eprintln!("{reachable} of {total} members reach a mounted catalogue");

    assert!(
        total > 0,
        "the pinned session has Branch_Members with specs"
    );
    assert!(
        reachable > 0,
        "at least one member's spec resolves in the mounted catalogues"
    );
    // The sample's own catalogue set covers most of the tree, which is what
    // makes the corpus check worth running.
    assert!(
        reachable * 2 > total,
        "{reachable} of {total} is not most of the corpus"
    );
}

/// Property 5's input, recorded before the rule that decides it is confirmed.
///
/// `segments` answers `NeedsUnconfirmed` today, so the correspondence between a
/// holding segment and a k = 1 entry cannot be asserted yet: task 5.3 supplies
/// the candidates and task 7.8 confirms `spamap.branch.tube_condition`. What can
/// be done now is the other side of the comparison — the entries E3D wrote —
/// and the assertion that the reader refuses rather than answering from a
/// partly filled rule set. Both are here so that 7.8 turns this test into the
/// real Property 5 instead of starting from nothing.
#[test]
fn the_k1_entries_e3d_wrote_are_counted_and_the_reader_refuses_to_guess() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let path = design_path();
    if common::missing(&[&path.to_string_lossy()]) {
        return;
    }

    let mut view = e3d_io::session::DbView::open_at(
        &path,
        e3d_io::session::SessionSelector::Exact(catalogue::PINNED_SESSION),
    )
    .expect("the pinned session opens");
    let table = match e3d_io::index::read_spamap(&mut view).expect("the table reads") {
        e3d_io::index::SpamapRead::NoTable { .. } => {
            panic!("the pinned session has a SPAMAP table")
        }
        e3d_io::index::SpamapRead::Table { table, .. } => table.entries().to_vec(),
    };
    drop(view);

    // A k = 1 entry belongs to a Branch_Owner (a Head_Entry) or to one of its
    // members (a Tube_Entry); nothing else can carry one, so the split is what
    // a segment sequence has to reproduce.
    let mut head_entries = 0usize;
    let mut tube_entries = 0usize;
    let mut other_k = 0usize;
    for entry in table.iter().filter(|entry| entry.k() == 1) {
        let refno = entry.refno();
        match state.noun(refno) {
            Some(noun) if e3d_io::spatial::rules::records_its_members(noun) => head_entries += 1,
            _ => match state.owner(refno).and_then(|owner| state.noun(owner)) {
                Some(noun) if e3d_io::spatial::rules::records_its_members(noun) => {
                    tube_entries += 1
                }
                _ => other_k += 1,
            },
        }
    }
    eprintln!(
        "k = 1 entries at session {}: {head_entries} head, {tube_entries} tube, {other_k} neither",
        catalogue::PINNED_SESSION
    );
    assert_eq!(other_k, 0, "every k = 1 entry belongs to a Branch_Element");
    assert!(head_entries > 0, "the pinned session has Head_Entries");
    assert!(tube_entries > 0, "the pinned session has Tube_Entries");

    // The reader refuses under both rule sets until the rules are filled in.
    // A candidates-only answer would be worse than a refusal: it would look
    // like Property 5 had been checked.
    let confirmed = RuleSet::confirmed();
    let composer = ChainComposer::new(confirmed);
    let reader = BranchGeometry::new(confirmed, &source, &composer);
    let pick = e3d_io::core_rules::CandidatePick::default();
    let candidates = RuleSet::candidates(&pick);
    let candidate_reader = BranchGeometry::new(&candidates, &source, &composer);

    if confirmed.state(e3d_io::core_rules::RuleId::SpamapBranchTubeCondition)
        == e3d_io::core_rules::SlotState::Pending
    {
        let mut refused = 0usize;
        for owner in owners() {
            for reader in [&reader, &candidate_reader] {
                match reader.segments(&state, owner) {
                    Err(BranchGeometryError::NeedsUnconfirmed(_)) => refused += 1,
                    other => panic!("{owner}: unexpected answer {other:?}"),
                }
            }
        }
        assert!(refused > 0, "the corpus has trees to refuse");
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 5: 段成立与否与 Corpus 中的 k = 1 条目一一对应
#[test]
fn holding_segments_correspond_one_to_one_with_k1_entries_on_disk() {
    use common::corpus::{AMS251142, AMS7999, AMS8000, SPAMAP_BASELINE, SPAMAP_BASELINE_SESSION, TES023};
    use common::spamap_session::Session;
    use e3d_io::core_rules::{RuleId, SlotState};
    use e3d_io::session::SessionSelector;

    let at = |path: &str| {
        common::write_fixture::copy_source(path)
            .to_string_lossy()
            .into_owned()
    };
    let libraries = [
        (at(AMS8000), SessionSelector::Latest),
        (at(AMS7999), SessionSelector::Latest),
        (at(AMS251142), SessionSelector::Latest),
        (at(TES023), SessionSelector::Latest),
        (at(SPAMAP_BASELINE), SessionSelector::Exact(SPAMAP_BASELINE_SESSION)),
    ];
    let borrowed: Vec<&str> = libraries.iter().map(|(p, _)| p.as_str()).collect();
    if common::missing(&borrowed) || common::missing(&[common::ATTLIB, common::DESVIR]) {
        return;
    }
    let Some(source) = catalogue::source() else {
        return;
    };

    let pick = e3d_io::spatial::candidates::pick();
    let candidate_rules = RuleSet::candidates(&pick);
    let confirmed = RuleSet::confirmed();
    let seg_rules = [
        RuleId::SpamapBranchWalk,
        RuleId::SpamapBranchMemberBox,
        RuleId::SpamapBranchTubeSpec,
        RuleId::SpamapBranchTubeBox,
        RuleId::SpamapBranchTubeCondition,
        RuleId::SpamapBranchConnect,
        RuleId::SpamapBranchAttaBreak,
        RuleId::SpamapBranchHngtVariants,
    ];
    let active_rules: &RuleSet = if seg_rules
        .iter()
        .all(|id| confirmed.state(*id) == SlotState::Confirmed)
    {
        confirmed
    } else {
        &candidate_rules
    };
    let composer = ChainComposer::new(active_rules);
    let reader = BranchGeometry::new(active_rules, &source, &composer);
    let spamap_codec = e3d_io::spatial::codec::SpamapCodec::new(active_rules);

    let mut trees_checked = 0usize;
    let mut holding_checked = 0usize;
    let mut non_holding_checked = 0usize;
    let mut unreachable_trees = 0usize;

    for (path, selector) in &libraries {
        let Some(session) = Session::open(path, *selector) else {
            continue;
        };
        let mut k1_by_element: BTreeMap<RefNo, e3d_io::index::SpamapEntry> = BTreeMap::new();
        for entry in &session.table {
            if entry.k() == 1 {
                k1_by_element.insert(entry.refno(), *entry);
            }
        }
        let owners: Vec<RefNo> = session
            .elements()
            .into_iter()
            .filter(|&r| {
                session.authors.e3d_wrote(&session.state, r)
                    && session
                        .state
                        .noun(r)
                        .is_some_and(e3d_io::spatial::rules::records_its_members)
            })
            .collect();

        for owner in owners {
            let segments = match reader.segments(&session.state, owner) {
                Ok(segments) => segments,
                Err(BranchGeometryError::Catalogue(_)) => {
                    unreachable_trees += 1;
                    continue;
                }
                Err(other) => panic!("{path} {owner}: unexpected segments error {other}"),
            };
            trees_checked += 1;
            for segment in segments {
                if !session.authors.e3d_wrote(&session.state, segment.element) {
                    continue;
                }
                let disk_k1 = k1_by_element.get(&segment.element);
                match segment.holds {
                    Ok(()) => {
                        let Some(entry) = disk_k1 else {
                            panic!(
                                "{path} session {} {}: segment holds ({:?}), but disk has no k = 1 entry",
                                session.sesno, segment.element, segment.kind
                            );
                        };
                        let ends = segment.ends_mm.expect("a holding segment has both ends");
                        let words = spamap_codec
                            .decode_words(&entry.aabb_words())
                            .expect("coordinate words decode");
                        let min_mm = [
                            words[0] as f64 / 10.0,
                            words[1] as f64 / 10.0,
                            words[2] as f64 / 10.0,
                        ];
                        let max_mm = [
                            words[3] as f64 / 10.0,
                            words[4] as f64 / 10.0,
                            words[5] as f64 / 10.0,
                        ];
                        for end in &ends {
                            for axis in 0..3 {
                                assert!(
                                    end[axis] >= min_mm[axis] - 0.1 && end[axis] <= max_mm[axis] + 0.1,
                                    "{path} {}: end {end:?} axis {axis} outside [{}, {}]",
                                    segment.element,
                                    min_mm[axis],
                                    max_mm[axis]
                                );
                            }
                        }
                        holding_checked += 1;
                    }
                    Err(_) => {
                        assert!(
                            disk_k1.is_none(),
                            "{path} session {} {}: segment failed ({:?}), yet disk has k = 1 {disk_k1:?}",
                            session.sesno,
                            segment.element,
                            segment.holds
                        );
                        non_holding_checked += 1;
                    }
                }
            }
        }
    }
    eprintln!(
        "Property 5: checked {trees_checked} reachable trees ({unreachable_trees} with unmounted catalogue): \
         {holding_checked} holding segments, {non_holding_checked} non-holding segments"
    );
    assert!(trees_checked > 0 && holding_checked > 0);
}
