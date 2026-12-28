use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use serde_json::Value;

pub(super) fn create(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if path.components().any(|component| match component {
            Component::Prefix(prefix) => {
                matches!(prefix.kind(), Prefix::DeviceNS(_) | Prefix::Verbatim(_))
            }
            Component::Normal(name) => name.as_encoded_bytes().contains(&b':'),
            _ => false,
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "report must be a new file, not a device or alternate data stream",
            ));
        }
    }
    #[cfg(windows)]
    let candidate = path.to_string_lossy();
    #[cfg(windows)]
    let candidate = Path::new(candidate.trim_end_matches([' ', '.']));
    #[cfg(not(windows))]
    let candidate = path;
    if let Some(primary) = e3d_io::page::io::extent_path(candidate, 1) {
        if primary != candidate && primary.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "report would occupy a database extent of {}",
                    primary.display()
                ),
            ));
        }
    }
    let file = File::create_new(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "report must be a regular file",
        ));
    }
    Ok(file)
}

fn write_json(mut writer: impl Write, report: &Value) -> io::Result<()> {
    let mut data = serde_json::to_vec_pretty(report)?;
    data.push(b'\n');
    writer.write_all(&data)?;
    writer.flush()
}

pub(super) fn save(file: File, report: &Value) -> io::Result<()> {
    if let Err(error) = write_json(&file, report).and_then(|()| file.sync_all()) {
        // Only the reserved handle belongs to us. Its path could have been replaced.
        if let Err(clear) = file.set_len(0) {
            return Err(io::Error::new(
                error.kind(),
                format!("{error} (clearing incomplete report also failed: {clear})"),
            ));
        }
        return Err(error);
    }
    Ok(())
}

pub(super) fn failure(mut stderr: impl Write, path: &Path, error: io::Error, mut report: Value) {
    let _ = writeln!(
        stderr,
        "e3d-write: writing the report {}: {error}. Disregard this file.",
        path.display()
    );
    if let Some(sesno) = report["commit"]["written"]["sesno"].as_u64() {
        let _ = writeln!(
            stderr,
            "Database {} committed session {sesno}. Verify before any further writes.",
            report["primary_dbno"]
        );
    } else if let Some(kind) = report["recovery"]["kind"].as_str() {
        let _ = writeln!(
            stderr,
            "Database result {kind}. Verify the affected databases. Do not replay the operation."
        );
    } else if report["dry_run"] == true && report["error"].is_null() {
        let _ = writeln!(stderr, "Dry run finished. Nothing committed.");
    } else {
        let _ = writeln!(
            stderr,
            "Database operation failed. Check the result before retrying."
        );
    }
    let reconnect = report["kind"] == "reconnect_nozzle";
    if let Some(data) = report.as_object_mut() {
        data.retain(|key, _| {
            if reconnect {
                return !matches!(
                    key.as_str(),
                    "ops" | "ops_file" | "user" | "comment" | "project" | "mdb"
                );
            }
            matches!(
                key.as_str(),
                "error"
                    | "recovery"
                    | "dry_run"
                    | "database"
                    | "primary_dbno"
                    | "primary_appended_sha256"
                    | "primary_path"
                    | "journal"
                    | "branch"
                    | "parent_pipe"
                    | "kind"
                    | "zone"
                    | "pipe"
                    | "branches"
                    | "members"
                    | "head_connection"
                    | "tail_connection"
                    | "peer_policy"
                    | "peer_policy_applied"
                    | "peer_commits"
                    | "one_way_notices"
                    | "commit"
            )
        });
    }
    if let Some(commit) = report.get_mut("commit").and_then(Value::as_object_mut) {
        commit.remove("appended_pages");
    }
    let _ = writeln!(stderr, "e3d-write result JSON: {report}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FailOutput {
        fail_write: bool,
        bytes: Vec<u8>,
    }

    impl Write for FailOutput {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.fail_write {
                if !self.bytes.is_empty() {
                    return Err(io::Error::other("cannot write"));
                }
                self.bytes.push(buf[0]);
                return Ok(1);
            }
            self.bytes.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("cannot flush"))
        }
    }

    #[test]
    fn write_and_flush_errors_retain_the_database_result() {
        for report in [
            json!({"dry_run":true,"error":null,"commit":null}),
            json!({"kind":"reconnect_nozzle","journal":"recovery.jsonl","error":null,"dry_run":false,
                "spatial_policy":"require","spatial":{"policy":"require","skipped":[]},
                "catalogues_mounted":["acp"],"branch_entries":[],"reconnect_evidence":"reconnect/2",
                "reconnect_ports":{"format":"reconnect-ports/1"},"commit":{"written":{"sesno":17}}}),
            json!({"error":{"op":2,"message":"bad operation"},"dry_run":false}),
            json!({"error":null,"primary_dbno":7999, "branch":"24383/101744","parent_pipe":"24383/66458",
              "primary_appended_sha256":"a".repeat(64), "commit":{"written":{"sesno":16}},
              "peer_commits":[{"dbno":7997,"written_sesno":12,"appended_sha256":"b".repeat(64)}]}),
            json!({"error":{"op":null,"message":"sync failed"},"recovery":{"kind":"primary_commit_uncertain","primary_status":"verify","unattempted_peers":[{"dbno":7997}]}}),
            json!({"error":{"op":null,"message":"peer failed"},"recovery":{"kind":"partial_commit","committed_peers":[{"dbno":7997,"written_sesno":12}],"failed_peer":{"dbno":7998},"one_way_notices":[{"reason":"locked"}]}}),
            json!({"error":{"op":null,"message":"rollback failed"},"recovery":{"kind":"rollback_failed","cause":"cannot append","rollback_failures":[{"dbno":7997}]}}),
        ] {
            for fail_write in [true, false] {
                let mut file = FailOutput {
                    fail_write,
                    bytes: Vec::new(),
                };
                let error = write_json(&mut file, &report).unwrap_err();
                assert_eq!(
                    error.to_string(),
                    if fail_write {
                        "cannot write"
                    } else {
                        "cannot flush"
                    }
                );
                let mut stderr = Vec::new();
                failure(&mut stderr, Path::new("test.json"), error, report.clone());
                let message = String::from_utf8(stderr).unwrap();
                assert!(message.contains("test.json"));
                let (_, raw) = message.split_once("result JSON: ").unwrap();
                assert_eq!(serde_json::from_str::<Value>(raw).unwrap(), report);
            }
        }
    }
}
