use e3d_io::ReadOnlyEngine;
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn run(db: &Path, allowed: bool, input: &str, success: bool) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
    command
        .args(["work", "--db"])
        .arg(db)
        .args(["--schema", "schema/e3d31"]);
    if allowed {
        command.arg("--allow-save");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.success(), success, "{text}");
    text.lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn explicit_save_and_no_publication_on_error_or_eof() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("test_0001");
    fs::copy("tests/fixtures/create/aps0101_0001", &db).unwrap();
    let original = fs::read(&db).unwrap();
    let batch = r#"{"ops":[{"op":"insert","owner":"/*","noun":"SITE","name":"/SDK-SITE"}]}"#;
    let initial = ReadOnlyEngine::open(&db).unwrap().session().sesno;
    let preview = run(
        &db,
        false,
        &format!("{batch}\n{{\"preview_name\":\"/SDK-SITE\"}}"),
        true,
    );
    let lookup = &preview[1]["result"];
    assert_eq!(lookup["base_session"], initial);
    assert_eq!(lookup["latest_session"], initial);
    assert_eq!(lookup["new_session"], initial + 1);
    assert!(lookup["base"].is_null() && lookup["latest"].is_null());
    assert!(lookup["working"].is_string());
    assert_eq!(lookup["working"], lookup["new"]);
    let id = lookup["working"].as_str().unwrap();
    let query = serde_json::json!({"preview_element":id});
    let views = run(&db, false, &format!("{batch}\n{query}"), true);
    let element = &views[1]["result"];
    assert!(element["base"].is_null() && element["latest"].is_null());
    assert_eq!(element["working"]["refno"], id);
    assert_eq!(element["new"]["refno"], id);
    assert_eq!(element["new"]["members"], serde_json::json!([]));
    assert!(element["new"]["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["name"] == "NAME" && a["value"] == "/SDK-SITE"));
    for bad in ["0/0", "24384/47", "bad"] {
        let request = serde_json::json!({"preview_element":bad});
        let denied = run(&db, false, &format!("{batch}\n{request}"), false);
        assert_eq!(denied[1]["status"], "error");
    }
    assert_eq!(original, fs::read(&db).unwrap());
    let data = format!("{batch}\n{{\"preview\":true}}\n");
    let outputs = run(&db, false, &data, true);
    assert_eq!(outputs[1]["result"]["next"], initial + 1);
    for (allowed, last) in [
        (false, r#"{"save":true}"#),
        (true, r#"{"save":false}"#),
        (true, r#"{"save":false,"save":true}"#),
        (true, r#"{"ops":[],"ops":[]}"#),
        (true, r#"{"save":true,"unexpected":1}"#),
        (true, r#"{"restore":"unknown"}"#),
    ] {
        let r = run(
            &db,
            allowed,
            &format!("{batch}\n{last}\n{{\"save\":true}}"),
            false,
        );
        assert_eq!(r.len(), 2);
        assert_eq!(r[1]["status"], "error");
        assert_eq!(r[1]["replay_allowed"], false);
        assert!(original == fs::read(&db).unwrap());
    }
    let script = format!("{{\"mark\":\"start\"}}\n{batch}\n{{\"undo\":true}}\n{{\"redo\":true}}\n{{\"restore\":\"start\"}}\n{{\"redo\":true}}\n{{\"save\":true}}\n{{\"status\":true}}");
    let r = run(&db, true, &script, true);
    assert_eq!(r[4]["pending"], serde_json::json!([]));
    assert_eq!(r[6]["result"]["published"], initial + 1);
    assert_eq!(r[7]["base"], initial + 1);
    assert_eq!(r[7]["pending"], serde_json::json!([]));
    let mut db = ReadOnlyEngine::open(db).unwrap();
    assert_eq!(db.session().sesno, initial + 1);
    assert!(db.find_by_name("/SDK-SITE").unwrap().is_some());
}
