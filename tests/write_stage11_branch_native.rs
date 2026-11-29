//! Native `BRAN` cloning roundtrip on the four Corpus databases
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 10.11; Property 22;
//! requirement 7.10).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use common::catalogue::{self, AMS_DIR, CATALOGUE_DBS};
use common::corpus::{AMS251142, AMS7999, AMS8000, TES023};
use common::spamap_session::Session;
use common::write_fixture::DbCopy;
use e3d_attlib::db1_hash;
use e3d_io::core_rules::RuleSet;
use e3d_io::index::{SpamapEntry, SPAMAP_NAME_HASH};
use e3d_io::record::template::NounTemplate;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::session::SessionSelector;
use e3d_io::spatial::aabb::ChainComposer;
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::branch::codec::{BranchCodec, BranchElementOutcome, BranchMissing};
use e3d_io::spatial::codec::SpamapCodec;
use e3d_io::spatial::{SpatialState, WorldAabb};
use e3d_io::write::{RecordDraft, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use spatial_write::*;

/// Copy all non-identity, non-NAME, non-SPAMAP attributes from `src` onto `dst`.
fn copy_geometry_fields(src: &RecordDraft, dst: &mut RecordDraft, template: &NounTemplate) {
    let spamap_implicit_range = template
        .attrs
        .iter()
        .find(|a| a.hash == SPAMAP_NAME_HASH && a.wide.location.word_offset() != 0)
        .map(|a| {
            let start = a.wide.location.word_offset() as usize;
            start..(start + a.wide.storage_words as usize)
        });

    let len = src.implicit().len().min(dst.implicit().len());
    for i in 11..len {
        if spamap_implicit_range
            .as_ref()
            .is_some_and(|range| range.contains(&i))
        {
            continue;
        }
        *dst.implicit_word_mut(i).unwrap() = src.implicit()[i];
    }

    let name_hash = db1_hash("NAME");
    for (hash, type_code, words) in src.parse_explicit_fields() {
        if hash == name_hash || hash == SPAMAP_NAME_HASH {
            continue;
        }
        dst.set_explicit_words(hash, type_code, words);
    }
}

/// Find all E3D-authored, catalogue-reachable `BRAN`s in `db_path` that have a
/// `Head_Entry` (`k = 1`) on disk.
fn qualifying_native_brans(db_path: &Path, source: &CatalogueSource) -> Vec<RefNo> {
    let Some(session) = Session::open(&db_path.to_string_lossy(), SessionSelector::Latest) else {
        return Vec::new();
    };
    let bran_hash = db1_hash("BRAN");
    let has_head: BTreeSet<RefNo> = session
        .table
        .iter()
        .filter(|e| e.k() == 1 && session.state.noun(e.refno()) == Some(bran_hash))
        .map(SpamapEntry::refno)
        .filter(|&r| session.e3d_wrote(r))
        .collect();

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, source, &composer);
    let dummy = WorldAabb::from_mm([0.0, 0.0, 0.0, 10.0, 10.0, 10.0]).unwrap();

    let mut reachable = Vec::new();
    for bran in has_head {
        let Ok(encoded) = codec.encode_tree(&session.state, bran, &|_| Some(dummy)) else {
            continue;
        };
        let all_ok = encoded
            .elements
            .values()
            .all(|out| matches!(out, BranchElementOutcome::Entries { .. }));
        if all_ok {
            reachable.push(bran);
        }
    }
    reachable.sort();
    reachable
}

// Feature: write-path-phase-4-branch-spamap, Property 22: 原生 BRAN 复刻往返
#[test]
fn libraries_without_qualifying_bran_assert_zero_without_skipping() {
    let Some(source) = catalogue::source() else {
        return;
    };
    for raw in [AMS251142, TES023] {
        let path = common::write_fixture::copy_source(raw);
        if common::missing(&[&path.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
            return;
        }
        let found = qualifying_native_brans(&path, &source);
        assert_eq!(
            found.len(),
            0,
            "Requirement 7.10: {} has 0 qualifying BRANs and passes without skip",
            path.display()
        );
    }
}

// Feature: write-path-phase-4-branch-spamap, Property 22: 原生 BRAN 复刻往返
#[test]
fn cloned_native_brans_write_identical_spamap_entries_modulo_refno_words() {
    let Some(source) = catalogue::source() else {
        return;
    };
    if common::missing(&[common::ATTLIB, common::DESVIR]) {
        return;
    }
    let schema = SchemaPack::open_version(bundled_schema_root(), "e3d31").unwrap();
    let rules = RuleSet::confirmed();
    let spamap_codec = SpamapCodec::new(rules);
    let composer = ChainComposer::new(rules);
    let branch_codec = BranchCodec::new(rules, &source, &composer);

    for (raw_db, max_sample) in [(AMS8000, usize::MAX), (AMS7999, 20usize)] {
        let src_path = common::write_fixture::copy_source(raw_db);
        if common::missing(&[&src_path.to_string_lossy()]) {
            return;
        }
        let all_qualifying = qualifying_native_brans(&src_path, &source);
        assert!(
            !all_qualifying.is_empty(),
            "{}: expected qualifying native BRANs",
            src_path.display()
        );
        if raw_db == AMS8000 {
            assert_eq!(
                all_qualifying.len(),
                2,
                "ams8000_0001 has 3 native BRANs with Head_Entry on disk, 2 of which have all members reachable under the 4-catalogue fixture"
            );
        }

        let selected: Vec<RefNo> = if all_qualifying.len() <= max_sample {
            all_qualifying
        } else {
            let step = all_qualifying.len() / max_sample;
            (0..max_sample)
                .map(|i| all_qualifying[i * step])
                .collect()
        };

        let copy = DbCopy::of(&src_path.to_string_lossy());
        let before_entries = table(&copy.path);
        let mut native_by_ref: BTreeMap<RefNo, Vec<SpamapEntry>> = BTreeMap::new();
        for e in &before_entries {
            native_by_ref.entry(e.refno()).or_default().push(*e);
        }

        let session = Session::open(&copy.path.to_string_lossy(), SessionSelector::Latest).unwrap();
        let mut raw_engine = ReadOnlyEngine::open(&copy.path).unwrap();
        let mut load_draft = |r: RefNo| -> RecordDraft {
            let view = raw_engine.find_element(r).unwrap().unwrap();
            RecordDraft::from_record_bytes(&view.raw_bytes).unwrap()
        };

        let mut templates = provider();
        let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
        for name in CATALOGUE_DBS {
            tx.mount_catalogue(Path::new(AMS_DIR).join(name), &schema)
                .unwrap();
        }

        // `(native_refno, cloned_refno)` pairs across all cloned trees!
        let mut pairs: Vec<(RefNo, RefNo)> = Vec::new();

        for &native_bran in &selected {
            let parent = session
                .state
                .owner(native_bran)
                .expect("native BRAN has an owner");
            let bare = branch_codec
                .encode_tree(&session.state, native_bran, &|_| None)
                .expect("native tree bare walk");
            let needs_given: BTreeSet<RefNo> = bare
                .elements
                .iter()
                .filter(|(_, out)| {
                    matches!(
                        out,
                        BranchElementOutcome::MissingInput(BranchMissing::MemberBoxNeeded)
                    )
                })
                .map(|(r, _)| *r)
                .collect();

            let bran_draft = load_draft(native_bran);
            let cloned_bran = tx
                .insert(parent, bran_draft.noun_hash, None, |dst, tmpl| {
                    copy_geometry_fields(&bran_draft, dst, tmpl);
                    Ok(())
                })
                .unwrap();
            pairs.push((native_bran, cloned_bran));

            let native_members = session.state.members(native_bran).unwrap_or_default();
            for native_m in native_members {
                let m_draft = load_draft(native_m);
                let cloned_m = tx
                    .insert(cloned_bran, m_draft.noun_hash, None, |dst, tmpl| {
                        copy_geometry_fields(&m_draft, dst, tmpl);
                        Ok(())
                    })
                    .unwrap();
                if needs_given.contains(&native_m) {
                    let k0 = native_by_ref[&native_m]
                        .iter()
                        .find(|e| e.k() == 0)
                        .expect("native member has k = 0 entry");
                    let words = spamap_codec.decode_words(&k0.aabb_words()).unwrap();
                    let mm = words.map(|w| w as f64 / 10.0);
                    tx.set_aabb(cloned_m, mm).unwrap();
                }
                pairs.push((native_m, cloned_m));
            }
        }

        tx.commit(&request())
            .expect("cloning native BRANs commits cleanly under Require");

        // Read back ONLY through the read-side `read_spamap` (`table`)!
        let after_entries = table(&copy.path);
        let mut after_by_ref: BTreeMap<RefNo, Vec<SpamapEntry>> = BTreeMap::new();
        for e in after_entries {
            after_by_ref.entry(e.refno()).or_default().push(e);
        }

        for (native_ref, cloned_ref) in pairs {
            let mut orig = native_by_ref
                .get(&native_ref)
                .cloned()
                .unwrap_or_default();
            let mut made = after_by_ref
                .get(&cloned_ref)
                .cloned()
                .unwrap_or_default();
            orig.sort_by_key(SpamapEntry::k);
            made.sort_by_key(SpamapEntry::k);
            assert_eq!(
                orig.len(),
                made.len(),
                "native {native_ref} vs cloned {cloned_ref}: entry count mismatch"
            );
            for (o, c) in orig.iter().zip(made.iter()) {
                assert_eq!(
                    o.key[0], c.key[0],
                    "Key0 mismatch on {native_ref} -> {cloned_ref}"
                );
                assert_eq!(c.refno(), cloned_ref);
                assert_eq!(
                    o.key[3], c.key[3],
                    "k mismatch on {native_ref} -> {cloned_ref}"
                );
                assert_eq!(
                    o.value, c.value,
                    "7 value words (6 coords + Spatial_Flags) mismatch on {native_ref} -> {cloned_ref}"
                );
            }
        }
    }
}
