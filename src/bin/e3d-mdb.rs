//! `e3d-mdb`：看一个 E3D 项目由哪些库组成（[`e3d_io::mdb`]），结果打成 JSON。
//!
//! ```text
//! e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...
//! e3d-mdb mdbs --schema <schema 包目录> --sys <SYS 库文件>
//! e3d-mdb declare --schema <schema 包目录> --sys <SYS 库文件> <MDB 名>
//! e3d-mdb bind --schema <schema 包目录> --root <搜索根>... --project <项目码或目录名> [--name <元素名>]... <MDB 名>
//! ```
//!
//! `locate`：在搜索根里按 `<code>000` 找项目。给的名字先当项目码找，找不到再当项目目录名找。
//! `mdbs`：列出 SYS 库里全部 MDB。
//! `declare`：读 SYS 库里那个 MDB 的 `CURD` 声明（带 `/`，如 `/ALL`）。
//! `bind`：定位项目、读它 SYS 里的声明、把声明的库绑到文件，并核对每个文件头自报的库号；再列出 WORLD 下的
//! SITE（`SITE n of WORLD` 的 n），并按 `--name` 在设计库里找元素。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use e3d_io::mdb::{
    find_sys_file, locate_code, locate_project_folder, scan_roots, MdbBinding, MdbDeclaration,
    DEFAULT_ROOT_SCAN_TIMEOUT,
};
use e3d_io::SchemaPack;
use serde_json::{json, Value};

const USAGE: &str = "用法：
  e3d-mdb register --sys FILE --out NEW_SYS --schema DIR --from /ALL --name /E3DIO\n  e3d-mdb preflight --source FILE\n  e3d-mdb rebuild --source FILE --out FILE\n  e3d-mdb verify-rebuild --source FILE --out FILE\n  e3d-mdb locate --root <搜索根> [--root <搜索根>]... <项目码或项目目录名>...
  e3d-mdb mdbs --schema <schema 包目录> --sys <SYS 库文件>
  e3d-mdb declare --schema <schema 包目录> --sys <SYS 库文件> <MDB 名>
  e3d-mdb bind --schema <schema 包目录> --root <搜索根>... --project <项目码或目录名> [--name <元素名>]... <MDB 名>";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn fail(message: impl std::fmt::Display) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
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

fn millis(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// `--name value` 形式的参数与其余位置参数。同名参数可以重复。
struct Args {
    named: BTreeMap<String, Vec<String>>,
    positional: Vec<String>,
}

impl Args {
    fn parse(args: Vec<String>) -> Option<Self> {
        let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut positional = Vec::new();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.strip_prefix("--") {
                Some(name) => named
                    .entry(name.to_string())
                    .or_default()
                    .push(args.next()?),
                None => positional.push(arg),
            }
        }
        Some(Self { named, positional })
    }

    fn one(&self, name: &str) -> Option<&str> {
        match self.named.get(name).map(Vec::as_slice) {
            Some([value]) => Some(value.as_str()),
            _ => None,
        }
    }

    fn all(&self, name: &str) -> Vec<PathBuf> {
        self.named
            .get(name)
            .map(|values| values.iter().map(PathBuf::from).collect())
            .unwrap_or_default()
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let Some(rest) = Args::parse(args.collect()) else {
        return usage();
    };
    match command.as_deref() {
        Some("register") => register(rest),
        Some("preflight") => preflight(rest),
        Some("rebuild") => rebuild(rest, true),
        Some("verify-rebuild") => rebuild(rest, false),
        Some("locate") => locate(rest),
        Some("mdbs") => mdbs(rest),
        Some("declare") => declare(rest),
        Some("bind") => bind(rest),
        _ => usage(),
    }
}

fn schema(args: &Args) -> Result<SchemaPack, ExitCode> {
    let Some(dir) = args.one("schema") else {
        return Err(usage());
    };
    SchemaPack::open(dir).map_err(|error| fail(format!("schema {dir}: {error}")))
}

fn locate(args: Args) -> ExitCode {
    let roots = args.all("root");
    if roots.is_empty() || args.positional.is_empty() {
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
    let located: Vec<Value> = args
        .positional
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

fn mdbs(args: Args) -> ExitCode {
    let pack = match schema(&args) {
        Ok(pack) => pack,
        Err(code) => return code,
    };
    let Some(sys) = args.one("sys") else {
        return usage();
    };
    match MdbDeclaration::mdb_names(&pack, Path::new(sys)) {
        Ok(names) => {
            let names: Vec<Value> = names
                .iter()
                .map(|(element, name)| json!({ "element": element.to_string(), "name": name }))
                .collect();
            print(&json!({ "sys": sys, "mdbs": names }));
            ExitCode::SUCCESS
        }
        Err(error) => fail(error),
    }
}

fn declaration_json(declaration: &MdbDeclaration) -> Value {
    let mut by_styp: BTreeMap<String, usize> = BTreeMap::new();
    for database in &declaration.databases {
        let styp = database
            .styp
            .map_or_else(|| "unknown".to_string(), |styp| styp.to_string());
        *by_styp.entry(styp).or_default() += 1;
    }
    json!({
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
        "problems": declaration.problems,
    })
}

fn declare(args: Args) -> ExitCode {
    let pack = match schema(&args) {
        Ok(pack) => pack,
        Err(code) => return code,
    };
    let (Some(sys), [mdb]) = (args.one("sys"), args.positional.as_slice()) else {
        return usage();
    };
    let started = Instant::now();
    let declaration = match MdbDeclaration::read(&pack, Path::new(sys), mdb) {
        Ok(Some(declaration)) => declaration,
        Ok(None) => return fail(format!("{sys} 里没有名为 {mdb} 的 MDB")),
        Err(error) => return fail(error),
    };
    let elapsed_ms = millis(started);
    let databases: Vec<Value> = declaration
        .databases
        .iter()
        .map(|database| {
            json!({
                "curd_index": database.curd_index,
                "element": database.element.to_string(),
                "dbno": database.dbno,
                "file_number": database.file_number,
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
    let mut report = declaration_json(&declaration);
    report["elapsed_ms"] = json!(elapsed_ms);
    report["databases"] = json!(databases);
    print(&report);
    ExitCode::SUCCESS
}

fn bind(args: Args) -> ExitCode {
    let pack = match schema(&args) {
        Ok(pack) => pack,
        Err(code) => return code,
    };
    let roots = args.all("root");
    let (Some(project), [mdb], false) = (
        args.one("project"),
        args.positional.as_slice(),
        roots.is_empty(),
    ) else {
        return usage();
    };

    let started = Instant::now();
    let scans = scan_roots(&roots, DEFAULT_ROOT_SCAN_TIMEOUT);
    let location =
        match locate_code(&scans, project).or_else(|_| locate_project_folder(&scans, project)) {
            Ok(location) => location,
            Err(failure) => return fail(format!("项目 {project}：{failure}")),
        };
    if location.code.contains('+') {
        return fail(format!(
            "{} 里有几个项目代号（{}），请直接给代号",
            location.project_dir.display(),
            location.code
        ));
    }
    let Some(sys) = find_sys_file(&location.db_dirs, &location.code) else {
        return fail(format!(
            "{} 下没有 {}sys",
            paths(&location.db_dirs),
            location.code.to_ascii_lowercase()
        ));
    };
    let locate_ms = millis(started);

    let started = Instant::now();
    let declaration = match MdbDeclaration::read(&pack, &sys, mdb) {
        Ok(Some(declaration)) => declaration,
        Ok(None) => {
            let names = MdbDeclaration::mdb_names(&pack, &sys)
                .map(|names| {
                    names
                        .into_iter()
                        .map(|(_, name)| name)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_else(|error| format!("（列不出：{error}）"));
            return fail(format!(
                "{} 里没有名为 {mdb} 的 MDB；有的是：{names}",
                sys.display()
            ));
        }
        Err(error) => return fail(error),
    };
    let declare_ms = millis(started);

    let started = Instant::now();
    let binding = match MdbBinding::bind(&declaration, &location.code, &location.db_dirs, &scans) {
        Ok(binding) => binding,
        Err(error) => return fail(error),
    };
    let bind_ms = millis(started);

    let started = Instant::now();
    let mut header_mismatches = Vec::new();
    let databases: Vec<Value> = binding
        .databases
        .iter()
        .map(|bound| {
            let header = bound
                .path
                .as_deref()
                .map(|path| binding.database_mark_of(path));
            let matches = match &header {
                Some(Ok(dbno)) => Some(*dbno == bound.declared.dbno),
                _ => None,
            };
            if bound.path.is_some() && matches != Some(true) {
                header_mismatches.push(bound.declared.dbno);
            }
            json!({
                "dbno": bound.declared.dbno,
                "file_number": bound.declared.file_number,
                "styp": bound.declared.styp,
                "declared_project": bound.declared.project_code,
                "name": bound.declared.name,
                "project": bound.project,
                "path": bound.path.as_ref().map(|path| path.display().to_string()),
                "shadowed": paths(&bound.shadowed),
                "header_dbno": match &header {
                    Some(Ok(dbno)) => json!(dbno),
                    Some(Err(error)) => json!(error),
                    None => Value::Null,
                },
            })
        })
        .collect();
    let check_ms = millis(started);
    let (resolver, resolver_problems) = binding.resolver(&pack);
    let resolver_pins = resolver.dbnos().count();
    let opened = binding.open_db_set_with_resolver(&pack, resolver);

    let started = Instant::now();
    let names: Vec<Value> = args
        .named
        .get("name")
        .into_iter()
        .flatten()
        .map(|name| {
            let (hits, problems) = match &opened {
                Ok(set) => binding.find_named_in_set(set, name),
                Err(_) => binding.find_named(name),
            };
            let hits: Vec<String> = hits.iter().map(ToString::to_string).collect();
            json!({ "name": name, "hits": hits, "problems": problems })
        })
        .collect();
    let names_ms = millis(started);

    let started = Instant::now();
    let sites = match opened
        .map_err(|error| error.to_string())
        .and_then(|set| binding.site_roots(&set).map_err(|error| error.to_string()))
    {
        Ok(sites) => json!(sites
            .iter()
            .map(|site| json!({
                "ordinal": site.ordinal,
                "dbno": site.dbno,
                "site": site.site.to_string(),
                "name": site.name,
            }))
            .collect::<Vec<_>>()),
        Err(error) => json!({ "error": error }),
    };
    let sites_ms = millis(started);

    let projects: Vec<Value> = binding
        .projects
        .iter()
        .map(|project| json!({ "code": project.code, "db_dirs": paths(&project.db_dirs) }))
        .collect();
    let mut report = json!({
        "project": location.code,
        "project_dir": location.project_dir.display().to_string(),
        "declaration": declaration_json(&declaration),
        "projects": projects,
        "bound": binding.databases.len() - binding.unbound(),
        "unbound": binding.unbound(),
        "header_mismatches": header_mismatches,
        "dirs_scanned": binding.dirs_scanned,
        "entries": binding.entries,
        "problems": binding.problems,
        "resolver": { "pins": resolver_pins, "problems": resolver_problems },
        "design_databases": binding.design_databases().len(),
        "names": names,
        "sites": sites,
        "elapsed_ms": {
            "locate": locate_ms,
            "declare": declare_ms,
            "bind": bind_ms,
            "header_check": check_ms,
            "names": names_ms,
            "sites": sites_ms,
        },
    });
    report["databases"] = json!(databases);
    print(&report);
    let clean = binding.unbound() == 0
        && report["header_mismatches"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && report["resolver"]["problems"]
            .as_array()
            .is_some_and(Vec::is_empty);
    if !clean {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn preflight(args: Args) -> ExitCode {
    let Some(src) = args.one("source") else {
        return usage();
    };
    if args.named.len() != 1 || !args.positional.is_empty() {
        return usage();
    }
    match e3d_io::write::rebuild::preflight(Path::new(src)) {
        Ok(report) => {
            print(&report);
            ExitCode::SUCCESS
        }
        Err(err) => fail(err),
    }
}

fn rebuild(args: Args, write: bool) -> ExitCode {
    let (Some(src), Some(dst)) = (args.one("source"), args.one("out")) else {
        return usage();
    };
    if args.named.len() != 2 || !args.positional.is_empty() {
        return usage();
    }
    let action = if write {
        e3d_io::write::rebuild::rebuild
    } else {
        e3d_io::write::rebuild::verify
    };
    match action(Path::new(src), Path::new(dst)) {
        Ok(report) => {
            print(&report);
            ExitCode::SUCCESS
        }
        Err(err) => fail(err),
    }
}

fn register(args: Args) -> ExitCode {
    let (Some(src), Some(out), Some(from), Some(to)) = (
        args.one("sys"),
        args.one("out"),
        args.one("from"),
        args.one("name"),
    ) else {
        return usage();
    };
    if args.named.len() != 5 || !args.positional.is_empty() {
        return usage();
    }
    let pack = match schema(&args) {
        Ok(p) => p,
        Err(code) => return code,
    };
    match e3d_io::write::register_mdb::register(Path::new(src), Path::new(out), &pack, from, to) {
        Ok(report) => {
            print(&report);
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_commands_reject_duplicate_and_unexpected_arguments() {
        let parse =
            |args: &str| Args::parse(args.split_whitespace().map(String::from).collect()).unwrap();
        let usage = ExitCode::from(2);
        assert_eq!(preflight(parse("--source a --out b")), usage);
        assert_eq!(preflight(parse("--source a --source b")), usage);
        for write in [true, false] {
            assert_eq!(rebuild(parse("--source a --out b --out c"), write), usage);
            assert_eq!(rebuild(parse("--source a --out b extra"), write), usage);
        }
        assert_eq!(
            register(parse(
                "--sys a --out b --schema s --from /A --name /B --name /C"
            )),
            usage
        );
        assert_eq!(
            register(parse(
                "--sys a --out b --schema s --from /A --name /B --extra c"
            )),
            usage
        );
    }
}
