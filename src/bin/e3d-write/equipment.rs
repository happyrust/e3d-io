use e3d_io::write::equipment;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(super) fn command(cmd: &str, args: impl Iterator<Item = String>) -> ExitCode {
    let result = run(cmd, args);
    let (code, message) = match result {
        Ok(body) => (0, body),
        Err((code, message)) => (
            code,
            json!({"status":if code==2{"indeterminate"}else{"refused"},"reason":message}),
        ),
    };
    println!("{message:#}");
    ExitCode::from(code)
}
fn run(cmd: &str, mut args: impl Iterator<Item = String>) -> Result<Value, (u8, String)> {
    let mut opts = HashMap::new();
    let allowed: &[&str] = match cmd {
        "equipment-preview" => &["--db", "--ops", "--schema", "--state-dir"],
        "equipment-commit" => &["--db", "--plan"],
        "equipment-snapshot" => &["--db", "--output"],
        "equipment-restore-copy" => &["--journal", "--output"],
        _ => return Err((2, "unknown equipment command".into())),
    };
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .ok_or_else(|| (2, format!("missing value for {flag}")))?;
        if !allowed.contains(&flag.as_str())
            || opts.insert(flag.clone(), PathBuf::from(value)).is_some()
        {
            return Err((2, format!("unknown or duplicate {flag}")));
        }
    }
    let get = |k: &str| -> Result<&Path, (u8, String)> {
        opts.get(k)
            .map(PathBuf::as_path)
            .ok_or_else(|| (2, format!("missing {k}")))
    };
    match cmd {
        "equipment-preview" => equipment::preview(
            get("--db")?,
            get("--ops")?,
            get("--schema")?,
            get("--state-dir")?,
        ),
        "equipment-commit" => equipment::commit(get("--db")?, get("--plan")?),
        "equipment-snapshot" => equipment::open_snapshot(get("--db")?, get("--output")?),
        _ => equipment::restore_copy(get("--journal")?, get("--output")?),
    }
    .map_err(|e| {
        (
            if matches!(e, equipment::Error::Recovery { .. }) {
                2
            } else {
                1
            },
            e.to_string(),
        )
    })
}
