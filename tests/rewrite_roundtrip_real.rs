//! B5 whole-database rewrite round-trip & `compare-db` verification
//! (`docs/plans/2026-12-03-full-database-write-out-plan.md` §4 B5).

mod common;

use std::path::Path;
use std::process::Command;

use common::write_fixture::{copy_source, AMS251142, AMS8000, TES023};
use common::{ATTLIB, DESVIR};
use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::compare::{
    compare_databases, CompareOptions, DbCompareReport, ElementCompareKind,
};
use e3d_io::session::dump::dump_session;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{
    create_database, load_stream, CreateRequest, ElementStream, LoadOptions, MemberPosition,
    SessionClock, SessionRequest, Transaction,
};
use e3d_io::{ReadOnlyEngine, RefNo};

const DESCRIPTOR_EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");
const SCHEMA_PACK: &str = common::SCHEMA_PACK;

fn clock() -> SessionClock {
    let at = SessionDate {
        year: 2026,
        month: 12,
        day: 7,
        hour: 10,
        minute: 0,
        second: 0,
        millisecond: 0,
    };
    SessionClock::fixed(at, at)
}

fn schema() -> (AttlibData, TemplateProvider) {
    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    (attlib, provider)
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
            creation_info: "e3dio at 10:00:00 on Mon, 7  Dec 2026 using tests with e3d-io",
            created: clock(),
            initial_elements: clock(),
        },
    )
    .unwrap()
    .world
}

fn seeded_pair() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf, RefNo, RefNo, RefNo) {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a_0001");
    let b = dir.path().join("b_0001");
    let world = new_db(&a, 1001, 1);

    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut tx = Transaction::open(&a, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let site = tx
        .insert(world, db1_hash("SITE"), Some("/S1"), |_, _| Ok(()))
        .unwrap();
    let zone = tx
        .insert(site, db1_hash("ZONE"), Some("/Z1"), |_, _| Ok(()))
        .unwrap();
    let b1 = tx
        .insert(zone, db1_hash("BOX"), Some("/B1"), |_, _| Ok(()))
        .unwrap();
    let b2 = tx
        .insert(zone, db1_hash("BOX"), Some("/B2"), |_, _| Ok(()))
        .unwrap();
    tx.set(b1, "XLEN", "300").unwrap();
    tx.set(b2, "XLEN", "400").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "seed",
        clock: Some(clock()),
    })
    .unwrap();

    std::fs::copy(&a, &b).unwrap();
    (dir, a, b, zone, b1, b2)
}

#[test]
fn compare_db_identical_reports_zero_diffs() {
    let (_dir, a, b, ..) = seeded_pair();
    let (attlib, mut provider) = schema();
    let report =
        compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(report.total_diffs(), 0, "{report:#?}");
    assert_eq!(report.elements_a, 4);
    assert_eq!(report.elements_b, 4);
    assert!(report.is_same());
}

#[test]
fn compare_db_detects_single_attribute_diff() {
    let (_dir, a, b, _, b1, _) = seeded_pair();
    let (attlib, mut provider) = schema();
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.set(b1, "XLEN", "555").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "mutate xlen",
        clock: Some(clock()),
    })
    .unwrap();

    let report =
        compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(report.total_diffs(), 1, "{report:#?}");
    assert_eq!(report.element_diffs.len(), 1);
    assert_eq!(report.element_diffs[0].refno, b1);
    match &report.element_diffs[0].kind {
        ElementCompareKind::Changed { attributes, .. } => {
            assert_eq!(attributes.len(), 1);
            assert_eq!(attributes[0].name, "XLEN");
        }
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[test]
fn compare_db_detects_single_member_order_diff() {
    let (_dir, a, b, zone, b1, b2) = seeded_pair();
    let (attlib, mut provider) = schema();
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.reorder(b1, MemberPosition::After(b2)).unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "reorder",
        clock: Some(clock()),
    })
    .unwrap();

    let report =
        compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(report.total_diffs(), 1, "{report:#?}");
    assert_eq!(report.element_diffs.len(), 1);
    assert_eq!(report.element_diffs[0].refno, zone);
    match &report.element_diffs[0].kind {
        ElementCompareKind::Changed { members, .. } => {
            assert_eq!(members.len(), 1);
            assert_eq!(members[0].kind, "order");
        }
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[test]
fn compare_db_detects_single_name_diff() {
    let (_dir, a, b, _, b1, _) = seeded_pair();
    let (attlib, mut provider) = schema();
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.rename(b1, "/B1-RENAMED").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "rename",
        clock: Some(clock()),
    })
    .unwrap();

    let report =
        compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(report.total_diffs(), 1, "{report:#?}");
    assert_eq!(report.element_diffs.len(), 1);
    assert_eq!(report.element_diffs[0].refno, b1);
    match &report.element_diffs[0].kind {
        ElementCompareKind::Changed { name, .. } => {
            assert_eq!(
                name.as_ref(),
                Some(&(Some("/B1".to_string()), Some("/B1-RENAMED".to_string())))
            );
        }
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[test]
fn compare_db_cli_exits_zero_when_equal_and_one_when_different() {
    let (_dir, a, b, _, b1, _) = seeded_pair();
    let eq = Command::new(DESCRIPTOR_EXE)
        .arg("compare-db")
        .arg(&a)
        .arg(&b)
        .args(["--schema", SCHEMA_PACK])
        .output()
        .unwrap();
    assert_eq!(
        eq.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&eq.stdout),
        String::from_utf8_lossy(&eq.stderr)
    );
    let eq_json: serde_json::Value = serde_json::from_slice(&eq.stdout).unwrap();
    assert_eq!(eq_json["total_diffs"], 0);
    assert_eq!(eq_json["pass"], true);

    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.rename(b1, "/B1-CLI").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "rename",
        clock: Some(clock()),
    })
    .unwrap();

    let neq = Command::new(DESCRIPTOR_EXE)
        .arg("compare-db")
        .arg(&a)
        .arg(&b)
        .args(["--schema", SCHEMA_PACK])
        .output()
        .unwrap();
    assert_eq!(neq.status.code(), Some(1));
    let neq_json: serde_json::Value = serde_json::from_slice(&neq.stdout).unwrap();
    assert_eq!(neq_json["total_diffs"], 1);
    assert_eq!(neq_json["pass"], false);
}

fn source_sub_type(engine: &mut ReadOnlyEngine) -> u32 {
    let page0 = engine.read_page(0).unwrap();
    let start = 93 * 4;
    u32::from_be_bytes(page0[start..start + 4].try_into().unwrap())
}

fn roundtrip_fixed_sample(label: &str, raw_path: &str) -> Option<DbCompareReport> {
    let src = copy_source(raw_path);
    if common::missing(&[src.to_str().unwrap()]) {
        return None;
    }
    let (attlib, mut provider) = schema();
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
        .with_spatial(SpatialPolicy::Off);
    let loaded = load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.refnos.len(), dump_summary.elements);
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "b5 roundtrip",
        clock: Some(clock()),
    })
    .unwrap();

    let report = compare_databases(
        &src,
        &rewritten,
        &attlib,
        &mut provider,
        &CompareOptions::default(),
    )
    .unwrap();
    eprintln!(
        "roundtrip {label}: elements={}/{} attr_rows={} dump_attrs={} rev_tables={} rev_edges={}/{} unreachable_orig={} diffs={}",
        report.elements_a,
        report.elements_b,
        report.attribute_rows_compared,
        dump_summary.attributes,
        report.reverse_tables_compared,
        report.reverse_edges_a,
        report.reverse_edges_b,
        report.unreachable_a.len(),
        report.total_diffs(),
    );
    assert_eq!(report.total_diffs(), 0, "{label}: {report:#?}");
    Some(report)
}

#[test]
fn real_roundtrip_ams8000() {
    roundtrip_fixed_sample("ams8000_0001", AMS8000);
}

#[test]
fn real_roundtrip_ams7999() {
    roundtrip_fixed_sample("ams7999_0001", common::ams000!("ams7999_0001"));
}

#[test]
fn real_roundtrip_ams251142() {
    roundtrip_fixed_sample("ams251142_0001", AMS251142);
}

#[test]
fn absent_chunk2_seeded_explicit_default_survives_roundtrip_and_diff_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a_0001");
    let a_seeded = dir.path().join("a_seeded_0001");
    let b = dir.path().join("b_0001");
    let world = new_db(&a, 1002, 1);

    let (attlib, mut provider) = schema();
    let mut tx = Transaction::open(&a, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let site = tx.insert(world, db1_hash("SITE"), None, |_, _| Ok(())).unwrap();
    let zone = tx.insert(site, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
    let pipe = tx.insert(zone, db1_hash("PIPE"), None, |_, _| Ok(())).unwrap();
    let bran = tx.insert(pipe, db1_hash("BRAN"), None, |_, _| Ok(())).unwrap();
    let bend = tx.insert(bran, db1_hash("BEND"), None, |_, _| Ok(())).unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "seeded bend",
        clock: Some(clock()),
    })
    .unwrap();
    std::fs::copy(&a, &a_seeded).unwrap();

    let mut tx = Transaction::open(&a, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.set(bend, "CLUTCH", "unset").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "unset clutch",
        clock: Some(clock()),
    })
    .unwrap();

    let diff = compare_databases(&a, &a_seeded, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(diff.total_diffs(), 1, "{diff:#?}");

    let mut engine = ReadOnlyEngine::open(&a).unwrap();
    let mut dumped = Vec::new();
    dump_session(&mut engine, &attlib, &mut provider, None, &mut dumped).unwrap();
    drop(engine);

    let stream = ElementStream::parse(std::str::from_utf8(&dumped).unwrap()).unwrap();
    new_db(&b, 1002, 1);
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "roundtrip",
        clock: Some(clock()),
    })
    .unwrap();

    let same = compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(same.total_diffs(), 0, "{same:#?}");
}

#[test]
fn inline_explicit_uda_survives_roundtrip_and_diff_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a_0001");
    let a_mut = dir.path().join("a_mut_0001");
    let b = dir.path().join("b_0001");
    let world = new_db(&a, 1003, 1);

    const UDA_TEXT_HASH: u32 = 642_952_080;
    const UDA_INT_HASH: u32 = 642_952_081;

    let (attlib, mut provider) = schema();
    let mut tx = Transaction::open(&a, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let site = tx.insert(world, db1_hash("SITE"), None, |_, _| Ok(())).unwrap();
    let zone = tx.insert(site, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
    let equi = tx.insert(zone, db1_hash("EQUI"), None, |_, _| Ok(())).unwrap();
    tx.set_text_uda(equi, UDA_TEXT_HASH, 0x3C00, "002").unwrap();
    tx.set_raw_uda(equi, UDA_INT_HASH, 0x0C00, vec![42]).unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "seed uda",
        clock: Some(clock()),
    })
    .unwrap();

    std::fs::copy(&a, &a_mut).unwrap();
    let mut tx = Transaction::open(&a_mut, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.set_text_uda(equi, UDA_TEXT_HASH, 0x3C00, "003").unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "mutate uda",
        clock: Some(clock()),
    })
    .unwrap();

    let diff = compare_databases(&a, &a_mut, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(diff.total_diffs(), 1, "{diff:#?}");

    let mut engine = ReadOnlyEngine::open(&a).unwrap();
    let mut dumped = Vec::new();
    dump_session(&mut engine, &attlib, &mut provider, None, &mut dumped).unwrap();
    drop(engine);

    let stream = ElementStream::parse(std::str::from_utf8(&dumped).unwrap()).unwrap();
    new_db(&b, 1003, 1);
    let mut tx = Transaction::open(&b, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "roundtrip uda",
        clock: Some(clock()),
    })
    .unwrap();

    let same = compare_databases(&a, &b, &attlib, &mut provider, &CompareOptions::default()).unwrap();
    assert_eq!(same.total_diffs(), 0, "{same:#?}");
}

#[test]
fn real_roundtrip_tes023() {
    roundtrip_fixed_sample("TES023", TES023);
}
