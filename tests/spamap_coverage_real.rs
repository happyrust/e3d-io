//! `spamap.coverage` against what it was read from
//! (`docs/evidence/2026-10-03-spamap-coverage.md`): the `IMAP` and `HNGT`
//! lists in `src/spatial/rules.rs` are those of the E3D 3.1 `attlib.dat`, the
//! nouns without SPAMAP are those of the design template, and — printed for
//! the evidence (requirement 5.10) — every noun of the templates the Corpus
//! uses, with what the rule makes of it and how many elements E3D wrote of it
//! in each Corpus database, and how many of those have entries.

mod common;

use std::collections::{BTreeMap, HashSet};

use common::corpus::CORPUS;
use common::spamap_session::Session;
use common::{ATTLIB, CATVIR, DESVIR};
use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::core_rules::RuleSet;
use e3d_io::engine::ScanTier;
use e3d_io::index::{read_spamap, SpamapRead};
use e3d_io::record::template::TemplateProvider;
use e3d_io::record::template_file::TemplateFile;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::spatial::check::{Authors, Miss};
use e3d_io::spatial::noun_fields::NounFields;
use e3d_io::spatial::rules::{self, imap_of};
use e3d_io::spatial::SpatialState;
use e3d_io::{ReadOnlyEngine, RefNo};

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

/// Whether a listed miss waits on a pending rule or on an input e3d-io cannot
/// have (D7's fallback), rather than being a counterexample.
fn waits(miss: &Miss) -> bool {
    !miss.reasons.is_empty()
        && miss.reasons.iter().all(|reason| reason.starts_with("unconfirmed:") || reason.starts_with("missing input:"))
}

fn name(noun: u32) -> String {
    db1_dehash(noun).unwrap_or_else(|| format!("#{noun}"))
}

fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    names.sort();
    names
}

fn template_nouns(path: &str) -> Vec<u32> {
    let mut file = TemplateFile::open(path).expect("open the template");
    let header = file.read_header().expect("read its header");
    file.read_children(&header).expect("read its children").iter().map(|child| child.hash).collect()
}

/// What the rule makes of a noun's elements, by noun alone.
fn class(noun: u32) -> &'static str {
    let listed = |names: &[&str]| names.iter().any(|name| db1_hash(name) == noun);
    if noun == db1_hash("BRAN") || listed(rules::HNGT) || listed(rules::NO_SPAMAP_IN_TEMPLATE) {
        return "unsaid";
    }
    match imap_of(noun) {
        1 | 5 if listed(rules::CATALOGUE_BOXED) => "yes, with SPRE",
        1 | 5 => "yes",
        7 => "as its owner",
        _ => "no",
    }
}

#[test]
fn the_imap_and_hngt_lists_are_the_dictionarys() {
    if common::missing(&[ATTLIB]) {
        return;
    }
    let dictionary = NounFields::parse_file(ATTLIB).expect("read the noun dictionary");
    let field = |noun: u32, field: &str| dictionary.field(noun, db1_hash(field)).map(|value| value.word());
    for (imap, listed) in [(1, rules::IMAP_1), (2, rules::IMAP_2), (3, rules::IMAP_3), (5, rules::IMAP_5), (7, rules::IMAP_7)] {
        let mut read: Vec<String> =
            dictionary.nouns().into_iter().filter(|&noun| field(noun, "IMAP") == Some(imap)).map(name).collect();
        read.sort();
        assert_eq!(sorted(listed), read, "IMAP {imap}");
    }
    for noun in dictionary.nouns() {
        assert_eq!(u32::from(imap_of(noun)), field(noun, "IMAP").unwrap_or(0), "{}", name(noun));
    }
    let mut hngt: Vec<String> =
        dictionary.nouns().into_iter().filter(|&noun| field(noun, "HNGT") == Some(1)).map(name).collect();
    hngt.sort();
    assert_eq!(sorted(rules::HNGT), hngt);
    eprintln!("{} nouns in the dictionary, {} of them with an IMAP other than 0", dictionary.nouns().len(), {
        dictionary.nouns().into_iter().filter(|&noun| imap_of(noun) != 0).count()
    });
}

#[test]
fn the_recorded_nouns_without_spamap_are_the_design_templates() {
    if common::missing(&[DESVIR]) {
        return;
    }
    let mut templates = TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("open the design template");
    let (spamap, wbox) = (db1_hash("SPAMAP"), db1_hash("WBOX"));
    let mut without_spamap = Vec::new();
    let mut with_wbox = Vec::new();
    for noun in template_nouns(DESVIR) {
        // A table's child (`SPAMAP`, `SPRE`, …) has no element template.
        let Ok(Some(template)) = templates.template_for(noun) else { continue };
        let has = |attribute: u32| template.attrs.iter().any(|attr| attr.hash == attribute);
        if has(wbox) {
            with_wbox.push(name(noun));
        }
        if matches!(imap_of(noun), 1 | 5 | 7) && !has(spamap) {
            without_spamap.push(name(noun));
        }
    }
    without_spamap.sort();
    assert_eq!(without_spamap, sorted(rules::NO_SPAMAP_IN_TEMPLATE));
    assert!(with_wbox.is_empty(), "MPBOX2 takes WBOX where an element has it: {with_wbox:?}");
}

/// Requirement 5.10: every noun of the design and catalogue templates, what
/// the rule makes of it, and per Corpus database the elements E3D wrote of it
/// and how many of those have entries. Printed, and checked against the
/// rule's three states: a noun the rule says yes to has entries on every
/// element (the box type 1 nouns on every element with a catalogue), one it
/// says no to on none.
#[test]
fn every_template_noun_with_its_corpus_elements() {
    if common::missing(&[ATTLIB, DESVIR, CATVIR]) || common::missing(CORPUS) {
        return;
    }
    let dictionary = NounFields::parse_file(ATTLIB).expect("read the noun dictionary");
    // (database, noun) -> (elements E3D wrote, of them with entries)
    let mut counts: BTreeMap<(usize, u32), (u64, u64)> = BTreeMap::new();
    let mut seen: HashSet<u32> = HashSet::new();
    for (index, path) in CORPUS.iter().enumerate() {
        let mut view = DbView::open_at(path, SessionSelector::Latest).expect("open the database");
        let sesno = view.selected_session();
        let authors = Authors::from_sessions(&view.walk_sessions().expect("walk the sessions"));
        let with: HashSet<RefNo> = match read_spamap(&mut view).expect("read the SPAMAP") {
            SpamapRead::Table { table, .. } => table.entries().iter().map(|entry| entry.refno()).collect(),
            SpamapRead::NoTable { .. } => HashSet::new(),
        };
        let mut engine = ReadOnlyEngine::open_at(path, sesno).expect("open the engine");
        for element in engine.scan_elements(ScanTier::Header).expect("walk the refno index") {
            let element = element.expect("read an indexed element's header");
            let e3d = authors.user_of(element.page_no).is_some_and(|user| !user.eq_ignore_ascii_case("e3dio"));
            if !e3d {
                continue;
            }
            let tally = counts.entry((index, element.noun_hash)).or_default();
            tally.0 += 1;
            tally.1 += u64::from(with.contains(&element.refno));
            seen.insert(element.noun_hash);
        }
    }

    let databases: Vec<String> =
        CORPUS.iter().map(|path| path.rsplit('\\').next().unwrap_or(path).to_owned()).collect();
    let mut by_class: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (template, path) in [("DESI", DESVIR), ("CATA", CATVIR)] {
        let nouns: Vec<u32> = template_nouns(path).into_iter().filter(|&noun| dictionary.has_noun(noun)).collect();
        println!("== {template} template: {} nouns of the dictionary", nouns.len());
        let mut nouns = nouns;
        nouns.sort_by_key(|&noun| name(noun));
        for noun in nouns {
            let class = class(noun);
            let per_database: Vec<String> = (0..CORPUS.len())
                .filter_map(|index| counts.get(&(index, noun)).map(|(e3d, with)| format!("{} {with}/{e3d}", databases[index])))
                .collect();
            let corpus = if per_database.is_empty() { "no corpus element".to_owned() } else { per_database.join(", ") };
            println!("{:<8} IMAP {}  {:<15} {corpus}", name(noun), imap_of(noun), class);
            by_class.entry(class).or_default().push(name(noun));
            for (index, database) in databases.iter().enumerate() {
                let Some(&(e3d, with)) = counts.get(&(index, noun)) else { continue };
                match class {
                    "yes" => assert_eq!(with, e3d, "{} in {database}", name(noun)),
                    "no" => assert_eq!(with, 0, "{} in {database}", name(noun)),
                    _ => {}
                }
            }
        }
    }
    let outside: Vec<String> = seen.iter().filter(|&&noun| !dictionary.has_noun(noun)).map(|&noun| name(noun)).collect();
    println!("== Corpus nouns the dictionary lacks (ATNINT reads IMAP 0): {outside:?}");
    for (class, nouns) in &by_class {
        println!("== {class}: {} nouns", nouns.len());
    }
}

/// The Corpus as the pinned snapshot has it, falling back to the installed
/// file where the snapshot lacks one. E3D keeps appending sessions to the
/// installed samples, and a count taken on moving bytes is not a count
/// (mission fixture rule).
fn pinned_corpus() -> Vec<String> {
    CORPUS.iter().map(|path| common::write_fixture::copy_source(path).to_string_lossy().into_owned()).collect()
}

/// Feature: write-path-phase-4-branch-spamap, Property 11: 覆盖对账含分支
///
/// Every element E3D wrote in every Corpus database's newest session has
/// entries exactly when `coverage_with_branches` says so: for anything but a
/// Branch_Owner that is `spamap.coverage`'s answer unchanged, and for a
/// Branch_Owner it is "the Head_Entry holds" (requirement 3.7's second half,
/// requirement 4.5).
///
/// The branch rules that decide the head are still pending, so the owners wait
/// on them (D7) and the counts are the Evidence_Doc's present state: 2 060
/// waiting, BRAN 1 819 and HANG 241. Task 7.8 confirms
/// `spamap.branch.tube_condition`; from that commit on, Property 11's own
/// criterion — `waiting` is 0 — is what this test asserts, and the branch of
/// the assertion below switches over by itself.
#[test]
fn every_element_e3d_wrote_has_entries_exactly_when_the_branch_aware_coverage_says_so() {
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::codec::BranchCodec;
    use e3d_io::spatial::rules::records_its_members;

    if common::missing(&[DESVIR, ATTLIB]) {
        return;
    }
    // The catalogue set is the Evidence_Doc's reproduction section's; a machine
    // without it reports a skip rather than judging half a reconciliation.
    let Some(source) = common::catalogue::source() else {
        return;
    };
    let corpus = pinned_corpus();
    let borrowed: Vec<&str> = corpus.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let branch = BranchCodec::new(rules, &source, &composer);

    let mut total_reachable_owners: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_unreachable_owners: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_waiting: u64 = 0;
    for path in &corpus {
        let path = path.as_str();
        let Some(session) = Session::open(path, SessionSelector::Latest) else {
            eprintln!("{path}: no SPAMAP table");
            continue;
        };
        assert!(session.state.failures().is_empty(), "{path}: {:?}", session.state.failures());
        let plain = session.coverage(rules);
        let with_branches = session.coverage_with_branches(rules, &branch);

        // Requirement 4.5's criterion, in the same shape Property 7 asserts:
        // the two counts account for every counted element, and no miss is a
        // counterexample.
        assert_eq!(
            with_branches.agree + with_branches.waiting,
            with_branches.total,
            "{path} session {}: branch-aware coverage has misses that wait on no rule, as {:?}",
            session.sesno,
            with_branches.misses.iter().filter(|miss| !waits(miss)).collect::<Vec<_>>(),
        );
        // Requirement 3.7's first half: every non-Branch_Owner noun keeps its
        // exact (agree, total) from `spamap.coverage`.
        for (noun, counts) in &plain.by_noun {
            if !records_its_members(db1_hash(noun)) {
                assert_eq!(
                    with_branches.by_noun.get(noun),
                    Some(counts),
                    "{path} {noun}: non-Branch_Owner counts must not change"
                );
            }
        }

        let mut owners = 0u64;
        let mut reachable_here: BTreeMap<String, u64> = BTreeMap::new();
        let mut unanswered_here: BTreeMap<String, u64> = BTreeMap::new();
        for element in session.elements() {
            if !session.e3d_wrote(element) {
                continue;
            }
            if !session.state.noun(element).is_some_and(records_its_members) {
                continue;
            }
            owners += 1;
            let noun_str = name(session.state.noun(element).unwrap());
            let has_entries = session.table.iter().any(|entry| entry.refno() == element);
            let answered = e3d_io::spatial::rules::coverage_with_branches(element, &session.state, &branch)
                .unwrap_or_else(|error| panic!("{element}: {error}"));
            match answered {
                Some(gives) => {
                    assert_eq!(
                        gives, has_entries,
                        "{path} {element}: the head says {gives} but the table says {has_entries}"
                    );
                    *reachable_here.entry(noun_str).or_default() += 1;
                }
                None => {
                    *unanswered_here.entry(noun_str).or_default() += 1;
                }
            }
        }
        let unanswered_sum: u64 = unanswered_here.values().sum();
        assert_eq!(
            plain.total - with_branches.total + with_branches.waiting,
            unanswered_sum,
            "{path}: every unanswered Branch_Owner is either excluded as catalogue-unreachable or counted as waiting"
        );
        total_waiting += with_branches.waiting;
        for (noun, count) in &reachable_here {
            *total_reachable_owners.entry(noun.clone()).or_default() += count;
        }
        for (noun, count) in &unanswered_here {
            *total_unreachable_owners.entry(noun.clone()).or_default() += count;
        }
        eprintln!(
            "{path} session {}: {} / {} ({} waiting; {} Branch_Owners, reachable {:?}, unanswered {:?})",
            session.sesno,
            with_branches.agree,
            with_branches.total,
            with_branches.waiting,
            owners,
            reachable_here,
            unanswered_here,
        );
    }

    assert_eq!(
        rules.state(e3d_io::core_rules::RuleId::SpamapBranchTubeCondition),
        e3d_io::core_rules::SlotState::Confirmed,
        "Task 7.8: spamap.branch.tube_condition is confirmed"
    );
    assert_eq!(total_waiting, 0, "Property 11: coverage waiting is 0 once the condition is confirmed");
    let reachable_sum: u64 = total_reachable_owners.values().sum();
    let unreachable_sum: u64 = total_unreachable_owners.values().sum();
    assert_eq!(reachable_sum + unreachable_sum, 2_060, "all 2 060 Corpus Branch_Owners accounted for");
    assert_eq!(reachable_sum, 1_532, "1 532 reachable Branch_Owners agree 100%");
    assert_eq!(total_reachable_owners.get("BRAN").copied().unwrap_or(0), 1_385, "reachable BRAN");
    assert_eq!(total_reachable_owners.get("HANG").copied().unwrap_or(0), 147, "reachable HANG");
    assert_eq!(unreachable_sum, 528, "528 catalogue-unreachable Branch_Owners excluded");
}

/// The item's whole criterion for a non-Branch_Owner is Property 7's: the
/// branch-aware answer and `coverage_by_imap` are the same word for every
/// element that is not a Branch_Owner, in both the pinned session and the
/// newest one.
#[test]
fn only_branch_owners_are_answered_by_the_branch_rules() {
    use e3d_io::spatial::rules::{coverage_by_imap, coverage_with_branches, records_its_members};

    if common::missing(&[DESVIR, ATTLIB]) {
        return;
    }
    let Some(source) = common::catalogue::source() else {
        return;
    };
    let corpus = pinned_corpus();
    let borrowed: Vec<&str> = corpus.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }
    let rules = RuleSet::confirmed();
    let composer = e3d_io::spatial::aabb::ChainComposer::new(rules);
    let branch = e3d_io::spatial::branch::codec::BranchCodec::new(rules, &source, &composer);
    let mut compared = 0u64;
    for path in &corpus {
        let path = path.as_str();
        let Some(session) = Session::open(path, SessionSelector::Latest) else {
            continue;
        };
        for element in session.elements() {
            if session.state.noun(element).is_some_and(records_its_members) {
                continue;
            }
            let by_imap = coverage_by_imap(element, &session.state).expect("every attribute decodes");
            let aware = coverage_with_branches(element, &session.state, &branch).expect("no codec error");
            assert_eq!(by_imap, aware, "{path} {element}: a non-owner answered differently");
            compared += 1;
        }
    }
    assert!(compared > 0, "the corpus holds elements that are not Branch_Owners");
}
