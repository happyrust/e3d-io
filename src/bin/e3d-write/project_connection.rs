//! The legacy JSON shape is accepted only at preview. Publication consumes
//! the saved intent, never the original command file or a second edit.
use super::*;
use e3d_io::write::{parse_recovery_json, ProjectConnection};
use std::io::Write;
use std::path::Path;

fn invalid(message: impl ToString) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(message.to_string())
}

fn parse(
    path: &Path,
    target: &DesignTarget,
) -> Result<(ProjectConnection, String, String), ProjectWriteError> {
    let text = fs::read_to_string(path)?;
    let text = text.trim_start_matches('\u{feff}');
    let doc = parse_recovery_json(text.as_bytes()).map_err(invalid)?;
    let object = doc
        .as_object()
        .ok_or_else(|| invalid("expected one managed operation"))?;
    if object.contains_key("parent") || object.contains_key("ops") {
        return Err(invalid(
            "use --target and one connection operation, not parent or batch",
        ));
    }
    match doc["kind"].as_str() {
        Some("create_branch") => {
            for k in object.keys() {
                if !matches!(
                    k.as_str(),
                    "kind"
                        | "name"
                        | "pspe"
                        | "head"
                        | "tail"
                        | "hstu"
                        | "members"
                        | "extra_attrs"
                        | "user"
                        | "comment"
                ) {
                    return Err(invalid(format!("unexpected branch field {k}")));
                }
            }
            check_pipe_fields(object).map_err(|e| invalid(e.message()))?;
        }
        Some("create_pipe" | "reconnect_nozzle") => {}
        _ => {
            return Err(invalid(
                "expected create_branch, create_pipe or reconnect_nozzle",
            ))
        }
    }
    let payload =
        parse_project_payload(&doc, text, Some(target), path).map_err(|e| invalid(e.message()))?;
    let (action, user, comment) = match payload {
        ProjectPayload::CreateBranch {
            spec,
            user,
            comment,
            ..
        } => (ProjectConnection::CreateBranch { spec }, user, comment),
        ProjectPayload::CreatePipe {
            spec,
            additional,
            user,
            comment,
            ..
        } => (
            ProjectConnection::CreatePipe { spec, additional },
            user,
            comment,
        ),
        ProjectPayload::Reconnect {
            spec,
            user,
            comment,
            ..
        } => (ProjectConnection::ReconnectNozzle { spec }, user, comment),
        ProjectPayload::Batch { .. } => {
            return Err(invalid(
                "ordinary batches cannot be used as connection plans",
            ))
        }
    };
    Ok((
        action,
        user.unwrap_or_else(|| DEFAULT_USER.into()),
        comment.unwrap_or_else(|| "managed connection".into()),
    ))
}

fn execute(name: &str, mut args: impl Iterator<Item = String>) -> Result<Value, ProjectWriteError> {
    let accepted: &[&str] = match name {
        "project-connection-preview" => &[
            "--root",
            "--project",
            "--mdb",
            "--schema",
            "--target",
            "--state-dir",
            "--ops",
        ],
        "project-connection-copy" => &["--root", "--plan", "--output"],
        "project-connection-commit" => &["--root", "--plan", "--in-place"],
        _ => return Err(invalid("unknown project connection command")),
    };
    let mut opts = BTreeMap::new();
    while let Some(key) = args.next() {
        if !accepted.contains(&key.as_str()) || opts.contains_key(&key) {
            return Err(invalid(format!("unknown or repeated option {key}")));
        }
        let value = if key == "--in-place" {
            String::new()
        } else {
            args.next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or_else(|| invalid(format!("missing value for {key}")))?
        };
        opts.insert(key, value);
    }
    let get = |key: &str| {
        opts.get(key)
            .map(String::as_str)
            .ok_or_else(|| invalid(format!("missing {key}")))
    };
    for k in accepted {
        get(k)?;
    }
    let root = Path::new(get("--root")?);
    match name {
        "project-connection-preview" => {
            let cfg = ProjectOpenConfig::new(
                vec![root.into()],
                get("--project")?,
                get("--mdb")?,
                get("--schema")?,
            );
            let target = DesignTarget::parse(get("--target")?).map_err(invalid)?;
            let (op, user, comment) = parse(Path::new(get("--ops")?), &target)?;
            ProjectContext::preview_project_connection(
                &cfg,
                &target,
                &op,
                Path::new(get("--state-dir")?),
                &user,
                &comment,
            )
        }
        "project-connection-copy" => ProjectContext::export_project_connection_copy(
            root,
            Path::new(get("--plan")?),
            Path::new(get("--output")?),
        ),
        _ => ProjectContext::commit_project_connection(root, Path::new(get("--plan")?)),
    }
}

pub(super) fn command(name: &str, args: impl Iterator<Item = String>) -> ExitCode {
    let (result, code) = match execute(name, args) {
        Ok(v) => (v, 0),
        Err(ProjectWriteError::MoveUncertain { journal, reason }) => {
            let id = journal
                .parent()
                .and_then(Path::file_name)
                .and_then(|x| x.to_str());
            (
                json!({"status":"indeterminate","operation_id":id,"journal":journal,"reason":reason,"replay_allowed":false}),
                2,
            )
        }
        Err(e) => (
            json!({"status":"refused","reason":e.to_string(),"replay_allowed":false}),
            1,
        ),
    };
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{result:#}")
        .and_then(|()| out.flush())
        .is_err()
    {
        let _ = writeln!(std::io::stderr().lock(), "e3d-write result JSON: {result}");
        return ExitCode::from(2);
    }
    ExitCode::from(code)
}
