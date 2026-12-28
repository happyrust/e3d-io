#![cfg(windows)]

#[path = "common/project_write_fixture.rs"]
#[allow(dead_code)]
mod fixture;
#[path = "common/windows_byte_lock.rs"]
mod windows_byte_lock;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use windows_byte_lock::RawByteLock;

fn verify(root: &Path, option: &str, path: &Path, exit: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .args(["--schema", "schema/e3d31", option])
        .arg(path)
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(exit), "{data}");
    assert_eq!(data["replay_allowed"], false);
    data
}

fn missing_confirmation(mut report: Value, operation: &str) -> Value {
    let mut recovery = report.clone();
    recovery["kind"] = json!("journal_confirmation_uncertain");
    recovery["operation"] = json!(operation);
    recovery["primary_status"] = json!("committed");
    recovery["primary_sesno"] = report["commit"]["written"]["sesno"].clone();
    recovery["committed_peers"] = report["peer_commits"].clone();
    recovery["failed_peer"] = Value::Null;
    recovery["unattempted_peers"] = json!([]);
    recovery["rollback_failures"] = json!([]);
    recovery["journal_phase"] = json!("published");
    recovery["journal_dbno"] = json!(7997);
    recovery["operation_id"] = json!("uncertain");
    recovery["replay_allowed"] = json!(false);
    report["error"] = json!({"message":"last confirmation failed"});
    report["commit"] = Value::Null;
    report["recovery"] = recovery;
    report
}

#[test]
fn reconnect_stderr_after_report_write_failure_is_independently_verifiable() {
    let project = fixture::legacy_sandbox().expect("isolated AMS project required");
    let root = project.path();
    let dir = tempfile::tempdir().unwrap();
    let apply = |target: &str, ops: &Path, report: &Path| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
        cmd.args(["project-apply", "--root"])
            .arg(root)
            .args([
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--schema",
                "schema/e3d31",
            ])
            .args(["--target", target, "--ops"])
            .arg(ops)
            .arg("--report")
            .arg(report);
        cmd
    };
    let create = apply(
        "24384/47",
        Path::new("tools/e3d/pipe_equipment.json"),
        &dir.path().join("created.json"),
    )
    .output()
    .unwrap();
    assert!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    let created = dir.path().join("created.json");
    let path = dir.path().join("fallback.json");
    assert_eq!(verify(root, "--report", &created, 0)["status"], "verified");
    let pipe = serde_json::from_slice(&fs::read(&created).unwrap()).unwrap();
    let mut uncertain = missing_confirmation(pipe, "create_pipe");
    fs::write(&path, uncertain.to_string()).unwrap();
    let outcome = verify(root, "--report", &path, 2);
    assert_eq!(outcome["status"], "indeterminate");
    assert_eq!(outcome["primary"]["status"], "matched", "{outcome}");
    assert_eq!(outcome["peers"][0]["status"], "matched");
    uncertain["recovery"]["journal_dbno"] = json!(8000);
    fs::write(&path, uncertain.to_string()).unwrap();
    assert_eq!(
        verify(root, "--report", &path, 2)["reason"],
        "inconsistent journal failure evidence"
    );

    let ops = dir.path().join("reconnect.json");
    fs::write(
        &ops,
        json!({"kind":"reconnect_nozzle","end":"tail","expected_old":"24381/57801",
               "new":"24381/57803"})
        .to_string(),
    )
    .unwrap();
    let output = dir.path().join("result.json");
    let mut child = apply("/IO-EQUIP-065/B1", &ops, &output)
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The writer reserves a fresh name before opening the project. Blocking
    // byte zero on a separate handle fails only the subsequent report write.
    while !output.exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "report was never reserved"
        );
        std::thread::yield_now();
    }
    let lock = RawByteLock::acquire(&output, 0, false);
    let result = child.wait_with_output().unwrap();
    drop(lock);
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    let lines: Vec<_> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("e3d-write result JSON: "))
        .collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    fs::write(&path, lines[0]).unwrap();
    let report: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(report["kind"], "reconnect_nozzle");
    assert_eq!(report["error"], Value::Null);
    assert!(report.get("ops").is_none());
    assert!(report["commit"].get("appended_pages").is_none());
    let checked = verify(root, "--report", &path, 0);
    let journal = Path::new(report["journal"].as_str().unwrap());
    let logged = verify(root, "--journal", journal, 0);
    for data in [checked, logged] {
        assert_eq!(data["status"], "verified");
        for name in [
            "port_geometry",
            "spatial",
            "history",
            "references",
            "publication",
        ] {
            assert_eq!(data["reconnect_checks"][name], "matched", "{name}: {data}");
        }
    }
    let uncertain = missing_confirmation(report.clone(), "reconnect_nozzle");
    fs::write(&path, uncertain.to_string()).unwrap();
    let outcome = verify(root, "--report", &path, 2);
    assert_eq!(outcome["status"], "indeterminate");
    assert_eq!(outcome["primary"]["status"], "matched");
    assert_eq!(outcome["peers"][0]["status"], "matched");
    assert_eq!(outcome["reconnect_checks"]["publication"], "unconfirmed");
    let mut incomplete = report;
    incomplete.as_object_mut().unwrap().remove("spatial");
    fs::write(&path, incomplete.to_string()).unwrap();
    assert_eq!(
        verify(root, "--report", &path, 2)["status"],
        "indeterminate"
    );
}
