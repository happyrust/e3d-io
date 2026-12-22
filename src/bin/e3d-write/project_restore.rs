use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

pub(super) fn command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut run = || -> Result<serde_json::Value, (String, bool)> {
        let invalid = |msg: String| (msg, false);
        let mut options = BTreeMap::new();
        let mut full = false;
        while let Some(flag) = args.next() {
            if flag == "--full-project" && !full {
                full = true;
                continue;
            }
            if !matches!(
                flag.as_str(),
                "--root" | "--schema" | "--journal" | "--output"
            ) || options.contains_key(&flag)
            {
                return Err(invalid(format!("unexpected or repeated option {flag}")));
            }
            let value = args
                .next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or_else(|| invalid(format!("missing {flag} value")))?;
            options.insert(flag, value);
        }
        let get = |k: &str| {
            options
                .get(k)
                .map(Path::new)
                .ok_or_else(|| invalid(format!("missing {k}")))
        };
        let restore = if full {
            e3d_io::write::project::restore_project_copy
        } else {
            e3d_io::write::project::restore_project_backups
        };
        restore(
            get("--root")?,
            get("--journal")?,
            get("--schema")?,
            get("--output")?,
        )
        .map_err(|e| {
            let uncertain = matches!(e, e3d_io::write::ProjectWriteError::MoveUncertain { .. });
            (e.to_string(), uncertain)
        })
    };
    match run() {
        Ok(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Err((e, uncertain)) => {
            let status = if uncertain {
                "indeterminate"
            } else {
                "refused"
            };
            println!(
                "{}",
                serde_json::json!({"status":status,"reason":e,"replay_allowed":false})
            );
            if uncertain {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
