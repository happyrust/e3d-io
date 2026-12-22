//! Rejected instructions may not leak through a later successful save.
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{apply_batch_into, AppliedBatch, BatchSpec, SessionRequest, Transaction};
use e3d_io::ReadOnlyEngine;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn setup() -> (tempfile::TempDir, std::path::PathBuf, TemplateProvider) {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("ams8000_0001");
    let source = std::env::var_os("E3DIO_SAMPLES_AMS000")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(r"D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000")
        });
    fs::copy(source.join("ams8000_0001"), &target).unwrap();
    let t = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    (root, target, t)
}

fn desc(path: &Path, id: &str) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["extract", "--db"])
        .arg(path)
        .args(["--refno", id, "--schema", "schema/e3d31"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "DESC")
        .unwrap()["value"]
        .clone()
}
fn req() -> SessionRequest<'static> {
    SessionRequest {
        user: "test",
        comment: "rollback",
        clock: None,
    }
}
fn batch(doc: Value) -> BatchSpec {
    BatchSpec::from_json_str(&doc.to_string()).unwrap()
}

#[test]
fn preserve_only_accepted_instructions_on_reuse() {
    let (_dir, db, mut t) = setup();
    let original = desc(&db, "24384/24776");
    let mut tx = Transaction::open(&db, &mut t).unwrap();
    let mut result = AppliedBatch::default();
    let bad = batch(json!({"ops":[
        {"op":"set","refno":"24384/47","attrs":{"DESC":"keep"}},
        {"op":"set","refno":"24384/24776","attrs":{"DESC":"rejected","MDSYSF":"=2147483649/57"}}
    ]}));
    let error = apply_batch_into(&mut tx, &bad.ops, &mut result).unwrap_err();
    assert_eq!(error.op, 1);
    assert!(error.reason.contains("MDSYSF"));
    assert_eq!(result.ops.len(), 1);
    tx.commit(&req()).unwrap();
    assert_eq!(desc(&db, "24384/47"), "keep");
    assert_eq!(desc(&db, "24384/24776"), original);
}

#[test]
fn failure_restores_previous_draft_and_name_index() {
    let (_dir, db, mut t) = setup();
    let mut tx = Transaction::open(&db, &mut t).unwrap();
    let mut out = AppliedBatch::default();
    let add = batch(
        json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","name":"/KEPT-EQUIPMENT","attrs":{"DESC":"previous"}}]}),
    );
    apply_batch_into(&mut tx, &add.ops, &mut out).unwrap();
    let r = out.inserts[0].1;
    let bad=BatchSpec::from_json_str(r#"{"ops":[{"op":"set","refno":"/KEPT-EQUIPMENT","attrs":{"NAME":"/DISCARDED-NAME","DESC":"lost","MDSYSF":"=2147483649/57"}}]}"#).unwrap();
    let err = apply_batch_into(&mut tx, &bad.ops, &mut out).unwrap_err();
    assert!(err.reason.contains("MDSYSF"), "{err}");
    assert_eq!(out.ops.len(), 1);
    assert_eq!(tx.find_by_name("/KEPT-EQUIPMENT").unwrap(), Some(r));
    assert_eq!(tx.find_by_name("/DISCARDED-NAME").unwrap(), None);
    tx.commit(&req()).unwrap();
    assert_eq!(desc(&db, &r.to_string()), "previous");
    let mut reader = ReadOnlyEngine::open(&db).unwrap();
    assert_eq!(reader.find_by_name("/KEPT-EQUIPMENT").unwrap(), Some(r));
    assert_eq!(reader.find_by_name("/DISCARDED-NAME").unwrap(), None);
}

#[test]
fn failed_insert_spends_no_number_and_leaves_no_owner_or_name_edit() {
    let (_dir, db, mut t) = setup();
    let (_other, control, mut other) = setup();
    let mut tx = Transaction::open(&db, &mut t).unwrap();
    let mut reference = Transaction::open(&control, &mut other).unwrap();
    let mut applied = AppliedBatch::default();
    let mut good = AppliedBatch::default();
    for failure in [
        json!({"op":"insert","owner":"24384/47","noun":"EQUI","name":"/REJECTED-A","attrs":{"MDSYSF":"=2147483649/57"}}),
        json!({"op":"insert","owner":"24384/47","noun":"EQUI","name":"/REJECTED-B","at":{"after":"24384/99999999"}}),
    ] {
        let op = batch(json!({"ops":[failure]}));
        assert!(apply_batch_into(&mut tx, &op.ops, &mut applied).is_err());
        assert!(applied.ops.is_empty() && applied.inserts.is_empty());
        assert_eq!(tx.allocation_basis(), reference.allocation_basis());
    }
    let op =
        batch(json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","name":"/KEPT-C"}]}));
    apply_batch_into(&mut tx, &op.ops, &mut applied).unwrap();
    apply_batch_into(&mut reference, &op.ops, &mut good).unwrap();
    assert_eq!(applied.inserts, good.inserts);
    let request = SessionRequest {
        clock: Some(e3d_io::write::SessionClock::now(0)),
        ..req()
    };
    tx.commit(&request).unwrap();
    reference.commit(&request).unwrap();
    for name in ["/REJECTED-A", "/REJECTED-B"] {
        assert_eq!(
            ReadOnlyEngine::open(&db)
                .unwrap()
                .find_by_name(name)
                .unwrap(),
            None
        );
    }
    assert!(fs::read(db).unwrap() == fs::read(control).unwrap());
}

#[test]
fn rejected_move_restores_membership_and_earlier_spatial_edit() {
    use e3d_io::write::BatchOp;
    let (_home, db, mut templates) = setup();
    let (_second, other, mut refs) = setup();
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    let mut control = Transaction::open(&other, &mut refs).unwrap();
    let prefix = batch(json!({"ops":[
        {"op":"insert","id":"one","owner":"24384/47","noun":"EQUI","name":"/LEFT-BOXES"},
        {"op":"insert","id":"two","owner":"24384/47","noun":"EQUI","name":"/RIGHT-BOXES"},
        {"op":"insert","id":"box","owner":"@one","noun":"BOX","name":"/TEST-BOX",
         "attrs":{"XLEN":"8","YLEN":"10","ZLEN":"12"},"aabb":[0,0,0,8,10,12]}
    ]}));
    let mut a = AppliedBatch::default();
    let mut b = AppliedBatch::default();
    apply_batch_into(&mut tx, &prefix.ops, &mut a).unwrap();
    apply_batch_into(&mut control, &prefix.ops, &mut b).unwrap();
    let mut bad = batch(json!({"ops":[
        {"op":"move","refno":"/TEST-BOX","owner":"/RIGHT-BOXES","at":"last"}
    ]}));
    // Typed callers can supply an invalid bound after the move was queued.
    let BatchOp::Move { aabb, .. } = &mut bad.ops[0] else {
        unreachable!()
    };
    *aabb = Some([f64::NAN, 0., 0., 8., 10., 12.]);
    let err = apply_batch_into(&mut tx, &bad.ops, &mut a).unwrap_err();
    assert!(err.reason.to_ascii_lowercase().contains("aabb"), "{err}");
    assert_eq!(a.ops.len(), 3);
    let next = batch(json!({"ops":[
        {"op":"set","refno":"/LEFT-BOXES","attrs":{"DESC":"after rollback"}}
    ]}));
    apply_batch_into(&mut tx, &next.ops, &mut a).unwrap();
    apply_batch_into(&mut control, &next.ops, &mut b).unwrap();
    let request = SessionRequest {
        clock: Some(e3d_io::write::SessionClock::now(0)),
        ..req()
    };
    tx.commit(&request).unwrap();
    control.commit(&request).unwrap();
    assert!(fs::read(db).unwrap() == fs::read(other).unwrap());
}
