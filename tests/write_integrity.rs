//! Regression cases from the write review. Only mutate private, independent files.
#[allow(dead_code)]
#[path = "common/project_write_fixture.rs"]
mod fixture;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const EQUI: &str = "24384/24776";
const NOZZ: &str = "24381/57710";
const PIPE: &str = "24383/66458";
const AMS: &str = "AvevaMarineSample/ams000";
fn write(root: &Path, entry: &str, target: &str, ops: Value) -> Output {
    let path = root.join("instructions.json");
    fs::write(&path, serde_json::to_vec(&ops).unwrap()).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
    c.arg(entry)
        .arg("--schema")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31"))
        .arg("--ops")
        .arg(path);
    if entry == "project-apply" {
        c.arg("--root")
            .arg(root)
            .args(["--project", "AMS", "--mdb", "/ALL", "--target", target]);
    } else {
        c.arg("--db")
            .arg(root.join(AMS).join(if target.starts_with("24383/") {
                "ams7999_0001"
            } else {
                "ams8000_0001"
            }));
        if entry == "equipment-preview" {
            c.arg("--state-dir").arg(root.join("state"));
        }
    }
    c.output().unwrap()
}
fn setup() -> tempfile::TempDir {
    fixture::phase3_sandbox(&[
        "ams8000_0001",
        "amssys",
        "amscom",
        "ams7999_0001",
        "ams7997_0001",
        "ams5052_0001",
        "ams5053_0001",
    ])
    .0
}
fn expect_safe(root: &Path, entry: &str, target: &str, ops: Value, expected: &str) {
    let snapshot = || {
        ["ams7999_0001", "ams7997_0001", "ams8000_0001"]
            .map(|name| fixture::file_sha256(&root.join(AMS).join(name)))
    };
    let before = snapshot();
    let output = write(root, entry, target, ops);
    let diagnostic = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "{entry} accepted unsafe edit or failed unexpectedly: {diagnostic}"
    );
    assert!(
        diagnostic.to_ascii_lowercase().contains(expected),
        "{entry} wrong refusal: {diagnostic}"
    );
    assert_eq!(snapshot(), before, "{entry} changed a database on refusal");
}
fn connected(root: &Path) -> String {
    let creation = json!({"kind":"create_branch","name":"/CLI-PEER-LOCK-TEST",
        "head":{"mode":"connect_to","target":NOZZ,"ppoint":1,"write_peer_cref":true},
        "tail":{"mode":"explicit","pos":[12000.0,9341.29,-4004.8],"dir":[-1.0,0.0,0.0],"bore":65.0,"con":"FBD"}});
    let path = root.join("create.json");
    fs::write(&path, creation.to_string()).unwrap();
    let report = root.join("created.json");
    let o = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["project-apply", "--root"])
        .arg(root)
        .args([
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            PIPE,
            "--schema",
            "schema/e3d31",
            "--ops",
        ])
        .arg(path)
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(r["peer_commits"].as_array().unwrap().len(), 1);
    r["branch"].as_str().unwrap().to_owned()
}
#[test]
fn ordinary_batches_cannot_detach_a_live_branch() {
    let dir = setup();
    let root = dir.path();
    let branch = connected(root);
    for entry in ["project-apply", "apply"] {
        for op in [
            json!({"op":"set","refno":branch,"attrs":{"HREF":"UNSET"}}),
            json!({"op":"delete","refno":branch}),
            json!({"op":"delete","refno":PIPE}),
        ] {
            expect_safe(root, entry, &branch, json!({"ops":[op]}), "connected");
        }
    }
    let ok = write(
        root,
        "project-apply",
        &branch,
        json!({"ops":[{"op":"set","refno":branch,"attrs":{"DESC":"ordinary change"}}]}),
    );
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
}
#[test]
fn mdsysf_rejects_wrong_or_unavailable_references() {
    let dir = setup();
    for entry in ["apply", "project-apply"] {
        for value in [
            "=24384/47",
            "/1RX03-MSUP",
            "=24384/99999999",
            "=2013287590/9",
        ] {
            expect_safe(
                dir.path(),
                entry,
                EQUI,
                json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"MDSYSF":value}}]}),
                "mdsysf",
            );
        }
    }
    let initial: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let ok = write(dir.path(), "apply", EQUI, initial);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let ok = write(
        dir.path(),
        "apply",
        EQUI,
        json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"MDSYSF":"/E3DIO-A6-SYS1 /E3DIO-A6-SYS2"}}]}),
    );
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
}
#[test]
fn invalid_reference_words_are_not_null() {
    let dir = setup();
    let root = dir.path();
    let branch = "24384/2500";
    for entry in ["apply", "project-apply"] {
        for invalid in ["=0/57", "=24381/2147483648"] {
            expect_safe(
                root,
                entry,
                branch,
                json!({"ops":[{"op":"set","refno":branch,"attrs":{"HREF":invalid}}]}),
                "connected",
            );
        }
        expect_safe(
            root,
            entry,
            EQUI,
            json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"MDSYSF":"NULREF =2147483649/57"}}]}),
            "mdsysf",
        );
    }
    let result = write(
        root,
        "apply",
        EQUI,
        json!({"ops":[
            {"op":"set","refno":branch,"attrs":{"HREF":"NULREF","TREF":"=0/0"}},
            {"op":"set","refno":EQUI,"attrs":{"MDSYSF":"NULREF"}}
        ]}),
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn pending_operation_blocks_all_ordinary_entries() {
    let dir = setup();
    let root = dir.path();
    let marker = root.join(AMS).join(".ams8000_0001.e3dio-pending");
    fs::write(&marker, b"unrecognized interrupted operation").unwrap();
    for entry in ["equipment-preview", "apply", "project-apply"] {
        expect_safe(
            root,
            entry,
            EQUI,
            json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"DESC":"pending test"}}]}),
            "unresolved",
        );
        assert_eq!(
            fs::read(&marker).unwrap(),
            b"unrecognized interrupted operation"
        );
    }
}

#[test]
fn a_reference_cannot_be_left_pointing_to_a_deleted_group() {
    let dir = setup();
    let root = dir.path();
    let mut v: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let commands = v["ops"].as_array_mut().unwrap();
    commands.push(json!({"op":"set","refno":EQUI,"attrs":{"MDSYSF":"/E3DIO-A6-SYS1"}}));
    commands.push(json!({"op":"delete","refno":"@s1"}));
    expect_safe(root, "apply", EQUI, v, "mdsysf");
}

#[test]
fn explicit_one_way_policy_does_not_bypass_recovery() {
    let dir = setup();
    let root = dir.path();
    let marker = root.join(AMS).join(".ams7997_0001.e3dio-pending");
    fs::write(&marker, b"incomplete").unwrap();
    let ops = root.join("oneway.json");
    let primary = root.join(AMS).join("ams7999_0001");
    let peer = root.join(AMS).join("ams7997_0001");
    let before = [fixture::file_sha256(&primary), fixture::file_sha256(&peer)];
    fs::write(&ops,json!({"kind":"create_branch","name":"/PENDING-PEER-TEST",
        "head":{"mode":"connect_to","target":NOZZ,"ppoint":1,"write_peer_cref":true},
        "tail":{"mode":"explicit","pos":[12000.0,9341.29,-4004.8],"dir":[-1.0,0.0,0.0],"bore":65.0,"con":"FBD"}}).to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["project-apply", "--root"])
        .arg(root)
        .args([
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            PIPE,
            "--schema",
            "schema/e3d31",
            "--peer-policy",
            "allow-one-way",
            "--ops",
        ])
        .arg(ops)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(err.contains("unresolved"), "{err}");
    assert_eq!(
        [fixture::file_sha256(&primary), fixture::file_sha256(&peer)],
        before
    );
    assert_eq!(fs::read(&marker).unwrap(), b"incomplete");
}

#[test]
fn stale_ordinary_batch_cannot_erase_a_new_connection() {
    let dir = setup();
    let root = dir.path();
    let branch = connected(root);
    let primary = root.join(AMS).join("ams7999_0001");
    let peer = root.join(AMS).join("ams7997_0001");
    let pins = [fixture::file_sha256(&primary), fixture::file_sha256(&peer)];
    let path = root.join("historical.json");
    fs::write(
        &path,
        json!({"ops":[{"op":"delete","refno":PIPE}]}).to_string(),
    )
    .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["apply", "--db"])
        .arg(&primary)
        .args([
            "--base",
            "242",
            "--on-clash",
            "writer-wins",
            "--schema",
            "schema/e3d31",
            "--ops",
        ])
        .arg(path)
        .output()
        .unwrap();
    let msg = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "erased {branch}: {msg}");
    assert!(
        msg.contains("connected") || msg.contains("conflict"),
        "{msg}"
    );
    assert_eq!(
        [fixture::file_sha256(&primary), fixture::file_sha256(&peer)],
        pins
    );
}

#[test]
fn reference_insert_and_renamed_group_use_the_pending_tree() {
    let dir = setup();
    let root = dir.path();
    let mut v: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let fields = v["ops"].as_array_mut().unwrap();
    fields.push(json!({"op":"rename","refno":"@s1","name":"/RENAMED-SYSTEM"}));
    fields.push(json!({"op":"set","refno":EQUI,"attrs":{"MDSYSF":"/RENAMED-SYSTEM"}}));
    let ok = write(root, "apply", EQUI, v);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let op = json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","attrs":{"MDSYSF":"=24384/47"}}]});
    expect_safe(root, "apply", EQUI, op, "mdsysf");
    let invalid =
        json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"MDSYSF":"/RENAMED-SYSTEM =24384/47"}}]});
    expect_safe(root, "apply", EQUI, invalid, "mdsysf");
}

#[test]
fn ordinary_batch_cannot_create_a_one_way_endpoint_or_ignore_marker_directory() {
    let dir = setup();
    let bad = json!({"ops":[{"op":"set","refno":"24384/2500","attrs":{"HREF":"=24381/57710"}}]});
    expect_safe(dir.path(), "apply", EQUI, bad, "connected");
    let dir2 = dir.path().join(AMS);
    let p = dir2.join(".ams8000_0001.e3dio-pending");
    fs::create_dir(&p).unwrap();
    let changes = json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"DESC":"readonly"}}]});
    expect_safe(dir.path(), "apply", EQUI, changes, "unresolved");
    assert!(p.is_dir());
}

#[test]
fn refusing_bad_cref_does_not_leave_a_partially_qualified_draft() {
    use e3d_io::record::template::TemplateProvider;
    use e3d_io::write::batch::BatchSpec;
    use e3d_io::write::Transaction;
    use e3d_io::RefNo;
    let tmp = setup();
    let path = tmp.path().join(AMS).join("ams8000_0001");
    let mut provider = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut tx = Transaction::open(&path, &mut provider).unwrap();
    let bad = BatchSpec::from_json_str(
        r#"{"ops":[{"op":"set","refno":"24384/2500","attrs":{"HREF":"=24381/57710"}}]}"#,
    )
    .unwrap();
    assert!(e3d_io::write::batch::apply_batch(&mut tx, &bad.ops).is_err());
    assert!(tx.contains(RefNo::new(24384, 2500)).unwrap());
    let op = BatchSpec::from_json_str(
        r#"{"ops":[{"op":"set","refno":"24384/2500","attrs":{"DESC":"after refusal"}}]}"#,
    )
    .unwrap();
    e3d_io::write::batch::apply_batch(&mut tx, &op.ops)
        .expect("a rejected binding must not mutate HREF");
    tx.commit(&e3d_io::write::SessionRequest {
        user: "test",
        comment: "after refusal",
        clock: None,
    })
    .unwrap();
    let read = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .arg("extract")
        .arg("--db")
        .arg(path)
        .args(["--schema", "schema/e3d31", "--refno", "24384/2500"])
        .output()
        .unwrap();
    assert!(read.status.success());
    let val: Value = serde_json::from_slice(&read.stdout).unwrap();
    let href = val["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "HREF")
        .unwrap();
    assert_eq!(href["value"]["display"], "0/0");
}

#[test]
fn connection_rejection_applies_without_dictionary_and_during_dry_run() {
    let dir = setup();
    let root = dir.path();
    let branch = connected(root);
    let db = root.join(AMS).join("ams7999_0001");
    let peer = root.join(AMS).join("ams7997_0001");
    let ops = root.join("clear.json");
    fs::write(
        &ops,
        json!({"ops":[{"op":"set","refno":branch,"attrs":{"HREF":"UNSET"}}]}).to_string(),
    )
    .unwrap();
    let before = [fixture::file_sha256(&db), fixture::file_sha256(&peer)];
    for flags in [
        vec!["--spatial", "off", "--no-dictionary", "--dry-run"],
        vec!["--spatial", "off", "--no-dictionary"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
            .args(["apply", "--db"])
            .arg(&db)
            .arg("--ops")
            .arg(&ops)
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("connected"));
        assert_eq!(
            [fixture::file_sha256(&db), fixture::file_sha256(&peer)],
            before
        );
    }
}

#[cfg(any(windows, unix))]
#[test]
fn a_hard_link_cannot_evade_the_pending_marker() {
    let dir = setup();
    let root = dir.path();
    let primary = root.join(AMS).join("ams8000_0001");
    let alias = root.join("alternate.db");
    fs::hard_link(&primary, &alias).unwrap();
    fs::write(
        root.join(AMS).join(".ams8000_0001.e3dio-pending"),
        "pending",
    )
    .unwrap();
    let before = fixture::file_sha256(&primary);
    let ops = root.join("alias-edit.json");
    fs::write(
        &ops,
        json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"DESC":"should not be written"}}]})
            .to_string(),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["apply", "--db"])
        .arg(alias)
        .arg("--ops")
        .arg(ops)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(fixture::file_sha256(&primary), before);
}

#[test]
fn deleting_a_referenced_system_group_requires_clearing_the_edge() {
    let dir = setup();
    let root = dir.path();
    let mut a: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    a["ops"]
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"set","refno":EQUI,"attrs":{"MDSYSF":"/E3DIO-A6-SYS1"}}));
    let ok = write(root, "apply", EQUI, a);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let delete = json!({"op":"delete","refno":"/E3DIO-A6-SYS1"});
    expect_safe(
        root,
        "apply",
        EQUI,
        json!({"ops":[delete.clone()]}),
        "mdsysf",
    );
    // Even after clearing a local edge, a single file cannot disprove
    // incoming references from another declared database.
    let good = json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"MDSYSF":"UNSET"}},delete]});
    expect_safe(root, "apply", EQUI, good, "complete mdb");
}

#[test]
fn project_delete_sees_an_inbound_reference_even_when_the_peer_cref_is_empty() {
    let dir = setup();
    let root = dir.path();
    // The existing one-way policy is intentional. An ordinary destructive
    // edit must not assume that the absent back-reference means the nozzle
    // is free.
    let payload = json!({
        "kind":"create_branch",
        "name":"/INBOUND-ONLY-FOR-TEST",
        "head":{"mode":"connect_to","target":NOZZ,"ppoint":1,"write_peer_cref":false},
        "tail":{"mode":"explicit","pos":[12000.,9341.29,-4004.8],"dir":[-1.,0.,0.],"bore":65.,"con":"FBD"}
    });
    let setup = write(root, "project-apply", PIPE, payload);
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let op = json!({"ops":[{"op":"delete","refno":NOZZ}]});
    expect_safe(root, "project-apply", NOZZ, op, "connected");
}

#[test]
fn project_delete_cannot_orphan_a_system_group_in_another_design_file() {
    let dir = setup();
    let root = dir.path();
    let ops: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let setup = write(root, "apply", EQUI, ops);
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let group: Value = serde_json::from_slice(
        &Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .arg("extract")
            .arg("--db")
            .arg(root.join(AMS).join("ams8000_0001"))
            .args(["--schema", "schema/e3d31", "--refno", "24384/26733"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(group["noun_name"], "SYSGRP");
    let assignment =
        json!({"ops":[{"op":"set","refno":"24381/57737","attrs":{"MDSYSF":"=24384/26733"}}]});
    let applied = write(root, "project-apply", "24381/57737", assignment);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let del = json!({"ops":[{"op":"delete","refno":"24384/26733"}]});
    expect_safe(root, "project-apply", EQUI, del, "mdsysf");
}

#[test]
fn checked_batch_refuses_a_replaced_file_even_if_the_session_is_identical() {
    use e3d_io::record::template::TemplateProvider;
    use e3d_io::write::{apply_batch, BatchSpec, SessionRequest, Transaction};
    let dir = setup();
    let db = dir.path().join(AMS).join("ams8000_0001");
    let mut t = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut tx = Transaction::open(&db, &mut t).unwrap();
    let spec = BatchSpec::from_json_str(
        &json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"DESC":"old file only"}}]}).to_string(),
    )
    .unwrap();
    apply_batch(&mut tx, &spec.ops).unwrap();
    let previous = dir.path().join("prior.db");
    fs::rename(&db, &previous).unwrap();
    fs::copy(&previous, &db).unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "replacement",
        clock: None,
    };
    let result = tx.commit(&request);
    assert!(
        result.is_err(),
        "a replacement database was written: {result:?}"
    );
    assert_eq!(fixture::file_sha256(&db), fixture::file_sha256(&previous));
}

#[test]
fn missing_declared_peer_does_not_mean_no_incoming_edges() {
    let dir = setup();
    let root = dir.path();
    let groups: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    assert!(write(root, "apply", EQUI, groups).status.success());
    let link =
        json!({"ops":[{"op":"set","refno":"24381/57737","attrs":{"MDSYSF":"=24384/26733"}}]});
    assert!(write(root, "project-apply", "24381/57737", link)
        .status
        .success());
    let file = root.join(AMS).join("ams8000_0001");
    let missing = root.join(AMS).join("ams7997_0001");
    let held = root.join("held.db");
    let old = fixture::file_sha256(&missing);
    fs::rename(&missing, &held).unwrap();
    let meta = json!({"ops":[{"op":"set","refno":EQUI,"attrs":{"DESC":"isolated description"}}]});
    assert!(write(root, "project-apply", EQUI, meta).status.success());
    let before = fixture::file_sha256(&file);
    for victim in ["24384/26733", "/E3DIO-A6-SYGPAR"] {
        let output = write(
            root,
            "project-apply",
            EQUI,
            json!({"ops":[{"op":"delete","refno":victim}]}),
        );
        let reason = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{reason}");
        assert!(
            reason.contains("7997") && reason.contains("MDB"),
            "{reason}"
        );
        assert_eq!(fixture::file_sha256(&file), before);
    }
    fs::rename(&held, &missing).unwrap();
    assert_eq!(fixture::file_sha256(&missing), old);
    let mut reader = e3d_io::ReadOnlyEngine::open(&file).unwrap();
    assert!(reader
        .find_element(e3d_io::RefNo::new(24384, 26733))
        .unwrap()
        .is_some());
}

#[test]
#[ignore = "needs complete isolated AMS + ACP + SCB design sources"]
fn cross_database_unlink_allows_delete_and_retains_the_prior_view() {
    use e3d_io::{ReadOnlyEngine, RefNo};
    let dir = setup();
    let root = dir.path();
    fixture::complete_design_set(root);
    let ops: Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let run = |target: &str, ops| {
        let result = write(root, "project-apply", target, ops);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    run(EQUI, ops);
    let main = root.join(AMS).join("ams8000_0001");
    let peer = root.join(AMS).join("ams7997_0001");
    let group = ReadOnlyEngine::open(&main)
        .unwrap()
        .find_by_name("/E3DIO-A6-SYS1")
        .unwrap()
        .unwrap();
    let source = RefNo::new(24381, 57737);
    let key = e3d_attlib::db1_hash("MDSYSF");
    let assign = |value: &str| json!({"ops":[{"op":"set","refno":source.to_string(),"attrs":{"MDSYSF":value}}]});
    let delete = json!({"ops":[{"op":"delete","refno":group.to_string()}]});
    run(&source.to_string(), assign(&format!("={group}")));
    let old = ReadOnlyEngine::open(&peer).unwrap().session().sesno;
    let base = ReadOnlyEngine::open(&main).unwrap().session().sesno;
    expect_safe(root, "project-apply", EQUI, delete.clone(), "mdsysf");
    assert_eq!(ReadOnlyEngine::open(&main).unwrap().session().sesno, base);
    run(&source.to_string(), assign("UNSET"));
    assert!(ReadOnlyEngine::open(&peer)
        .unwrap()
        .referrers_of(key, group)
        .unwrap()
        .is_empty());
    let peer_digest = fixture::file_sha256(&peer);
    run(EQUI, delete);
    let mut now = ReadOnlyEngine::open(&main).unwrap();
    assert_eq!(now.session().sesno, base + 1);
    assert!(now.find_element(group).unwrap().is_none());
    assert!(now.find_by_name("/E3DIO-A6-SYS1").unwrap().is_none());
    assert_eq!(fixture::file_sha256(&peer), peer_digest);
    assert_eq!(
        ReadOnlyEngine::open_at(&peer, old)
            .unwrap()
            .referrers_of(key, group)
            .unwrap(),
        vec![source]
    );
    assert!(ReadOnlyEngine::open_at(&main, base)
        .unwrap()
        .find_element(group)
        .unwrap()
        .is_some());
}

#[test]
fn a_missing_design_cannot_hide_a_one_way_connection_to_a_nozzle() {
    let scratch = setup();
    let root = scratch.path();
    let payload = json!({"kind":"create_branch","name":"/ONE-WAY-MISSING",
        "head":{"mode":"connect_to","target":NOZZ,"ppoint":1,"write_peer_cref":false},
        "tail":{"mode":"explicit","pos":[12000.,9341.29,-4004.8],"dir":[-1.,0.,0.],"bore":65.,"con":"FBD"}});
    assert!(write(root, "project-apply", PIPE, payload).status.success());
    let hidden = root.join(AMS).join("ams7999_0001");
    let held = root.join("held.db");
    let peer = root.join(AMS).join("ams7997_0001");
    fs::rename(&hidden, &held).unwrap();
    let before = fixture::file_sha256(&peer);
    for op in [
        json!({"op":"set","refno":NOZZ,"attrs":{"POS":"0 0 10"}}),
        json!({"op":"delete","refno":NOZZ}),
        json!({"op":"delete","refno":"24381/57646"}),
    ] {
        let out = write(root, "project-apply", NOZZ, json!({"ops":[op]}));
        let message = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{message}");
        assert!(
            message.contains("7999") && message.contains("MDB"),
            "{message}"
        );
        assert_eq!(before, fixture::file_sha256(&peer));
    }
    fs::rename(&held, &hidden).unwrap();
}

#[test]
fn pending_reference_cannot_follow_a_replaced_design_file() {
    use e3d_io::write::{SessionRequest, WorkingSession};
    let scratch = setup();
    let root = scratch.path();
    let groups = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    assert!(write(root, "apply", EQUI, groups).status.success());
    let target = root.join(AMS).join("ams8000_0001");
    let peer = root.join(AMS).join("ams7997_0001");
    let before = fixture::file_sha256(&peer);
    let mut work = WorkingSession::open(&peer, Path::new("schema/e3d31")).unwrap();
    work.bind_design_peer(8000, &target).unwrap();
    let op = json!({"ops":[{"op":"set","refno":"24381/57737","attrs":{"MDSYSF":"=24384/26733"}}]});
    work.append(&op.to_string()).unwrap();
    let req = SessionRequest {
        user: "test",
        comment: "bound peer",
        clock: None,
    };
    work.preview(&req).unwrap();
    let original = root.join("original.db");
    fs::rename(&target, &original).unwrap();
    fs::copy(&original, &target).unwrap();
    let e = work.save(&req).unwrap_err().to_string();
    assert!(e.contains("identity") && e.contains("8000"), "{e}");
    assert_eq!(fixture::file_sha256(&peer), before);
    assert_eq!(work.pending(), 1);
    fs::rename(&target, root.join("replacement.db")).unwrap();
    fs::rename(&original, &target).unwrap();
    for obstacle in [".ams8000_0001.e3dio-pending", "ams8000_0003"] {
        let file = root.join(AMS).join(obstacle);
        fs::write(&file, b"not ready").unwrap();
        assert!(work.save(&req).is_err());
        assert_eq!(work.pending(), 1);
        assert_eq!(fixture::file_sha256(&peer), before);
        fs::remove_file(file).unwrap();
    }
    work.save(&req).unwrap();
    assert_eq!(work.pending(), 0);
}
