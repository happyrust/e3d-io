//! Refusal under `Require` and old-entry removal under `Skip` for branch trees
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 10.8; Property 19;
//! requirements 5.10, 6.2, 6.7, 6.8, 7.5, 7.6, 8.7).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::SystemTime;

use common::catalogue::{self, AMS_DIR, CATALOGUE_DBS};
use common::corpus::AMS251142;
use common::write_fixture::{DbCopy, AMS8000};
use e3d_attlib::{AttlibData, db1_hash};
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::branch::CatalogueBreak;
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::{MissingReason, SpatialError, SpatialPolicy, SpatialState};
use e3d_io::write::{Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use spatial_write::*;

struct SeededRefuse {
    bytes: Vec<u8>,
    bran: RefNo,
    seeded_members: [RefNo; 4],
    healthy_member: RefNo,
    gmre_less_scom: RefNo,
}

fn find_gmre_less_scom(source: &e3d_io::spatial::branch::catalogue::CatalogueSource) -> RefNo {
    for name in &CATALOGUE_DBS[..2] {
        let p = Path::new(AMS_DIR).join(name);
        let mut eng = ReadOnlyEngine::open(&p).unwrap();
        let scom_hash = db1_hash("SCOM");
        for el in eng
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .unwrap()
            .filter_map(Result::ok)
        {
            if el.noun_hash == scom_hash {
                if let Ok(scom) = source.element(el.refno, "SPRE", el.refno) {
                    if matches!(scom.get_ref("GMRE"), Ok(None)) {
                        return el.refno;
                    }
                }
            }
        }
    }
    panic!("expected at least one SCOM with GMRE = 0/0 in CATALOGUE_DBS[..2]");
}

fn shared_schema() -> &'static SchemaPack {
    static SCHEMA: OnceLock<SchemaPack> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("bundled schema opens")
    })
}

fn shared_seeded_refuse() -> &'static SeededRefuse {
    static SEEDED: OnceLock<SeededRefuse> = OnceLock::new();
    SEEDED.get_or_init(|| {
        let ams8000 = common::write_fixture::copy_source(AMS8000);
        let source = catalogue::source().expect("catalogues installed");
        let sesno = ReadOnlyEngine::open(&ams8000).unwrap().session().sesno;
        let attlib = AttlibData::parse_file(common::ATTLIB).unwrap();
        let state = ReadState::open(&ams8000, sesno, attlib, provider()).unwrap();
        let mut engine = ReadOnlyEngine::open(&ams8000).unwrap();
        let ftub = db1_hash("FTUB");
        let (mut valid_spre, mut valid_lstu) = (RefNo::new(0, 0), RefNo::new(0, 0));
        for el in engine
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .unwrap()
            .filter_map(Result::ok)
        {
            if el.noun_hash != ftub {
                continue;
            }
            let Some(DescriptorValue::RefNo(spre)) =
                state.attr(el.refno, db1_hash("SPRE")).unwrap()
            else {
                continue;
            };
            let Some(DescriptorValue::RefNo(lstu)) =
                state.attr(el.refno, db1_hash("LSTU")).unwrap()
            else {
                continue;
            };
            if spre.is_valid()
                && lstu.is_valid()
                && source.element(el.refno, "SPRE", spre).is_ok()
                && source.element(el.refno, "LSTU", lstu).is_ok()
            {
                valid_spre = spre;
                valid_lstu = lstu;
                break;
            }
        }
        assert!(valid_spre.is_valid(), "expected reachable FTUB SPRE/LSTU");

        let copy = DbCopy::of(AMS251142);
        let world = {
            let mut eng = ReadOnlyEngine::open(&copy.path).unwrap();
            eng.scan_elements(e3d_io::engine::ScanTier::Header)
                .unwrap()
                .map(Result::unwrap)
                .find(|e| e.noun_hash == db1_hash("WORL"))
                .unwrap()
                .refno
        };
        let schema = shared_schema();
        let mut templates = provider();
        let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
        for name in &CATALOGUE_DBS[..2] {
            tx.mount_catalogue(Path::new(AMS_DIR).join(name), schema)
                .unwrap();
        }
        let zone = tx
            .insert(world, db1_hash("ZONE"), None, |_, _| Ok(()))
            .unwrap();
        let pipe = tx
            .insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))
            .unwrap();
        let bran = tx
            .insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(()))
            .unwrap();
        tx.set(bran, "HPOS", "0 0 0").unwrap();
        tx.set(bran, "HDIR", "0 0 1").unwrap();
        tx.set(bran, "HBOR", "100").unwrap();
        tx.set(bran, "LHEA", "true").unwrap();
        tx.set(bran, "TPOS", "0 0 2000").unwrap();
        tx.set(bran, "TDIR", "0 0 -1").unwrap();
        tx.set(bran, "TBOR", "100").unwrap();
        tx.set(bran, "LTAI", "true").unwrap();
        tx.set(bran, "HSTU", &format!("={valid_lstu}")).unwrap();

        let gmre_less_scom = find_gmre_less_scom(&source);
        let mut ms = Vec::new();
        for i in 0..4i32 {
            let m = tx
                .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
                .unwrap();
            let z = (i + 1) * 300;
            tx.set(m, "POS", &format!("0 0 {z}")).unwrap();
            tx.set(m, "SPRE", &format!("={valid_spre}")).unwrap();
            tx.set(m, "LSTU", &format!("={valid_lstu}")).unwrap();
            tx.set_aabb(
                m,
                [-25.0, -25.0, (z - 25) as f64, 25.0, 25.0, (z + 25) as f64],
            )
            .unwrap();
            ms.push(m);
        }
        let healthy = tx
            .insert(bran, db1_hash("FTUB"), None, |_, _| Ok(()))
            .unwrap();
        tx.set(healthy, "POS", "100 200 300").unwrap();
        tx.commit(&request()).expect("seed BRAN commit succeeds");

        SeededRefuse {
            bytes: fs::read(&copy.path).unwrap(),
            bran,
            seeded_members: ms.try_into().unwrap(),
            healthy_member: healthy,
            gmre_less_scom,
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

// Feature: write-path-phase-4-branch-spamap, Property 19: 缺值拒写与跳过
proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    #[test]
    fn missing_branch_inputs_refuse_under_require_and_purge_old_entries_under_skip(
        mount_catalogues in any::<bool>(),
        faults in prop::collection::vec(0u8..4, 1..=4),
    ) {
        let Some(cat_paths) = catalogue::catalogue_paths() else {
            return Ok(());
        };
        if common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR]) {
            return Ok(());
        }

        let seeded = shared_seeded_refuse();
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("ams251142_0001");
        fs::write(&db_path, &seeded.bytes).unwrap();
        let schema = shared_schema();

        let before_design_hash = sha256_file(&db_path);
        let cat_stamps = shared_cat_stamps(&cat_paths[..2]);
        static CASE_IDX: AtomicUsize = AtomicUsize::new(0);
        let full_cat_hash = CASE_IDX.fetch_add(1, Ordering::Relaxed) == 0;

        let apply_faults = |tx: &mut Transaction<'_>| {
            if mount_catalogues {
                for name in &CATALOGUE_DBS[..2] {
                    tx.mount_catalogue(Path::new(AMS_DIR).join(name), schema)
                        .unwrap();
                }
            }
            tx.set(seeded.healthy_member, "POS", "150 250 350").unwrap();
            for (i, &m) in seeded.seeded_members.iter().enumerate() {
                if i < faults.len() {
                    match faults[i] % 4 {
                        // 0: Unmounted database `7320` on `SPRE` (`NotMounted`)
                        0 => {
                            tx.set(m, "SPRE", "=15512/100").unwrap();
                            tx.set_aabb(m, [-10.0, -10.0, -10.0, 10.0, 10.0, 10.0])
                                .unwrap();
                        }
                        // 1: Absent element in mounted `ams5052` (`NoSuchElement`)
                        1 => {
                            tx.set(m, "SPRE", "=13244/2147483630").unwrap();
                            tx.set_aabb(m, [-10.0, -10.0, -10.0, 10.0, 10.0, 10.0])
                                .unwrap();
                        }
                        // 2: BEND with GMRE-less SCOM (`RADI = 0`) and NO `set_aabb` -> `MemberBoxNeeded`
                        2 => {
                            let b = tx
                                .insert(seeded.bran, db1_hash("BEND"), None, |_, _| Ok(()))
                                .unwrap();
                            tx.set(b, "POS", &format!("10 0 {}", (i as i32 + 1) * 300))
                                .unwrap();
                            tx.set(b, "SPRE", &format!("={}", seeded.gmre_less_scom))
                                .unwrap();
                            tx.set_aabb(m, [-25.0, -25.0, 0.0, 25.0, 25.0, 50.0])
                                .unwrap();
                        }
                        // 3: Broken `SPRE` pointing to a `PTSE`/`SVER` element without `PTRE` or unmounted dbno `7000`
                        _ => {
                            tx.set(m, "SPRE", "=15192/100").unwrap();
                            tx.set_aabb(m, [-10.0, -10.0, -10.0, 10.0, 10.0, 10.0])
                                .unwrap();
                        }
                    }
                } else {
                    tx.set_aabb(m, [-25.0, -25.0, 0.0, 25.0, 25.0, 50.0])
                        .unwrap();
                }
            }
            let _ = seeded.bran;
        };

        // 1. `SpatialPolicy::Require`: must refuse the entire batch, sorted by RefNo,
        //    leaving design DB and all catalogue DBs byte-for-byte unchanged!
        {
            let mut templates = provider();
            let mut tx = Transaction::open(&db_path, &mut templates)
                .unwrap()
                .with_spatial(SpatialPolicy::Require);
            apply_faults(&mut tx);
            let err = tx.commit(&request()).expect_err("Require must refuse missing branch inputs");
            match err {
                TransactionError::Spatial(SpatialError::MissingAabb(missing)) => {
                    prop_assert!(!missing.is_empty());
                    let refnos: Vec<RefNo> = missing.iter().map(|m| m.refno).collect();
                    let mut sorted = refnos.clone();
                    sorted.sort();
                    prop_assert_eq!(&refnos, &sorted, "Requirement 7.5: missing list sorted by RefNo");
                    if !mount_catalogues {
                        for item in &missing {
                            prop_assert_eq!(&item.reasons, &vec![MissingReason::NoCatalogue]);
                        }
                    } else {
                        for item in &missing {
                            prop_assert!(
                                item.reasons.iter().any(|r| matches!(
                                    r,
                                    MissingReason::CatalogueUnreachable {
                                        cause: CatalogueBreak::NotMounted { .. }
                                            | CatalogueBreak::NoSuchElement { .. },
                                        ..
                                    } | MissingReason::MemberBoxNeeded
                                )),
                                "unexpected reason on {}: {:?}",
                                item.refno,
                                item.reasons
                            );
                        }
                    }
                }
                other => prop_assert!(false, "expected MissingAabb, got {other:?}"),
            }
            prop_assert_eq!(
                sha256_file(&db_path),
                before_design_hash,
                "Requirement 7.5: refused commit leaves design DB byte-identical"
            );
            verify_cat_stamps(cat_stamps, full_cat_hash)?;
        }

        // 2. `SpatialPolicy::Skip`: commits, removes ALL old entries of skipped
        //    elements, and writes healthy elements in the same tree (when mounted)!
        {
            let mut templates = provider();
            let mut tx = Transaction::open(&db_path, &mut templates)
                .unwrap()
                .with_spatial(SpatialPolicy::Skip);
            apply_faults(&mut tx);
            let committed = tx.commit_reporting(&request()).expect("Skip commits");
            prop_assert!(!committed.spatial.skipped.is_empty());
            let skipped_refs: Vec<RefNo> =
                committed.spatial.skipped.iter().map(|m| m.refno).collect();
            let mut sorted = skipped_refs.clone();
            sorted.sort();
            prop_assert_eq!(
                &skipped_refs,
                &sorted,
                "Requirement 7.6: skipped list sorted by RefNo"
            );
            let skipped_set: BTreeSet<RefNo> = skipped_refs.into_iter().collect();
            for &s in &skipped_set {
                prop_assert!(
                    entries(&db_path, s).is_empty(),
                    "Requirement 7.6: skipped element {s} has all old entries removed"
                );
            }
            if mount_catalogues && !skipped_set.contains(&seeded.healthy_member) {
                let h_entries = entries(&db_path, seeded.healthy_member);
                prop_assert_eq!(h_entries.len(), 1);
                prop_assert_eq!(
                    &h_entries[0].value[..6],
                    &[1500, 2500, 3500, 1500, 2500, 3500],
                    "healthy member in the same BRAN still gets its updated point box"
                );
            }
            verify_cat_stamps(cat_stamps, full_cat_hash)?;
        }
    }
}
