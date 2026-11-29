//! `e3d-descriptor spamap-check --catalogue`
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 6.5, requirements
//! 4.1, 4.2 and 4.12).
//!
//! The binary is run for real, because what is being held is what a script
//! sees:
//!
//! * the branch section exists with its five items and the unreachable count,
//!   and the fields a run without `--catalogue` prints are exactly the ones
//!   `db448d8` printed — the branch section is the only addition;
//! * a catalogue database is byte-for-byte unchanged by a run (length and
//!   content, before and after);
//! * each of the three bad paths — absent, unreadable, not a database — exits
//!   non-zero and prints no report at all;
//! * the same arguments twice print byte-identical standard output.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use common::catalogue::{AMS_DIR, CATALOGUE_DBS};
use common::write_fixture::SNAPSHOT_DIR;

const EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");

/// The fields `spamap-check` printed per database at `db448d8`, before
/// `--catalogue` existed. A run without the flag must print exactly these plus
/// `branch`.
const BASELINE_FIELDS: &[&str] = &[
    "authored_elements",
    "built_in_aabb",
    "coverage",
    "entries",
    "entries_k",
    "excluded_elements",
    "flags",
    "key0",
    "path",
    "refno",
    "sesno",
    "unreadable_records",
];

/// The branch section's own fields (requirement 4.9).
const BRANCH_FIELDS: &[&str] =
    &["catalogue_unreachable", "entries_k", "head", "member_built_in", "member_given", "tube"];

/// The pinned design database: a copy nothing writes to.
fn design_path() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from(common::corpus::AMS8000)
    }
}

fn schema_pack() -> String {
    common::SCHEMA_PACK.to_owned()
}

fn catalogue_paths() -> Vec<PathBuf> {
    CATALOGUE_DBS.iter().map(|name| Path::new(AMS_DIR).join(name)).collect()
}

fn run(args: &[String]) -> std::process::Output {
    Command::new(EXE).args(args).output().expect("the binary runs")
}

fn base_args(db: &Path) -> Vec<String> {
    vec![
        "spamap-check".into(),
        "--input".into(),
        db.to_string_lossy().into_owned(),
        "--schema".into(),
        schema_pack(),
        "--rules".into(),
        "confirmed".into(),
    ]
}

/// Every file of a catalogue database and its siblings, by name, with length
/// and bytes: a run that wrote anything shows up here.
fn snapshot(paths: &[PathBuf]) -> Vec<(String, u64, Vec<u8>)> {
    let mut out = Vec::new();
    for path in paths {
        let bytes = fs::read(path).expect("the catalogue file reads");
        out.push((path.to_string_lossy().into_owned(), bytes.len() as u64, bytes));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn without_catalogue_the_fields_are_the_ones_db448d8_printed() {
    let db = design_path();
    if common::missing(&[&db.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
        return;
    }
    let result = run(&base_args(&db));
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).expect("the output is JSON");
    let database = &report["databases"][0];
    let printed: BTreeSet<String> =
        database.as_object().expect("a database report is an object").keys().cloned().collect();

    let expected: BTreeSet<String> =
        BASELINE_FIELDS.iter().map(|field| (*field).to_owned()).chain(std::iter::once("branch".to_owned())).collect();
    assert_eq!(printed, expected, "without --catalogue the only addition to db448d8's fields is the branch section");

    // Requirement 4.9 and `design.md`: with no catalogue every branch item
    // waits, and says why.
    let branch = &database["branch"];
    let branch_fields: BTreeSet<String> =
        branch.as_object().expect("the branch section is an object").keys().cloned().collect();
    assert_eq!(branch_fields, BRANCH_FIELDS.iter().map(|field| (*field).to_owned()).collect());
    for item in ["entries_k", "tube", "head", "member_built_in", "member_given"] {
        let item = &branch[item];
        assert_eq!(item["agree"], 0, "{item}: nothing agrees without a catalogue");
        assert_eq!(
            item["agree"].as_u64().unwrap() + item["waiting"].as_u64().unwrap(),
            item["total"].as_u64().unwrap(),
            "every branch case waits"
        );
        assert_eq!(item["counterexamples"], 0, "nothing is a counterexample without a catalogue");
    }
    assert!(branch["entries_k"]["total"].as_u64().unwrap() > 0, "the pinned database holds Branch_Owners");
    assert_eq!(branch["catalogue_unreachable"]["count"], 0);
}

#[test]
fn with_catalogue_the_branch_section_counts_its_five_items() {
    let db = design_path();
    let catalogues = catalogue_paths();
    let mut paths: Vec<String> = vec![db.to_string_lossy().into_owned()];
    paths.extend(catalogues.iter().map(|path| path.to_string_lossy().into_owned()));
    paths.push(common::ATTLIB.to_owned());
    paths.push(common::DESVIR.to_owned());
    let borrowed: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }
    let mut args = base_args(&db);
    for catalogue in &catalogues {
        args.push("--catalogue".into());
        args.push(catalogue.to_string_lossy().into_owned());
    }
    let result = run(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).expect("the output is JSON");
    let branch = &report["databases"][0]["branch"];

    // Requirement 4.9: five items, each with agree / total / waiting, its
    // counterexamples and their count, and the unreachable count with its
    // first hundred.
    for name in ["entries_k", "tube", "head", "member_built_in", "member_given"] {
        let item = &branch[name];
        for field in ["agree", "total", "waiting", "counterexamples", "misses"] {
            assert!(item.get(field).is_some(), "{name} has {field}");
        }
        // VAL-READ-009's CLI half and Property 12's first clause: the total is
        // the sum of its three parts, read straight off the report.
        assert_eq!(
            item["agree"].as_u64().unwrap()
                + item["waiting"].as_u64().unwrap()
                + item["counterexamples"].as_u64().unwrap(),
            item["total"].as_u64().unwrap(),
            "{name}: agree + waiting + counterexamples = total"
        );
        assert_eq!(
            item["counterexamples"].as_u64().unwrap(),
            item["misses"].as_array().unwrap().len() as u64,
            "{name}: every counterexample is listed, up to the cap of 100"
        );
    }
    let unreachable = &branch["catalogue_unreachable"];
    assert!(unreachable["count"].is_u64(), "the unreachable count is a number");
    assert!(unreachable["first"].is_array(), "the first hundred are listed");
    for element in unreachable["first"].as_array().unwrap() {
        assert!(element["refno"].is_string(), "each unreachable element names its refno");
        assert!(element["attrs"].is_array(), "each names the attribute that broke");
    }

    // VAL-READ-009's CLI half: the five items are there, and each one's total
    // is the sum of its parts. The branch totals are the tree's elements, so
    // the entries_k total is the members plus the owners.
    let entries_k = branch["entries_k"]["total"].as_u64().unwrap();
    let tube = branch["tube"]["total"].as_u64().unwrap();
    let head = branch["head"]["total"].as_u64().unwrap();
    assert_eq!(entries_k, tube + head, "one entries_k case per element, tube and head apart");
    assert_eq!(
        branch["member_built_in"]["total"].as_u64().unwrap() + branch["member_given"]["total"].as_u64().unwrap(),
        tube,
        "every member is in exactly one of the two member items"
    );
}

#[test]
fn a_run_leaves_every_catalogue_file_byte_for_byte_unchanged() {
    let db = design_path();
    let catalogues = catalogue_paths();
    let mut paths: Vec<String> = vec![db.to_string_lossy().into_owned()];
    paths.extend(catalogues.iter().map(|path| path.to_string_lossy().into_owned()));
    paths.push(common::ATTLIB.to_owned());
    paths.push(common::DESVIR.to_owned());
    let borrowed: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }
    let before = snapshot(&catalogues);
    let mut args = base_args(&db);
    for catalogue in &catalogues {
        args.push("--catalogue".into());
        args.push(catalogue.to_string_lossy().into_owned());
    }
    let result = run(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let after = snapshot(&catalogues);
    assert_eq!(
        before.iter().map(|(path, length, _)| (path.clone(), *length)).collect::<Vec<_>>(),
        after.iter().map(|(path, length, _)| (path.clone(), *length)).collect::<Vec<_>>(),
        "requirement 4.1: the lengths are unchanged"
    );
    for ((path, _, was), (_, _, is)) in before.iter().zip(after.iter()) {
        assert_eq!(was, is, "{path}: the bytes are unchanged");
    }
}

#[test]
fn the_three_bad_paths_exit_non_zero_and_print_no_report() {
    let db = design_path();
    if common::missing(&[&db.to_string_lossy(), common::ATTLIB, common::DESVIR]) {
        return;
    }
    let temp = tempfile::tempdir().expect("a temp directory");
    let absent = temp.path().join("no-such-catalogue_0001");
    let not_a_database = temp.path().join("not-a-database_0001");
    fs::write(&not_a_database, b"this is not a dabacon file").expect("write the decoy");

    // An unreadable path: a directory where a file is expected. `CatalogueSource`
    // opens it read-only and the open fails, which is the "cannot read" case a
    // caller can reach without changing a file's permissions.
    let unreadable = temp.path().join("a-directory_0001");
    fs::create_dir(&unreadable).expect("make the directory");

    for (what, path) in [("absent", &absent), ("unreadable", &unreadable), ("not a database", &not_a_database)] {
        let mut args = base_args(&db);
        args.push("--catalogue".into());
        args.push(path.to_string_lossy().into_owned());
        let result = run(&args);
        assert!(!result.status.success(), "{what}: a catalogue that will not mount must end the run non-zero");
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.trim().is_empty(), "{what}: no report is printed, got {stdout}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(path.to_string_lossy().as_ref()), "{what}: the message names the path: {stderr}");
        assert!(!stderr.contains("\"databases\""), "{what}: the message is not a report: {stderr}");
    }
}

#[test]
fn the_same_arguments_twice_print_the_same_bytes() {
    let db = design_path();
    let catalogues = catalogue_paths();
    let mut paths: Vec<String> = vec![db.to_string_lossy().into_owned()];
    paths.extend(catalogues.iter().map(|path| path.to_string_lossy().into_owned()));
    paths.push(common::ATTLIB.to_owned());
    paths.push(common::DESVIR.to_owned());
    let borrowed: Vec<&str> = paths.iter().map(String::as_str).collect();
    if common::missing(&borrowed) {
        return;
    }
    let mut args = base_args(&db);
    for catalogue in &catalogues {
        args.push("--catalogue".into());
        args.push(catalogue.to_string_lossy().into_owned());
    }
    let first = run(&args);
    let second = run(&args);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(
        first.stdout, second.stdout,
        "requirement 4.12: the same commit, the same arguments, byte-identical output"
    );
    // Nothing in the output is a timestamp or an absolute temp path.
    let text = String::from_utf8_lossy(&first.stdout);
    assert!(!text.contains("timestamp"), "no timestamp in the report");
}

#[test]
fn the_usage_line_names_the_catalogue_flag() {
    let result = Command::new(EXE).args(["spamap-check", "--help"]).output().unwrap();
    // `spamap-check --help` is not a subcommand of its own: the usage text is
    // what a caller sees, and it must spell the new flag.
    let text = String::from_utf8_lossy(&result.stdout).into_owned() + &String::from_utf8_lossy(&result.stderr);
    let usage = Command::new(EXE).output().unwrap();
    let usage_text = String::from_utf8_lossy(&usage.stderr).into_owned() + &String::from_utf8_lossy(&usage.stdout);
    let combined = format!("{text}{usage_text}");
    assert!(
        combined.contains("spamap-check --input FILE_OR_DIR") && combined.contains("[--catalogue PATH ...]"),
        "the usage names --catalogue: {combined}"
    );
}
