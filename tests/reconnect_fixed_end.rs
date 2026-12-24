use sha2::{Digest, Sha256};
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

fn write_chain(path: &Path, rows: Vec<Value>) {
    let mut log = Vec::new();
    let mut previous = String::new();
    for mut row in rows {
        row["previous"] = json!(previous);
        previous = format!("{:x}", Sha256::digest(serde_json::to_vec(&row).unwrap()));
        serde_json::to_writer(&mut log, &json!({"digest":previous, "item":row})).unwrap();
        log.push(b'\n');
    }
    fs::write(path, log).unwrap();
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

    let catalogue = db(5053);
    let saved_catalogue = out.path().join("original-catalogue");
    fs::rename(&catalogue, &saved_catalogue).unwrap();
    fs::write(&catalogue, b"not a catalogue").unwrap();
    for (flag, file) in [("--report", &receipt), ("--journal", &journal)] {
        let damaged = verify(root, flag, file, false);
        let checks = &damaged["reconnect_checks"];
        assert_eq!(checks["catalogue"], "unconfirmed", "{damaged}");
        assert_eq!(checks["issues"][0]["check"], "catalogue", "{damaged}");
        assert_eq!(checks["publication"], "matched", "{damaged}");
    }
    fs::remove_file(&catalogue).unwrap();
    fs::rename(&saved_catalogue, &catalogue).unwrap();
    assert_eq!(for_report(), clean);
    assert_eq!(verify(root, "--journal", &journal, true), clean_log);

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
            verify(root, "--journal", &journal, false);
            let mut entries = e3d_io::write::project::read_journal(&journal).unwrap();
            let row = entries[1]["data"]["databases"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|db| db["dbno"] == 7997)
                .unwrap();
            row["expected"]["sha256"] = json!(format!("{:x}", fixture::file_sha256(&peer)));
            let alternate = out.path().join("cref-recomputed.jsonl");
            write_chain(&alternate, entries);
            let logged = verify(root, "--journal", &alternate, false);
            for result in [&damaged, &logged] {
                let checks = &result["reconnect_checks"];
                assert_eq!(checks["catalogue"], "matched", "{checks}");
                assert_eq!(checks["port_geometry"], "unconfirmed", "{checks}");
                assert_eq!(checks["references"], "unconfirmed", "{checks}");
                assert_eq!(checks["ports"]["old"], "matched");
                assert_eq!(checks["ports"]["new"], "matched");
                assert_eq!(checks["ports"]["fixed"], "unconfirmed");
                assert!(
                    checks["issues"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|issue| issue["check"] == "port_geometry"),
                    "{checks}"
                );
            }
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
    verify(root, "--journal", &journal, false);
    overwrite(&main, at, &old_code);
    assert_eq!(for_report(), clean);

    let outside = RefNo::new(24382, 57710);
    let update = outside.to_be_bytes();
    let prior_at = primary_start + i;
    let latest_at = primary_end
        + current[primary_end..]
            .windows(8)
            .position(|w| w == fixed_id)
            .unwrap();
    overwrite(&main, prior_at, &update);
    overwrite(&main, latest_at, &update);
    for n in [session, session + 1] {
        assert_eq!(
            extract(&main, branch, n, "HREF")["value"]["display"],
            outside.to_string()
        );
    }
    let changed = fs::read(&main).unwrap();
    let appended = format!("{:x}", Sha256::digest(&changed[primary_end..end(&main)]));
    let mut altered = report.clone();
    altered["other_end"] = json!(outside.to_string());
    altered["primary_appended_sha256"] = json!(appended);
    let alternate = out.path().join("third-db.json");
    fs::write(&alternate, altered.to_string()).unwrap();
    let mut rows = e3d_io::write::project::read_journal(&journal).unwrap();
    let staged = &mut rows[1]["data"];
    let fixed_link = staged["references"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|link| link["attribute"] == "HREF")
        .unwrap();
    fixed_link["target"] = json!(outside.to_string());
    let design = &mut staged["databases"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|db| db["dbno"] == 8000)
        .unwrap()["expected"];
    design["sha256"] = json!(format!("{:x}", Sha256::digest(&changed)));
    design["appended_sha256"] = json!(appended);
    let third_journal = out.path().join("third-db.jsonl");
    write_chain(&third_journal, rows);
    e3d_io::write::project::read_journal(&third_journal).unwrap();
    for (flag, path) in [("--report", alternate), ("--journal", third_journal)] {
        let unavailable = verify(root, flag, &path, false);
        let check = &unavailable["reconnect_checks"];
        assert_eq!(check["references"], "unconfirmed", "{unavailable}");
        assert_eq!(check["fixed_end"]["target"], outside.to_string());
        assert_eq!(check["fixed_end"]["reverse_reference"], "not_recorded");
        assert_eq!(check["fixed_end"]["branch_attributes"], "unchanged");
    }
    overwrite(&main, prior_at, &fixed_id);
    overwrite(&main, latest_at, &fixed_id);
    assert_eq!(for_report(), clean);
    assert_eq!(verify(root, "--journal", &journal, true), clean_log);

    for result in [clean, clean_log] {
        let evidence = &result["reconnect_checks"]["fixed_end"];
        assert_eq!(evidence["end"], "head");
        assert_eq!(evidence["target"], fixed);
        assert_eq!(evidence["branch_attributes"], "unchanged");
        assert_eq!(evidence["reverse_reference"], "matched");
        assert_eq!(evidence["port_geometry"], "matched");
    }
}

#[test]
fn axial_shift_in_prior_session_cannot_be_certified_by_matching_receipts() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let main = root.join("AvevaMarineSample/ams000/ams8000_0001");
    let span_start = end(&main);
    let create = serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let created = apply(
        root,
        "24384/47",
        create,
        tempfile::tempdir().unwrap().path(),
    );
    let branch = created["branch"].as_str().unwrap();
    let span_end = end(&main);
    let previous = DbView::open(&main).unwrap().session().sesno;
    let dir = tempfile::tempdir().unwrap();
    let mut report = apply(
        root,
        branch,
        json!({"kind":"reconnect_nozzle", "end":"tail",
        "expected_old":"24381/57801", "new":"24381/57803"}),
        dir.path(),
    );
    let source = dir.path().join("report.json");
    let journal = PathBuf::from(report["journal"].as_str().unwrap());
    verify(root, "--report", &source, true);
    verify(root, "--journal", &journal, true);
    let attr = |name| extract(&main, branch, previous, name)["value"].clone();
    let old: [f64; 3] = serde_json::from_value(attr("TPOS")).unwrap();
    let axis: [f64; 3] = serde_json::from_value(attr("TDIR")).unwrap();
    let shifted: [f64; 3] = std::array::from_fn(|i| old[i] + 10. * axis[i]);
    fn words(v: [f64; 3]) -> Vec<u8> {
        v.into_iter()
            .flat_map(|x| x.to_bits().rotate_left(32).to_be_bytes())
            .collect()
    }
    let original = fs::read(&main).unwrap();
    let bytes = words(old);
    let offsets: Vec<_> = original[span_start..span_end]
        .windows(bytes.len())
        .enumerate()
        .filter_map(|(i, row)| (row == bytes).then_some(span_start + i))
        .collect();
    assert_eq!(offsets.len(), 1);
    overwrite(&main, offsets[0], &words(shifted));
    let stored: [f64; 3] = serde_json::from_value(attr("TPOS")).unwrap();
    for i in 0..3 {
        assert!((stored[i] - shifted[i]).abs() < 1e-8);
    }
    report["old_position_mm"] = json!(shifted);
    let changed = dir.path().join("axial.json");
    fs::write(&changed, report.to_string()).unwrap();
    let mut rows = e3d_io::write::project::read_journal(&journal).unwrap();
    let stage = &mut rows[1]["data"];
    let new_pos = json!(shifted.map(|v| v.to_string()));
    stage["reconnect"]["change"]["old_position_mm"] = new_pos.clone();
    stage["reconnect"]["route_before"][0]["TPOS"] = new_pos;
    stage["databases"][0]["expected"]["sha256"] =
        json!(format!("{:x}", fixture::file_sha256(&main)));
    let altered = dir.path().join("axial.jsonl");
    write_chain(&altered, rows);
    e3d_io::write::project::read_journal(&altered).unwrap();
    for (flag, file) in [("--report", changed), ("--journal", altered)] {
        let result = verify(root, flag, &file, false);
        let checks = &result["reconnect_checks"];
        assert_eq!(checks["port_geometry"], "unconfirmed", "{result}");
        assert_eq!(checks["ports"]["old"], "unconfirmed", "{result}");
        assert_eq!(checks["ports"]["new"], "matched");
        assert_eq!(checks["ports"]["fixed"], "matched");
        assert_eq!(checks["fixed_end"]["port_geometry"], "matched");
        assert_eq!(checks["catalogue"], "matched");
        assert_eq!(checks["spatial"], "matched");
        assert_eq!(checks["publication"], "matched");
        assert_eq!(result["replay_allowed"], false);
    }
    overwrite(&main, offsets[0], &bytes);
    assert_eq!(fixture::file_sha256(&main), Sha256::digest(original));
    verify(root, "--report", &source, true);
    verify(root, "--journal", &journal, true);
}
