//! Explicit change commands never take an arbitrary list of set/delete ops.
use e3d_io::mdb::DesignTarget;
use e3d_io::write::project::{ProjectChange, ProjectWriteError};
use e3d_io::write::{ProjectContext, ProjectOpenConfig};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, process::ExitCode};

fn invalid(s: impl std::fmt::Display) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(s.to_string())
}

pub(super) fn command(name: &str, mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut run = || -> Result<Value, ProjectWriteError> {
        let allowed: &[&str] =
            match name {
                "project-change-preview" => &[
                    "--root",
                    "--project",
                    "--mdb",
                    "--schema",
                    "--target",
                    "--action",
                    "--end",
                    "--expected-old",
                    "--state-dir",
                ],
                "project-change-commit" => &["--root", "--plan"],
                "project-change-copy" => &["--root", "--plan", "--output"],
                _ => return Err(invalid(
                    "expected project-change-preview, project-change-commit or project-change-copy",
                )),
            };
        let mut opts = BTreeMap::new();
        while let Some(k) = args.next() {
            if !allowed.contains(&k.as_str()) || opts.contains_key(&k) {
                return Err(invalid(format!("unknown or duplicate {k}")));
            }
            let v = args
                .next()
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| invalid(format!("missing {k} value")))?;
            opts.insert(k, v);
        }
        let get = |k: &str| {
            opts.get(k)
                .map(String::as_str)
                .ok_or_else(|| invalid(format!("missing {k}")))
        };
        let root = Path::new(get("--root")?);
        match name {
            "project-change-preview" => {
                let cfg = ProjectOpenConfig::new(
                    vec![root.into()],
                    get("--project")?,
                    get("--mdb")?,
                    get("--schema")?,
                );
                let target = DesignTarget::parse(get("--target")?).map_err(invalid)?;
                let action = match get("--action")? {
                    "disconnect_branch_end" => {
                        let head = match get("--end")? {
                            "head" => true,
                            "tail" => false,
                            _ => return Err(invalid("head or tail required")),
                        };
                        let DesignTarget::RefNo(expected_old) =
                            DesignTarget::parse(get("--expected-old")?).map_err(invalid)?
                        else {
                            return Err(invalid("expected-old requires a RefNo"));
                        };
                        ProjectChange::DisconnectBranchEnd { head, expected_old }
                    }
                    k @ ("delete_pipe" | "delete_branch") => {
                        if opts.contains_key("--end") || opts.contains_key("--expected-old") {
                            return Err(invalid("endpoint options require disconnect_branch_end"));
                        }
                        if k == "delete_pipe" {
                            ProjectChange::DeletePipe
                        } else {
                            ProjectChange::DeleteBranch
                        }
                    }
                    _ => {
                        return Err(invalid(
                            "expected disconnect_branch_end, delete_branch or delete_pipe",
                        ))
                    }
                };
                ProjectContext::preview_project_change(
                    &cfg,
                    &target,
                    action,
                    Path::new(get("--state-dir")?),
                )
            }
            "project-change-commit" => {
                ProjectContext::commit_project_change(root, Path::new(get("--plan")?))
            }
            _ => ProjectContext::export_project_change_copy(
                root,
                Path::new(get("--plan")?),
                Path::new(get("--output")?),
            ),
        }
    };
    let (report, code) = match run() {
        Ok(v) => (v, 0),
        Err(ProjectWriteError::MoveUncertain { journal, reason }) => (
            json!({"status":"indeterminate","journal":journal,"reason":reason,"replay_allowed":false}),
            2,
        ),
        Err(e) => (
            json!({"status":"refused","reason":e.to_string(),"replay_allowed":false}),
            1,
        ),
    };
    println!("{report:#}");
    ExitCode::from(code)
}
