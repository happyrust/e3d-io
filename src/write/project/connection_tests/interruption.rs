//! A real child exits without unwinding the staged writes. A fresh reader
//! inspects the same private project after the OS has released every lock.
use super::*;
use crate::write::equipment::storage;
use std::process::Command;

const CHILD: &str = "E3DIO_CONNECTION_TEST_CUT";
const STOP: i32 = 86;

thread_local! {
    static APPEND_FAULT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static FAULT: std::cell::Cell<Option<(u32, bool)>> = const { std::cell::Cell::new(None) };
}

pub(in crate::write) fn append(
    mut file: crate::write::PageFile,
    db: u32,
) -> crate::write::PageFile {
    APPEND_FAULT.with(|slot| {
        if slot.get() == Some(db) {
            slot.set(None);
            file.fail_next_sync = true;
        }
    });
    file
}

pub(in crate::write::project) fn arm(mut session: StagedSession, database: u32) -> StagedSession {
    FAULT.with(|slot| {
        if let Some((n, short)) = slot.get() {
            if n == database {
                if short {
                    session.file.short_write_at = Some(0);
                } else {
                    session.file.fail_next_sync = true;
                }
                slot.set(None);
            }
        }
    });
    session
}

fn child(request: &str) {
    let (op, cut) = request.split_once('/').unwrap();
    let operation = OPERATIONS
        .into_iter()
        .find(|v| format!("{v:?}") == op)
        .unwrap();
    let root = std::env::current_dir().unwrap();
    let log = root.join("publication.jsonl");
    assert_eq!(
        fs::read_to_string(root.join("test-request")).unwrap(),
        request
    );
    assert!(!log.exists());
    let selected = cut.to_owned();
    let append_fault = cut.starts_with("append-sync-");
    if append_fault {
        APPEND_FAULT.with(|slot| slot.set(Some(if cut.ends_with("peer") { 7997 } else { 8000 })));
    }
    let fault = cut.starts_with("short-") || cut.starts_with("sync-");
    if fault {
        FAULT.with(|slot| {
            slot.set(Some((
                if cut.ends_with("peer") { 7997 } else { 8000 },
                cut.starts_with("short-"),
            )))
        });
    }
    storage::on_sync_for_test(move |phase, n| {
        let role = match n {
            Some(8000) => "-primary",
            Some(7997) => "-peer",
            None => "",
            Some(_) => return,
        };
        if format!("{phase}{role}") == selected {
            std::process::exit(STOP);
        }
    });
    let result = apply(&root, operation, false, Some(&log));
    if append_fault {
        assert!(APPEND_FAULT.with(|slot| slot.get().is_none()));
        let err = result.unwrap_err().to_string();
        assert!(err.contains("injected sync failure"), "{err}");
        return;
    }
    if fault {
        assert!(FAULT.with(|slot| slot.get().is_none()));
        let error = result.unwrap_err().to_string();
        eprintln!("injected {request} -> {error}");
        return;
    }
    panic!("cut not reached {request} {result:?}");
}

#[test]
#[ignore = "isolated AMS and matching E3DIO_TEST_RECOVERY_CLI required"]
fn connection_publication_interruptions() {
    if let Ok(request) = std::env::var(CHILD) {
        child(&request);
        return;
    }
    let cli = std::env::var_os("E3DIO_TEST_RECOVERY_CLI").unwrap();
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
    for op in OPERATIONS {
        for (cut, expected) in [
            ("project_prepared", "not_committed"),
            ("appended-primary", "indeterminate"),
            ("appended-peer", "indeterminate"),
            ("append-sync-primary", "not_committed"),
            ("append-sync-peer", "not_committed"),
            ("descriptor_synced", "indeterminate"),
            ("project_staged", "indeterminate"),
            ("journal_tail-primary", "indeterminate"),
            ("journal_tail-peer", "indeterminate"),
            ("publishing-primary", "indeterminate"),
            ("committed-primary", "indeterminate"),
            ("published-primary", "indeterminate"),
            ("publishing-peer", "indeterminate"),
            ("committed-peer", "indeterminate"),
            ("published-peer", "verified"),
            ("short-primary", "disk"),
            ("short-peer", "indeterminate"),
            ("sync-primary", "disk"),
            ("sync-peer", "indeterminate"),
        ] {
            let dir = fixture();
            let root = dir.path();
            let request = format!("{op:?}/{cut}");
            let fault = cut.starts_with("short-")
                || cut.starts_with("sync-")
                || cut.starts_with("append-sync-");
            fs::write(root.join("test-request"), &request).unwrap();
            let start = [8000, 7997, 7999].map(|n| head(root, n));
            let worker = Command::new(std::env::current_exe().unwrap())
                .current_dir(root)
                .env(CHILD, &request)
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert_eq!(
                worker.status.code(),
                Some(if fault { 0 } else { STOP }),
                "{request} {} {}",
                String::from_utf8_lossy(&worker.stdout),
                String::from_utf8_lossy(&worker.stderr)
            );
            let log = root.join("publication.jsonl");
            let current = [8000, 7997, 7999].map(|n| storage::hash(&db(root, n)).unwrap());
            assert_eq!(current[2], start[2].1);
            let log_hash = storage::hash(&log).unwrap();
            let response = Command::new(&cli)
                .arg("verify-recovery")
                .arg("--root")
                .arg(root)
                .arg("--schema")
                .arg(&schema)
                .arg("--journal")
                .arg(&log)
                .output()
                .unwrap();
            let result: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
            eprintln!("connection-cut {request} {result}");
            assert_eq!(result["replay_allowed"], false);
            // A short descriptor write may have overwritten every changed byte.
            // A sync error can likewise leave the new session fully visible.
            // Check the original and projected whole-file digests independently.
            let expected = if expected == "disk" {
                let log_rows = super::super::read_journal(&log).unwrap();
                let projected = &log_rows[1]["data"]["databases"][0]["expected"]["sha256"];
                assert_eq!(start[1].1, current[1], "peer rollback after {request}");
                if projected == &current[0] {
                    assert_eq!(head(root, 8000).0, start[0].0 + 1);
                    "partial"
                } else {
                    assert_ne!(start[0].1, current[0]);
                    "indeterminate"
                }
            } else {
                expected
            };
            assert_eq!(result["status"], expected, "{request}: {result}");
            assert_eq!(
                response.status.code(),
                Some(if expected == "verified" { 0 } else { 2 })
            );
            if cut.starts_with("append-sync-") {
                assert_eq!(
                    current,
                    start.map(|v| v.1),
                    "append failure must restore both files"
                );
            }
            if !cut.starts_with("journal_tail-") {
                let rows = result["databases"]
                    .as_array()
                    .unwrap_or_else(|| panic!("missing diagnostics {request}: {result}"));
                assert_eq!(rows.len(), 2);
                let attempts = match cut {
                    "project_prepared" | "appended-primary" | "appended-peer"
                    | "project_staged" => [false, false],
                    "append-sync-primary" | "append-sync-peer" => [false, false],
                    "descriptor_synced" | "short-primary" | "sync-primary" => [true, false],
                    "publishing-primary" | "committed-primary" | "published-primary" => {
                        [true, false]
                    }
                    _ => [true, true],
                };
                let confirmations = match cut {
                    "published-peer" => [true, true],
                    "published-primary" | "publishing-peer" | "committed-peer" | "short-peer"
                    | "sync-peer" => [true, false],
                    _ => [false, false],
                };
                for (i, row) in rows.iter().enumerate() {
                    assert_eq!(row["publication_attempted"], attempts[i]);
                    assert_eq!(row["publication_confirmed"], confirmations[i]);
                    assert_eq!(row["actual_sha256"], current[i]);
                }
            }
            for n in [8000, 7997, 7999] {
                assert!(can_write(&db(root, n)));
            }
            assert_eq!(log_hash, storage::hash(&log).unwrap());
            assert_eq!(
                current,
                [8000, 7997, 7999].map(|n| storage::hash(&db(root, n)).unwrap())
            );
        }
    }
}
