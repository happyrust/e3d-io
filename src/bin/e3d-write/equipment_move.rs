//! Project-level equipment translation. Cross-file publication requires explicit opt-in.
use e3d_io::mdb::DesignTarget;
use e3d_io::write::project::ProjectWriteError;
use e3d_io::write::{ProjectContext, ProjectOpenConfig};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, process::ExitCode};

pub(super) fn command(name: &str, args: impl Iterator<Item = String>) -> ExitCode {
    match run(name, args) {
        Ok(report) => {
            println!("{report:#}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            let (result, code) = match error {
                ProjectWriteError::MoveUncertain { journal, reason } => {
                    let id = journal
                        .parent()
                        .and_then(Path::file_name)
                        .and_then(|s| s.to_str());
                    (
                        json!({"status":"indeterminate","journal":journal,"operation_id":id,
                        "reason":reason,"replay_allowed":false}),
                        2,
                    )
                }
                e => (
                    json!({"status":"refused","reason":e.to_string(),"replay_allowed":false}),
                    1,
                ),
            };
            println!("{result:#}");
            ExitCode::from(code)
        }
    }
}

fn invalid(s: impl std::fmt::Display) -> ProjectWriteError {
    ProjectWriteError::InvalidMove(s.to_string())
}

fn run(name: &str, mut args: impl Iterator<Item = String>) -> Result<Value, ProjectWriteError> {
    let allowed: &[&str] = match name {
        "project-move-preview" => &[
            "--root",
            "--project",
            "--mdb",
            "--target",
            "--delta-mm",
            "--schema",
            "--state-dir",
            "--user",
            "--comment",
        ],
        "project-move-commit" | "project-move-commit-multi" => &["--root", "--plan"],
        "project-move-copy" => &["--root", "--plan", "--output"],
        _ => return Err(invalid(format!("unknown project move command {name}"))),
    };
    let mut options = BTreeMap::new();
    while let Some(flag) = args.next() {
        if !allowed.contains(&flag.as_str()) || options.contains_key(&flag) {
            return Err(invalid(format!("unknown or duplicate {flag}")));
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
            .ok_or_else(|| invalid(format!("expected value for {flag}")))?;
        options.insert(flag, value);
    }
    let get = |key: &str| {
        options
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| invalid(format!("missing {key}")))
    };
    let root = Path::new(get("--root")?);
    match name {
        "project-move-preview" => {
            let cfg = ProjectOpenConfig::new(
                vec![root.into()],
                get("--project")?,
                get("--mdb")?,
                get("--schema")?,
            );
            let target = DesignTarget::parse(get("--target")?).map_err(invalid)?;
            let delta: [f64; 3] = get("--delta-mm")?
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| invalid("expected three numbers in world millimetres"))?
                .try_into()
                .map_err(|_| invalid("expected three numbers in world millimetres"))?;
            let plan = ProjectContext::preview_equipment_move_with_session(
                &cfg,
                &target,
                delta,
                Path::new(get("--state-dir")?),
                options.get("--user").map_or("e3dio", String::as_str),
                options
                    .get("--comment")
                    .map_or("equipment translation", String::as_str),
            )?;
            Ok(plan.into_json())
        }
        "project-move-commit-multi" => {
            ProjectContext::commit_equipment_move_across_databases(root, Path::new(get("--plan")?))
        }
        "project-move-commit" => {
            ProjectContext::commit_equipment_move(root, Path::new(get("--plan")?))
        }
        _ => ProjectContext::export_equipment_move_copy(
            root,
            Path::new(get("--plan")?),
            Path::new(get("--output")?),
        ),
    }
}
