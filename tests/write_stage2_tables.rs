//! The keyed tables under the element write path (`docs/plans/2026-09-20-dabacon-write-plan.md`
//! §2 阶段 2 第 4 条 / §7 2026-09-20 反向表), on `ams8000_0001`: `TYPEX` and the
//! reverse-reference tables (`SPRE`, `ISPE`, `SPCREF`, …) follow the records
//! the session writes the way `core.dll`'s `sub_5AB91B0` / `sub_5AB3620` keep
//! them — a new element of a `TYPEX`-listing noun gets its field and key, a
//! type-16 reference set files `[target, self]` under the attribute's name
//! (creating the table when the directory has none), a change moves the edge,
//! a delete withdraws every key the element made. Everything is checked back
//! through the read side (`index::reference`, `session::tables`), and a write
//! without templates leaves every table exactly where it was.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::write_fixture::{
    assert_appended_contiguous, assert_prefix_unchanged, page_word, DbCopy, AMS251142, AMS8000,
};
use common::DESVIR;
use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::engine::ScanTier;
use e3d_io::index::reference::ReferenceTable;
use e3d_io::record::element::ParsedElement;
use e3d_io::record::explicit::ExplicitValue;
use e3d_io::record::template::{NounTemplate, TemplateProvider};
use e3d_io::session::{DbView, SessionDate, SessionSelector};
use e3d_io::write::record::{KEYED_TYPE_CODE, REFERENCE_ARRAY_TYPE_CODE, REFERENCE_TYPE_CODE, SET_TYPE_CODE};
use e3d_io::write::{
    reference_array, reference_value, set_reference, set_reference_array, table_keys, typex_table_hash,
    write_element_session, write_element_session_with, ElementWrite, RecordDraft, SessionClock, SessionRequest,
    WriteError, WriteOptions,
};
use e3d_io::{ReadOnlyEngine, RefNo};

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;
const PAGE0_COMMIT_WORDS: &[usize] = &[9, 10, 11, 94, 96];

type Key = [u32; 4];

fn clock() -> SessionClock {
    SessionClock::fixed(
        SessionDate { year: 2026, month: 9, day: 20, hour: 22, minute: 0, second: 0, millisecond: 0 },
        SessionDate { year: 2026, month: 9, day: 20, hour: 14, minute: 0, second: 0, millisecond: 0 },
    )
}

fn templates() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir")
}

fn template(provider: &mut TemplateProvider, noun_hash: u32) -> NounTemplate {
    provider
        .template_for(noun_hash)
        .expect("load template")
        .unwrap_or_else(|| panic!("desvir has no template for {:?}", db1_dehash(noun_hash)))
        .clone()
}

fn name(hash: u32) -> String {
    db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

/// Every keyed table the session names — the 4-dword-key, valueless ones —
/// as its full key set, read through the reverse-reference reader (`TYPEX`
/// decodes under it too: same page shape). `NAME` and `SPAMAP` are skipped
/// by their header.
fn keyed_tables(view: &mut DbView) -> BTreeMap<u32, BTreeSet<Key>> {
    let mut out = BTreeMap::new();
    for table in view.tables().to_vec() {
        let page = view.pages_mut().get(table.root).expect("root page").to_vec();
        let word = |i: usize| u32::from_be_bytes(page[i * 4..i * 4 + 4].try_into().unwrap());
        if word(3) != 4 || word(4) != 0 {
            continue;
        }
        let keys: BTreeSet<Key> = ReferenceTable::open(view, table.name_hash)
            .expect("open keyed table")
            .iter()
            .map(|entry| {
                let entry = entry.expect("walk keyed table");
                [entry.target.word0, entry.target.word1, entry.referrer.word0, entry.referrer.word1]
            })
            .collect();
        out.insert(table.name_hash, keys);
    }
    out
}

fn roots(view: &DbView) -> BTreeMap<u32, u32> {
    view.tables().iter().map(|t| (t.name_hash, t.root.page)).collect()
}

#[test]
fn reminted_references_follow_the_insert_in_counted_arrays_and_reverse_tables() {
    use e3d_io::record::descriptor::DescriptorValue;
    use e3d_io::spatial::SpatialPolicy;
    use e3d_io::write::Transaction;

    let source = common::write_fixture::copy_source(AMS251142);
    if common::missing(&[source.to_str().unwrap(), DESVIR]) {
        return;
    }
    let request = |user| SessionRequest { user, comment: "counted reference remint", clock: Some(clock()) };
    for concurrent in [false, true] {
        let copy = DbCopy::of(AMS251142);
        let path = &copy.path;
        let (head, tail) = (db1_hash("HCREF"), db1_hash("TCREF"));
        let mut view = DbView::open(path).unwrap();
        let before = keyed_tables(&mut view);
        let [w0, w1, r0, r1] = *before[&head].first().unwrap();
        let original = RefNo::new(w0, w1);
        let referrer = RefNo::new(r0, r1);
        let mut engine = ReadOnlyEngine::open(path).unwrap();
        let target = draft_of(&mut engine, original);
        let r = draft_of(&mut engine, referrer);
        let t = template(&mut templates(), r.noun_hash);
        let mut tb = templates();
        let mut b = Transaction::open(path, &mut tb).unwrap().with_spatial(SpatialPolicy::Off);
        let given = b.insert(target.owner, target.noun_hash, None, |_, _| Ok(())).unwrap();
        b.set_value(referrer, "HCREF", &DescriptorValue::RefNoArray(vec![given])).unwrap();
        b.set_value(referrer, "TCREF", &DescriptorValue::RefNoArray(vec![original, given])).unwrap();
        if concurrent {
            let mut ta = templates();
            let mut a = Transaction::open(path, &mut ta).unwrap().with_spatial(SpatialPolicy::Off);
            assert_eq!(a.insert(target.owner, target.noun_hash, None, |_, _| Ok(())).unwrap(), given);
            a.commit(&request("A")).unwrap();
        }
        let commit = b.commit_reporting(&request("B")).unwrap();
        assert_eq!(commit.reminted.len(), usize::from(concurrent));
        let written = if concurrent {
            assert_eq!(commit.reminted[0].0, given);
            assert_ne!(commit.reminted[0].1, given);
            commit.reminted[0].1
        } else {
            given
        };
        let mut latest = ReadOnlyEngine::open(path).unwrap();
        assert_eq!(draft_of(&mut latest, given).noun_hash, target.noun_hash);
        assert_eq!(draft_of(&mut latest, written).noun_hash, target.noun_hash);
        let updated = draft_of(&mut latest, referrer);
        let tables = keyed_tables(&mut DbView::open(path).unwrap());
        for (hash, expected) in [(head, vec![written]), (tail, vec![original, written])] {
            let (code, words) = updated.explicit_words(hash).unwrap();
            assert_eq!(code, REFERENCE_ARRAY_TYPE_CODE);
            assert_eq!(words[0] as usize, expected.len());
            assert!(words[1 + 2 * expected.len()..].iter().all(|&word| word == 0));
            assert_eq!(reference_array(&updated, &t, hash).unwrap(), expected);
            let edges: BTreeSet<_> = tables[&hash].iter()
                .filter(|k| k[2..] == [r0, r1]).copied().collect();
            assert_eq!(edges, expected.iter().map(|v| [v.word0, v.word1, r0, r1]).collect());
        }
        assert_eq!(keyed_tables(&mut view), before);
    }
}

fn draft_of(engine: &mut ReadOnlyEngine, refno: RefNo) -> RecordDraft {
    let view = engine.find_element(refno).expect("lookup").unwrap_or_else(|| panic!("{refno} is indexed"));
    RecordDraft::from_record_bytes(&view.raw_bytes).expect("draft")
}

/// The first element of `noun`, the largest word1 in use, and the count.
fn survey(engine: &mut ReadOnlyEngine, noun: &str) -> (RefNo, u32, usize) {
    let wanted = db1_hash(noun);
    let mut first = None;
    let mut max_word1 = 0;
    let mut count = 0;
    for element in engine.scan_elements(ScanTier::Header).expect("scan") {
        let element = element.expect("header");
        count += 1;
        max_word1 = max_word1.max(element.refno.word1);
        if first.is_none() && element.noun_hash == wanted {
            first = Some(element.refno);
        }
    }
    (first.unwrap_or_else(|| panic!("the sample has a {noun}")), max_word1, count)
}

fn tally(path: &std::path::Path, from: u32, to: u32) -> (u64, u64, u64) {
    let mut view = DbView::open(path).expect("open");
    let diff = view
        .diff_sessions(SessionSelector::Exact(from), SessionSelector::Exact(to))
        .expect("diff");
    let t = diff.tally();
    (t.deleted, t.inserted, t.modified)
}

/// The file before a write is unchanged up to that write's previous end (bar
/// page 0's commit words), and the new pages follow contiguously.
fn assert_bytes(before: &[u8], copy: &DbCopy, report: &e3d_io::write::CommitReport) {
    let bytes = copy.current_bytes();
    let page_bytes = 4 * page_word(before, 2048, 0, 13) as usize;
    let old_last = report.previous.end.page as usize;
    let new_end = *report.appended_pages.iter().max().unwrap() as usize;
    assert_prefix_unchanged(before, &bytes, page_bytes, old_last, PAGE0_COMMIT_WORDS);
    assert_appended_contiguous(&bytes, page_bytes, old_last, new_end, &[3, 5, 7]);
}

/// A new ZONE under the first SITE, with `ISPE` (type 16, implicit-resident)
/// and `SPCREF` (type 16, explicit-resident, no table in the sample yet) set:
/// it carries the `TYPEX` `RecordDraft::from_template` gives it, and the write
/// files that key and both edges — building the
/// `SPCREF` table and listing it behind the eight the sample has — and every
/// other table, page for page, stays.
#[test]
fn a_new_zone_files_its_typex_key_and_its_reference_edges_and_builds_a_missing_table() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let zone_hash = db1_hash("ZONE");
    let (ispe, spcref) = (db1_hash("ISPE"), db1_hash("SPCREF"));
    let zone_template = template(&mut provider, zone_hash);
    assert!(
        zone_template.attrs.iter().any(|a| a.hash == typex_table_hash() && a.storage_type_code == 14),
        "ZONE's template lists TYPEX"
    );
    for (hash, offset_is_implicit) in [(ispe, true), (spcref, false)] {
        let attr = zone_template.attrs.iter().find(|a| a.hash == hash).expect("ZONE lists the attribute");
        assert_eq!(attr.storage_type_code, 16, "{} is a type-16 reference", name(hash));
        assert_eq!(attr.wide.location.word_offset() != 0, offset_is_implicit, "{} residence", name(hash));
    }

    let (before, roots_before, base_sesno) = {
        let mut view = DbView::open(&copy.path).expect("open");
        (keyed_tables(&mut view), roots(&view), view.session().sesno)
    };
    assert_eq!(roots_before.len(), 8, "the sample names eight tables");
    assert!(before.contains_key(&ispe) && !before.contains_key(&spcref), "ISPE has a table, SPCREF has none yet");
    // A real specification the sample already files ISPE edges under, and a
    // fabricated catalogue refno for SPCREF (targets live in other databases).
    let ispe_target = {
        let first = before[&ispe].iter().next().expect("ISPE has edges");
        RefNo::new(first[0], first[1])
    };
    let spcref_target = RefNo::new(13_244, 424_242);

    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let (site, max_word1, count_before) = survey(&mut engine, "SITE");
    let zone = RefNo::new(site.word0, max_word1 + 3000);
    let mut zone_draft = RecordDraft::from_template(zone, site, &zone_template).expect("zone draft");
    assert!(set_reference(&mut zone_draft, &zone_template, ispe, ispe_target));
    assert!(set_reference(&mut zone_draft, &zone_template, spcref, spcref_target));
    assert_eq!(reference_value(&zone_draft, &zone_template, ispe), Some(ispe_target));
    assert_eq!(reference_value(&zone_draft, &zone_template, spcref), Some(spcref_target));
    assert_eq!(
        zone_draft.explicit_words(typex_table_hash()),
        Some((KEYED_TYPE_CODE, vec![1, zone_hash])),
        "from_template gave it TYPEX"
    );
    let mut site_draft = draft_of(&mut engine, site);
    site_draft.push_member(zone);
    drop(engine);

    let report = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: a zone with ISPE and SPCREF", clock: Some(clock()) },
        &[ElementWrite::Insert(zone_draft), ElementWrite::Update(site_draft)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write");
    assert_eq!(report.written.sesno, base_sesno + 1);
    assert_eq!(tally(&copy.path, base_sesno, base_sesno + 1), (0, 1, 1));

    // --- the directory: nine tables, SPCREF appended, a fresh leaf root ---
    let mut view = DbView::open(&copy.path).expect("reopen");
    let roots_after = roots(&view);
    assert_eq!(view.tables().len(), 9, "SPCREF was added to the directory");
    assert_eq!(view.tables()[8].name_hash, spcref, "behind the existing eight");
    let spcref_root = view.table_root(spcref).expect("SPCREF root");
    {
        let page = view.pages_mut().get(spcref_root).expect("root").to_vec();
        let word = |i: usize| u32::from_be_bytes(page[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(
            [word(0), word(1), word(2), word(3), word(4), word(5)],
            [5, spcref, 0, 4, 0, 0],
            "page type 5, the name hash, a leaf, key 4, no value, flags 0 — sub_5AFF6D0's header"
        );
    }
    for (table, root) in &roots_before {
        if *table == typex_table_hash() || *table == ispe {
            assert_ne!(roots_after[table], *root, "{} was rewritten", name(*table));
        } else {
            assert_eq!(roots_after[table], *root, "{} was not touched, not even copied", name(*table));
        }
    }

    // --- the keys: exactly the three new ones, nothing else moved ---
    let after = keyed_tables(&mut view);
    let typex_key: Key = [zone_hash, zone.word0, zone.word1, 0];
    let ispe_key: Key = [ispe_target.word0, ispe_target.word1, zone.word0, zone.word1];
    let spcref_key: Key = [spcref_target.word0, spcref_target.word1, zone.word0, zone.word1];
    for (table, keys) in &before {
        let mut expected = keys.clone();
        if *table == typex_table_hash() {
            expected.insert(typex_key);
        }
        if *table == ispe {
            expected.insert(ispe_key);
        }
        assert_eq!(&after[table], &expected, "{} keys", name(*table));
    }
    assert_eq!(after[&spcref], BTreeSet::from([spcref_key]), "the new table holds the one edge");

    // --- through the reader's own question ---
    let referrers = ReferenceTable::open(&mut view, spcref).unwrap().referrers_of(spcref_target).unwrap();
    assert_eq!(referrers, vec![zone]);
    let referrers = ReferenceTable::open(&mut view, ispe).unwrap().referrers_of(ispe_target).unwrap();
    assert!(referrers.contains(&zone), "the zone is among {ispe_target}'s ISPE referrers");
    drop(view);

    // --- the record: TYPEX first, as ZONE seeds no prefix, then SPCREF — the
    // order E3D 3.1 lays out the elements it creates in
    // (`examples/typex_position_census.rs`); the two references where set ---
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open written");
    let record = engine.find_element(zone).expect("lookup").expect("indexed");
    let parsed = ParsedElement::parse_as(&record.raw_bytes, engine.text_format()).expect("parse");
    let typex_field = parsed.explicit_attributes.first().expect("the stream is not empty");
    assert_eq!(typex_field.hash, typex_table_hash(), "TYPEX opens the explicit stream");
    assert_eq!(typex_field.type_code, KEYED_TYPE_CODE);
    assert_eq!(typex_field.value, ExplicitValue::RawWords(vec![1, zone_hash]));
    assert_eq!(parsed.explicit_attributes.iter().filter(|a| a.hash == typex_table_hash()).count(), 1);
    let spcref_field = parsed.explicit_attributes.iter().find(|a| a.hash == spcref).expect("SPCREF stored");
    assert_eq!(spcref_field.type_code, REFERENCE_TYPE_CODE);
    assert_eq!(spcref_field.value, ExplicitValue::RefNo(spcref_target));
    let written = RecordDraft::from_record_bytes(&record.raw_bytes).unwrap();
    assert_eq!(reference_value(&written, &zone_template, ispe), Some(ispe_target));
    assert_eq!(
        table_keys(&written, &zone_template).expect("keys"),
        BTreeSet::from([(typex_table_hash(), typex_key), (ispe, ispe_key), (spcref, spcref_key)])
    );
    let (_, _, count_after) = survey(&mut engine, "SITE");
    assert_eq!(count_after, count_before + 1);

    assert_bytes(&copy.original, &copy, &report);
}

/// Take the first `SPRE` edge `[A, R]`: pointing `R`'s `SPRE` at `B` moves the
/// edge from `A` to `B` and touches no other table; deleting `R` then
/// withdraws every key `R` made — its `SPRE` edge and its `TYPEX` key among
/// them — and nothing that belongs to any other element.
#[test]
fn changing_a_reference_moves_its_edge_and_deleting_the_element_withdraws_all_its_keys() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let spre = db1_hash("SPRE");

    let (before, roots_before, sesno) = {
        let mut view = DbView::open(&copy.path).expect("open");
        (keyed_tables(&mut view), roots(&view), view.session().sesno)
    };
    let spre_keys = &before[&spre];
    let first = spre_keys.iter().next().expect("SPRE has edges");
    let (a, r) = (RefNo::new(first[0], first[1]), RefNo::new(first[2], first[3]));
    let last = spre_keys.iter().next_back().unwrap();
    let mut b = RefNo::new(last[0], last[1]);
    if b == a {
        b = RefNo::new(a.word0, a.word1 + 1);
    }

    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let r_draft = draft_of(&mut engine, r);
    let r_template = template(&mut provider, r_draft.noun_hash);
    assert_eq!(reference_value(&r_draft, &r_template, spre), Some(a), "the edge says what the record says");
    let r_keys_before = table_keys(&r_draft, &r_template).expect("keys");
    assert!(r_keys_before.contains(&(spre, *first)));
    let r_has_typex = r_keys_before.iter().any(|(table, _)| *table == typex_table_hash());
    // Every key R makes is in its table now.
    for (table, key) in &r_keys_before {
        assert!(before[table].contains(key), "{} holds {key:?} before", name(*table));
    }
    let owner = r_draft.owner;
    drop(engine);

    // --- S+1: R's SPRE goes from A to B ---
    let mut changed = r_draft.clone();
    assert!(set_reference(&mut changed, &r_template, spre, b));
    let report = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: move an SPRE edge", clock: Some(clock()) },
        &[ElementWrite::Update(changed)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write S+1");
    assert_eq!(tally(&copy.path, sesno, sesno + 1), (0, 0, 1));
    assert_bytes(&copy.original, &copy, &report);
    let bytes_after1 = copy.current_bytes();

    let mut view = DbView::open(&copy.path).expect("reopen");
    let after1 = keyed_tables(&mut view);
    let roots_after1 = roots(&view);
    let moved: Key = [b.word0, b.word1, r.word0, r.word1];
    for (table, keys) in &before {
        let mut expected = keys.clone();
        if *table == spre {
            expected.remove(first);
            expected.insert(moved);
        }
        assert_eq!(&after1[table], &expected, "{} keys after the change", name(*table));
        if *table != spre {
            assert_eq!(roots_after1[table], roots_before[table], "{} was not even copied", name(*table));
        }
    }
    let mut table = ReferenceTable::open(&mut view, spre).unwrap();
    assert!(!table.referrers_of(a).unwrap().contains(&r), "{r} no longer references {a}");
    assert!(table.referrers_of(b).unwrap().contains(&r), "{r} now references {b}");
    drop(view);

    // --- S+2: R is deleted (and taken out of its owner's members) ---
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let mut owner_draft = draft_of(&mut engine, owner);
    assert!(owner_draft.remove_member(r), "{owner} lists {r}");
    drop(engine);
    let report = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: delete a referrer", clock: Some(clock()) },
        &[ElementWrite::Delete(r), ElementWrite::Update(owner_draft)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write S+2");
    assert_eq!(tally(&copy.path, sesno + 1, sesno + 2), (1, 0, 1));
    assert_bytes(&bytes_after1, &copy, &report);

    let mut view = DbView::open(&copy.path).expect("reopen");
    let after2 = keyed_tables(&mut view);
    let mut withdrawn = 0usize;
    for (table, keys) in &after1 {
        let expected: BTreeSet<Key> = keys
            .iter()
            .copied()
            .filter(|key| {
                let mine = if *table == typex_table_hash() {
                    (key[1], key[2]) == (r.word0, r.word1)
                } else {
                    (key[2], key[3]) == (r.word0, r.word1)
                };
                withdrawn += usize::from(mine);
                !mine
            })
            .collect();
        assert_eq!(&after2[table], &expected, "{} keys after the delete", name(*table));
    }
    let expected_withdrawn = 1 + usize::from(r_has_typex);
    assert!(
        withdrawn >= expected_withdrawn,
        "R made at least {expected_withdrawn} keys (its SPRE edge{}) and every one went",
        if r_has_typex { " and its TYPEX key" } else { "" }
    );
    assert!(!ReferenceTable::open(&mut view, spre).unwrap().referrers_of(b).unwrap().contains(&r));
    drop(view);
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    assert!(engine.find_element(r).unwrap().is_none(), "{r} is gone from the index");
}

/// A type-17 reference array files one edge per entry (`sub_5AB91B0` case 17,
/// `sub_5AB3620`): on the cable-tray database, every key the first `HCREF`
/// referrer `R` makes is in its table; replacing one entry of `R`'s `HCREF`
/// moves exactly that edge and copies no other table; deleting `R` withdraws
/// every key it made — its `HCREF` and `TCREF` edges and its `TYPEX` key —
/// and no one else's.
#[test]
fn a_reference_array_moves_one_edge_per_entry_and_a_deleted_referrer_withdraws_them_all() {
    if common::missing(&[AMS251142, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS251142);
    let mut provider = templates();
    let (hcref, tcref) = (db1_hash("HCREF"), db1_hash("TCREF"));

    let (before, roots_before, sesno) = {
        let mut view = DbView::open(&copy.path).expect("open");
        (keyed_tables(&mut view), roots(&view), view.session().sesno)
    };
    assert!(
        before.contains_key(&hcref) && before.contains_key(&tcref),
        "the cable-tray database files HCREF and TCREF: {:?}",
        before.keys().map(|k| name(*k)).collect::<Vec<_>>()
    );

    // R: the first HCREF referrer that has both an HCREF and a TCREF set, so
    // that the delete has two arrays' worth of edges to withdraw.
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let mut chosen = None;
    for key in &before[&hcref] {
        let r = RefNo::new(key[2], key[3]);
        let draft = draft_of(&mut engine, r);
        let template = template(&mut provider, draft.noun_hash);
        let hcref_targets = reference_array(&draft, &template, hcref).unwrap_or_default();
        let tcref_targets = reference_array(&draft, &template, tcref).unwrap_or_default();
        if !hcref_targets.is_empty() && !tcref_targets.is_empty() {
            chosen = Some((r, draft, template, hcref_targets, tcref_targets));
            break;
        }
    }
    let (r, r_draft, r_template, hcref_targets, tcref_targets) = chosen.expect("a referrer with HCREF and TCREF set");
    let r_attr = r_template.attrs.iter().find(|a| a.hash == hcref).expect("template lists HCREF");
    assert_eq!(r_attr.storage_type_code, 17, "HCREF is a type-17 array on {}", name(r_draft.noun_hash));
    assert_eq!(r_attr.wide.location.word_offset(), 0, "explicit-resident");
    let (_, hcref_data) = r_draft.explicit_words(hcref).expect("HCREF stored explicitly");
    assert_eq!(hcref_data[0] as usize, hcref_targets.len(), "the count word says how many are set");

    // Every key R makes is in its table now — HCREF and TCREF edges, one per
    // entry, and the TYPEX key.
    let r_keys_before = table_keys(&r_draft, &r_template).expect("keys");
    for target in &hcref_targets {
        assert!(r_keys_before.contains(&(hcref, [target.word0, target.word1, r.word0, r.word1])));
    }
    for target in &tcref_targets {
        assert!(r_keys_before.contains(&(tcref, [target.word0, target.word1, r.word0, r.word1])));
    }
    assert!(r_keys_before.iter().any(|(table, _)| *table == typex_table_hash()), "{} lists TYPEX", name(r_draft.noun_hash));
    for (table, key) in &r_keys_before {
        assert!(before[table].contains(key), "{} holds {key:?} before", name(*table));
    }
    let owner = r_draft.owner;
    drop(engine);

    // --- S+1: the first HCREF entry A becomes B; the rest of the array stays ---
    let a = hcref_targets[0];
    let b = RefNo::new(a.word0, a.word1 + 500_000);
    assert!(!before[&hcref].contains(&[b.word0, b.word1, r.word0, r.word1]), "B is a fresh target");
    let mut new_targets = hcref_targets.clone();
    new_targets[0] = b;
    let mut changed = r_draft.clone();
    assert!(set_reference_array(&mut changed, &r_template, hcref, &new_targets));
    assert_eq!(reference_array(&changed, &r_template, hcref), Some(new_targets.clone()));
    let report = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: re-point one HCREF entry", clock: Some(clock()) },
        &[ElementWrite::Update(changed)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write S+1");
    assert_eq!(tally(&copy.path, sesno, sesno + 1), (0, 0, 1));
    assert_bytes(&copy.original, &copy, &report);
    let bytes_after1 = copy.current_bytes();

    let mut view = DbView::open(&copy.path).expect("reopen");
    let after1 = keyed_tables(&mut view);
    let roots_after1 = roots(&view);
    let (gone, came): (Key, Key) = ([a.word0, a.word1, r.word0, r.word1], [b.word0, b.word1, r.word0, r.word1]);
    for (table, keys) in &before {
        let mut expected = keys.clone();
        if *table == hcref {
            // A is withdrawn only if no other entry of R still names it.
            if !new_targets.contains(&a) {
                expected.remove(&gone);
            }
            expected.insert(came);
        }
        assert_eq!(&after1[table], &expected, "{} keys after the change", name(*table));
        if *table != hcref {
            assert_eq!(roots_after1[table], roots_before[table], "{} was not even copied", name(*table));
        }
    }
    {
        let mut table = ReferenceTable::open(&mut view, hcref).unwrap();
        assert!(table.referrers_of(b).unwrap().contains(&r), "{r} now references {b}");
        if !new_targets.contains(&a) {
            assert!(!table.referrers_of(a).unwrap().contains(&r), "{r} no longer references {a}");
        }
    }
    drop(view);
    {
        let mut engine = ReadOnlyEngine::open(&copy.path).expect("open written");
        let record = engine.find_element(r).expect("lookup").expect("indexed");
        let parsed = ParsedElement::parse_as(&record.raw_bytes, engine.text_format()).expect("parse");
        let field = parsed.explicit_attributes.iter().find(|f| f.hash == hcref).expect("HCREF stored");
        assert_eq!(field.type_code, REFERENCE_ARRAY_TYPE_CODE, "17 << 10, as every corpus field states");
        let written = RecordDraft::from_record_bytes(&record.raw_bytes).unwrap();
        assert_eq!(reference_array(&written, &r_template, hcref), Some(new_targets.clone()));
        assert_eq!(reference_array(&written, &r_template, tcref), Some(tcref_targets.clone()), "TCREF untouched");
    }

    // --- S+2: R is deleted (and taken out of its owner's members) ---
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let mut owner_draft = draft_of(&mut engine, owner);
    assert!(owner_draft.remove_member(r), "{owner} lists {r}");
    drop(engine);
    let report = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: delete a cable-tray referrer", clock: Some(clock()) },
        &[ElementWrite::Delete(r), ElementWrite::Update(owner_draft)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write S+2");
    assert_eq!(tally(&copy.path, sesno + 1, sesno + 2), (1, 0, 1));
    assert_bytes(&bytes_after1, &copy, &report);

    let mut view = DbView::open(&copy.path).expect("reopen");
    let after2 = keyed_tables(&mut view);
    let mut withdrawn = 0usize;
    for (table, keys) in &after1 {
        let expected: BTreeSet<Key> = keys
            .iter()
            .copied()
            .filter(|key| {
                let mine = if *table == typex_table_hash() {
                    (key[1], key[2]) == (r.word0, r.word1)
                } else {
                    (key[2], key[3]) == (r.word0, r.word1)
                };
                withdrawn += usize::from(mine);
                !mine
            })
            .collect();
        assert_eq!(&after2[table], &expected, "{} keys after the delete", name(*table));
    }
    let distinct_hcref: BTreeSet<(u32, u32)> = new_targets.iter().map(|t| (t.word0, t.word1)).collect();
    let distinct_tcref: BTreeSet<(u32, u32)> = tcref_targets.iter().map(|t| (t.word0, t.word1)).collect();
    assert!(
        withdrawn > distinct_hcref.len() + distinct_tcref.len(),
        "R made {} HCREF, {} TCREF edges and a TYPEX key; {withdrawn} went",
        distinct_hcref.len(),
        distinct_tcref.len()
    );
    assert!(!ReferenceTable::open(&mut view, hcref).unwrap().referrers_of(b).unwrap().contains(&r));
    drop(view);
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    assert!(engine.find_element(r).unwrap().is_none(), "{r} is gone from the index");
    eprintln!(
        "{}: R = {} {r} with {} HCREF and {} TCREF entries; tables before {:?}; {withdrawn} keys withdrawn on delete",
        AMS251142,
        name(r_draft.noun_hash),
        hcref_targets.len(),
        tcref_targets.len(),
        before.iter().map(|(t, keys)| (name(*t), keys.len())).collect::<Vec<_>>()
    );
}

/// A `BOX` — whose template lists no `TYPEX` — gets neither field nor key,
/// like the 45 boxes of the sample; and a write **without** templates, even of
/// a ZONE with a reference set, leaves every table page where it was.
#[test]
fn a_noun_without_typex_gets_no_key_and_a_write_without_templates_moves_no_table() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let (box_hash, zone_hash) = (db1_hash("BOX"), db1_hash("ZONE"));
    let box_template = template(&mut provider, box_hash);
    assert!(!box_template.attrs.iter().any(|a| a.hash == typex_table_hash()), "BOX lists no TYPEX");
    let zone_template = template(&mut provider, zone_hash);

    let (before, roots_before, sesno) = {
        let mut view = DbView::open(&copy.path).expect("open");
        (keyed_tables(&mut view), roots(&view), view.session().sesno)
    };
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let (zone, max_word1, _) = survey(&mut engine, "ZONE");
    let (site, _, _) = survey(&mut engine, "SITE");
    let new_box = RefNo::new(zone.word0, max_word1 + 4000);
    let new_zone = RefNo::new(zone.word0, max_word1 + 4001);

    // --- S+1, with templates: a BOX ---
    let box_draft = {
        let mut implicit = vec![0u32; 11];
        implicit.extend_from_slice(&box_template.defaults.implicit);
        RecordDraft::new(new_box, box_hash, zone, implicit, vec![], vec![]).unwrap()
    };
    let mut zone_draft = draft_of(&mut engine, zone);
    zone_draft.push_member(new_box);
    drop(engine);
    write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: a box", clock: Some(clock()) },
        &[ElementWrite::Insert(box_draft), ElementWrite::Update(zone_draft)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    )
    .expect("write S+1");
    assert_eq!(tally(&copy.path, sesno, sesno + 1), (0, 1, 1));
    {
        let mut view = DbView::open(&copy.path).expect("reopen");
        assert_eq!(roots(&view), roots_before, "no table was copied for a BOX");
        assert_eq!(keyed_tables(&mut view), before);
        drop(view);
        let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
        let record = engine.find_element(new_box).unwrap().expect("box indexed");
        let parsed = ParsedElement::parse_as(&record.raw_bytes, engine.text_format()).unwrap();
        assert!(!parsed.explicit_attributes.iter().any(|a| a.hash == typex_table_hash()), "no TYPEX on a BOX");
    }

    // --- S+2, without templates: a ZONE with ISPE set, tables untouched ---
    let ispe_target = RefNo::new(13_245, 918_008);
    let mut zone2 = {
        let mut implicit = vec![0u32; 11];
        implicit.extend_from_slice(&zone_template.defaults.implicit);
        RecordDraft::new(new_zone, zone_hash, site, implicit, vec![], vec![]).unwrap()
    };
    assert!(set_reference(&mut zone2, &zone_template, db1_hash("ISPE"), ispe_target));
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let mut site_draft = draft_of(&mut engine, site);
    site_draft.push_member(new_zone);
    drop(engine);
    write_element_session(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: a zone, no templates", clock: Some(clock()) },
        &[ElementWrite::Insert(zone2), ElementWrite::Update(site_draft)],
        &[],
    )
    .expect("write S+2");
    assert_eq!(tally(&copy.path, sesno + 1, sesno + 2), (0, 1, 1));
    let mut view = DbView::open(&copy.path).expect("reopen");
    assert_eq!(roots(&view), roots_before, "without templates every table root is carried over");
    assert_eq!(keyed_tables(&mut view), before);
    drop(view);
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let record = engine.find_element(new_zone).unwrap().expect("zone indexed");
    let parsed = ParsedElement::parse_as(&record.raw_bytes, engine.text_format()).unwrap();
    assert!(
        !parsed.explicit_attributes.iter().any(|a| a.hash == typex_table_hash()),
        "a draft not made from the template carries no TYPEX, and nothing adds one"
    );
}

/// 旧记录的类型 18 集合字段解析不成记录串时，带模板的更新整笔拒绝，文件一字不动。
/// 按键索引从集合条目派生，把解析不了的数据当成空集，差分就会删错或漏删键。
#[test]
fn an_update_over_an_unparsable_set_field_is_refused_and_writes_nothing() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let udastb = db1_hash("UDASTB");

    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    let (refno, _) = common::first_element_with_noun(&mut engine, |noun| {
        provider
            .template_for(noun)
            .ok()
            .flatten()
            .is_some_and(|t| t.attrs.iter().any(|a| a.hash == udastb && a.storage_type_code == 18))
    })
    .expect("a noun whose template lists UDASTB as a set");
    let original = draft_of(&mut engine, refno);
    drop(engine);
    assert!(original.explicit_words(udastb).is_none(), "the sample sets no UDASTB");

    // 不带模板的写入不派生按键索引，畸形字段原样落盘：长度字说 3，数据只有 2 个字。
    let mut malformed = original.clone();
    malformed.set_explicit_words(udastb, SET_TYPE_CODE, vec![3, 1]);
    write_element_session(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: an unparsable set", clock: Some(clock()) },
        &[ElementWrite::Update(malformed)],
        &[],
    )
    .expect("a write without templates derives no keys");
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("reopen");
    assert_eq!(draft_of(&mut engine, refno).explicit_words(udastb), Some((SET_TYPE_CODE, vec![3, 1])));
    drop(engine);

    // 带模板清掉这个集合：旧记录的键派生不出来，整笔拒绝。
    let before = copy.current_bytes();
    let refused = write_element_session_with(
        &copy.path,
        &SessionRequest { user: "e3dio", comment: "e3d-io tables: clear the set", clock: Some(clock()) },
        &[ElementWrite::Update(original)],
        &[],
        WriteOptions { templates: Some(&mut provider) },
    );
    assert!(
        matches!(&refused, Err(WriteError::UnparsableSet { refno: r, hash }) if *r == refno && *hash == udastb),
        "the old record's set cannot be keyed: {refused:?}"
    );
    assert_eq!(copy.current_bytes(), before, "a refused write leaves the file as it was");
}

/// Read the stored UDASTB pages independently of the writer. A leaf carries
/// no value. A separator carries a page number and an extent.
fn set_index_words(view: &mut DbView) -> Vec<Vec<u32>> {
    fn walk(view: &mut DbView, page: e3d_io::page::PageId, keys: &mut Vec<Vec<u32>>, depth: u32) {
        assert!(depth < 8);
        let data = view.pages_mut().get(page).unwrap().to_vec();
        let (dwords, remainder) = data.as_chunks::<4>();
        assert!(remainder.is_empty());
        let words: Vec<_> = dwords.iter().copied().map(u32::from_be_bytes).collect();
        assert_eq!(&words[..2], &[5, db1_hash("UDASTB")]);
        assert_eq!(&words[3..6], &[u32::MAX, 0, 1]);
        let end = words.len() - words[6] as usize;
        let mut at = 7;
        while at < end {
            let len = words[at] as usize;
            let key = words[at + 1..at + 1 + len].to_vec();
            at += len + 1;
            if words[2] == 0 {
                keys.push(key);
            } else {
                assert_eq!(words[at + 1], 1);
                walk(view, e3d_io::page::PageId::primary(words[at]), keys, depth + 1);
                at += 2;
            }
        }
        assert_eq!(at, end);
    }
    let root = view.tables().iter().find(|t| t.name_hash == db1_hash("UDASTB")).unwrap().root;
    let mut keys = Vec::new();
    walk(view, root, &mut keys, 0);
    keys
}

#[test]
fn native_set_index_tracks_full_payload_replacement_split_and_clear() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let hash = db1_hash("UDASTB");
    let mut engine = ReadOnlyEngine::open(&copy.path).unwrap();
    let (id, _) = common::first_element_with_noun(&mut engine, |noun| {
        provider.template_for(noun).unwrap().is_some_and(|t| {
            t.attrs.iter().any(|a| a.hash == hash && a.storage_type_code == 18)
        })
    }).unwrap();
    let original = draft_of(&mut engine, id);
    drop(engine);
    let request = SessionRequest { user: "e3dio", comment: "set index", clock: Some(clock()) };
    let mut large = vec![100];
    for i in (0..100).rev() {
        large.extend([4, 400 + i, 0x61626364, i + 1]);
    }
    let mut expected = Vec::new();
    for data in [
        vec![1, 3, 0x2c14ae78, 0x41697200],
        vec![2, 3, 0x2c14ae78, 0x47617300, 4, 0x2c14ae79, 0x4c697175, 0x69640000],
        large,
        vec![1, 3, 499, 0x58590000],
        vec![],
    ] {
        let mut draft = original.clone();
        if !data.is_empty() {
            draft.set_explicit_words(hash, SET_TYPE_CODE, data.clone());
        }
        let mut previous = DbView::open(&copy.path).unwrap();
        let had_table = previous.tables().iter().any(|t| t.name_hash == hash);
        write_element_session_with(
            &copy.path, &request, &[ElementWrite::Update(draft)], &[],
            WriteOptions { templates: Some(&mut provider) },
        ).unwrap();
        if had_table {
            assert_eq!(set_index_words(&mut previous), expected, "old root must remain readable");
        }
        expected.clear();
        let mut at = 1;
        while at < data.len() {
            let end = at + data[at] as usize;
            let mut key = data[at + 1..end].to_vec();
            key.extend([0, id.word0, id.word1]);
            expected.push(key);
            at = end;
        }
        expected.sort();
        let mut after = DbView::open(&copy.path).unwrap();
        assert_eq!(set_index_words(&mut after), expected);
        let mut engine = ReadOnlyEngine::open(&copy.path).unwrap();
        let actual = draft_of(&mut engine, id).explicit_words(hash);
        assert_eq!(actual, (!data.is_empty()).then_some((SET_TYPE_CODE, data)));
    }
}

/// Point E3DIO_SET_SAMPLES at a flat directory of native ENGITE / XPITEM
/// databases. Each database is edited only in a private temporary directory.
#[test]
#[ignore = "requires populated E3DIO_SET_SAMPLES"]
fn native_set_rewrite_and_restore_every_entry() {
    use e3d_io::index::IndexCursor;
    use e3d_io::record::descriptor::DescriptorValue;
    use e3d_io::record::read_element_record;
    use e3d_io::record::text::TextFormat;

    let dir = std::env::var_os("E3DIO_SET_SAMPLES").expect("set E3DIO_SET_SAMPLES");
    let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path())
        .filter(|p| p.is_file() && p.to_string_lossy().ends_with("_0001")).collect();
    paths.sort();
    assert!(!paths.is_empty(), "expected at least one database");
    let hash = db1_hash("UDASTB");
    let request = SessionRequest { user: "e3dio", comment: "native sets", clock: Some(clock()) };
    let mut totals = (0, 0, 0);
    for source in paths {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(source.file_name().unwrap());
        std::fs::copy(&source, &path).unwrap();
        let mut old = DbView::open(&path).unwrap();
        let ext = old.index_root().ext;
        let entries = IndexCursor::new(&mut old).walk().collect::<Result<Vec<_>, _>>().unwrap();
        let mut records = Vec::new();
        for entry in entries {
            let record = read_element_record(old.pages_mut(), ext, &entry.entry()).unwrap();
            let draft = RecordDraft::from_record_bytes(&record.raw_bytes).unwrap();
            if let Some((code, data)) = draft.explicit_words(hash) {
                assert_eq!(code, SET_TYPE_CODE);
                records.push((draft, data));
            }
        }
        assert!(!records.is_empty(), "no populated sets in {source:?}");
        let mut provider = TemplateProvider::open("schema/e3d31/binaries/engvir.dat", None).unwrap();
        let original = set_index_words(&mut old);
        let mut previous = original.clone();
        for change in [true, false] {
            let mut expected = Vec::new();
            let mut updates = Vec::new();
            for (record, stored) in &records {
                let mut draft = record.clone();
                let mut data = stored.clone();
                let mut at = 1;
                for _ in 0..data[0] {
                    let end = at + data[at] as usize;
                    assert!(end >= at + 3);
                    if change {
                        data[end - 1] ^= 1;
                    }
                    let mut key = data[at + 1..end].to_vec();
                    key.extend([0, draft.refno.word0, draft.refno.word1]);
                    expected.push(key);
                    at = end;
                }
                assert_eq!(at, data.len());
                let t = provider.template_for(draft.noun_hash).unwrap().expect("native noun template");
                draft.set_attribute(t, hash, &DescriptorValue::RawWords(data), TextFormat::Utf8).unwrap();
                updates.push(ElementWrite::Update(draft));
            }
            expected.sort();
            if change {
                assert_ne!(expected, original);
            } else {
                assert_eq!(expected, original, "independent native index comparison");
            }
            let mut prior = DbView::open(&path).unwrap();
            write_element_session_with(
                &path, &request, &updates, &[], WriteOptions { templates: Some(&mut provider) },
            ).unwrap();
            assert_eq!(set_index_words(&mut prior), previous);
            let mut current = DbView::open(&path).unwrap();
            assert_eq!(set_index_words(&mut current), expected);
            let mut engine = ReadOnlyEngine::open(&path).unwrap();
            for ((before, _), write) in records.iter().zip(updates) {
                let ElementWrite::Update(written) = write else { unreachable!() };
                let actual = draft_of(&mut engine, before.refno);
                assert_eq!(actual.parse_explicit_fields(), written.parse_explicit_fields());
                if !change {
                    assert_eq!(actual.parse_explicit_fields(), before.parse_explicit_fields());
                }
                assert_eq!(&actual.implicit()[11..], &before.implicit()[11..]);
                assert_eq!(actual.members(), before.members());
                assert_eq!(actual.owner, before.owner);
            }
            previous = expected;
        }
        assert_eq!(set_index_words(&mut old), original);
        eprintln!("{source:?}: {} sets, {} keys", records.len(), original.len());
        totals.0 += 1;
        totals.1 += records.len();
        totals.2 += original.len();
    }
    eprintln!("verified {} databases, {} sets, {} keys", totals.0, totals.1, totals.2);
}

/// Two writers open the same populated ENGITE / XPITEM database before either
/// saves. Check published words and the complete independently walked index.
#[test]
#[ignore = "requires populated E3DIO_SET_SAMPLES"]
fn native_set_concurrent_edits_keep_committed_keys_and_historical_indexes() {
    use e3d_io::index::IndexCursor;
    use e3d_io::record::descriptor::DescriptorValue;
    use e3d_io::record::read_element_record;
    use e3d_io::write::{SpatialPolicy, Transaction};

    let dir = std::env::var_os("E3DIO_SET_SAMPLES").expect("set E3DIO_SET_SAMPLES");
    let paths = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file() && p.to_string_lossy().ends_with("_0001"));
    let hash = db1_hash("UDASTB");
    let req = SessionRequest {
        user: "e3dio",
        comment: "set merge",
        clock: Some(clock()),
    };
    let mut cases = [0; 2];
    for source in paths {
        let bytes = std::fs::read(&source).unwrap();
        let mut data = DbView::open(&source).unwrap();
        let ext = data.index_root().ext;
        let entries = IndexCursor::new(&mut data)
            .walk()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut field = None;
        for entry in entries {
            let rec = read_element_record(data.pages_mut(), ext, &entry.entry()).unwrap();
            let draft = RecordDraft::from_record_bytes(&rec.raw_bytes).unwrap();
            if let Some((code, raw)) = draft.explicit_words(hash) {
                assert_eq!(code, SET_TYPE_CODE);
                if raw[0] == 0 {
                    continue;
                }
                let first = 1 + raw[1] as usize;
                let distinct = raw[0] > 1 && raw[2] != raw[first + 1];
                if field.is_none() || distinct {
                    field = Some((draft.refno, raw, distinct));
                }
                if distinct {
                    break;
                }
            }
        }
        let (id, original, distinct) = field.expect("expected a populated set");
        let original_index = set_index_words(&mut data);
        let as_entries = |raw: &[u32]| {
            let mut list = Vec::new();
            let mut at = 1;
            for _ in 0..raw[0] {
                let end = at + raw[at] as usize;
                let mut item = raw[at + 1..end].to_vec();
                item.extend([0, id.word0, id.word1]);
                list.push(item);
                at = end;
            }
            assert_eq!(at, raw.len());
            list.sort();
            list
        };
        let expected_index = |raw: &[u32]| {
            let mut entries = original_index.clone();
            for key in as_entries(&original) {
                let i = entries.binary_search(&key).unwrap();
                entries.remove(i);
            }
            entries.extend(as_entries(raw));
            entries.sort();
            entries
        };
        let first = 1 + original[1] as usize;
        for overlap in [false, true] {
            if !overlap && !distinct {
                continue;
            }
            let tmp = tempfile::tempdir().unwrap();
            let copy = tmp.path().join(source.file_name().unwrap());
            std::fs::write(&copy, &bytes).unwrap();
            let mut old = DbView::open(&copy).unwrap();
            let templates =
                || TemplateProvider::open("schema/e3d31/binaries/engvir.dat", None).unwrap();
            let (mut t1, mut t2) = (templates(), templates());
            let mut one = Transaction::open(&copy, &mut t1)
                .unwrap()
                .with_spatial(SpatialPolicy::Off);
            let mut two = Transaction::open(&copy, &mut t2)
                .unwrap()
                .with_spatial(SpatialPolicy::Off);
            let base = one.base_sesno();
            assert_eq!(two.base_sesno(), base);
            let mut left = original.clone();
            left[first - 1] ^= 1;
            let mut right = original.clone();
            let pos = if overlap {
                first - 1
            } else {
                first + original[first] as usize - 1
            };
            right[pos] ^= 2;
            let mut expected = left.clone();
            if !overlap {
                expected[pos] ^= 2;
            }
            one.set_value(id, "UDASTB", &DescriptorValue::RawWords(left.clone()))
                .unwrap();
            two.set_value(id, "UDASTB", &DescriptorValue::RawWords(right))
                .unwrap();
            let a = one.commit(&req).unwrap();
            assert_eq!(a.written.sesno, base + 1);
            let mut mid = DbView::open(&copy).unwrap();
            assert_eq!(set_index_words(&mut mid), expected_index(&left));
            let merged = two.commit_reporting(&req).unwrap();
            assert_eq!(merged.merged_onto, Some(base + 1));
            let b = merged.report;
            assert_eq!(b.previous.sesno, base + 1);
            assert_eq!(b.written.sesno, base + 2);
            let mut end = DbView::open(&copy).unwrap();
            let mut reader = ReadOnlyEngine::open(&copy).unwrap();
            let (code, actual) = draft_of(&mut reader, id).explicit_words(hash).unwrap();
            assert_eq!(code, SET_TYPE_CODE);
            assert_eq!(
                as_entries(&actual),
                as_entries(&expected),
                "{source:?} {id} overlap={overlap}"
            );
            assert_eq!(set_index_words(&mut end), expected_index(&expected));
            assert_eq!(set_index_words(&mut mid), expected_index(&left));
            assert_eq!(set_index_words(&mut old), original_index);
            cases[usize::from(overlap)] += 1;
        }
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        eprintln!("{source:?}: checked {id}, disjoint={distinct}, same-key=true");
    }
    assert!(cases[0] > 0 && cases[1] > 0);
    eprintln!(
        "native set merge cases: {} disjoint, {} same-key",
        cases[0], cases[1]
    );
}
