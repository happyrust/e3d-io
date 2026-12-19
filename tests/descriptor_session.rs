//! Extraction must use the selected session even when the RefNo still exists
//! and has been edited since that session.
use std::process::Command;

use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{SessionRequest, Transaction};
use e3d_io::ReadOnlyEngine;
use serde_json::Value;

#[test]
fn extract_reads_the_requested_session_and_refuses_a_missing_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("aps0101_0001");
    std::fs::copy("tests/fixtures/create/aps0101_0001", &db).unwrap();
    let world = ReadOnlyEngine::open(&db)
        .unwrap()
        .world()
        .unwrap()
        .unwrap()
        .refno;
    let mut templates =
        TemplateProvider::open("schema/e3d31/binaries/desvir.dat", Some(db1_hash("DESI"))).unwrap();
    let request = SessionRequest {
        user: "e3dio",
        comment: "extract session",
        clock: None,
    };
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    let site = tx
        .insert(world, db1_hash("SITE"), Some("/FIRST"), |_, _| Ok(()))
        .unwrap();
    tx.set(site, "DESC", "first session").unwrap();
    let first = tx.commit(&request).unwrap().written.sesno;
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    tx.set(site, "DESC", "second session").unwrap();
    let last = tx.commit(&request).unwrap().written.sesno;
    let before = std::fs::read(&db).unwrap();
    let capture = dir.path().join("site.log");
    std::fs::write(
        &capture,
        format!("NOUN-ALL-ATTRIBUTES-BEGIN\nSITE /FIRST\nRef ={site}\nType SITE\nNOUN-ATTLIST-BEGIN\nZZA Description\nDescription first session\nNOUN-ATTLIST-END\nNOUN-ALL-ATTRIBUTES-END\n"),
    ).unwrap();
    let extract = |command: &str, session: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"));
        cmd.arg(command).arg("--db").arg(&db).args([
            "--refno",
            &site.to_string(),
            "--schema",
            "schema/e3d31",
        ]);
        if let Some(s) = session {
            cmd.args(["--session", s]);
        }
        if command == "extract-complete" {
            cmd.arg("--tty-log").arg(&capture);
        }
        cmd.output().unwrap()
    };
    let read = |session: Option<&str>| -> Value {
        let out = extract("extract", session);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let desc = |v: &Value| {
        v["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "DESC")
            .unwrap()["value"]
            .clone()
    };
    let current = read(None);
    assert_eq!(desc(&current), "second session");
    assert!(current.get("selected_session_number").is_none());
    let historical = read(Some(&first.to_string()));
    assert_eq!(desc(&historical), "first session");
    assert_eq!(historical["selected_session_number"], first);
    let pinned = read(Some(&last.to_string()));
    assert_eq!(pinned["selected_session_number"], last);
    assert_eq!(pinned["attributes"], current["attributes"]);
    for (session, expected) in [(first, "first session"), (last, "second session")] {
        let out = extract("extract-complete", Some(&session.to_string()));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(result["selected_session_number"], session);
        assert_eq!(result["attributes"][0]["binary_value"], expected);
    }
    for command in ["extract", "extract-complete"] {
        for s in ["bad", "0", "99999999", "2"] {
            let out = extract(command, Some(s));
            assert_eq!(out.status.code(), Some(2));
            assert!(out.stdout.is_empty());
            assert!(!out.stderr.is_empty());
        }
    }
    assert_eq!(std::fs::read(db).unwrap(), before);
}
