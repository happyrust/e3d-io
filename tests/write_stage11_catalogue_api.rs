//! Catalogue mounting API and `set_aabb` acceptance for branch trees
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, tasks 9.3 and 9.4;
//! Property 15, requirements 5.7, 6.1, 6.3–6.6, 7.4).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::fs;
use std::path::{Path, PathBuf};

use common::catalogue::{AMS_DIR, CATALOGUE_DBS};
use common::write_fixture::{DbCopy, AMS8000};
use e3d_attlib::db1_hash;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::{CatalogueMountError, SpatialError, SpatialPolicy};
use e3d_io::write::{Transaction, TransactionError};
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use spatial_write::*;

fn schema_pack() -> SchemaPack {
    SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("bundled e3d31 schema opens")
}

fn sha256_file(path: &Path) -> (u64, String) {
    let bytes = fs::read(path).expect("read file for sha256");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    (bytes.len() as u64, format!("{:X}", hasher.finalize()))
}

#[test]
fn set_aabb_accepts_branch_owners_and_branch_members_while_rejecting_non_geometric_containers() {
    if common::missing(&[AMS8000, common::DESVIR]) {
        return;
    }
    let (copy, zone) = fixture();
    let mut templates = provider();
    let mut tx = Transaction::open(&copy.path, &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);

    // Non-geometric container (`ZONE`) continues to return `NotGeometric`.
    assert!(matches!(
        tx.set_aabb(zone, [0.0, 0.0, 0.0, 10.0, 10.0, 10.0]),
        Err(TransactionError::Spatial(SpatialError::NotGeometric { .. }))
    ));

    let pipe = tx
        .insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))
        .unwrap();
    assert!(matches!(
        tx.set_aabb(pipe, [0.0, 0.0, 0.0, 10.0, 10.0, 10.0]),
        Err(TransactionError::Spatial(SpatialError::NotGeometric { .. }))
    ));

    // Requirement 7.4: Branch_Owners (`BRAN`, `HANG`, ...) are accepted by `set_aabb`.
    let bran = tx
        .insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(()))
        .unwrap();
    tx.set_aabb(bran, [0.0, 0.0, 0.0, 100.0, 200.0, 300.0])
        .expect("BRAN set_aabb is accepted");

    let hang = tx
        .insert(zone, db1_hash("HANG"), None, |_, _| Ok(()))
        .unwrap();
    tx.set_aabb(hang, [0.0, 0.0, 0.0, 50.0, 50.0, 50.0])
        .expect("HANG set_aabb is accepted");

    // Branch_Members under a Branch_Owner are accepted regardless of their own IMAP.
    let atta = tx
        .insert(bran, db1_hash("ATTA"), None, |_, _| Ok(()))
        .unwrap();
    tx.set_aabb(atta, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
        .expect("Branch_Member ATTA set_aabb is accepted");

    let pcla = tx
        .insert(hang, db1_hash("PCLA"), None, |_, _| Ok(()))
        .unwrap();
    tx.set_aabb(pcla, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
        .expect("Branch_Member PCLA set_aabb is accepted");
}

// Example 6.3: mounting and committing leave every catalogue file's SHA-256 and
// directory listing byte-identical.
#[test]
fn mounting_and_committing_leave_catalogue_files_and_directory_unchanged() {
    let Some(cat_paths) = common::catalogue::catalogue_paths() else {
        return;
    };
    if common::missing(&[AMS8000, common::DESVIR]) {
        return;
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let mut local_cats = Vec::new();
    for src in &cat_paths[..2] {
        let dst = temp.path().join(src.file_name().unwrap());
        fs::copy(src, &dst).expect("copy catalogue");
        local_cats.push(dst);
    }
    let dir_listing = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let before_listing = dir_listing(temp.path());
    let before_hashes: Vec<(u64, String)> = local_cats.iter().map(|p| sha256_file(p)).collect();

    let (copy, zone) = fixture();
    let schema = schema_pack();
    let mut templates = provider();
    let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
    for cat in &local_cats {
        tx.mount_catalogue(cat, &schema).expect("mount catalogue");
    }
    assert_eq!(tx.catalogues().len(), 2);
    let _b = insert_box(&mut tx, zone, 250.0);
    let committed = tx.commit_reporting(&request()).expect("commit");
    assert_eq!(committed.spatial.catalogues.len(), 2);

    let after_listing = dir_listing(temp.path());
    let after_hashes: Vec<(u64, String)> = local_cats.iter().map(|p| sha256_file(p)).collect();
    assert_eq!(before_listing, after_listing, "no lock or scratch files created beside catalogues");
    assert_eq!(before_hashes, after_hashes, "catalogue files are read-only and byte-identical");
}

// Example 5.7 & Requirement 6.4: appending a session to a mounted catalogue
// database after `mount_catalogue` does not change the pinned `sesno` or
// `Moved`-retry staging.
#[test]
fn external_catalogue_session_after_mount_keeps_pinned_sesno_across_moved_retry() {
    let cat_src = Path::new(AMS_DIR).join(CATALOGUE_DBS[0]);
    if !cat_src.is_file() || common::missing(&[AMS8000, common::DESVIR]) {
        return;
    }
    let cat_copy = DbCopy::of(&cat_src.to_string_lossy());
    let (design_copy, zone) = fixture();
    let base_bytes = fs::read(&design_copy.path).expect("read base design bytes");
    let after_a_bytes = {
        let mut other_templates = provider();
        let mut other = Transaction::open(&design_copy.path, &mut other_templates)
            .unwrap()
            .with_spatial(SpatialPolicy::Off);
        let _ = other
            .insert(zone, db1_hash("PIPE"), None, |_, _| Ok(()))
            .unwrap();
        other.commit(&request()).expect("writer A commits");
        fs::read(&design_copy.path).expect("read after-A design bytes")
    };
    fs::write(&design_copy.path, &base_bytes).expect("restore base design bytes");

    let schema = schema_pack();
    let mut templates = provider();
    let mut tx = Transaction::open(&design_copy.path, &mut templates).unwrap();
    let initial_sesno = tx
        .mount_catalogue(&cat_copy.path, &schema)
        .expect("mount catalogue copy")
        .sesno;

    // External writer appends a new session onto the catalogue copy AFTER mount.
    let mut cat_templates =
        e3d_io::record::template::TemplateProvider::open(common::CATVIR, None)
            .expect("open catvir");
    let cat_tx = Transaction::open(&cat_copy.path, &mut cat_templates)
        .expect("open catalogue copy for external write")
        .with_spatial(SpatialPolicy::Off);
    let after_cat = cat_tx.commit(&request()).expect("append empty session to catalogue copy");
    assert!(after_cat.written.sesno > initial_sesno, "catalogue copy advanced its latest sesno");

    assert_eq!(
        tx.catalogues()[0].sesno,
        initial_sesno,
        "mounted catalogue keeps its pinned sesno"
    );

    let _b = insert_box(&mut tx, zone, 300.0);
    let design_path = design_copy.path.clone();
    let mut calls = 0usize;
    let committed = tx
        .commit_observed(&request(), |_staged| {
            calls += 1;
            if calls == 1 {
                fs::write(&design_path, &after_a_bytes).expect("A lands between stage and page-0 write");
            }
        })
        .expect("Moved retry succeeds");
    assert_eq!(calls, 2, "staged twice across Moved");
    assert!(committed.retried_after_move, "Moved retry was exercised");
    assert_eq!(committed.spatial.catalogues.len(), 1);
    assert_eq!(
        committed.spatial.catalogues[0].sesno,
        initial_sesno,
        "Moved retry reuses the same CatalogueSource with the original pinned sesno"
    );
}

// Feature: write-path-phase-4-branch-spamap, Property 15: 目录挂载序列
proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    #[test]
    fn catalogue_mount_sequence_deduplicates_canonical_paths_and_isolates_failures(
        ops in prop::collection::vec(0u8..8, 1..12)
    ) {
        let Some(cat_paths) = common::catalogue::catalogue_paths() else {
            return Ok(());
        };
        if common::missing(&[AMS8000, common::DESVIR]) {
            return Ok(());
        }
        let temp = tempfile::tempdir().unwrap();
        let bad_file = temp.path().join("not_a_dabacon_db_0001");
        fs::write(&bad_file, b"not an e3d 3.1 database").unwrap();
        let missing_file = temp.path().join("missing_db_0001");

        let (copy, zone) = fixture();
        let schema = schema_pack();
        let mut templates = provider();
        let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
        let _b = insert_box(&mut tx, zone, 220.0);

        let mut expected_canonicals: Vec<PathBuf> = Vec::new();

        for op in ops {
            let snapshot_before = tx.catalogues().to_vec();
            match op {
                // Valid catalogue 0, normal path
                0 => {
                    let p = &cat_paths[0];
                    let canon = fs::canonicalize(p).unwrap();
                    let m = tx.mount_catalogue(p, &schema).expect("valid cat 0");
                    prop_assert_eq!(&m.canonical, &canon);
                    if !expected_canonicals.contains(&canon) {
                        expected_canonicals.push(canon);
                    }
                }
                // Valid catalogue 0, alternate spelling (`dir\.\file` and changed case)
                1 => {
                    let p = &cat_paths[0];
                    let alt = p
                        .parent()
                        .unwrap()
                        .join(".")
                        .join(p.file_name().unwrap().to_string_lossy().to_uppercase());
                    let canon = fs::canonicalize(p).unwrap();
                    let m = tx.mount_catalogue(&alt, &schema).expect("alt spelling cat 0");
                    prop_assert_eq!(&m.canonical, &canon);
                    if !expected_canonicals.contains(&canon) {
                        expected_canonicals.push(canon);
                    }
                }
                // Valid catalogue 1
                2 => {
                    let p = &cat_paths[1];
                    let canon = fs::canonicalize(p).unwrap();
                    let m = tx.mount_catalogue(p, &schema).expect("valid cat 1");
                    prop_assert_eq!(&m.canonical, &canon);
                    if !expected_canonicals.contains(&canon) {
                        expected_canonicals.push(canon);
                    }
                }
                // Valid catalogue 3 (`ams7351_0001`)
                3 => {
                    let p = &cat_paths[3];
                    let canon = fs::canonicalize(p).unwrap();
                    let m = tx.mount_catalogue(p, &schema).expect("valid cat 3");
                    prop_assert_eq!(&m.canonical, &canon);
                    if !expected_canonicals.contains(&canon) {
                        expected_canonicals.push(canon);
                    }
                }
                // Missing path -> NotFound, state unchanged
                4 => {
                    let err = tx.mount_catalogue(&missing_file, &schema).unwrap_err();
                    prop_assert!(
                        matches!(
                            err,
                            TransactionError::Spatial(SpatialError::Catalogue(CatalogueMountError::NotFound { .. }))
                        ),
                        "expected NotFound, got {err:?}"
                    );
                    prop_assert_eq!(tx.catalogues(), snapshot_before.as_slice());
                }
                // Non-database file -> NotOpenable, state unchanged
                5 => {
                    let err = tx.mount_catalogue(&bad_file, &schema).unwrap_err();
                    prop_assert!(
                        matches!(
                            err,
                            TransactionError::Spatial(SpatialError::Catalogue(CatalogueMountError::NotOpenable { .. }))
                        ),
                        "expected NotOpenable, got {err:?}"
                    );
                    prop_assert_eq!(tx.catalogues(), snapshot_before.as_slice());
                }
                // Same as design database -> SameAsDesign, state unchanged
                6 => {
                    let err = tx.mount_catalogue(&copy.path, &schema).unwrap_err();
                    prop_assert!(
                        matches!(
                            err,
                            TransactionError::Spatial(SpatialError::Catalogue(CatalogueMountError::SameAsDesign { .. }))
                        ),
                        "expected SameAsDesign, got {err:?}"
                    );
                    prop_assert_eq!(tx.catalogues(), snapshot_before.as_slice());
                }
                // Same as design database via alternate spelling (`.\name`)
                _ => {
                    let alt_design = copy
                        .path
                        .parent()
                        .unwrap()
                        .join(".")
                        .join(copy.path.file_name().unwrap());
                    let err = tx.mount_catalogue(&alt_design, &schema).unwrap_err();
                    prop_assert!(
                        matches!(
                            err,
                            TransactionError::Spatial(SpatialError::Catalogue(CatalogueMountError::SameAsDesign { .. }))
                        ),
                        "expected SameAsDesign on alt spelling, got {err:?}"
                    );
                    prop_assert_eq!(tx.catalogues(), snapshot_before.as_slice());
                }
            }
            let current_canonicals: Vec<PathBuf> =
                tx.catalogues().iter().map(|m| m.canonical.clone()).collect();
            prop_assert_eq!(&current_canonicals, &expected_canonicals);
        }

        let committed = tx.commit_reporting(&request()).expect("commit succeeds");
        let reported_canonicals: Vec<PathBuf> = committed
            .spatial
            .catalogues
            .iter()
            .map(|m| m.canonical.clone())
            .collect();
        prop_assert_eq!(reported_canonicals, expected_canonicals);
    }
}
