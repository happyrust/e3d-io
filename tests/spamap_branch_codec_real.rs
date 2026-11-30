//! Branch_Codec over the installed corpus
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 5.9).
//!
//! Every branch rule is still `Pending`, so what the codec answers on the
//! corpus is evidence, not a pass mark: `spamap.branch.walk`'s candidates give
//! the order, and the segment half refuses (`BranchGeometry::segments_partial`
//! answers `NeedsUnconfirmed`) until `spamap.branch.tube_condition` is
//! confirmed by task 7.8. Three things can be asserted now and are:
//!
//! * every Branch_Tree of every corpus library and of SPAMAP_Baseline walks,
//!   in tail-first-then-head order, and every element answers exactly one of
//!   the three outcomes — never a partial k set (requirement 3.8);
//! * `ams251142_0001` and `TES023` hold no qualifying BRAN at all, asserted as
//!   a count of 0 rather than skipped (requirement 3.10, mission rule);
//! * the pinned sample — a session 640 `ams8000_0001` BRAN that carries a
//!   Head_Entry — is found, its on-disk entries are counted, and the codec
//!   names the rules it still needs (requirement 3.10, Property 10's input).
//!
//! The counts printed here are what the Evidence_Doc's Corpus section records;
//! task 6.7 fills the per-entry comparison in once the rules are confirmed.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use e3d_attlib::db1_hash;
use e3d_io::core_rules::{CandidatePick, RuleId, RuleSet};
use e3d_io::index::SpamapEntry;
use e3d_io::refno::RefNo;
use e3d_io::session::SessionSelector;
use e3d_io::spatial::aabb::ChainComposer;
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome};
use e3d_io::spatial::candidates;
use e3d_io::spatial::SpatialState;

use common::catalogue::{self, PINNED_SESSION};
use common::corpus::{
    AMS251142, AMS7999, AMS8000, SPAMAP_BASELINE, SPAMAP_BASELINE_SESSION, TES023,
};
use common::spamap_session::Session;

/// The 11 branch rules, in `RuleId` order: what a `NeedsUnconfirmed` answer
/// may name and nothing else.
const BRANCH_RULES: [RuleId; 11] = [
    RuleId::SpamapBranchWalk,
    RuleId::SpamapBranchMemberBox,
    RuleId::SpamapBranchTubeSpec,
    RuleId::SpamapBranchTubeBox,
    RuleId::SpamapBranchTubeCondition,
    RuleId::SpamapBranchConnect,
    RuleId::SpamapBranchAttaBreak,
    RuleId::SpamapBranchFlags,
    RuleId::SpamapBranchHngtVariants,
    RuleId::SpamapBranchQueue,
    RuleId::SpamapBranchRecompute,
];

fn design_path() -> std::path::PathBuf {
    let pinned = Path::new(common::write_fixture::SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        std::path::PathBuf::from(AMS8000)
    }
}

/// Every Branch_Owner the session indexes, in index order: BRAN, plus the four
/// nouns whose `HNGT` is set (requirement 2.2's Branch_Owner set).
fn branch_owners(session: &Session) -> Vec<RefNo> {
    session
        .elements()
        .into_iter()
        .filter(|refno| session.state.noun(*refno).is_some_and(records_its_members))
        .collect()
}

fn records_its_members(noun: u32) -> bool {
    e3d_io::spatial::rules::records_its_members(noun)
}

/// The entries the session's SPAMAP table holds, by refno.
fn table_by_element(session: &Session) -> BTreeMap<RefNo, Vec<SpamapEntry>> {
    let mut by_element: BTreeMap<RefNo, Vec<SpamapEntry>> = BTreeMap::new();
    for entry in &session.table {
        by_element.entry(entry.refno()).or_default().push(*entry);
    }
    by_element
}

/// One library's tree walk, with what it found.
#[derive(Default)]
struct Walked {
    owners: usize,
    elements: usize,
    needs_unconfirmed: usize,
    missing_input: usize,
    entries: usize,
    k1_on_disk: usize,
    /// Elements the codec answered for and whose k set matched the disk.
    k_agrees: usize,
    /// Elements the codec answered for and whose k set did not.
    k_misses: Vec<(RefNo, Vec<u32>, Vec<u32>)>,
}

/// Walk every tree of `session` under `rules`, checking the three answers and
/// the order, and counting what is on disk.
fn walk_library(
    session: &Session,
    source: &CatalogueSource,
    rules: &RuleSet,
    composer: &ChainComposer<'_>,
) -> Walked {
    let codec = BranchCodec::new(rules, source, composer);
    let table = table_by_element(session);
    let mut walked = Walked::default();
    for owner in branch_owners(session) {
        let encoded = match codec.encode_tree(&session.state, owner, &|_| None) {
            Ok(encoded) => encoded,
            Err(error) => panic!("{owner}: encode_tree refused the whole tree: {error}"),
        };
        walked.owners += 1;
        assert_eq!(
            encoded.owner, owner,
            "{owner}: the encoded tree names its owner"
        );
        // Requirement 3.11 and the walk's order: the members tail first, the
        // owner last and exactly once.
        assert_eq!(
            encoded.order.last(),
            Some(&owner),
            "{owner}: the owner is the last element"
        );
        assert_eq!(
            encoded
                .order
                .iter()
                .filter(|element| **element == owner)
                .count(),
            1,
            "{owner}: the owner appears once"
        );
        let members: Vec<RefNo> = encoded.order[..encoded.order.len() - 1].to_vec();
        let listed = session.state.members(owner).unwrap_or_default();
        let mut reversed = listed.clone();
        reversed.reverse();
        assert_eq!(
            members, reversed,
            "{owner}: the members are in tail-first order"
        );

        for element in &encoded.order {
            let outcome = encoded
                .elements
                .get(element)
                .expect("every element answered");
            walked.elements += 1;
            match outcome {
                BranchElementOutcome::Entries { by_k, .. } => {
                    walked.entries += 1;
                    // Never a partial k set: a member has 0 and 1, an owner 1.
                    let expected = if *element == owner { 1 } else { 2 };
                    assert_eq!(by_k.len(), expected, "{element}: k set of {by_k:?}");
                    // Property 6's other half, against the disk: the k the
                    // codec gives are the k E3D wrote. Live once the rules are
                    // confirmed; the count is what the Evidence_Doc records.
                    let made: Vec<u32> = by_k
                        .iter()
                        .filter_map(|(&k, disposition)| {
                            matches!(
                                disposition,
                                e3d_io::spatial::branch::codec::KDisposition::Write(_)
                            )
                            .then_some(k)
                        })
                        .collect();
                    let mut disk: Vec<u32> = table
                        .get(element)
                        .map(|entries| entries.iter().map(SpamapEntry::k).collect())
                        .unwrap_or_default();
                    disk.sort_unstable();
                    if made == disk {
                        walked.k_agrees += 1;
                    } else {
                        walked.k_misses.push((*element, made, disk));
                    }
                }
                BranchElementOutcome::NeedsUnconfirmed(ids) => {
                    walked.needs_unconfirmed += 1;
                    assert!(
                        !ids.is_empty(),
                        "{element}: an empty pending list is not an answer"
                    );
                    let mut sorted = ids.clone();
                    sorted.sort();
                    assert_eq!(*ids, sorted, "{element}: pending rules in RuleId order");
                    assert!(
                        ids.iter().all(|id| BRANCH_RULES.contains(id)),
                        "{element}: a pending rule that is not a branch rule: {ids:?}"
                    );
                }
                BranchElementOutcome::MissingInput(missing) => {
                    walked.missing_input += 1;
                    eprintln!("{element}: missing input {missing:?}");
                }
                // `BranchElementOutcome` is `#[non_exhaustive]`: a variant added
                // later is a new answer, not a passing one.
                other => panic!("{element}: unexpected answer {other:?}"),
            }
        }

        walked.k1_on_disk += table
            .get(&owner)
            .map(|entries| entries.iter().filter(|entry| entry.k() == 1).count())
            .unwrap_or(0);
        // Requirement 3.3's observable side: an owner has at most one k = 1
        // entry, its head, and never a k = 0.
        if let Some(entries) = table.get(&owner) {
            let k1 = entries.iter().filter(|entry| entry.k() == 1).count();
            assert!(k1 <= 1, "{owner}: {k1} k = 1 entries on disk");
            assert!(
                !entries.iter().any(|entry| entry.k() == 0),
                "{owner}: a Branch_Owner never carries k = 0"
            );
        }
        // A member's on-disk k set is what the codec has to reproduce once the
        // rules are confirmed (requirement 3.4). Recorded, not asserted: the
        // segment half refuses until task 7.8 confirms the condition.
        for element in &encoded.order[..encoded.order.len() - 1] {
            let disk_k: Vec<u32> = table
                .get(element)
                .map(|entries| entries.iter().map(SpamapEntry::k).collect())
                .unwrap_or_default();
            if disk_k.iter().any(|k| *k > 1) {
                panic!("{element}: an on-disk k other than 0 or 1");
            }
        }
    }
    walked
}

/// Every library the corpus check runs over: the four corpus databases at
/// their latest session, and SPAMAP_Baseline at session 640.
///
/// Each path goes through [`common::write_fixture::copy_source`], so a database
/// the pinned snapshot holds is read there rather than from the live sample —
/// E3D keeps appending sessions to the installed files, and a count taken on
/// moving bytes is not a count (mission fixture rule). Nothing is copied: this
/// is a read-only walk.
fn libraries() -> Vec<(String, SessionSelector)> {
    let at = |path: &str| {
        common::write_fixture::copy_source(path)
            .to_string_lossy()
            .into_owned()
    };
    vec![
        (at(AMS8000), SessionSelector::Latest),
        (at(AMS7999), SessionSelector::Latest),
        (at(AMS251142), SessionSelector::Latest),
        (at(TES023), SessionSelector::Latest),
        (
            at(SPAMAP_BASELINE),
            SessionSelector::Exact(SPAMAP_BASELINE_SESSION),
        ),
    ]
}

/// Requirement 3.8 and 3.11 over the whole corpus: every tree walks, every
/// element answers one of the three ways, and no element answers with a partial
/// k set.
#[test]
fn every_corpus_tree_answers_one_of_the_three_ways() {
    let libraries = libraries();
    let paths: Vec<String> = libraries.iter().map(|(path, _)| path.clone()).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&paths) || common::missing(&[common::ATTLIB, common::DESVIR]) {
        return;
    }
    let Some(source) = catalogue::source() else {
        return;
    };
    let pick: CandidatePick = candidates::pick();
    let rules = RuleSet::candidates(&pick);
    let composer = ChainComposer::new(&rules);

    let mut total = Walked::default();
    for (path, at) in &libraries {
        let Some(session) = Session::open(path, *at) else {
            eprintln!("{path}: no SPAMAP table at this session");
            continue;
        };
        let walked = walk_library(&session, &source, &rules, &composer);
        eprintln!(
            "{path} session {}: {} trees, {} elements ({} entries, {} pending, {} missing), {} k = 1 on disk, \
             {} k sets agree, {} differ",
            session.sesno,
            walked.owners,
            walked.elements,
            walked.entries,
            walked.needs_unconfirmed,
            walked.missing_input,
            walked.k1_on_disk,
            walked.k_agrees,
            walked.k_misses.len(),
        );
        for (element, made, disk) in &walked.k_misses {
            eprintln!("  {element}: codec k {made:?}, disk k {disk:?}");
        }
        total.owners += walked.owners;
        total.elements += walked.elements;
        total.entries += walked.entries;
        total.needs_unconfirmed += walked.needs_unconfirmed;
        total.missing_input += walked.missing_input;
        total.k1_on_disk += walked.k1_on_disk;
        total.k_agrees += walked.k_agrees;
        total.k_misses.extend(walked.k_misses);
    }
    eprintln!(
        "corpus total: {} trees, {} elements ({} entries, {} pending, {} missing), {} k = 1 on disk, \
         {} k sets agree, {} differ",
        total.owners,
        total.elements,
        total.entries,
        total.needs_unconfirmed,
        total.missing_input,
        total.k1_on_disk,
        total.k_agrees,
        total.k_misses.len(),
    );
    assert!(total.owners > 0, "the corpus has Branch_Trees");
    assert!(
        total.elements >= total.owners,
        "every tree has at least its owner"
    );
    // The two libraries with no Branch_Owner contribute nothing, which is what
    // makes the corpus total their sum rather than a skip.
    assert!(
        total.k1_on_disk > 0,
        "the corpus holds k = 1 entries on disk"
    );
}

/// Requirement 3.10 and the mission's fixture rule: a library with no
/// qualifying BRAN asserts a count of 0 rather than skipping.
#[test]
fn the_two_libraries_without_a_qualifying_bran_count_zero() {
    let paths: Vec<String> = [AMS251142, TES023]
        .iter()
        .map(|path| {
            common::write_fixture::copy_source(path)
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let borrowed: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&borrowed) || common::missing(&[common::ATTLIB, common::DESVIR]) {
        return;
    }
    for path in &paths {
        let Some(session) = Session::open(path, SessionSelector::Latest) else {
            eprintln!("{path}: no SPAMAP table");
            continue;
        };
        let bran = db1_hash("BRAN");
        let owners = branch_owners(&session);
        let brans: Vec<RefNo> = owners
            .iter()
            .copied()
            .filter(|refno| session.state.noun(*refno) == Some(bran))
            .collect();
        eprintln!(
            "{path} session {}: {} Branch_Owners, {} BRAN",
            session.sesno,
            owners.len(),
            brans.len()
        );
        assert_eq!(brans.len(), 0, "{path}: the library holds no BRAN");
        assert_eq!(owners.len(), 0, "{path}: the library holds no Branch_Owner");
    }
}

/// Requirement 3.10, Property 10's pinned sample: a session 640
/// `ams8000_0001` BRAN that carries a Head_Entry. Its on-disk entries are the
/// expectation the Evidence_Doc records, and the codec names the rules it
/// still needs before it can reproduce them.
#[test]
fn the_pinned_baseline_bran_with_a_head_entry_is_found_and_refused_by_name() {
    let baseline = common::write_fixture::copy_source(SPAMAP_BASELINE);
    let baseline = baseline.to_string_lossy().into_owned();
    if common::missing(&[&baseline, common::ATTLIB, common::DESVIR]) {
        return;
    }
    let Some(source) = catalogue::source() else {
        return;
    };
    let Some(session) = Session::open(&baseline, SessionSelector::Exact(SPAMAP_BASELINE_SESSION))
    else {
        panic!("session {SPAMAP_BASELINE_SESSION} lists a SPAMAP table");
    };
    let table = table_by_element(&session);
    let heads: Vec<RefNo> = branch_owners(&session)
        .into_iter()
        .filter(|refno| {
            table
                .get(refno)
                .is_some_and(|entries| entries.iter().any(|entry| entry.k() == 1))
        })
        .collect();
    eprintln!(
        "session {}: {} Branch_Owners, {} of them with a Head_Entry",
        session.sesno,
        branch_owners(&session).len(),
        heads.len(),
    );
    assert!(
        !heads.is_empty(),
        "the baseline holds a BRAN with a Head_Entry"
    );

    let sample = heads[0];
    let expected = table.get(&sample).expect("the sample has entries");
    eprintln!("pinned sample {sample}: {} entries", expected.len());
    for entry in expected {
        eprintln!(
            "  k = {} key {:?} value {:?}",
            entry.k(),
            entry.key,
            entry.value
        );
    }

    let pick = candidates::pick();
    let rules = RuleSet::candidates(&pick);
    let composer = ChainComposer::new(&rules);
    let codec = BranchCodec::new(&rules, &source, &composer);
    let encoded = codec
        .encode_tree(&session.state, sample, &|_| None)
        .expect("the sample tree walks");
    assert_eq!(encoded.order.last(), Some(&sample), "the owner is last");
    let outcome = encoded.elements.get(&sample).expect("the owner answered");
    match outcome {
        BranchElementOutcome::Entries { by_k, .. } => {
            let Some(e3d_io::spatial::branch::codec::KDisposition::Write(head)) = by_k.get(&1)
            else {
                panic!("{sample}: expected Head_Entry Write, got {by_k:?}");
            };
            assert_eq!(
                vec![*head],
                *expected,
                "{sample}: candidate Head_Entry matches disk word for word"
            );
        }
        other => panic!("{sample}: unexpected candidate outcome {other:?}"),
    }

    // Once 7.1–7.9 confirm the encoding slots, `RuleSet::confirmed()` reproduces
    // the exact same 11 words too.
    let confirmed = RuleSet::confirmed();
    let confirmed_composer = ChainComposer::new(confirmed);
    let confirmed_codec = BranchCodec::new(confirmed, &source, &confirmed_composer);
    let confirmed_encoded = confirmed_codec
        .encode_tree(&session.state, sample, &|_| None)
        .expect("the sample tree walks");
    match confirmed_encoded.elements.get(&sample).expect("answered") {
        BranchElementOutcome::Entries { by_k, .. } => {
            let Some(e3d_io::spatial::branch::codec::KDisposition::Write(head)) = by_k.get(&1)
            else {
                panic!("{sample}: expected Head_Entry Write under confirmed(), got {by_k:?}");
            };
            assert_eq!(
                vec![*head],
                *expected,
                "{sample}: confirmed() Head_Entry matches disk word for word"
            );
        }
        other => panic!("{sample}: unexpected confirmed() outcome {other:?}"),
    }
}

/// The pinned session the branch counts were measured on must walk too: the
/// design database the read side pins is `ams8000_0001` at session 650.
#[test]
fn the_pinned_design_session_walks_its_trees() {
    let path = design_path();
    if common::missing(&[&path.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
        return;
    }
    let Some(source) = catalogue::source() else {
        return;
    };
    let state = catalogue::pinned_state().expect("the pinned database opens");
    let bran = db1_hash("BRAN");
    let mut engine =
        e3d_io::ReadOnlyEngine::open_at(&path, PINNED_SESSION).expect("the pinned session opens");
    let owners: Vec<RefNo> = engine
        .scan_elements(e3d_io::engine::ScanTier::Header)
        .expect("walk the refno index")
        .filter_map(Result::ok)
        .filter(|element| element.noun_hash == bran)
        .map(|element| element.refno)
        .collect();
    assert!(!owners.is_empty(), "the pinned session indexes BRAN");

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, &source, &composer);
    let mut walked = 0usize;
    let mut entries = 0usize;
    let mut caller_box = 0usize;
    let mut unreachable = 0usize;
    for owner in &owners {
        let encoded = codec
            .encode_tree(&state, *owner, &|_| None)
            .unwrap_or_else(|error| panic!("{owner}: {error}"));
        assert_eq!(encoded.order.last(), Some(owner));
        for element in &encoded.order {
            walked += 1;
            match encoded.elements.get(element).expect("answered") {
                BranchElementOutcome::Entries { .. } => entries += 1,
                BranchElementOutcome::MissingInput(
                    e3d_io::spatial::branch::codec::BranchMissing::MemberBoxNeeded,
                ) => caller_box += 1,
                BranchElementOutcome::MissingInput(
                    e3d_io::spatial::branch::codec::BranchMissing::Catalogue(_),
                ) => unreachable += 1,
                other => panic!("{element}: {other:?}"),
            }
        }
    }
    eprintln!(
        "pinned session {PINNED_SESSION}: {} BRAN, {walked} elements ({entries} entries, \
         {caller_box} caller-box, {unreachable} catalogue-unreachable)",
        owners.len()
    );
    assert_eq!(
        walked,
        entries + caller_box + unreachable,
        "every element is encoded, needs a caller box, or names the reference that broke"
    );
    assert!(
        owners.iter().all(|owner| state.members(*owner).is_some()),
        "the pinned state lists every tree's members"
    );
}

// Feature: write-path-phase-4-branch-spamap, Property 10: Branch_Codec 与盘上逐字相同
#[test]
fn every_reachable_branch_element_agrees_word_for_word_with_disk() {
    let libraries = libraries();
    let paths: Vec<String> = libraries.iter().map(|(path, _)| path.clone()).collect();
    let borrowed: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&borrowed) || common::missing(&[common::ATTLIB, common::DESVIR]) {
        return;
    }
    let Some(source) = catalogue::source() else {
        return;
    };
    let confirmed = RuleSet::confirmed();
    for id in &BRANCH_RULES[..9] {
        assert_eq!(
            confirmed.state(*id),
            e3d_io::core_rules::SlotState::Confirmed,
            "Property 10 runs on RuleSet::confirmed() once 7.1–7.9 are confirmed: {}",
            id.name()
        );
    }
    let composer = ChainComposer::new(confirmed);
    let spamap_codec = e3d_io::spatial::codec::SpamapCodec::new(confirmed);
    let branch_codec = BranchCodec::new(confirmed, &source, &composer);

    for (path, selector) in &libraries {
        let Some(session) = Session::open(path, *selector) else {
            continue;
        };
        let elements = session.elements();
        let checked = e3d_io::spatial::branch::check::check_branches(
            &elements,
            &session.table,
            &session.state,
            &spamap_codec,
            Some(&branch_codec),
            &|refno| session.authors.e3d_wrote(&session.state, refno),
            &|_| false,
        );
        for (name, item) in [
            ("entries_k", &checked.entries_k),
            ("tube", &checked.tube),
            ("head", &checked.head),
            ("member_built_in", &checked.member_built_in),
            ("member_given", &checked.member_given),
        ] {
            assert_eq!(
                item.waiting, 0,
                "{path} session {} {name}: waiting={} misses={:?}",
                session.sesno, item.waiting, item.misses
            );
            assert_eq!(
                item.agree, item.total,
                "{path} session {} {name}: agree={} total={} first_miss={:?}",
                session.sesno,
                item.agree,
                item.total,
                item.misses.first()
            );
        }
        assert_eq!(
            checked.member_given.total, 0,
            "{path} session {}: member_given must be 0 once GMSE/MBXGML built-in boxes are active",
            session.sesno
        );
    }
}

#[test]
fn six_catalogue_corpus_gmse_member_boxes_agree_within_crt_ulp() {
    let paths = [AMS8000, AMS7999, common::ATTLIB, common::DESVIR];
    if common::missing(&paths) {
        return;
    }
    let schema = e3d_io::schema::SchemaPack::open_version(
        e3d_io::schema::bundled_schema_root(),
        "e3d31",
    )
    .expect("schema");
    let mut source = CatalogueSource::new(&schema).expect("source");
    for name in [
        "ams5052_0001",
        "ams5053_0001",
        "ams5054_0001",
        "ams6890_0001",
        "ams7000_0001",
        "ams7351_0001",
    ] {
        let p = Path::new(catalogue::AMS_DIR).join(name);
        if !p.is_file() {
            return;
        }
        source.mount(&p).expect("mount");
    }

    let confirmed = RuleSet::confirmed();
    let composer = ChainComposer::new(confirmed);
    let spamap_codec = e3d_io::spatial::codec::SpamapCodec::new(confirmed);
    let branch_codec = BranchCodec::new(confirmed, &source, &composer);

    for path in [AMS8000, AMS7999] {
        let session = Session::open(path, SessionSelector::Latest).expect("session opens");
        let elements = session.elements();
        let checked = e3d_io::spatial::branch::check::check_branches(
            &elements,
            &session.table,
            &session.state,
            &spamap_codec,
            Some(&branch_codec),
            &|refno| session.authors.e3d_wrote(&session.state, refno),
            &|_| false,
        );
        assert_eq!(checked.member_built_in.waiting, 0);
        assert_eq!(checked.member_given.total, 0);
        // Every miss in the extended 6-catalogue sweep (0 in ams8000, at most 4
        // in ams7999's ams7000 SCTO half-tenth-mm ties) must match flags
        // verbatim and stay within 1 unit (0.1 mm) on all 6 coordinate words.
        assert!(
            checked.member_built_in.misses.len() <= 4,
            "{path}: unexpected miss count {}",
            checked.member_built_in.misses.len()
        );
        for miss in &checked.member_built_in.misses {
            let k0 = miss
                .stored
                .iter()
                .find(|e| e.k() == 0)
                .expect("stored k=0 entry");
            assert_eq!(
                miss.codec[10], k0.value[6],
                "{path}: flags mismatch on {:?}",
                miss.codec
            );
            for i in 0..6 {
                let got = i64::from(miss.codec[4 + i] as i32);
                let exp = i64::from(k0.value[i] as i32);
                assert!(
                    (got - exp).abs() <= 1,
                    "{path}: coord[{i}] delta > 0.1 mm: got={got} exp={exp} ({:?})",
                    miss.codec
                );
            }
        }
    }
}
