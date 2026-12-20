//! Contract tests for equipment translation. The optional real project is
//! read-only. Publication tests run in the independent AMS acceptance runner.
use e3d_io::{
    mdb::DesignTarget,
    write::{PeerWritePolicy, ProjectContext, ProjectOpenConfig},
    RefNo,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn project(root: &Path) -> ProjectOpenConfig {
    ProjectOpenConfig::new(vec![root.into()], "AMS", "/ALL", "schema/e3d31")
}
fn target() -> DesignTarget {
    DesignTarget::RefNo(RefNo::new(24381, 57737))
}

#[test]
fn invalid_shift_and_session_refuse_without_creating_state() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let cfg = project(tmp.path());
    for v in [0., f64::NAN, f64::INFINITY, f64::MAX, 1e-9] {
        let e = ProjectContext::preview_equipment_move(&cfg, &target(), [0., 0., v], &state)
            .unwrap_err();
        assert!(e.to_string().contains("nonzero"), "{e}");
    }
    for (author, comment) in [
        ("", "ok"),
        ("a\n", "ok"),
        ("a", "\t"),
        (&"a".repeat(37), "ok"),
        ("a", &"b".repeat(633)),
    ] {
        let e = ProjectContext::preview_equipment_move_with_session(
            &cfg,
            &target(),
            [0., 0., 1.],
            &state,
            author,
            comment,
        )
        .unwrap_err();
        assert!(e.to_string().contains("session"), "{e}");
    }
    assert!(!state.exists());
}

#[test]
fn unsafe_project_options_never_reach_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    for option in 0..5 {
        let mut cfg = project(tmp.path());
        match option {
            0 => cfg.base_sesno = Some(1),
            1 => cfg.load_dictionary = false,
            2 => cfg.roots.push(tmp.path().into()),
            3 => cfg.peer_policy = PeerWritePolicy::AllowOneWay,
            _ => cfg.spatial = e3d_io::spatial::SpatialPolicy::Off,
        }
        let e = ProjectContext::preview_equipment_move(&cfg, &target(), [0., 0., 1.], &state)
            .unwrap_err();
        assert!(e.to_string().contains("mandatory"), "{e}");
    }
    assert!(!state.exists());
}

fn refuse(args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{:?}", out.stderr);
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["status"], "refused");
    assert_eq!(data["replay_allowed"], false);
    data
}

#[test]
fn commit_and_export_cannot_override_the_preview() {
    for arg in [
        "--user",
        "--delta-mm",
        "--project",
        "--schema",
        "--target",
        "--comment",
        "--root",
        "--force",
        "--allow-one-way",
    ] {
        for command in ["project-move-commit", "project-move-copy"] {
            let d = refuse(&[
                command,
                "--root",
                "none",
                "--plan",
                "none",
                arg,
                "inspect journal",
            ]);
            assert!(d["reason"].as_str().unwrap().contains("duplicate"));
        }
    }
    let data = refuse(&[
        "project-move-preview",
        "--root",
        "none",
        "--project",
        "AMS",
        "--mdb",
        "/ALL",
        "--target",
        "24381/57737",
        "--schema",
        "schema/e3d31",
        "--delta-mm",
        "1 2",
        "--state-dir",
        "none",
    ]);
    assert!(data["reason"].as_str().unwrap().contains("three numbers"));
}

#[test]
fn tamper_and_renaming_fail_before_project_io() {
    let tmp = tempfile::tempdir().unwrap();
    let plan = tmp.path().join("move-changed.json");
    fs::write(
        &plan,
        serde_json::to_vec(&json!({"format":"move-equipment/1"})).unwrap(),
    )
    .unwrap();
    let e = ProjectContext::commit_equipment_move(tmp.path(), &plan).unwrap_err();
    assert!(e.to_string().contains("renamed or changed"));
    let dst = tmp.path().join("out");
    assert!(ProjectContext::export_equipment_move_copy(tmp.path(), &plan, &dst).is_err());
    assert!(!dst.exists());
    assert!(!tmp.path().join("journal.jsonl").exists());
}

#[test]
#[ignore = "requires a complete isolated AMS+ACP+SCB with /IO-EQUIP-065/B1"]
fn fixture_exercises_head_tail_axial_two_elbows_and_length_boundary() {
    let root = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap());
    let tmp = tempfile::tempdir().unwrap();
    let cfg = project(&root);
    for (id, delta, count, which) in [
        (57737, [0., 0., 50.], 1, "tail"),
        (57646, [0., 0., 50.], 1, "head"),
        (57737, [0., 20., 50.], 2, "tail"),
        (57737, [99.80267284282716, 6.27905195293134, 0.], 0, "tail"),
        (57737, [0., 0., 1476.79], 1, "tail"),
    ] {
        let target = DesignTarget::RefNo(RefNo::new(24381, id));
        let preview =
            ProjectContext::preview_equipment_move(&cfg, &target, delta, tmp.path()).unwrap();
        assert_eq!(preview.databases, [7997, 8000]);
        let report = &preview.report["databases"];
        let link = &report[1]["branches"][0];
        assert_eq!(link["end"], which);
        assert_eq!(link["elbows"].as_array().unwrap().len(), count);
        assert_eq!(link["selection"].as_array().unwrap().len(), 5);
        assert_eq!(
            report[0]["equipment"]["nozzles"].as_array().unwrap().len(),
            8
        );
        assert_eq!(
            fs::read_dir(preview.path.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
        assert!(ProjectContext::commit_equipment_move(&root, &preview.path).is_err());
    }
    for z in [1476.8, 1476.81] {
        let err = ProjectContext::preview_equipment_move(&cfg, &target(), [0., 0., z], tmp.path())
            .unwrap_err();
        assert!(err.to_string().contains("requires > 100 mm"), "{err}");
    }
}
