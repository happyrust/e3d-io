//! Exercise the exact receipts used by CLI clients. A complete, independent
//! AMS/ACP/SCB project is needed for connection discovery across the MDB.
#[cfg(windows)]
use e3d_io::mdb::DesignTarget;
#[cfg(windows)]
use e3d_io::write::project::{verify_project_change, ProjectChange};
use e3d_io::write::ProjectContext;
#[cfg(windows)]
use e3d_io::write::ProjectOpenConfig;
#[cfg(windows)]
use e3d_io::RefNo;
use serde_json::Value;
use std::fs;
#[cfg(windows)]
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn unsafe_or_ambiguous_change_arguments_are_rejected_before_opening_the_project() {
    let dir = tempfile::tempdir().unwrap();
    for values in [
        &[
            "project-change-preview",
            "--action",
            "delete_pipe",
            "--root",
            "a",
            "--root",
            "b",
        ][..],
        &[
            "project-change-preview",
            "--action",
            "delete_pipe",
            "--root",
            "x",
            "--no-dictionary",
        ][..],
        &[
            "project-change-commit",
            "--root",
            "x",
            "--plan",
            "y",
            "--end",
            "tail",
        ][..],
        &[
            "project-change-copy",
            "--root",
            "x",
            "--plan",
            "y",
            "--output",
            "z",
            "--spatial",
            "off",
        ][..],
    ] {
        let response = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
            .current_dir(dir.path())
            .args(values)
            .output()
            .unwrap();
        assert_eq!(response.status.code(), Some(1));
        let v: Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(v["status"], "refused");
        assert_eq!(v["replay_allowed"], false);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn bad_or_forged_change_plans_cannot_create_a_journal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("change-wrong.json");
    fs::write(&path, b"{}").unwrap();
    assert!(ProjectContext::commit_project_change(dir.path(), &path).is_err());
    assert!(ProjectContext::export_project_change_copy(
        dir.path(),
        &path,
        &dir.path().join("copy")
    )
    .is_err());
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[test]
#[ignore = "requires an isolated and complete E3DIO_EQUIPMENT_MOVE_ROOT, Windows and space for the verified output copy"]
#[cfg(windows)]
fn disconnect_in_copy_then_delete_in_place() {
    let source = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap());
    let state = tempfile::tempdir().unwrap();
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
    let cfg = ProjectOpenConfig::new(vec![source.clone()], "AMS", "/ALL", &schema);
    let branch = DesignTarget::parse("/IO-EQUIP-065/B1").unwrap();
    let action = ProjectChange::DisconnectBranchEnd {
        head: true,
        expected_old: RefNo::new(24381, 57710),
    };
    let plan = ProjectContext::preview_project_change(&cfg, &branch, action, state.path()).unwrap();
    let receipt = Path::new(plan["plan"].as_str().unwrap());
    let target = state.path().join("published");
    let result = ProjectContext::export_project_change_copy(&source, receipt, &target).unwrap();
    let journal = Path::new(result["journal"].as_str().unwrap());
    assert_eq!(
        verify_project_change(&target, journal, &schema).unwrap()["status"],
        "verified"
    );
    let cfg = ProjectOpenConfig::new(vec![target.clone()], "AMS", "/ALL", &schema);
    let pipe = DesignTarget::parse("/IO-EQUIP-065").unwrap();
    let plan = ProjectContext::preview_project_change(
        &cfg,
        &pipe,
        ProjectChange::DeletePipe,
        state.path(),
    )
    .unwrap();
    let receipt = Path::new(plan["plan"].as_str().unwrap());
    let result = ProjectContext::commit_project_change(&target, receipt).unwrap();
    let journal = Path::new(result["journal"].as_str().unwrap());
    assert_eq!(
        verify_project_change(&target, journal, &schema).unwrap()["status"],
        "verified"
    );
    assert!(ProjectContext::commit_project_change(&target, receipt).is_err());
    let live = ProjectContext::open(&cfg).unwrap();
    assert!(live.resolve_target(&pipe).is_err());
    assert!(live.resolve_target(&branch).is_err());
    for id in [57710, 57801] {
        assert!(live
            .db_set
            .element(RefNo::new(24381, id))
            .get_ref("CREF")
            .unwrap()
            .is_none());
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires the isolated complete AMS project and private writable space"]
fn equipment_multi_move_is_explicit_and_recovers_both_databases() {
    use e3d_io::write::project::verify_equipment_move;
    let source = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap());
    let state = tempfile::tempdir().unwrap();
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
    let target = state.path().join("disposable");
    fn copy_tree(source: &Path, dest: &Path) {
        assert!(source.symlink_metadata().unwrap().is_dir());
        fs::create_dir(dest).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let child = entry.unwrap();
            let dst = dest.join(child.file_name());
            let ty = child.file_type().unwrap();
            if ty.is_dir() {
                copy_tree(&child.path(), &dst)
            } else {
                assert!(ty.is_file());
                fs::copy(child.path(), dst).unwrap();
            }
        }
    }
    copy_tree(&source, &target);
    let cfg = ProjectOpenConfig::new(vec![target.clone()], "AMS", "/ALL", &schema);
    let id = DesignTarget::RefNo(RefNo::new(24381, 57737));
    let plan =
        ProjectContext::preview_equipment_move(&cfg, &id, [0., 0., 50.], state.path()).unwrap();
    assert!(ProjectContext::commit_equipment_move(&target, &plan.path).is_err());
    let r = ProjectContext::commit_equipment_move_across_databases(&target, &plan.path).unwrap();
    assert_eq!(r["status"], "verified");
    let journal = Path::new(r["journal"].as_str().unwrap());
    let valid = verify_equipment_move(&target, journal, Some(&schema)).unwrap();
    assert_eq!(valid["status"], "verified");
    assert_eq!(r["databases"].as_array().unwrap().len(), 2);
    assert!(ProjectContext::commit_equipment_move_across_databases(&target, &plan.path).is_err());
}
