//! Branch trees under `Merge_Commit`, refno reminting, and `Moved` retry
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 10.9; Property 20;
//! requirement 7.8).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use common::catalogue::{self, AMS_DIR, CATALOGUE_DBS};
use common::corpus::AMS251142;
use common::write_fixture::{DbCopy, AMS8000};
use e3d_attlib::{AttlibData, db1_hash};
use e3d_io::core_rules::RuleSet;
use e3d_io::index::SpamapEntry;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::aabb::ChainComposer;
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::branch::codec::{
    BranchCodec, BranchElementOutcome, KDisposition,
};
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::{MissingReason, SpatialError, SpatialPolicy, SpatialState, WorldAabb};
use e3d_io::write::{Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};
use spatial_write::*;

struct SeededMerge {
    base_bytes: Vec<u8>,
    zone: RefNo,
    bran_a: RefNo,
    bran_b: RefNo,
    m_a1: RefNo,
    m_a2: RefNo,
    m_b1: RefNo,
    spre: RefNo,
    lstu: RefNo,
}

fn shared_schema() -> &'static SchemaPack {
    static SCHEMA: OnceLock<SchemaPack> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("bundled schema opens")
    })
}

fn shared_source() -> &'static CatalogueSource {
    static SOURCE: OnceLock<CatalogueSource> = OnceLock::new();
    SOURCE.get_or_init(|| catalogue::source().expect("catalogues installed"))
}

fn shared_attlib() -> &'static AttlibData {
    static ATTLIB: OnceLock<AttlibData> = OnceLock::new();
    ATTLIB.get_or_init(|| AttlibData::parse_file(common::ATTLIB).expect("attlib parses"))
}

fn mount_two(tx: &mut Transaction<'_>) {
    let schema = shared_schema();
    for name in &CATALOGUE_DBS[..2] {
        tx.mount_catalogue(Path::new(AMS_DIR).join(name), schema)
            .unwrap();
    }
}

fn shared_seeded_merge() -> &'static SeededMerge {
    static SEEDED: OnceLock<SeededMerge> = OnceLock::new();
    SEEDED.get_or_init(|| {
        let ams8000 = common::write_fixture::copy_source(AMS8000);
        let source = shared_source();
        let sesno = ReadOnlyEngine::open(&ams8000).unwrap().session().sesno;
        let state = ReadState::open(&ams8000, sesno, shared_attlib().clone(), provider()).unwrap();
        let mut eng = ReadOnlyEngine::open(&ams8000).unwrap();
        let ftub = db1_hash("FTUB");
        let (mut spre, mut lstu) = (RefNo::new(0, 0), RefNo::new(0, 0));
        for el in eng
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .unwrap()
            .filter_map(Result::ok)
        {
            if el.noun_hash != ftub {
                continue;
            }
            if let (Some(DescriptorValue::RefNo(s)), Some(DescriptorValue::RefNo(l))) = (
                state.attr(el.refno, db1_hash("SPRE")).unwrap(),
                state.attr(el.refno, db1_hash("LSTU")).unwrap(),
            ) {
                if s.is_valid()
                    && l.is_valid()
                    && source.element(el.refno, "SPRE", s).is_ok()
                    && source.element(el.refno, "LSTU", l).is_ok()
                {
                    spre = s;
                    lstu = l;
                    break;
                }
            }
        }
        assert!(spre.is_valid());

        let copy = DbCopy::of(AMS251142);
        let world = {
            let mut e = ReadOnlyEngine::open(&copy.path).unwrap();
            e.scan_elements(e3d_io::engine::ScanTier::Header)
                .unwrap()
                .map(Result::unwrap)
                .find(|x| x.noun_hash == db1_hash("WORL"))
                .unwrap()
                .refno
        };
        let mut templates = provider();
        let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
        mount_two(&mut tx);
        let zone = tx.insert(world, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
        let pipe = tx.insert(zone, db1_hash("PIPE"), None, |_, _| Ok(())).unwrap();

        let bran_a = tx.insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(())).unwrap();
        tx.set(bran_a, "HPOS", "0 0 0").unwrap();
        tx.set(bran_a, "TPOS", "0 0 2000").unwrap();
        let m_a1 = tx.insert(bran_a, db1_hash("FTUB"), None, |_, _| Ok(())).unwrap();
        tx.set(m_a1, "POS", "0 0 500").unwrap();
        let m_a2 = tx.insert(bran_a, db1_hash("FTUB"), None, |_, _| Ok(())).unwrap();
        tx.set(m_a2, "POS", "0 0 1200").unwrap();

        let bran_b = tx.insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(())).unwrap();
        tx.set(bran_b, "HPOS", "1000 0 0").unwrap();
        tx.set(bran_b, "TPOS", "1000 0 2000").unwrap();
        let m_b1 = tx.insert(bran_b, db1_hash("FTUB"), None, |_, _| Ok(())).unwrap();
        tx.set(m_b1, "POS", "1000 0 600").unwrap();
        tx.set(m_b1, "SPRE", &format!("={spre}")).unwrap();
        tx.set(m_b1, "LSTU", &format!("={lstu}")).unwrap();
        tx.set_aabb(m_b1, [980.0, -20.0, 580.0, 1020.0, 20.0, 620.0])
            .unwrap();

        tx.commit(&request()).expect("seed merge commit");
        SeededMerge {
            base_bytes: fs::read(&copy.path).unwrap(),
            zone,
            bran_a,
            bran_b,
            m_a1,
            m_a2,
            m_b1,
            spre,
            lstu,
        }
    })
}

// Feature: write-path-phase-4-branch-spamap, Property 20: 合并下的分支树
#[test]
fn merge_commit_with_reminted_member_and_moved_retry_matches_merged_state_oracle() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_merge();
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("ams251142_0001");
    fs::write(&db_path, &seeded.base_bytes).unwrap();

    // Writer A commits on top of base: edits `m_a1`'s POS and inserts a new
    // member into `bran_a` (taking the next `RefNo` so Writer B's insert must remint!).
    let (after_a_bytes, a_inserted, a_latest_sesno) = {
        let mut ta = provider();
        let mut tx_a = Transaction::open(&db_path, &mut ta).unwrap();
        mount_two(&mut tx_a);
        tx_a.set(seeded.m_a1, "POS", "0 0 550").unwrap();
        let ins_a = tx_a
            .insert(seeded.bran_a, db1_hash("FTUB"), None, |_, _| Ok(()))
            .unwrap();
        tx_a.set(ins_a, "POS", "0 0 1600").unwrap();
        let rep = tx_a.commit(&request()).expect("writer A commits");
        (fs::read(&db_path).unwrap(), ins_a, rep.written.sesno)
    };
    let merge_latest_table = table(&db_path);

    // Restore base so Writer B opens at `base_sesno`, then land A's bytes
    // inside `commit_observed` to exercise BOTH `Moved` retry AND `Merge_Commit` + reminting!
    fs::write(&db_path, &seeded.base_bytes).unwrap();

    let mut tb = provider();
    let mut tx_b = Transaction::open(&db_path, &mut tb).unwrap();
    mount_two(&mut tx_b);
    let initial_cat_sesnos: Vec<u32> = tx_b.catalogues().iter().map(|m| m.sesno).collect();

    // Writer B edits `m_a2` in `bran_a` (same BRAN A touched -> SPAMAP record item
    // merge exemption prevents false clash!) and inserts a catalogue-boxed member
    // with `set_aabb` whose initial `RefNo` collides with `a_inserted` -> reminted!
    tx_b.set(seeded.m_a2, "POS", "0 0 1250").unwrap();
    let b_given_ref = tx_b
        .insert(seeded.bran_a, db1_hash("FTUB"), None, |_, _| Ok(()))
        .unwrap();
    assert_eq!(
        b_given_ref, a_inserted,
        "B initially receives the same RefNo A took"
    );
    tx_b.set(b_given_ref, "POS", "0 0 1850").unwrap();
    tx_b.set(b_given_ref, "SPRE", &format!("={}", seeded.spre))
        .unwrap();
    tx_b.set(b_given_ref, "LSTU", &format!("={}", seeded.lstu))
        .unwrap();
    let given_box = [-35.0, -35.0, 1815.0, 35.0, 35.0, 1885.0];
    tx_b.set_aabb(b_given_ref, given_box).unwrap();

    let p_clone = db_path.clone();
    let mut calls = 0usize;
    let committed = tx_b
        .commit_observed(&request(), |_staged| {
            calls += 1;
            if calls == 1 {
                fs::write(&p_clone, &after_a_bytes).expect("A lands between stage and page-0");
            }
        })
        .expect("Writer B merge + Moved retry succeeds");

    assert_eq!(calls, 2, "staged twice due to Moved");
    assert!(committed.retried_after_move);
    assert_eq!(committed.merged_onto, Some(a_latest_sesno));
    assert_eq!(committed.reminted.len(), 1);
    let (old_no, reminted_no) = committed.reminted[0];
    assert_eq!(old_no, b_given_ref);
    assert_ne!(reminted_no, b_given_ref);
    assert_eq!(
        committed
            .spatial
            .catalogues
            .iter()
            .map(|m| m.sesno)
            .collect::<Vec<_>>(),
        initial_cat_sesnos,
        "CatalogueSource pinned sesnos unchanged across Moved retry"
    );
    assert_eq!(
        committed.spatial.elements[&reminted_no].given_as,
        Some(b_given_ref),
        "reminted member records given_as"
    );

    // Verify final SPAMAP table against `Merge_Latest` + `Merged_State` read-side oracle!
    let final_table = table(&db_path);
    let recomputed: BTreeSet<RefNo> = committed.spatial.elements.keys().copied().collect();
    let final_sesno = ReadOnlyEngine::open(&db_path).unwrap().session().sesno;
    let read_state =
        ReadState::open(&db_path, final_sesno, shared_attlib().clone(), provider()).unwrap();
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let branch_codec = BranchCodec::new(rules, shared_source(), &composer);

    let mut given_by_written: BTreeMap<RefNo, WorldAabb> = BTreeMap::new();
    given_by_written.insert(reminted_no, WorldAabb::from_mm(given_box).unwrap());

    let mut expected: Vec<SpamapEntry> = merge_latest_table
        .into_iter()
        .filter(|e| !recomputed.contains(&e.refno()))
        .collect();
    let encoded = branch_codec
        .encode_tree(&read_state, seeded.bran_a, &|m| {
            given_by_written.get(&m).copied()
        })
        .expect("Merged_State tree encodes");
    for &el in &encoded.order {
        if !recomputed.contains(&el) {
            continue;
        }
        if let Some(BranchElementOutcome::Entries { by_k, .. }) = encoded.elements.get(&el) {
            for disp in by_k.values() {
                if let KDisposition::Write(entry) = disp {
                    expected.push(*entry);
                }
            }
        }
    }
    expected.sort_unstable();
    assert_eq!(final_table, expected);
}

#[test]
fn given_member_box_is_invalidated_when_committed_session_moves_ancestor() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_merge();

    // Case A (`GMRE`-backed `FTUB` under `MBXCAT`): Writer A moving ancestor
    // `zone` invalidates Writer B's stale `set_aabb`, so `plan.rs` drops it
    // and `MBXCAT` recomputes the fresh world-frame box automatically.
    {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("ams251142_0001");
        fs::write(&db_path, &seeded.base_bytes).unwrap();

        let mut tb = provider();
        let mut tx_b = Transaction::open(&db_path, &mut tb)
            .unwrap()
            .with_spatial(SpatialPolicy::Require);
        mount_two(&mut tx_b);
        tx_b.set(seeded.bran_b, "TPOS", "1000 0 2500").unwrap();
        tx_b.set_aabb(seeded.m_b1, [980.0, -20.0, 580.0, 1020.0, 20.0, 620.0])
            .unwrap();

        {
            let mut ta = provider();
            let mut tx_a = Transaction::open(&db_path, &mut ta)
                .unwrap()
                .with_spatial(SpatialPolicy::Off);
            tx_a.set(seeded.zone, "POS", "500 0 0").unwrap();
            tx_a.commit(&request()).expect("writer A moves ancestor zone");
        }

        let committed = tx_b
            .commit_reporting(&request())
            .expect("GMRE-backed member falls back to fresh MBXCAT box after caller box invalidation");
        let elem = committed
            .spatial
            .elements
            .get(&seeded.m_b1)
            .expect("m_b1 recorded");
        assert_eq!(elem.aabb, e3d_io::spatial::AabbSource::BuiltIn);
        let k0 = entries(&db_path, seeded.m_b1)
            .into_iter()
            .find(|e| e.k() == 0)
            .expect("m_b1 k=0 written");
        // Moved `zone` shifted `m_b1` from X=1000 to X=1500, so stale X=980..1020 was NOT written.
        assert!((k0.aabb_words()[0] as i32) >= 14_000, "expected shifted X >= 1400mm, got {:?}", k0.aabb_words());
    }

    // Case B (`GMRE`-less `BEND` on `MBXGML` path): no built-in box exists, so
    // invalidating Writer B's caller box refuses with `[Invalidated, MemberBoxNeeded]`.
    {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("ams251142_0001");
        fs::write(&db_path, &seeded.base_bytes).unwrap();

        // Seed a `GMRE`-less `BEND` under `bran_b` first.
        let bend = {
            let mut ts = provider();
            let mut tx_s = Transaction::open(&db_path, &mut ts)
                .unwrap()
                .with_spatial(SpatialPolicy::Require);
            mount_two(&mut tx_s);
            let b = tx_s
                .insert(seeded.bran_b, db1_hash("BEND"), None, |_, _| Ok(()))
                .unwrap();
            tx_s.set(b, "POS", "1000 0 800").unwrap();
            tx_s.set(b, "SPRE", "=13244/109762").unwrap();
            tx_s.set_aabb(b, [980.0, -20.0, 780.0, 1020.0, 20.0, 820.0])
                .unwrap();
            tx_s.commit(&request()).expect("seed GMRE-less BEND");
            b
        };

        let mut tb = provider();
        let mut tx_b = Transaction::open(&db_path, &mut tb)
            .unwrap()
            .with_spatial(SpatialPolicy::Require);
        mount_two(&mut tx_b);
        tx_b.set(seeded.bran_b, "TPOS", "1000 0 2600").unwrap();
        tx_b.set_aabb(bend, [980.0, -20.0, 780.0, 1020.0, 20.0, 820.0])
            .unwrap();

        {
            let mut ta = provider();
            let mut tx_a = Transaction::open(&db_path, &mut ta)
                .unwrap()
                .with_spatial(SpatialPolicy::Off);
            tx_a.set(seeded.zone, "POS", "500 0 0").unwrap();
            tx_a.commit(&request()).expect("writer A moves ancestor zone");
        }
        let after_a = fs::read(&db_path).unwrap();

        let err = tx_b
            .commit(&request())
            .expect_err("invalidated caller box on GMRE-less BEND must refuse under Require");
        match err {
            TransactionError::Spatial(SpatialError::MissingAabb(missing)) => {
                let item = missing
                    .iter()
                    .find(|m| m.refno == bend)
                    .expect("bend listed in missing");
                assert_eq!(
                    item.reasons,
                    vec![MissingReason::Invalidated, MissingReason::MemberBoxNeeded]
                );
            }
            other => panic!("expected MissingAabb with Invalidated, got {other:?}"),
        }
        assert_eq!(fs::read(&db_path).unwrap(), after_a);
    }
}
