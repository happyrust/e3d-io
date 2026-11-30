//! Branch tree commit model, caller-given member boxes, and dry-run parity
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 10.7;
//! Properties 17, 18 and 21; requirements 5.8, 7.1–7.4, 7.9, 7.11, 7.12, 8.5).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::SystemTime;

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
use e3d_io::spatial::{AabbSource, RecomputeCause, SpatialPolicy, WorldAabb};
use e3d_io::write::{MemberPosition, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use spatial_write::*;

fn shared_schema() -> &'static SchemaPack {
    static SCHEMA: OnceLock<SchemaPack> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("bundled schema opens")
    })
}

fn shared_attlib() -> &'static AttlibData {
    static ATTLIB: OnceLock<AttlibData> = OnceLock::new();
    ATTLIB.get_or_init(|| AttlibData::parse_file(common::ATTLIB).expect("attlib parses"))
}

fn shared_source() -> &'static CatalogueSource {
    static SOURCE: OnceLock<CatalogueSource> = OnceLock::new();
    SOURCE.get_or_init(|| catalogue::source().expect("catalogues installed"))
}

struct SeededModel {
    bytes: Vec<u8>,
    before_table: Vec<SpamapEntry>,
    hstu: RefNo,
    spre: RefNo,
    lstu: RefNo,
    seed_brans: Vec<RefNo>,
    seed_members: Vec<Vec<(RefNo, bool)>>,
}

fn shared_seeded_model() -> &'static SeededModel {
    static SEEDED: OnceLock<SeededModel> = OnceLock::new();
    SEEDED.get_or_init(|| {
        let ams8000_path = common::write_fixture::copy_source(AMS8000);
        let (_orig_bran, hstu, spre, lstu) = sample_reachable_bran_refs(&ams8000_path);

        let copy = DbCopy::of(AMS251142);
        let world = {
            let mut engine = ReadOnlyEngine::open(&copy.path).unwrap();
            engine
                .scan_elements(e3d_io::engine::ScanTier::Header)
                .unwrap()
                .map(Result::unwrap)
                .find(|e| e.noun_hash == db1_hash("WORL"))
                .unwrap()
                .refno
        };
        let schema = shared_schema();
        let mut seed_brans = Vec::new();
        let mut seed_members: Vec<Vec<(RefNo, bool)>> = Vec::new();
        {
            let mut templates = provider();
            let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
            mount_all(&mut tx, schema);
            let zone = tx
                .insert(world, db1_hash("ZONE"), None, |_, _| Ok(()))
                .unwrap();
            let pipe = tx
                .insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))
                .unwrap();
            for b_idx in 0..2i32 {
                let x = b_idx * 2000;
                let bran = tx
                    .insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(()))
                    .unwrap();
                tx.set(bran, "HPOS", &format!("{x} 0 0")).unwrap();
                tx.set(bran, "HDIR", "0 0 1").unwrap();
                tx.set(bran, "HBOR", "100").unwrap();
                tx.set(bran, "TPOS", &format!("{x} 0 3000")).unwrap();
                tx.set(bran, "TDIR", "0 0 -1").unwrap();
                tx.set(bran, "TBOR", "100").unwrap();
                tx.set(bran, "HSTU", &format!("={hstu}")).unwrap();
                let mut ms = Vec::new();
                for m_idx in 0..3i32 {
                    let z = 600 + m_idx * 800;
                    let is_cat = m_idx % 2 == 0;
                    let m = tx
                        .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
                        .unwrap();
                    tx.set(m, "POS", &format!("{x} 0 {z}")).unwrap();
                    if is_cat {
                        tx.set(m, "SPRE", &format!("={spre}")).unwrap();
                        tx.set(m, "LSTU", &format!("={lstu}")).unwrap();
                        tx.set(m, "ARRI", "1").unwrap();
                        tx.set(m, "LEAV", "2").unwrap();
                        tx.set_aabb(
                            m,
                            [
                                (x - 50) as f64,
                                -50.0,
                                (z - 50) as f64,
                                (x + 50) as f64,
                                50.0,
                                (z + 50) as f64,
                            ],
                        )
                        .unwrap();
                    }
                    ms.push((m, is_cat));
                }
                seed_brans.push(bran);
                seed_members.push(ms);
            }
            tx.commit(&request()).expect("seed commit succeeds");
        }
        let before_table = table(&copy.path);
        let bytes = fs::read(&copy.path).expect("read seeded db");
        SeededModel {
            bytes,
            before_table,
            hstu,
            spre,
            lstu,
            seed_brans,
            seed_members,
        }
    })
}

fn sha256_file(path: &Path) -> (u64, String) {
    let bytes = fs::read(path).expect("read file");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    (bytes.len() as u64, format!("{:X}", hasher.finalize()))
}

struct CatStamp {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    sha256: (u64, String),
}

fn shared_cat_stamps(paths: &[PathBuf]) -> &'static [CatStamp] {
    static STAMPS: OnceLock<Vec<CatStamp>> = OnceLock::new();
    STAMPS.get_or_init(|| {
        paths
            .iter()
            .map(|p| {
                let meta = fs::metadata(p).expect("catalogue metadata");
                CatStamp {
                    path: p.clone(),
                    len: meta.len(),
                    modified: meta.modified().ok(),
                    sha256: sha256_file(p),
                }
            })
            .collect()
    })
}

fn verify_cat_stamps(stamps: &[CatStamp], full_hash: bool) -> Result<(), TestCaseError> {
    for s in stamps {
        let meta = fs::metadata(&s.path).expect("catalogue metadata");
        prop_assert_eq!(meta.len(), s.len);
        prop_assert_eq!(meta.modified().ok(), s.modified);
        if full_hash {
            prop_assert_eq!(sha256_file(&s.path), s.sha256.clone());
        }
    }
    Ok(())
}

fn mount_all(tx: &mut Transaction<'_>, schema: &SchemaPack) {
    for name in &CATALOGUE_DBS[..2] {
        let p = Path::new(AMS_DIR).join(name);
        tx.mount_catalogue(&p, schema).expect("mount catalogue");
    }
}

fn sample_reachable_bran_refs(db_path: &Path) -> (RefNo, RefNo, RefNo, RefNo) {
    let source = shared_source();
    let sesno = ReadOnlyEngine::open(db_path).unwrap().session().sesno;
    let state = ReadState::open(db_path, sesno, shared_attlib().clone(), provider()).unwrap();
    let entries_on_disk = table(db_path);
    let has_k1: BTreeSet<RefNo> = entries_on_disk
        .iter()
        .filter(|e| e.k() == 1)
        .map(SpamapEntry::refno)
        .collect();

    let mut engine = ReadOnlyEngine::open(db_path).unwrap();
    let bran_hash = db1_hash("BRAN");
    let mut brans: Vec<RefNo> = engine
        .scan_elements(e3d_io::engine::ScanTier::Header)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.noun_hash == bran_hash && has_k1.contains(&e.refno))
        .map(|e| e.refno)
        .collect();
    brans.sort();

    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let codec = BranchCodec::new(rules, source, &composer);
    for bran in brans {
        if let Ok(encoded) = codec.encode_tree(&state, bran, &|_| {
            Some(WorldAabb::from_mm([0.0, 0.0, 0.0, 10.0, 10.0, 10.0]).unwrap())
        }) {
            if matches!(
                encoded.elements.get(&bran),
                Some(BranchElementOutcome::Entries { by_k, .. })
                    if matches!(by_k.get(&1), Some(KDisposition::Write(_)))
            ) {
                use e3d_io::spatial::SpatialState;
                let Some(DescriptorValue::RefNo(hstu)) =
                    state.attr(bran, db1_hash("HSTU")).unwrap()
                else {
                    continue;
                };
                for m in state.members(bran).unwrap_or_default() {
                    let spre = match state.attr(m, db1_hash("SPRE")).unwrap() {
                        Some(DescriptorValue::RefNo(r)) if r.is_valid() => r,
                        _ => continue,
                    };
                    let lstu = match state.attr(m, db1_hash("LSTU")).unwrap() {
                        Some(DescriptorValue::RefNo(r)) if r.is_valid() => r,
                        _ => hstu,
                    };
                    if source.element(m, "SPRE", spre).is_ok()
                        && source.element(m, "LSTU", lstu).is_ok()
                    {
                        return (bran, hstu, spre, lstu);
                    }
                }
            }
        }
    }
    panic!("expected at least one reachable BRAN with Head_Entry in ams8000_0001");
}

// Feature: write-path-phase-4-branch-spamap, Property 18: 调用方给框
#[test]
fn caller_given_box_overrides_built_in_on_member_takes_last_value_and_is_unused_on_branch_owner() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS8000, common::ATTLIB, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_model();
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("ams8000_0001");
    fs::write(&db_path, &seeded.bytes).unwrap();

    let (hstu, spre, lstu) = (seeded.hstu, seeded.spre, seeded.lstu);
    let schema = shared_schema();
    let mut templates = provider();
    let mut tx = Transaction::open(&db_path, &mut templates).unwrap();
    mount_all(&mut tx, schema);

    let bran_parent = {
        let mut engine = ReadOnlyEngine::open(&db_path).unwrap();
        engine
            .find_element(seeded.seed_brans[0])
            .unwrap()
            .unwrap()
            .header()
            .owner
    };
    let bran = tx
        .insert(bran_parent, db1_hash("BRAN"), None, |_, _| Ok(()))
        .unwrap();
    tx.set(bran, "HPOS", "0 0 0").unwrap();
    tx.set(bran, "HDIR", "0 0 1").unwrap();
    tx.set(bran, "TPOS", "0 0 2000").unwrap();
    tx.set(bran, "TDIR", "0 0 -1").unwrap();
    tx.set(bran, "HSTU", &format!("={hstu}")).unwrap();

    // Give a box on `BRAN`: accepted, unused (`unused_aabb`), does not suppress `Head_Entry`.
    tx.set_aabb(bran, [-999.0, -999.0, -999.0, 999.0, 999.0, 999.0])
        .expect("set_aabb on BRAN succeeds");

    // Member 1: `SPRE = 0/0` (built-in `MBXPOI` point box), given twice -> last box wins!
    let m_point = tx
        .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
        .unwrap();
    tx.set(m_point, "POS", "100 200 300").unwrap();
    tx.set_aabb(m_point, [0.0, 0.0, 0.0, 10.0, 10.0, 10.0])
        .unwrap();
    tx.set_aabb(m_point, [50.0, 60.0, 70.0, 150.0, 260.0, 370.0])
        .unwrap();

    // Member 2: catalogue `SPRE` (`GMRE`), given once -> `AabbSource::Given`.
    let m_cat = tx
        .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
        .unwrap();
    tx.set(m_cat, "SPRE", &format!("={spre}")).unwrap();
    tx.set(m_cat, "LSTU", &format!("={lstu}")).unwrap();
    tx.set(m_cat, "ARRI", "1").unwrap();
    tx.set(m_cat, "LEAV", "2").unwrap();
    tx.set(m_cat, "POS", "0 0 1000").unwrap();
    tx.set_aabb(m_cat, [-20.0, -20.0, 980.0, 20.0, 20.0, 1020.0])
        .unwrap();

    // Member 3: `SPRE = 0/0` with NO `set_aabb` -> falls back to `MBXPOI` `BuiltIn` point box!
    let m_builtin = tx
        .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
        .unwrap();
    tx.set(m_builtin, "POS", "400 500 600").unwrap();

    let committed = tx.commit_reporting(&request()).expect("commit succeeds");
    assert_eq!(
        committed.spatial.unused_aabb,
        vec![bran],
        "Requirement 7.4: box given on BRAN is reported in unused_aabb"
    );
    assert_eq!(committed.spatial.elements[&m_point].aabb, AabbSource::Given);
    assert_eq!(committed.spatial.elements[&m_cat].aabb, AabbSource::Given);
    assert_eq!(
        committed.spatial.elements[&m_builtin].aabb,
        AabbSource::BuiltIn
    );

    let disk_point = entries(&db_path, m_point);
    assert_eq!(disk_point.len(), 1);
    assert_eq!(disk_point[0].k(), 0);
    assert_eq!(
        &disk_point[0].value[..6],
        &[500, 600, 700, 1500, 2600, 3700],
        "second set_aabb replaced first on m_point"
    );

    let disk_builtin = entries(&db_path, m_builtin);
    assert_eq!(disk_builtin.len(), 1);
    assert_eq!(
        &disk_builtin[0].value[..6],
        &[4000, 5000, 6000, 4000, 5000, 6000],
        "MBXPOI point box written at world origin"
    );
}

// Feature: write-path-phase-4-branch-spamap, Property 17: 分支树的提交模型
// Feature: write-path-phase-4-branch-spamap, Property 21: dry run 与提交一致
proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    #[test]
    fn branch_commit_model_and_dry_run_match_read_side_oracle(
        ops in prop::collection::vec((0u8..5, 0usize..6, -500i32..500, any::<bool>()), 1..=20),
        use_skip in any::<bool>(),
    ) {
        let Some(cat_paths) = catalogue::catalogue_paths() else {
            return Ok(());
        };
        if common::missing(&[AMS8000, common::ATTLIB, common::DESVIR]) {
            return Ok(());
        }
        let policy = if use_skip {
            SpatialPolicy::Skip
        } else {
            SpatialPolicy::Require
        };

        let seeded = shared_seeded_model();
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("ams8000_0001");
        fs::write(&db_path, &seeded.bytes).unwrap();

        let (spre, lstu) = (seeded.spre, seeded.lstu);
        let schema = shared_schema();
        let base_members: BTreeSet<RefNo> = seeded
            .seed_members
            .iter()
            .flatten()
            .map(|(m, _)| *m)
            .collect();

        let before_design_hash = sha256_file(&db_path);
        let cat_stamps = shared_cat_stamps(&cat_paths);
        static CASE_IDX: AtomicUsize = AtomicUsize::new(0);
        let full_cat_hash = CASE_IDX.fetch_add(1, Ordering::Relaxed) == 0;

        let apply_batch = |tx: &mut Transaction<'_>| -> BTreeMap<RefNo, WorldAabb> {
            let brans = seeded.seed_brans.clone();
            let mut members = seeded.seed_members.clone();
            let mut given_map: BTreeMap<RefNo, WorldAabb> = BTreeMap::new();
            for &(kind, sel, offset, flag) in &ops {
                let b_i = sel % brans.len();
                let bran = brans[b_i];
                match kind {
                    // 0: insert a new member into `bran`
                    0 => {
                        let noun = if flag { "FTUB" } else { "ATTA" };
                        let m = tx.insert(bran, db1_hash(noun), None, |_, _| Ok(())).unwrap();
                        let z = 1000 + offset;
                        tx.set(m, "POS", &format!("0 0 {z}")).unwrap();
                        if flag {
                            tx.set(m, "SPRE", &format!("={spre}")).unwrap();
                            tx.set(m, "LSTU", &format!("={lstu}")).unwrap();
                            tx.set(m, "ARRI", "1").unwrap();
                            tx.set(m, "LEAV", "2").unwrap();
                            let bx = [
                                -40.0,
                                -40.0,
                                (z - 40) as f64,
                                40.0,
                                40.0,
                                (z + 40) as f64,
                            ];
                            tx.set_aabb(m, bx).unwrap();
                            given_map.insert(m, WorldAabb::from_mm(bx).unwrap());
                        }
                        members[b_i].push((m, flag));
                    }
                    // 1: set `POS` on an existing member (or `TPOS` on `bran`)
                    1 => {
                        if members[b_i].is_empty() || flag {
                            let z = 3000 + offset;
                            tx.set(bran, "TPOS", &format!("0 0 {z}")).unwrap();
                        } else {
                            let m_i = sel % members[b_i].len();
                            let (m, _) = members[b_i][m_i];
                            let z = 500 + offset;
                            tx.set(m, "POS", &format!("0 0 {z}")).unwrap();
                        }
                    }
                    // 2: move_to between the two BRANs
                    2 => {
                        let other_i = (b_i + 1) % brans.len();
                        if other_i != b_i && !members[b_i].is_empty() {
                            let m_i = sel % members[b_i].len();
                            let (m, is_cat) = members[b_i].remove(m_i);
                            tx.move_to(m, brans[other_i], MemberPosition::Last).unwrap();
                            members[other_i].push((m, is_cat));
                        }
                    }
                    // 3: reorder within `bran`
                    3 => {
                        if members[b_i].len() >= 2 {
                            let m_i = sel % members[b_i].len();
                            let (m, is_cat) = members[b_i].remove(m_i);
                            tx.reorder(m, MemberPosition::First).unwrap();
                            members[b_i].insert(0, (m, is_cat));
                        }
                    }
                    // 4: delete a base-session member from `bran`
                    _ => {
                        if let Some(pos) = members[b_i]
                            .iter()
                            .position(|(m, _)| base_members.contains(m))
                        {
                            let (m, _) = members[b_i].remove(pos);
                            tx.delete(m).unwrap();
                            given_map.remove(&m);
                        }
                    }
                }
                if !use_skip || flag {
                    for b_list in &members {
                        for &(m, is_cat) in b_list {
                            if is_cat && !given_map.contains_key(&m) {
                                let bx = [-30.0, -30.0, 0.0, 30.0, 30.0, 60.0];
                                tx.set_aabb(m, bx).unwrap();
                                given_map.insert(m, WorldAabb::from_mm(bx).unwrap());
                            }
                        }
                    }
                }
            }
            given_map
        };

        // 1. Dry run (`stage` then `rollback`): check SHA-256 unchanged!
        let dry_spatial = {
            let mut templates = provider();
            let mut tx = Transaction::open(&db_path, &mut templates)
                .unwrap()
                .with_spatial(policy);
            mount_all(&mut tx, schema);
            let _ = apply_batch(&mut tx);
            let staged = tx.stage(&request()).expect("dry-run stage succeeds");
            let report = staged.spatial().clone();
            staged.rollback().expect("dry-run rollback succeeds");
            report
        };
        prop_assert_eq!(
            sha256_file(&db_path),
            before_design_hash,
            "Property 21: dry-run rollback leaves design DB byte-identical"
        );
        verify_cat_stamps(cat_stamps, full_cat_hash)?;

        // 2. Real commit on the exact same base state: spatial report must match dry-run!
        let mut templates = provider();
        let mut tx = Transaction::open(&db_path, &mut templates)
            .unwrap()
            .with_spatial(policy);
        mount_all(&mut tx, schema);
        let given_map = apply_batch(&mut tx);
        let committed = tx.commit_reporting(&request()).expect("commit succeeds");
        prop_assert_eq!(
            &committed.spatial,
            &dry_spatial,
            "Property 21: committed SpatialReport equals dry-run SpatialReport"
        );
        verify_cat_stamps(cat_stamps, full_cat_hash)?;

        // 3. Property 17: verify new SPAMAP table via independent read-side `ReadState` + `BranchCodec`!
        let after_table = table(&db_path);
        let new_sesno = ReadOnlyEngine::open(&db_path).unwrap().session().sesno;
        let read_state =
            ReadState::open(&db_path, new_sesno, shared_attlib().clone(), provider()).unwrap();
        let source = shared_source();
        let rules = RuleSet::confirmed();
        let composer = ChainComposer::new(rules);
        let branch_codec = BranchCodec::new(rules, source, &composer);
        let spamap_codec = e3d_io::spatial::codec::SpamapCodec::new(rules);

        let skipped_refs: BTreeSet<RefNo> =
            committed.spatial.skipped.iter().map(|s| s.refno).collect();
        let mut recomputed_ks: BTreeSet<(RefNo, u32)> = BTreeSet::new();
        for (&r, elem_spatial) in &committed.spatial.elements {
            use e3d_io::spatial::SpatialState;
            if read_state.noun(r).is_none() || skipped_refs.contains(&r) {
                recomputed_ks.insert((r, 0));
                recomputed_ks.insert((r, 1));
                continue;
            }
            for cause in &elem_spatial.causes {
                match cause {
                    RecomputeCause::Branch { kinds, .. } => {
                        for kind in kinds {
                            recomputed_ks.insert((r, kind.k()));
                        }
                    }
                    _ => {
                        recomputed_ks.insert((r, 0));
                        recomputed_ks.insert((r, 1));
                    }
                }
            }
        }

        let mut before_k0_box: BTreeMap<RefNo, WorldAabb> = BTreeMap::new();
        for e in &seeded.before_table {
            if e.k() == 0 {
                if let Ok(words) = spamap_codec.decode_words(&e.aabb_words()) {
                    let mm = words.map(|w| w as f64 / 10.0);
                    if let Ok(bx) = WorldAabb::new([mm[0], mm[1], mm[2]], [mm[3], mm[4], mm[5]]) {
                        before_k0_box.insert(e.refno(), bx);
                    }
                }
            }
        }
        let dummy_box = WorldAabb::from_mm([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).unwrap();

        let mut expected_table: Vec<SpamapEntry> = seeded
            .before_table
            .iter()
            .copied()
            .filter(|e| !recomputed_ks.contains(&(e.refno(), e.k())))
            .collect();

        for &bran in &seeded.seed_brans {
            let encoded = branch_codec
                .encode_tree(&read_state, bran, &|m| {
                    if recomputed_ks.contains(&(m, 0)) {
                        given_map.get(&m).copied()
                    } else {
                        before_k0_box.get(&m).copied().or(Some(dummy_box))
                    }
                })
                .expect("read-side BranchCodec walks committed tree");
            for &el in &encoded.order {
                if skipped_refs.contains(&el) {
                    continue;
                }
                if let Some(BranchElementOutcome::Entries { by_k, .. }) = encoded.elements.get(&el)
                {
                    for (&k, disp) in by_k {
                        if recomputed_ks.contains(&(el, k)) {
                            if let KDisposition::Write(entry) = disp {
                                expected_table.push(*entry);
                            }
                        }
                    }
                }
            }
        }
        expected_table.sort_unstable();
        prop_assert_eq!(
            after_table,
            expected_table,
            "Property 17: committed SPAMAP table matches read-side oracle word-for-word"
        );
    }
}
