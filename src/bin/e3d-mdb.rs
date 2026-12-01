//! `e3d-mdb`：看一个 E3D 项目由哪些库组成（[`e3d_io::mdb`]），结果打成 JSON。
//!
//! ```text
//! e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...
//! ```
//!
//! `locate`：在搜索根里按 `<code>000` 找项目。给的名字先当项目码找，找不到再当项目目录名找。

use std::path::PathBuf;
use std::process::ExitCode;

use e3d_io::mdb::{locate_code, locate_project_folder, scan_roots, DEFAULT_ROOT_SCAN_TIMEOUT};
use serde_json::{json, Value};

fn usage() -> ExitCode {
    eprintln!("用法：e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...");
    ExitCode::from(2)
}

fn paths(list: &[PathBuf]) -> Value {
    list.iter()
        .map(|path| json!(path.display().to_string()))
        .collect()
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("locate") {
        return usage();
    }
    let mut roots = Vec::new();
    let mut wanted = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--root" {
            match args.next() {
                Some(root) => roots.push(PathBuf::from(root)),
                None => return usage(),
            }
        } else {
            wanted.push(arg);
        }
    }
    if roots.is_empty() || wanted.is_empty() {
        return usage();
    }

    let scans = scan_roots(&roots, DEFAULT_ROOT_SCAN_TIMEOUT);
    let scanned: Vec<Value> = scans
        .iter()
        .map(|scan| {
            json!({
                "root": scan.root.display().to_string(),
                "reachable": scan.reachable,
                "problem": scan.problem,
                "codes": scan.codes_seen(),
                "skipped": scan.skipped,
                "elapsed_ms": scan.elapsed.as_millis() as u64,
            })
        })
        .collect();
    let mut failed = false;
    let located: Vec<Value> = wanted
        .iter()
        .map(|name| {
            match locate_code(&scans, name).or_else(|_| locate_project_folder(&scans, name)) {
                Ok(location) => json!({
                    "wanted": name,
                    "code": location.code,
                    "root": scans[location.root_index].root.display().to_string(),
                    "project_dir": location.project_dir.display().to_string(),
                    "db_dirs": paths(&location.db_dirs),
                    "shadowed": paths(&location.shadowed),
                    "problems": location.problems,
                }),
                Err(failure) => {
                    failed = true;
                    json!({ "wanted": name, "error": failure.to_string() })
                }
            }
        })
        .collect();
    let report = json!({ "roots": scanned, "located": located });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("JSON values always serialize")
    );
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
