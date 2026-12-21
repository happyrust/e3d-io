use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{equipment, PageFile, SessionRequest, Transaction};
use e3d_io::ReadOnlyEngine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn schema() -> &'static Path {
    Path::new("schema/e3d31")
}
fn setup() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("aps0101_0001");
    fs::copy("tests/fixtures/create/aps0101_0001", &db).unwrap();
    let world = ReadOnlyEngine::open(&db)
        .unwrap()
        .world()
        .unwrap()
        .unwrap()
        .refno;
    let mut provider =
        TemplateProvider::open("schema/e3d31/binaries/desvir.dat", Some(db1_hash("DESI"))).unwrap();
    let mut tx = Transaction::open(&db, &mut provider).unwrap();
    let site = tx
        .insert(world, db1_hash("SITE"), Some("/S"), |_, _| Ok(()))
        .unwrap();
    tx.insert(site, db1_hash("ZONE"), Some("/Z"), |_, _| Ok(()))
        .unwrap();
    tx.commit(&SessionRequest {
        user: "e3dio",
        comment: "base",
        clock: None,
    })
    .unwrap();
    (dir, db)
}
fn plan(db: &Path, ops: Value) -> Result<PathBuf, equipment::Error> {
    let root = db.parent().unwrap();
    let file = root.join("ops.json");
    fs::write(&file, serde_json::to_vec(&ops).unwrap()).unwrap();
    let v = equipment::preview(db, &file, schema(), &root.join("state"))?;
    Ok(PathBuf::from(v["plan"].as_str().unwrap()))
}
fn sample() -> Value {
    json!({"ops":[{"op":"insert","owner":"/Z","noun":"EQUI","id":"e","name":"/V-1"},
 {"op":"insert","owner":"@e","noun":"BOX","id":"b","name":"/V-BOX","attrs":{"XLEN":"30","YLEN":"40","ZLEN":"50","POS":"100 200 300"}}]})
}
fn ses(db: &Path) -> u32 {
    ReadOnlyEngine::open(db).unwrap().session().sesno
}
#[test]
fn guarded_edit_snapshot_recovery_and_restore() {
    let (dir, db) = setup();
    let bytes = fs::read(&db).unwrap();
    let n = ses(&db);
    let file = plan(&db, sample()).unwrap();
    assert_eq!(bytes, fs::read(&db).unwrap());
    let snapshot = dir.path().join("snapshot.db");
    equipment::open_snapshot(&db, &snapshot).unwrap();
    let old = ReadOnlyEngine::open(&snapshot).unwrap();
    let r = equipment::commit(&db, &file).unwrap();
    assert_eq!(r["status"], "verified");
    assert_eq!(ses(&db), n + 1);
    assert_eq!(old.session().sesno, n);
    assert_eq!(fs::read(&snapshot).unwrap(), bytes);
    assert!(equipment::commit(&db, &file).is_err());
    let j = Path::new(r["journal"].as_str().unwrap());
    assert_eq!(equipment::verify(&db, j).unwrap()["status"], "verified");
    let restored = dir.path().join("restored.db");
    equipment::restore_copy(j, &restored).unwrap();
    assert_eq!(fs::read(&restored).unwrap(), bytes);
    assert!(equipment::restore_copy(j, &db).is_err());
    assert!(equipment::open_snapshot(&db, &snapshot).is_err());
    let v = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--db"])
        .arg(&db)
        .arg("--journal")
        .arg(j)
        .output()
        .unwrap();
    assert!(
        v.status.success(),
        "{} {}",
        String::from_utf8_lossy(&v.stderr),
        String::from_utf8_lossy(&v.stdout)
    );
}
#[test]
fn recovery_checks_pending_ownership_and_never_removes_the_marker() {
    let (dir, db) = setup();
    let receipt = equipment::commit(&db, &plan(&db, sample()).unwrap()).unwrap();
    let journal = Path::new(receipt["journal"].as_str().unwrap());
    let before = fs::read(&db).unwrap();
    let log = fs::read(journal).unwrap();
    let marker = dir.path().join(".aps0101_0001.e3dio-pending");
    for (op, path) in [
        (json!("unrelated"), json!(journal)),
        (receipt["operation_id"].clone(), json!(dir.path().join("foreign.jsonl"))),
    ] {
        let body = serde_json::to_vec(&json!({"operation_id":op, "journal":path})).unwrap();
        fs::write(&marker, &body).unwrap();
        assert!(equipment::verify(&db, journal).is_err(), "foreign marker accepted");
        let result = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .args(["verify-recovery", "--db"]).arg(&db)
            .arg("--journal").arg(journal).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["status"], "indeterminate");
        assert_eq!(report["replay_allowed"], false);
        assert_eq!(fs::read(&marker).unwrap(), body);
    }
    let own = serde_json::to_vec(&json!({
        "operation_id":receipt["operation_id"], "journal":journal
    })).unwrap();
    fs::write(&marker, &own).unwrap();
    let verified = equipment::verify(&db, journal).unwrap();
    assert_eq!(verified["status"], "verified");
    assert_eq!(verified["pending"], true);
    assert_eq!(verified["replay_allowed"], false);
    assert_eq!(fs::read(&db).unwrap(), before);
    assert_eq!(fs::read(journal).unwrap(), log);
    assert_eq!(fs::read(&marker).unwrap(), own);
    assert!(equipment::open_snapshot(&db, &dir.path().join("blocked.db")).is_err());
}

#[test]
fn metrics_count_full_database_passes_and_do_not_change_the_plan() {
    let (dir, db) = setup();
    let ops = dir.path().join("ops.json");
    fs::write(&ops, sample().to_string()).unwrap();
    let bytes = fs::metadata(&db).unwrap().len();
    let invoke = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
            .env("E3DIO_WRITE_METRICS", "1")
            .args(args)
            .output().unwrap();
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(out.status.success(), "{result}");
        result
    };
    let db = db.to_str().unwrap();
    let pv = invoke(&["equipment-preview", "--db", db, "--ops", ops.to_str().unwrap(),
        "--schema", schema().to_str().unwrap(), "--state-dir", dir.path().to_str().unwrap()]);
    assert_eq!(pv["metrics"]["full_scan_bytes"], 3 * bytes);
    let plan = pv["plan"].as_str().unwrap();
    let record: Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
    assert!(record.get("metrics").is_none());
    let result = invoke(&["equipment-commit", "--db", db, "--plan", plan]);
    assert_eq!(result["metrics"]["full_scan_bytes"], 4 * bytes + 2 * fs::metadata(db).unwrap().len());
    assert!(result["metrics"]["phase_ms"]["locked"].is_number());
    assert_eq!(result["changes"], pv["changes"]);
}

#[test]
fn stale_source_cannot_publish_a_backup_or_create_an_intent() {
    let (_dir, db) = setup();
    let preview = plan(&db, sample()).unwrap();
    let root = preview.parent().unwrap();
    let mut bytes = fs::read(&db).unwrap();
    bytes.extend([0x4d; 19]);
    fs::write(&db, &bytes).unwrap();
    assert!(equipment::commit(&db, &preview).is_err());
    assert_eq!(fs::read(&db).unwrap(), bytes);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    assert!(!root.join("journal.jsonl").exists());
    assert!(!root.join("backup.db").exists());
}

#[test]
fn stale_plan_other_file_writer_collision_and_tamper_refused() {
    let (dir, db) = setup();
    let before = fs::read(&db).unwrap();
    let a = plan(&db, sample()).unwrap();
    let b = plan(&db, sample()).unwrap();
    let other = dir.path().join("other");
    fs::copy(&db, &other).unwrap();
    assert!(equipment::commit(&other, &a).is_err());
    let mut writer = PageFile::open(&db).unwrap();
    writer.lock_for_write().unwrap();
    assert!(equipment::commit(&db, &a).is_err());
    drop(writer);
    let mut bytes = fs::read(&a).unwrap();
    bytes.push(b' ');
    fs::write(&a, bytes).unwrap();
    assert!(equipment::commit(&db, &a).is_err());
    assert_eq!(before, fs::read(&db).unwrap());
    let c = plan(&db, sample()).unwrap();
    equipment::commit(&db, &c).unwrap();
    let committed = fs::read(&db).unwrap();
    assert!(equipment::commit(&db, &b).is_err());
    assert_eq!(committed, fs::read(&db).unwrap());
}
#[test]
fn refuses_non_equipment_and_invalid_geometry_before_writes() {
    let (_dir, db) = setup();
    let before = fs::read(&db).unwrap();
    for ops in [
        json!({"ops":[]}),
        json!({"ops":[{"op":"delete","refno":"/Z"}]}),
        json!({"ops":[{"op":"insert","noun":"NOZZ","owner":"/Z"}]}),
        json!({"ops":[{"op":"insert","noun":"EQUI","owner":"/Z","attrs":{"CACHID":"9"}}]}),
        json!({"ops":[{"op":"insert","noun":"BOX","owner":"/Z"}]}),
    ] {
        assert!(plan(&db, ops).is_err());
    }
    let mut bad = sample();
    bad["ops"][1]["attrs"]["XLEN"] = json!("-1");
    assert!(plan(&db, bad).is_err());
    assert_eq!(fs::read(&db).unwrap(), before);
}

fn apply(db: &Path, ops: Value) -> Value {
    let file = plan(db, ops).unwrap();
    equipment::commit(db, &file).unwrap()
}

#[test]
fn eight_primitives_move_rotate_rename_reorder_delete() {
    let (_dir, db) = setup();
    let n = ses(&db);
    let mut ops = vec![
        json!({"op":"insert","owner":"/Z","noun":"EQUI","name":"/E1","id":"eq"}),
        json!({"op":"insert","owner":"@eq","noun":"SUBE","name":"/S1","id":"a"}),
        json!({"op":"insert","owner":"@eq","noun":"SUBE","name":"/S2","id":"b"}),
    ];
    let shapes = [
        ("BOX", json!({"XLEN":"40","YLEN":"30","ZLEN":"50"})),
        ("CYLI", json!({"DIAM":"40","HEIG":"60"})),
        ("CONE", json!({"DBOT":"60","DTOP":"40","HEIG":"80"})),
        ("DISH", json!({"DIAM":"80","HEIG":"40","RADI":"10"})),
        (
            "SNOU",
            json!({"DBOT":"60","DTOP":"40","HEIG":"80","XOFF":"5","YOFF":"10"}),
        ),
        (
            "PYRA",
            json!({"XBOT":"80","YBOT":"60","XTOP":"20","YTOP":"10","HEIG":"90","XOFF":"5","YOFF":"3"}),
        ),
        ("CTOR", json!({"RINS":"50","ROUT":"100","ANGL":"90"})),
        (
            "RTOR",
            json!({"RINS":"50","ROUT":"100","ANGL":"90","HEIG":"30"}),
        ),
    ];
    for (noun, attrs) in shapes {
        ops.push(json!({"op":"insert","owner":"@a","noun":noun,"name":format!("/QT-{noun}"),"attrs":attrs}));
    }
    let receipt = apply(&db, json!({"ops":ops}));
    assert_eq!(receipt["changes"]["inserted"].as_array().unwrap().len(), 11);
    let mut edits = vec![
        json!({"op":"set","refno":"/E1","attrs":{"POS":"120 50 80","ORI":"0 0 90","DESC":"Moved"}}),
    ];
    for (i, noun) in [
        "BOX", "CYLI", "CONE", "DISH", "SNOU", "PYRA", "CTOR", "RTOR",
    ]
    .iter()
    .enumerate()
    {
        let label = format!("/QT-{noun}");
        edits.push(json!({"op":"set","refno":label,"attrs":{"POS":format!("{} 0 0",200*i)}}));
        edits.push(json!({"op":"move","refno":label,"owner":"/S2","at":"first"}));
    }
    apply(&db, json!({"ops":edits}));
    apply(
        &db,
        json!({"ops":[{"op":"reorder","refno":"/QT-BOX","at":"first"},{"op":"rename","refno":"/E1","name":"/E2"}]}),
    );
    apply(&db, json!({"ops":[{"op":"delete","refno":"/E2"}]}));
    assert_eq!(ses(&db), n + 4);
    let mut provider = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut tx = Transaction::open(&db, &mut provider).unwrap();
    for name in [
        "/E1", "/E2", "/S1", "/S2", "/QT-BOX", "/QT-CYLI", "/QT-RTOR",
    ] {
        assert!(tx.find_by_name(name).unwrap().is_none(), "{name}");
    }
}

#[test]
fn cli_writer_race_and_read_only_recovery() {
    let (dir, db) = setup();
    let exe = env!("CARGO_BIN_EXE_e3d-write");
    let n = ses(&db);
    let launch = |p: &Path| {
        Command::new(exe)
            .arg("equipment-commit")
            .arg("--db")
            .arg(&db)
            .arg("--plan")
            .arg(p)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let ops = dir.path().join("ops.json");
    fs::write(&ops, sample().to_string()).unwrap();
    let p = Command::new(exe)
        .args(["equipment-preview", "--db"])
        .arg(&db)
        .arg("--ops")
        .arg(&ops)
        .arg("--schema")
        .arg(schema())
        .arg("--state-dir")
        .arg(dir.path().join("state"))
        .output()
        .unwrap();
    assert!(p.status.success(), "{}", String::from_utf8_lossy(&p.stdout));
    let first: Value = serde_json::from_slice(&p.stdout).unwrap();
    let second = plan(&db, sample()).unwrap();
    let a = launch(Path::new(first["plan"].as_str().unwrap()));
    let b = launch(&second);
    let outcomes = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
    assert_eq!(outcomes.iter().filter(|v| v.status.success()).count(), 1);
    assert_eq!(ses(&db), n + 1);
    let win = outcomes.iter().find(|v| v.status.success()).unwrap();
    let info: Value = serde_json::from_slice(&win.stdout).unwrap();
    let j = Path::new(info["journal"].as_str().unwrap());
    let dbbytes = fs::read(&db).unwrap();
    let raw = fs::read_to_string(j).unwrap();
    let lines = raw.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 6);
    for count in 1..=6 {
        fs::write(j, format!("{}\n", lines[..count].join("\n"))).unwrap();
        let result = equipment::verify(&db, j).unwrap();
        assert_eq!(
            result["status"],
            if count >= 4 {
                "verified"
            } else {
                "indeterminate"
            }
        );
    }
    fs::write(j, raw.replace("publishing", "xx")).unwrap();
    assert!(equipment::verify(&db, j).is_err());
    assert_eq!(dbbytes, fs::read(&db).unwrap());
}

#[test]
fn refuses_second_extent_links_and_pending_operations() {
    let (dir, db) = setup();
    let other = dir.path().join("aps0101_0002");
    fs::write(&other, b"another extent").unwrap();
    assert!(plan(&db, sample()).is_err());
    fs::remove_file(other).unwrap();
    let alias = dir.path().join("hardlink.db");
    fs::hard_link(&db, &alias).unwrap();
    assert!(plan(&db, sample()).is_err());
    fs::remove_file(alias).unwrap();
    let op = plan(&db, sample()).unwrap();
    let marker = dir.path().join(".aps0101_0001.e3dio-pending");
    fs::write(&marker, b"unknown").unwrap();
    let before = fs::read(&db).unwrap();
    assert!(equipment::commit(&db, &op).is_err());
    assert!(plan(&db, sample()).is_err());
    assert!(equipment::open_snapshot(&db, &dir.path().join("read")).is_err());
    assert_eq!(before, fs::read(db).unwrap());
}
#[test]
fn short_log_wrong_backup_and_existing_destination_are_not_success() {
    let (dir, db) = setup();
    let op = plan(&db, sample()).unwrap();
    let receipt = equipment::commit(&db, &op).unwrap();
    let log = Path::new(receipt["journal"].as_str().unwrap());
    let mut bytes = fs::read(log).unwrap();
    let all = bytes.clone();
    bytes.pop();
    fs::write(log, bytes).unwrap();
    assert!(equipment::verify(&db, log).is_err());
    fs::write(log, all).unwrap();
    let backup = Path::new(receipt["backup"].as_str().unwrap());
    fs::write(backup, b"damaged").unwrap();
    assert_eq!(
        equipment::verify(&db, log).unwrap()["status"],
        "indeterminate"
    );
    let missing = dir.path().join("must-not-appear.db");
    assert!(equipment::restore_copy(log, &missing).is_err());
    assert!(
        !missing.exists(),
        "a rejected backup must not occupy its destination"
    );

    let out = dir.path().join("restored");
    fs::write(&out, b"mine").unwrap();
    assert!(equipment::restore_copy(log, &out).is_err());
    assert_eq!(fs::read(out).unwrap(), b"mine");
}
#[test]
fn snapshot_and_cli_are_bound_to_one_version() {
    let (dir, db) = setup();
    let n = ses(&db);
    let file = plan(&db, sample()).unwrap();
    let snap = dir.path().join("read-only.db");
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .arg("equipment-snapshot")
        .arg("--db")
        .arg(&db)
        .arg("--output")
        .arg(&snap)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let mut old = ReadOnlyEngine::open(&snap).unwrap();
    let committed = equipment::commit(&db, &file).unwrap();
    assert!(old.find_by_name("/V-1").unwrap().is_none());
    let second = dir.path().join("new.db");
    equipment::open_snapshot(&db, &second).unwrap();
    let mut current = ReadOnlyEngine::open(&second).unwrap();
    assert!(current.find_by_name("/V-1").unwrap().is_some());
    assert_eq!(old.session().sesno, n);
    assert_eq!(current.session().sesno, n + 1);
    let receipt = Path::new(committed["journal"].as_str().unwrap());
    let restored = dir.path().join("drill.db");
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .arg("equipment-restore-copy")
        .arg("--journal")
        .arg(receipt)
        .arg("--output")
        .arg(&restored)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(fs::read(snap).unwrap(), fs::read(restored).unwrap());
}

#[test]
fn restore_refuses_contradictory_stages_before_creating_a_file() {
    let (dir, db) = setup();
    let saved = apply(&db, sample());
    let log = Path::new(saved["journal"].as_str().unwrap());
    let raw = fs::read_to_string(log).unwrap();
    let lines = raw.lines().collect::<Vec<_>>();
    let extra = dir.path().join("invalid.db");
    let mut entries = lines
        .iter()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    entries[2]["item"]["phase"] = json!("verified");
    use sha2::{Digest, Sha256};
    let mut previous = String::new();
    let mut output = String::new();
    for row in &mut entries {
        row["item"]["previous"] = json!(previous);
        previous = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&row["item"]).unwrap())
        );
        row["digest"] = json!(previous);
        output.push_str(&row.to_string());
        output.push('\n');
    }
    fs::write(log, output).unwrap();
    assert!(equipment::verify(&db, log).is_err());
    assert!(equipment::restore_copy(log, &extra).is_err());
    assert!(!extra.exists());
}

#[test]
fn missing_backup_and_wrong_database_cannot_be_verified_as_complete() {
    let (dir, db) = setup();
    let saved = apply(&db, sample());
    let log = Path::new(saved["journal"].as_str().unwrap());
    let other = dir.path().join("other-file");
    fs::copy(&db, &other).unwrap();
    let prior = fs::read(&other).unwrap();
    assert_eq!(
        equipment::verify(&other, log).unwrap()["status"],
        "indeterminate"
    );
    assert_eq!(prior, fs::read(&other).unwrap());
    fs::rename(
        saved["backup"].as_str().unwrap(),
        dir.path().join("stored.db"),
    )
    .unwrap();
    assert_eq!(
        equipment::verify(&db, log).unwrap()["status"],
        "indeterminate"
    );
    assert!(equipment::restore_copy(log, &dir.path().join("empty.db")).is_err());
    assert!(!dir.path().join("empty.db").exists());
}
