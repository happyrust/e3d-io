//! `e3d-mdb`：看一个 E3D 项目由哪些库组成（[`e3d_io::mdb`]），结果打成 JSON。
//!
//! ```text
//! e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...
//! e3d-mdb declare --schema <schema 包目录> --sys <SYS 库文件> <MDB 名>
//! ```
//!
//! `locate`：在搜索根里按 `<code>000` 找项目。给的名字先当项目码找，找不到再当项目目录名找。
//! `declare`：读 SYS 库里那个 MDB 的 `CURD` 声明（带 `/`，如 `/ALL`）。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use e3d_io::mdb::{
    locate_code, locate_project_folder, scan_roots, MdbDeclaration, DEFAULT_ROOT_SCAN_TIMEOUT,
};
use e3d_io::SchemaPack;
use serde_json::{json, Value};

const USAGE: &str = "用法：
  e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...
  e3d-mdb declare --schema <schema 包目录> --sys <SYS 库文件> <MDB 名>";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn paths(list: &[PathBuf]) -> Value {
    list.iter()
        .map(|path| json!(path.display().to_string()))
        .collect()
}

fn print(report: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(report).expect("JSON values always serialize")
    );
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let rest: Vec<String> = args.collect();
    match command.as_deref() {
        Some("locate") => locate(rest),
        Some("declare") => declare(rest),
        _ => usage(),
    }
}

fn locate(args: Vec<String>) -> ExitCode {
    let mut args = args.into_iter();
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
    print(&json!({ "roots": scanned, "located": located }));
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn declare(args: Vec<String>) -> ExitCode {
    let mut args = args.into_iter();
    let mut schema = None;
    let mut sys = None;
    let mut mdb = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--schema" => schema = args.next().map(PathBuf::from),
            "--sys" => sys = args.next().map(PathBuf::from),
            _ if mdb.is_none() => mdb = Some(arg),
            _ => return usage(),
        }
    }
    let (Some(schema), Some(sys), Some(mdb)) = (schema, sys, mdb) else {
        return usage();
    };
    let pack = match SchemaPack::open(&schema) {
        Ok(pack) => pack,
        Err(error) => {
            eprintln!("schema {}: {error}", schema.display());
            return ExitCode::FAILURE;
        }
    };

    let started = Instant::now();
    let declaration = match MdbDeclaration::read(&pack, &sys, &mdb) {
        Ok(Some(declaration)) => declaration,
        Ok(None) => {
            eprintln!("{} 里没有名为 {mdb} 的 MDB", sys.display());
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;

    let mut by_styp: BTreeMap<String, usize> = BTreeMap::new();
    for database in &declaration.databases {
        let styp = database
            .styp
            .map_or_else(|| "unknown".to_string(), |styp| styp.to_string());
        *by_styp.entry(styp).or_default() += 1;
    }
    let databases: Vec<Value> = declaration
        .databases
        .iter()
        .map(|database| {
            json!({
                "curd_index": database.curd_index,
                "element": database.element.to_string(),
                "dbno": database.dbno,
                "styp": database.styp,
                "project": database.project_code,
                "name": database.name,
                "via": database.via,
                "access": database.access.access,
                "reference_only": database.access.reference_only,
                "claim": database.access.claim,
                "writable": database.access.writable(),
            })
        })
        .collect();
    print(&json!({
        "sys": declaration.sys.display().to_string(),
        "sys_sesno": declaration.sys_sesno,
        "mdb": declaration.mdb,
        "root": declaration.root.to_string(),
        "named_matches": declaration.named_matches,
        "curd_entries": declaration.curd_entries,
        "dbset_entries": declaration.dbset_entries,
        "decoded": declaration.databases.len(),
        "undecoded": declaration.undecoded,
        "complete": declaration.complete(),
        "by_styp": by_styp,
        "elapsed_ms": elapsed_ms,
        "problems": declaration.problems,
        "databases": databases,
    }));
    ExitCode::SUCCESS
}
