//! Recovery must reject conflicting evidence before resolving any project file.
use std::process::Command;

#[test]
fn ambiguous_recovery_reports_are_never_accepted() {
    let scratch = tempfile::tempdir().unwrap();
    let report = scratch.path().join("report.json");
    for raw in [
        r#"{"branch":null,"branch":"24383/101745"}"#,
        r#"{"peer_commits":[{"dbno":0,"\u0064bno":7997}]}"#,
        r#"{"recovery":{"kind":"partial","kind":"rollback_failed"}}"#,
    ] {
        let bytes = format!("\u{feff}{raw}\n");
        std::fs::write(&report, &bytes).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .arg("verify-recovery")
            .arg("--root")
            .arg(scratch.path())
            .arg("--report")
            .arg(&report)
            .output()
            .unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(reply["status"], "indeterminate");
        assert_eq!(reply["replay_allowed"], false);
        assert!(
            reply["reason"]
                .as_str()
                .unwrap()
                .contains("duplicate recovery field"),
            "{reply}"
        );
        assert_eq!(std::fs::read(&report).unwrap(), bytes.as_bytes());
    }
}
