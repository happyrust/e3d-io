//! B6 whole-database `SPAMAP` rewrite verification
//! (`docs/plans/2026-12-03-full-database-write-out-plan.md` §4 B6).

mod common;

use std::path::{Path, PathBuf};

use common::write_fixture::{copy_source, AMS251142, AMS8000, TES023};
use common::{AMS000_DIR, ATTLIB, DESVIR, SCHEMA_PACK};
use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::core_rules::RuleSet;
use e3d_io::index::{read_spamap, SpamapRead};
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::schema::SchemaPack;
use e3d_io::session::compare::{compare_databases, CompareOptions};
use e3d_io::session::dump::dump_session;
use e3d_io::session::{DbView, SessionDate};
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::spatial::check::{DatabaseCheckOptions, DatabaseCheckReport, DatabaseChecker, Item};
use e3d_io::spatial::{MissingReason, SpatialError, SpatialPolicy};
use e3d_io::write::{
    create_database, load_stream, CreateRequest, ElementStream, LoadErrorKind, LoadOptions,
    SessionClock, SessionRequest, Transaction, TransactionError,
};
use e3d_io::{ReadOnlyEngine, RefNo};

const MARINE_CATALOGUES: [&str; 6] = [
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams6890_0001",
    "ams7000_0001",
    "ams7351_0001",
];

fn clock() -> SessionClock {
    let at = SessionDate {
        year: 2026,
        month: 12,
        day: 7,
        hour: 11,
        minute: 30,
        second: 0,
        millisecond: 0,
    };
    SessionClock::fixed(at, at)
}

fn new_db(path: &Path, dbno: u32, sub_type: u32) -> RefNo {
    create_database(
        path,
        &CreateRequest {
            db_type: "DESI",
            dbno,
            page_size: PageSize::from_header_words(512).unwrap(),
            format: 1,
            sub_type,
            user: "e3dio",
            creation_info: "e3dio at 11:30:00 on Mon, 7  Dec 2026 using tests with e3d-io",
            created: clock(),
            initial_elements: clock(),
        },
    )
    .unwrap()
    .world
}

fn source_sub_type(engine: &mut ReadOnlyEngine) -> u32 {
    let page0 = engine.read_page(0).unwrap();
    let start = 93 * 4;
    u32::from_be_bytes(page0[start..start + 4].try_into().unwrap())
}

fn marine_catalogue_paths() -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = MARINE_CATALOGUES
        .iter()
        .map(|name| Path::new(AMS000_DIR).join(name))
        .collect();
    if paths.iter().all(|p| p.is_file()) {
        Some(paths)
    } else {
        let missing: Vec<_> = paths
            .iter()
            .filter(|p| !p.is_file())
            .map(|p| p.display().to_string())
            .collect();
        eprintln!("skipped: marine catalogues missing: {}", missing.join(", "));
        None
    }
}

fn assert_item_parity(label: &str, item_name: &str, orig: &Item, rewr: &Item) {
    assert_eq!(
        orig.counterexamples(),
        0,
        "{label} original {item_name} has counterexamples: {:?}",
        orig.counterexample_misses
    );
    assert_eq!(
        rewr.counterexamples(),
        0,
        "{label} rewritten {item_name} has counterexamples: {:?}",
        rewr.counterexample_misses
    );
    assert_eq!(
        (rewr.agree, rewr.total),
        (orig.agree, orig.total),
        "{label} {item_name} mismatch: rewr=({}/{}) orig=({}/{})",
        rewr.agree,
        rewr.total,
        orig.agree,
        orig.total
    );
}

fn verify_spamap_sample(label: &str, raw_path: &str, mount_marine_cats: bool) {
    let src = copy_source(raw_path);
    if common::missing(&[src.to_str().unwrap()]) {
        return;
    }
    let catalogues = if mount_marine_cats {
        let Some(paths) = marine_catalogue_paths() else {
            return;
        };
        paths
    } else {
        Vec::new()
    };

    let schema_pack = SchemaPack::open(SCHEMA_PACK).unwrap();
    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();

    let mut engine = ReadOnlyEngine::open(&src).unwrap();
    let dbno = engine.descriptor().db_mark;
    let sub_type = source_sub_type(&mut engine);
    let mut dumped = Vec::new();
    let dump_summary = dump_session(
        &mut engine,
        &attlib,
        &mut provider,
        src.file_name().and_then(|s| s.to_str()),
        &mut dumped,
    )
    .unwrap();
    drop(engine);

    let stream = ElementStream::parse(std::str::from_utf8(&dumped).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let rewritten = dir.path().join(format!("{label}.rewritten"));
    new_db(&rewritten, dbno, sub_type);

    let mut tx = Transaction::open(&rewritten, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    for cat in &catalogues {
        tx.mount_catalogue(cat, &schema_pack).unwrap();
    }
    let loaded = load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.refnos.len(), dump_summary.elements);
    let commit = tx
        .commit_reporting(&SessionRequest {
            user: "e3dio",
            comment: "b6 spamap roundtrip",
            clock: Some(clock()),
        })
        .unwrap();
    assert!(
        commit.spatial.skipped.is_empty(),
        "{label}: unexpected skipped entries: {:?}",
        commit.spatial.skipped
    );

    let cmp = compare_databases(
        &src,
        &rewritten,
        &attlib,
        &mut provider,
        &CompareOptions {
            include_spatial: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(cmp.total_diffs(), 0, "{label}: {cmp:#?}");
    assert!(cmp.spatial_entries_a > 0, "{label}: expected non-empty SPAMAP");
    assert_eq!(cmp.spatial_entries_a, cmp.spatial_entries_b);
    assert!(cmp.spatial_table_diffs.is_empty());

    let cat_source = if catalogues.is_empty() {
        None
    } else {
        let mut source = CatalogueSource::new(&schema_pack).unwrap();
        for cat in &catalogues {
            source.mount(cat).unwrap();
        }
        Some(source)
    };
    let checker = DatabaseChecker::open_files(
        RuleSet::confirmed(),
        DESVIR,
        Path::new(ATTLIB),
        cat_source.as_ref(),
    )
    .unwrap();
    let check_opts = DatabaseCheckOptions {
        all_authors: true,
        ..Default::default()
    };
    let DatabaseCheckReport::Checked {
        entries: orig_entries,
        checked: orig_checked,
        unreadable_records: orig_bad,
        ..
    } = checker.check_database(&src, &check_opts).unwrap()
    else {
        panic!("{label}: original has no SPAMAP table");
    };
    let DatabaseCheckReport::Checked {
        entries: rewr_entries,
        checked: rewr_checked,
        unreadable_records: rewr_bad,
        ..
    } = checker.check_database(&rewritten, &check_opts).unwrap()
    else {
        panic!("{label}: rewritten has no SPAMAP table");
    };

    assert!(orig_bad.is_empty(), "{label} orig unreadable: {orig_bad:?}");
    assert!(rewr_bad.is_empty(), "{label} rewr unreadable: {rewr_bad:?}");
    assert_eq!(orig_entries, rewr_entries);
    assert_item_parity(label, "key0", &orig_checked.key0, &rewr_checked.key0);
    assert_item_parity(label, "entries_k", &orig_checked.entries_k, &rewr_checked.entries_k);
    assert_item_parity(label, "flags", &orig_checked.flags, &rewr_checked.flags);
    assert_item_parity(
        label,
        "built_in_aabb",
        &orig_checked.built_in_aabb,
        &rewr_checked.built_in_aabb,
    );
    assert_item_parity(
        label,
        "branch.entries_k",
        &orig_checked.branch.entries_k,
        &rewr_checked.branch.entries_k,
    );
    assert_item_parity(label, "branch.head", &orig_checked.branch.head, &rewr_checked.branch.head);
    assert_item_parity(label, "branch.tube", &orig_checked.branch.tube, &rewr_checked.branch.tube);
    assert_item_parity(
        label,
        "branch.member_built_in",
        &orig_checked.branch.member_built_in,
        &rewr_checked.branch.member_built_in,
    );

    eprintln!(
        "b6 {label} (cats={}): entries={} key0={}/{} entries_k={}/{} head={}/{} tube={}/{} mbi={}/{} diffs=0",
        catalogues.len(),
        rewr_entries,
        rewr_checked.key0.agree,
        rewr_checked.key0.total,
        rewr_checked.entries_k.agree,
        rewr_checked.entries_k.total,
        rewr_checked.branch.head.agree,
        rewr_checked.branch.head.total,
        rewr_checked.branch.tube.agree,
        rewr_checked.branch.tube.total,
        rewr_checked.branch.member_built_in.agree,
        rewr_checked.branch.member_built_in.total,
    );
}

#[test]
fn real_spamap_roundtrip_ams8000_with_catalogues() {
    verify_spamap_sample("ams8000_0001", AMS8000, true);
}

#[test]
fn real_spamap_roundtrip_ams8000_fallback_only() {
    verify_spamap_sample("ams8000_0001_nocat", AMS8000, false);
}

#[test]
fn real_spamap_roundtrip_ams7999_with_catalogues() {
    verify_spamap_sample("ams7999_0001", common::ams000!("ams7999_0001"), true);
}

#[test]
fn real_spamap_roundtrip_ams251142() {
    verify_spamap_sample("ams251142_0001", AMS251142, false);
}

#[test]
fn real_spamap_roundtrip_tes023() {
    verify_spamap_sample("TES023", TES023, false);
}

#[test]
fn load_prefers_confirmed_self_computation_over_stream_spamap_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("self_compute_0001");
    new_db(&path, 1004, 1);
    let (_attlib, mut provider) = (
        AttlibData::parse_file(ATTLIB).unwrap(),
        TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap(),
    );

    let stream = ElementStream::parse(concat!(
        "{\"e3dio_dump\":1,\"db_type\":\"DESI\",\"dbno\":1004}\n",
        "{\"id\":\"s\",\"noun\":\"SITE\",\"owner\":\"/*\"}\n",
        "{\"id\":\"z\",\"noun\":\"ZONE\",\"owner\":\"@s\"}\n",
        "{\"id\":\"b\",\"noun\":\"BOX\",\"owner\":\"@z\",\"attrs\":{\"POS\":\"100 200 300\",\"XLEN\":\"400\",\"YLEN\":\"200\",\"ZLEN\":\"100\"},\"spamap\":[{\"k\":0,\"aabb\":[9000,9000,9000,9100,9100,9100],\"flags\":2}]}\n",
    ))
    .unwrap();

    let mut tx = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    let loaded = load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    let box_ref = loaded.refnos[2];
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "self-compute over wrong fallback",
        clock: Some(clock()),
    })
    .unwrap();

    let mut view = DbView::open(&path).unwrap();
    let SpamapRead::Table { table, .. } = read_spamap(&mut view).unwrap() else {
        panic!("expected SPAMAP table");
    };
    let entries: Vec<_> = table.for_refno(box_ref).copied().collect();
    assert_eq!(entries.len(), 1);
    // Built-in BOX centered at (100,200,300) with (400,200,100) => [-100..300, 100..300, 250..350] mm
    // Stored words in 0.1 mm: [-1000, 1000, 2500, 3000, 3000, 3500]
    let vals = entries[0].value;
    assert_eq!(
        [vals[0] as i32, vals[1] as i32, vals[2] as i32, vals[3] as i32, vals[4] as i32, vals[5] as i32],
        [-1000, 1000, 2500, 3000, 3000, 3500]
    );
}

#[test]
fn load_missing_both_rule_and_fallback_obeys_require_and_skip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing_0001");
    new_db(&path, 1005, 1);
    let before = std::fs::read(&path).unwrap();
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();

    let stream = ElementStream::parse(concat!(
        "{\"e3dio_dump\":1,\"db_type\":\"DESI\",\"dbno\":1005}\n",
        "{\"id\":\"s\",\"noun\":\"SITE\",\"owner\":\"/*\"}\n",
        "{\"id\":\"z\",\"noun\":\"ZONE\",\"owner\":\"@s\"}\n",
        "{\"id\":\"e\",\"noun\":\"EXTR\",\"owner\":\"@z\"}\n",
    ))
    .unwrap();

    let mut tx_req = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    let loaded_req = load_stream(&mut tx_req, &stream, &LoadOptions::default()).unwrap();
    let err = tx_req
        .commit(&SessionRequest {
            user: "e3dio",
            comment: "require missing box",
            clock: Some(clock()),
        })
        .unwrap_err();
    assert!(
        matches!(err, TransactionError::Spatial(SpatialError::MissingAabb(_))),
        "unexpected error: {err:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let _ = loaded_req;

    let mut tx_skip = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Skip);
    let loaded_skip = load_stream(&mut tx_skip, &stream, &LoadOptions::default()).unwrap();
    let extr_ref = loaded_skip.refnos[2];
    let commit = tx_skip
        .commit_reporting(&SessionRequest {
            user: "e3dio",
            comment: "skip missing box",
            clock: Some(clock()),
        })
        .unwrap();
    assert_eq!(commit.spatial.skipped.len(), 1);
    assert_eq!(commit.spatial.skipped[0].refno, extr_ref);
}

#[test]
fn compare_db_include_spatial_detects_single_box_change() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a_0001");
    let b = dir.path().join("b_0001");
    let world = new_db(&a, 1006, 1);

    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut tx = Transaction::open(&a, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    let site = tx.insert(world, db1_hash("SITE"), Some("/S1"), |_, _| Ok(())).unwrap();
    let zone = tx.insert(site, db1_hash("ZONE"), Some("/Z1"), |_, _| Ok(())).unwrap();
    let bx = tx.insert(zone, db1_hash("BOX"), Some("/B1"), |_, _| Ok(())).unwrap();
    tx.set(bx, "XLEN", "300").unwrap();
    tx.set(bx, "YLEN", "200").unwrap();
    tx.set(bx, "ZLEN", "100").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "seed box",
        clock: Some(clock()),
    })
    .unwrap();

    std::fs::copy(&a, &b).unwrap();
    let mut tx_b = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    tx_b.set(bx, "XLEN", "500").unwrap();
    tx_b.commit(&SessionRequest {
        user: "e3dio",
        comment: "widen box",
        clock: Some(clock()),
    })
    .unwrap();

    let no_spatial = compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert!(no_spatial.spatial_table_diffs.is_empty());

    let with_spatial = compare_databases(
        &a,
        &b,
        &attlib,
        &mut provider,
        &CompareOptions {
            include_spatial: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!with_spatial.spatial_table_diffs.is_empty());
    assert!(with_spatial.total_diffs() > no_spatial.total_diffs());
}

#[test]
fn out_of_bounds_spamap_k_is_rejected_without_oom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oom_k_0001");
    new_db(&path, 1007, 1);
    let before = std::fs::read(&path).unwrap();
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();

    let stream = ElementStream::parse(concat!(
        "{\"e3dio_dump\":1,\"db_type\":\"DESI\",\"dbno\":1007}\n",
        "{\"id\":\"s\",\"noun\":\"SITE\",\"owner\":\"/*\"}\n",
        "{\"id\":\"z\",\"noun\":\"ZONE\",\"owner\":\"@s\"}\n",
        "{\"id\":\"e\",\"noun\":\"EXTR\",\"owner\":\"@z\",\"spamap\":[{\"k\":4294967295,\"aabb\":[0,0,0,10,10,10],\"flags\":2}]}\n",
    ))
    .unwrap();

    let mut tx = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    let err = load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap_err();
    assert_eq!(err.kind, LoadErrorKind::Refused);
    assert!(err.message.contains("exceeds slot capacity"), "{err}");
    drop(tx);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn concurrent_merge_ancestor_pose_invalidates_spamap_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merge_fb_0001");
    let world = new_db(&path, 1008, 1);
    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();

    let mut seed = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    let site = seed.insert(world, db1_hash("SITE"), Some("/S1"), |_, _| Ok(())).unwrap();
    let zone = seed.insert(site, db1_hash("ZONE"), Some("/Z1"), |_, _| Ok(())).unwrap();
    let extr = seed.insert(zone, db1_hash("EXTR"), Some("/E1"), |_, _| Ok(())).unwrap();
    seed.set_aabb(extr, [0.0, 0.0, 0.0, 100.0, 100.0, 100.0]).unwrap();
    seed.commit(&SessionRequest {
        user: "e3dio",
        comment: "seed",
        clock: Some(clock()),
    })
    .unwrap();

    let mut tx_b = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    tx_b.set(extr, "HEIG", "100").unwrap();
    tx_b.set_spamap_fallback(extr, vec![(0, [0.0, 0.0, 0.0, 100.0, 100.0, 100.0], 2)])
        .unwrap();

    // Commit an ancestor pose change after tx_b opened.
    let mut provider_a = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut tx_a = Transaction::open(&path, &mut provider_a)
        .unwrap()
        .with_spatial(SpatialPolicy::Require);
    tx_a.set(zone, "POS", "1000 0 0").unwrap();
    tx_a.set_aabb(extr, [1000.0, 0.0, 0.0, 1100.0, 100.0, 100.0])
        .unwrap();
    tx_a.commit(&SessionRequest {
        user: "e3dio",
        comment: "move ancestor zone",
        clock: Some(clock()),
    })
    .unwrap();

    let err = tx_b
        .commit(&SessionRequest {
            user: "e3dio",
            comment: "stale fallback should invalidate",
            clock: Some(clock()),
        })
        .unwrap_err();
    match err {
        TransactionError::Spatial(SpatialError::MissingAabb(missing)) => {
            assert_eq!(missing.len(), 1);
            assert_eq!(missing[0].refno, extr);
            assert!(
                missing[0].reasons.contains(&MissingReason::Invalidated),
                "expected Invalidated reason, got {:?}",
                missing[0].reasons
            );
        }
        other => panic!("expected SpatialError::MissingAabb, got {other:?}"),
    }
}
