#[path = "common/project_write_fixture.rs"]
#[allow(dead_code)]
mod fixture;

use e3d_io::session::DbView;
use e3d_io::RefNo;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn apply(root: &Path, target: &str, spec: Value, dir: &Path) -> Value {
    let ops = dir.join("ops.json");
    let report = dir.join("report.json");
    fs::write(&ops, spec.to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["project-apply", "--root"])
        .arg(root)
        .args([
            "--schema",
            "schema/e3d31",
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            target,
            "--ops",
        ])
        .arg(ops)
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&fs::read(report).unwrap()).unwrap()
}

fn verify(root: &Path, mode: &str, path: &Path, ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .args(["--schema", "schema/e3d31", mode])
        .arg(path)
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(if ok { 0 } else { 2 }), "{result}");
    assert_eq!(
        result["status"],
        if ok { "verified" } else { "indeterminate" },
        "{result}"
    );
    assert_eq!(result["replay_allowed"], false);
    result
}

fn extract(path: &Path, id: &str, session: u32, key: &str) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["extract", "--db"])
        .arg(path)
        .args([
            "--schema",
            "schema/e3d31",
            "--refno",
            id,
            "--session",
            &session.to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    result["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == key)
        .unwrap()
        .clone()
}

fn overwrite(file: &Path, offset: usize, bytes: &[u8]) {
    let mut out = OpenOptions::new().write(true).open(file).unwrap();
    out.seek(SeekFrom::Start(offset as u64)).unwrap();
    out.write_all(bytes).unwrap();
    out.sync_all().unwrap();
}

fn end(path: &Path) -> usize {
    (DbView::open(path).unwrap().session().end.page as usize + 1) * 2048
}

#[test]
fn fixed_end_damage_outside_the_reconnect_append_is_not_verified() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let db = |n| root.join(format!("AvevaMarineSample/ams000/ams{n}_0001"));
    let peer = db(7997);
    let main = db(8000);
    let start = end(&peer);
    let primary_start = end(&main);
    let spec = serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let created = apply(root, "24384/47", spec, tempfile::tempdir().unwrap().path());
    let branch = created["branch"].as_str().unwrap();
    let peer_end = end(&peer);
    let primary_end = end(&main);
    let session = DbView::open(&main).unwrap().session().sesno;
    let out = tempfile::tempdir().unwrap();
    let report = apply(
        root,
        branch,
        json!({"kind":"reconnect_nozzle","end":"tail",
        "expected_old":"24381/57801","new":"24381/57803"}),
        out.path(),
    );
    let receipt = out.path().join("report.json");
    let journal = PathBuf::from(report["journal"].as_str().unwrap());
    let fixed = "24381/57710";
    assert_eq!(report["other_end"], fixed);
    let for_report = || verify(root, "--report", &receipt, true);
    let clean = for_report();
    let clean_log = verify(root, "--journal", &journal, true);

    let (_, word) = branch.split_once('/').unwrap();
    let expected = RefNo::new(24384, word.parse().unwrap()).to_be_bytes();
    let original = fs::read(&peer).unwrap();
    let number = DbView::open(&peer).unwrap().session().sesno;
    let cref = || extract(&peer, fixed, number, "CREF")["value"]["display"].clone();
    assert_eq!(cref(), branch);
    let mut corrupted = false;
    for (i, bytes) in original[start..peer_end].windows(8).enumerate() {
        if bytes != expected {
            continue;
        }
        overwrite(&peer, start + i, &[0; 8]);
        corrupted = cref() == "0/0";
        if corrupted {
            let damaged = verify(root, "--report", &receipt, false);
            assert_eq!(
                damaged["reconnect_checks"]["fixed_end"]["reverse_reference"],
                "unconfirmed"
            );
            assert_eq!(damaged["peers"][0]["content_status"], "matched");
            assert_eq!(cref(), "0/0");
        }
        overwrite(&peer, start + i, &expected);
        if corrupted {
            break;
        }
    }
    assert!(corrupted);
    assert_eq!(cref(), branch);

    let reference = extract(&main, branch, session, "HREF");
    let connection = extract(&main, branch, session, "HCON");
    let offset = |v: &Value| v["storage"]["word_offset"].as_u64().unwrap() as usize * 4;
    let old_code = (connection["value"]["raw"].as_u64().unwrap() as u32).to_be_bytes();
    let current = fs::read(&main).unwrap();
    let fixed_id = RefNo::new(24381, 57710).to_be_bytes();
    let i = current[primary_start..primary_end]
        .windows(8)
        .position(|w| w == fixed_id)
        .unwrap();
    let at = primary_start + i + offset(&connection) - offset(&reference);
    assert_eq!(&current[at..at + 4], &old_code);
    overwrite(&main, at, &e3d_attlib::db1_hash("BWD").to_be_bytes());
    assert_ne!(
        extract(&main, branch, session, "HCON")["value"],
        connection["value"]
    );
    let damaged = verify(root, "--report", &receipt, false);
    assert_eq!(damaged["primary"]["content_status"], "matched");
    assert_eq!(
        damaged["reconnect_checks"]["fixed_end"]["branch_attributes"],
        "unconfirmed"
    );
    overwrite(&main, at, &old_code);
    assert_eq!(for_report(), clean);
    for result in [clean, clean_log] {
        let evidence = &result["reconnect_checks"]["fixed_end"];
        assert_eq!(evidence["end"], "head");
        assert_eq!(evidence["target"], fixed);
        assert_eq!(evidence["branch_attributes"], "unchanged");
        assert_eq!(evidence["reverse_reference"], "matched");
        assert_eq!(evidence["port_geometry"], "not_recorded");
    }
}
