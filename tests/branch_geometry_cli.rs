//! `e3d-descriptor branch-geometry`
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 4.6, requirement 2.8
//! and 2.9).
//!
//! The subcommand is the read side's own door: a caller names a design
//! database, a session, one Branch_Element and the catalogue databases, and
//! gets the element's P points (a member) or its Tube_Segment sequence and
//! walk order (a Branch_Owner) as JSON. What is checked here is what a caller
//! depends on:
//!
//! * the subcommand exists and says how it is called, and so does every
//!   subcommand that was there before it;
//! * a call that is missing an argument prints that usage and exits non-zero,
//!   so a script cannot mistake "I was called wrong" for "nothing to report";
//! * a real member of the pinned database answers its P points, each direction
//!   a unit vector, and the JSON parses;
//! * the commands that were there before it report the same fields.
//!
//! Nothing here copies a database: the design side is opened through
//! `ReadState` and the catalogues through `CatalogueSource`, both read-only.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use e3d_io::refno::RefNo;
use e3d_io::spatial::SpatialState;
use serde_json::Value;

use common::catalogue::{self, PinnedMember};
use common::write_fixture::SNAPSHOT_DIR;

const EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");

/// The pinned design database the corpus checks read.
fn design_path() -> PathBuf {
    let pinned = Path::new(SNAPSHOT_DIR).join("ams8000_0001");
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from(common::corpus::AMS8000)
    }
}

/// The schema pack this checkout ships: the default a caller who names none
/// gets, and the one the catalogue mounts read their templates from.
fn schema_pack() -> String {
    common::SCHEMA_PACK.to_owned()
}

/// The catalogue files the branch read side is checked against, or `None`
/// after reporting the skip.
fn catalogue_paths() -> Option<Vec<PathBuf>> {
    catalogue::catalogue_paths()
}

/// A member of the pinned database whose whole point set this reader knows how
/// to work out, so the test measures the command rather than one point noun's
/// absence.
fn pinned_member(
    state: &e3d_io::spatial::state::ReadState,
    source: &e3d_io::spatial::branch::catalogue::CatalogueSource,
) -> Option<PinnedMember> {
    let mounted: Vec<u32> = source.mounts().iter().map(|mount| mount.dbno).collect();
    catalogue::pinned_member(state, source, |_, _, spec| {
        if !mounted.contains(&spec.dbno()) {
            return false;
        }
        let (_, nouns) = catalogue::point_set(source, spec);
        !nouns.is_empty()
            && nouns
                .iter()
                .all(|noun| matches!(noun.as_str(), "PTCA" | "PTAX" | "PTMI"))
    })
}

#[test]
fn help_prints_the_subcommand_and_every_existing_one() {
    let result = Command::new(EXE)
        .args(["branch-geometry", "--help"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8_lossy(&result.stdout);

    assert!(
        text.contains("e3d-descriptor branch-geometry --db PATH"),
        "the subcommand's own usage line is in the text: {text}"
    );
    assert!(
        text.contains("--catalogue PATH"),
        "the usage names the catalogue flag: {text}"
    );
    // The commands that were there before this one keep their usage lines:
    // a caller's script reads this text.
    for line in [
        "e3d-descriptor sessions --db PATH",
        "e3d-descriptor spamap-census --input FILE_OR_DIR",
        "e3d-descriptor spamap-check --input FILE_OR_DIR",
        "e3d-descriptor world-frame --db PATH",
        "e3d-descriptor project-dab-tags --project-root PATH",
        "e3d-descriptor diff --db PATH",
        "e3d-descriptor describe --desvir PATH",
        "e3d-descriptor extract --db PATH",
        "e3d-descriptor list-uda --db PATH",
        "e3d-descriptor compile-metadata --template-dir PATH",
        "e3d-descriptor emit-attr-info --template-dir PATH",
        "e3d-descriptor emit-uda-table --attlib PATH",
    ] {
        assert!(text.contains(line), "usage lost {line:?}");
    }
}

#[test]
fn missing_arguments_print_usage_and_exit_non_zero() {
    let db = design_path().to_string_lossy().into_owned();
    let pack = schema_pack();
    let cases: Vec<Vec<String>> = vec![
        // Nothing at all.
        vec![],
        // No --refno.
        vec![
            "--db".into(),
            db.clone(),
            "--catalogue".into(),
            pack.clone(),
        ],
        // No --catalogue: a catalogue reference can never resolve, so the
        // call is refused rather than answered with every member unreachable.
        vec!["--db".into(), db.clone(), "--refno".into(), "0/0".into()],
        // No --db.
        vec!["--refno".into(), "0/0".into(), "--catalogue".into(), pack],
    ];
    for args in cases {
        let mut command = Command::new(EXE);
        command.arg("branch-geometry").args(&args);
        let result = command.output().unwrap();
        assert!(
            !result.status.success(),
            "{args:?}: a call missing an argument must not succeed"
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains("e3d-descriptor branch-geometry --db PATH"),
            "{args:?}: the usage is printed, got {stderr}"
        );
        assert!(
            result.stdout.is_empty(),
            "{args:?}: nothing is reported on stdout, got {}",
            String::from_utf8_lossy(&result.stdout)
        );
    }
}

#[test]
fn a_real_branch_member_answers_its_p_points() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let Some(pinned) = pinned_member(&state, &source) else {
        panic!("the pinned database indexes a Branch_Member whose spec resolves");
    };
    let Some(paths) = catalogue_paths() else {
        return;
    };

    let mut command = Command::new(EXE);
    command
        .args(["branch-geometry", "--db"])
        .arg(design_path())
        .args(["--session", &catalogue::PINNED_SESSION.to_string()])
        .args(["--refno", &pinned.member.to_string()])
        .args(["--schema", &schema_pack()])
        .args(["--rules", "confirmed"]);
    for path in &paths {
        command.arg("--catalogue").arg(path);
    }
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let report: Value = serde_json::from_slice(&result.stdout).expect("the report parses as JSON");
    assert_eq!(report["refno"], json_string(pinned.member));
    assert_eq!(report["role"], "member");
    assert_eq!(report["sesno"], catalogue::PINNED_SESSION);
    assert_eq!(report["rules"], "confirmed");
    let catalogues = report["catalogues"]
        .as_array()
        .expect("catalogues is a list");
    assert_eq!(catalogues.len(), paths.len(), "every mount is reported");

    let points = report["p_points"].as_array().expect("p_points is a list");
    assert!(
        !points.is_empty(),
        "{}: the point set answers at least one point",
        pinned.member
    );
    for point in points {
        let direction = point["direction"]
            .as_array()
            .expect("direction is a triple");
        assert_eq!(direction.len(), 3);
        let length: f64 = direction
            .iter()
            .map(|axis| axis.as_f64().expect("a direction axis is a number").powi(2))
            .sum::<f64>()
            .sqrt();
        assert!(
            (length - 1.0).abs() <= 1e-6,
            "{}: |{length} − 1| > 1e-6",
            pinned.member
        );
        assert_eq!(
            point["position_mm"].as_array().map(Vec::len),
            Some(3),
            "a position is a triple in millimetres"
        );
        assert!(
            point["catalogue"].is_string(),
            "the point names its element"
        );
        assert!(point["number"].is_i64(), "the point names its NUMB");
        assert!(point["bore_mm"].is_number(), "the point carries its bore");
    }

    // Same input, same answer: the read side is stateless (requirement 2.1).
    let mut again = Command::new(EXE);
    again
        .args(["branch-geometry", "--db"])
        .arg(design_path())
        .args(["--session", &catalogue::PINNED_SESSION.to_string()])
        .args(["--refno", &pinned.member.to_string()])
        .args(["--schema", &schema_pack()])
        .args(["--rules", "confirmed"]);
    for path in &paths {
        again.arg("--catalogue").arg(path);
    }
    let second = again.output().unwrap();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(
        second.stdout, result.stdout,
        "two runs over the same input print the same bytes"
    );
}

#[test]
fn a_branch_owner_answers_its_walk_order() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(source) = catalogue::source() else {
        return;
    };
    let Some(pinned) = pinned_member(&state, &source) else {
        panic!("the pinned database indexes a Branch_Member whose spec resolves");
    };
    let Some(paths) = catalogue_paths() else {
        return;
    };

    let mut command = Command::new(EXE);
    command
        .args(["branch-geometry", "--db"])
        .arg(design_path())
        .args(["--session", &catalogue::PINNED_SESSION.to_string()])
        .args(["--refno", &pinned.owner.to_string()])
        .args(["--rules", "confirmed"]);
    for path in &paths {
        command.arg("--catalogue").arg(path);
    }
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let report: Value = serde_json::from_slice(&result.stdout).expect("the report parses as JSON");
    assert_eq!(report["role"], "owner");
    let elements = report["elements"].as_array().expect("elements is a list");
    assert!(!elements.is_empty(), "a tree has at least its head tube");
    // The order is MPBXBR's: the members from the last to the first, then the
    // owner's head tube.
    let last = elements.last().unwrap();
    assert_eq!(last["entry"], "head");
    assert_eq!(last["refno"], json_string(pinned.owner));
    assert_eq!(last["k"], 1);
    for element in &elements[..elements.len() - 1] {
        assert_eq!(element["entry"], "tube");
        assert_eq!(element["k"], 1);
    }
    // No branch rule is confirmed yet, so the segments are refused with the
    // rules that would answer them, not guessed at.
    if report["segments"].is_null() {
        let pending = report["needs_unconfirmed"]
            .as_array()
            .expect("a refusal names the rules");
        assert!(
            pending.iter().any(|rule| rule == "spamap.branch.walk"),
            "the walk rule is named: {pending:?}"
        );
    } else {
        assert_eq!(
            report["segments"].as_array().map(Vec::len),
            Some(elements.len()),
            "one segment per element in walk order"
        );
    }
}

#[test]
fn an_element_that_is_neither_role_is_refused() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let Some(paths) = catalogue_paths() else {
        return;
    };
    // The owner chain's top, which is neither a Branch_Member nor a
    // Branch_Owner.
    let world = RefNo::new(16192, 0);
    assert!(
        state.noun(world).is_some(),
        "the pinned database holds the WORLD"
    );
    assert!(
        !e3d_io::spatial::rules::records_its_members(state.noun(world).unwrap()),
        "the WORLD is not a Branch_Owner"
    );

    let mut command = Command::new(EXE);
    command
        .args(["branch-geometry", "--db"])
        .arg(design_path())
        .args(["--session", &catalogue::PINNED_SESSION.to_string()])
        .args(["--refno", &world.to_string()]);
    for path in &paths {
        command.arg("--catalogue").arg(path);
    }
    let result = command.output().unwrap();
    assert!(!result.status.success(), "a refusal is not a report");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("not a Branch_Member"),
        "the refusal says which role it is not: {stderr}"
    );
    assert!(result.stdout.is_empty(), "no partial answer on stdout");
}

#[test]
fn the_commands_that_were_here_before_report_the_same_fields() {
    let Some(state) = catalogue::pinned_state() else {
        return;
    };
    let _ = state;
    let result = Command::new(EXE)
        .args(["sessions", "--db"])
        .arg(design_path())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let mut keys: Vec<&str> = report
        .as_object()
        .expect("the report is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["db", "db_num", "db_type", "newest", "oldest", "retained", "sessions"],
        "sessions reports the same field set"
    );
}

/// A refno as the report spells it: `WORD0/WORD1`.
fn json_string(refno: RefNo) -> Value {
    Value::String(refno.to_string())
}
