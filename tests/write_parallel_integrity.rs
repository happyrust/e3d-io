//! Overlapping transactions must use the final RefNo and the committed target.
use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{apply_batch, BatchSpec, SessionRequest, Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::{json, Value};
use std::fs;

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let input = std::env::var_os("E3DIO_SAMPLES_AMS000")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(r"D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000")
        });
    let path = home.path().join("ams8000_0001");
    fs::copy(input.join("ams8000_0001"), &path).unwrap();
    (home, path)
}
fn templates() -> TemplateProvider {
    TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap()
}
fn save() -> SessionRequest<'static> {
    SessionRequest {
        user: "test",
        comment: "simultaneous edits",
        clock: None,
    }
}
fn groups() -> Value {
    serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap()
}
fn apply(tx: &mut Transaction<'_>, doc: Value) {
    let batch = BatchSpec::from_json_str(&doc.to_string()).unwrap();
    apply_batch(tx, &batch.ops).unwrap();
}
fn first_group(tx: &mut Transaction<'_>) -> RefNo {
    tx.find_by_name("/E3DIO-A6-SYS1").unwrap().unwrap()
}

#[test]
fn two_writers_remint_a_group_without_retargeting_the_other_writers_edge() {
    let (_dir, db) = fixture();
    let (mut pa, mut pb) = (templates(), templates());
    let mut a = Transaction::open(&db, &mut pa).unwrap();
    let mut b = Transaction::open(&db, &mut pb).unwrap();
    let mut setup_a = groups();
    setup_a["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"set","refno":"24384/24776","attrs":{"MDSYSF":"/E3DIO-A6-SYS1"}}));
    apply(&mut a, setup_a);
    let taken = first_group(&mut a);
    let mut setup_b: Value =
        serde_json::from_str(&groups().to_string().replace("E3DIO-A6", "E3DIO-B6")).unwrap();
    // Use an existing EQUI other than the first writer's target.
    let mut before = ReadOnlyEngine::open(&db).unwrap();
    let first = RefNo::new(24384, 24776);
    let second = before
        .scan_elements(e3d_io::engine::ScanTier::Header)
        .unwrap()
        .map(Result::unwrap)
        .filter(|v| v.noun_hash == db1_hash("EQUI") && v.refno != first)
        .map(|v| v.refno)
        .next()
        .unwrap();
    setup_b["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"set","refno":second.to_string(),"attrs":{"MDSYSF":"/E3DIO-B6-SYS1"}}));
    apply(&mut b, setup_b);
    assert_eq!(b.find_by_name("/E3DIO-B6-SYS1").unwrap(), Some(taken));
    let previous = a.commit(&save()).unwrap().written.sesno;
    let report = b.commit_reporting(&save()).unwrap();
    let new = report
        .reminted
        .iter()
        .find(|(old, _)| *old == taken)
        .unwrap()
        .1;
    assert_ne!(new, taken);
    assert_eq!(report.merged_onto, Some(previous));
    let mut reader = ReadOnlyEngine::open(&db).unwrap();
    let attr = db1_hash("MDSYSF");
    assert_eq!(reader.find_by_name("/E3DIO-B6-SYS1").unwrap(), Some(new));
    assert_eq!(reader.find_by_name("/E3DIO-A6-SYS1").unwrap(), Some(taken));
    assert_eq!(reader.referrers_of(attr, taken).unwrap(), vec![first]);
    assert_eq!(reader.referrers_of(attr, new).unwrap(), vec![second]);
    let mut old = ReadOnlyEngine::open_at(&db, previous).unwrap();
    assert!(old.referrers_of(attr, new).unwrap().is_empty());
    assert_eq!(old.referrers_of(attr, taken).unwrap(), vec![first]);
}

#[test]
fn concurrent_target_removal_rejects_the_stale_assignment_before_append() {
    let (_dir, db) = fixture();
    let mut t = templates();
    let mut init = Transaction::open(&db, &mut t).unwrap();
    apply(&mut init, groups());
    init.commit(&save()).unwrap();
    let (mut pa, mut pb) = (templates(), templates());
    let mut remove = Transaction::open(&db, &mut pa).unwrap();
    let mut assign = Transaction::open(&db, &mut pb).unwrap();
    apply(
        &mut assign,
        json!({"ops":[{"op":"set","refno":"24384/24776","attrs":{"MDSYSF":"/E3DIO-A6-SYS1"}}]}),
    );
    // Construct the concurrent disappearance through the low-level writer.
    // The managed single-file path must now reject deleting any persisted SYSGRP.
    let id = first_group(&mut remove);
    remove.delete(id).unwrap();
    let session = remove.commit(&save()).unwrap().written.sesno;
    let before = fs::read(&db).unwrap();
    let stop = assign.commit(&save()).unwrap_err();
    assert!(
        matches!(&stop,TransactionError::Integrity{detail} if detail.contains("MDSYSF")),
        "{stop}"
    );
    assert_eq!(ReadOnlyEngine::open(&db).unwrap().session().sesno, session);
    assert!(before == fs::read(db).unwrap());
}
