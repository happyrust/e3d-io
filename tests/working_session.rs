use e3d_io::write::{SessionRequest, WorkError, WorkingSession};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
fn setup() -> (tempfile::TempDir, WorkingSession) {
    let dir = tempfile::tempdir().unwrap();
    let source = std::env::var_os("E3DIO_SAMPLES_AMS000")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(r"D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000")
        });
    let dest = dir.path().join("ams8000_0001");
    fs::copy(source.join("ams8000_0001"), &dest).unwrap();
    let s = WorkingSession::open(&dest, Path::new("schema/e3d31")).unwrap();
    (dir, s)
}
fn edit(v: &str) -> String {
    json!({"ops":[{"op":"set","refno":"24384/24776","attrs":{"DESC":v}}]}).to_string()
}
fn request() -> SessionRequest<'static> {
    SessionRequest {
        user: "test",
        comment: "local history",
        clock: None,
    }
}
#[test]
fn undo_redo_discard_and_marks_are_pure_and_cannot_cross_branches() {
    let (dir, mut work) = setup();
    let target = dir.path().join("ams8000_0001");
    let before = Sha256::digest(fs::read(&target).unwrap());
    assert!(!work.undo());
    let root = work.mark();
    work.append(&edit("one")).unwrap();
    let mark = work.mark();
    work.append(&edit("two")).unwrap();
    let abandoned = work.mark();
    assert!(work.undo());
    assert!(work.redo());
    work.restore(&mark).unwrap();
    assert!(work.append("garbage").is_err());
    assert!(work.redo());
    work.restore(&mark).unwrap();
    work.append(&edit("three")).unwrap();
    assert!(matches!(
        work.restore(&abandoned),
        Err(WorkError::InvalidMark)
    ));
    work.restore(&root).unwrap();
    assert_eq!(work.pending(), 0);
    assert!(work.redo());
    work.discard().unwrap();
    assert!(matches!(work.restore(&root), Err(WorkError::InvalidMark)));
    assert!(!work.redo());
    assert_eq!(Sha256::digest(fs::read(&target).unwrap()), before);
}

#[test]
fn preview_is_reversible_and_save_publishes_only_the_selected_prefix() {
    let (dir, mut work) = setup();
    let file = dir.path().join("ams8000_0001");
    let bytes = Sha256::digest(fs::read(&file).unwrap());
    let base = work.base_session();
    work.append(&edit("kept")).unwrap();
    let mark = work.mark();
    work.append(&edit("dropped")).unwrap();
    assert!(work.undo());
    assert_eq!(work.preview(&request()).unwrap(), base + 1);
    assert_eq!(Sha256::digest(fs::read(&file).unwrap()), bytes);
    let r = work.save(&request()).unwrap();
    assert_eq!(r.report.written.sesno, base + 1);
    assert_eq!(work.pending(), 0);
    assert!(!work.redo());
    assert!(matches!(work.restore(&mark), Err(WorkError::InvalidMark)));
    assert!(matches!(work.save(&request()), Err(WorkError::Empty)));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .arg("extract")
        .arg("--db")
        .arg(file)
        .args(["--refno", "24384/24776", "--schema", "schema/e3d31"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let desc = v["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "DESC")
        .unwrap();
    assert_eq!(desc["value"], "kept");
}

fn on_zone(v: &str) -> String {
    json!({"ops":[{"op":"set","refno":"24384/47","attrs":{"DESC":v}}]}).to_string()
}
fn description(p: &Path, id: &str) -> serde_json::Value {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["extract", "--db"])
        .arg(p)
        .args(["--refno", id, "--schema", "schema/e3d31"])
        .output()
        .unwrap();
    assert!(run.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    doc["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "DESC")
        .unwrap()["value"]
        .clone()
}
#[test]
fn partial_saves_retain_independent_edits_and_reject_overlap() {
    let (dir, mut tx) = setup();
    let path = dir.path().join("ams8000_0001");
    let orig = description(&path, "24384/47");
    let base = tx.base_session();
    let x = tx.append(&edit("first")).unwrap();
    let y = tx.append(&on_zone("second")).unwrap();
    let z = tx.append(&edit("third")).unwrap();
    let before = Sha256::digest(fs::read(&path).unwrap());
    assert!(tx.save_batches(&[x], &request()).is_err());
    assert!(tx.save_batches(&[x, x], &request()).is_err());
    assert!(tx.save_all_but(&[777], &request()).is_err());
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
    assert_eq!(tx.pending(), 3);
    tx.discard_batches(&[z]).unwrap();
    let r = tx.save_all_but(&[y], &request()).unwrap();
    assert_eq!(r.report.written.sesno, base + 1);
    assert_eq!(tx.pending_ids().collect::<Vec<_>>(), [y]);
    assert_eq!(description(&path, "24384/24776"), "first");
    assert_eq!(description(&path, "24384/47"), orig);
    tx.save_batches(&[y], &request()).unwrap();
    assert_eq!(description(&path, "24384/47"), "second");
    assert_eq!(tx.base_session(), base + 2);
    assert_eq!(tx.pending(), 0);
}

#[test]
fn partial_save_never_rebases_the_remainder_over_an_external_commit() {
    let (dir, mut tx) = setup();
    let path = dir.path().join("ams8000_0001");
    let chosen = tx.append(&edit("chosen")).unwrap();
    tx.append(&on_zone("pending")).unwrap();
    let mut external = WorkingSession::open(&path, Path::new("schema/e3d31")).unwrap();
    external.append(&on_zone("external")).unwrap();
    external.save(&request()).unwrap();
    let before = Sha256::digest(fs::read(&path).unwrap());
    assert!(tx.save_batches(&[chosen], &request()).is_err());
    assert_eq!(tx.pending(), 2);
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
    assert_eq!(description(&path, "24384/47"), "external");
}

#[test]
fn replacing_a_file_with_identical_bytes_invalidates_the_old_work_set() {
    let (dir, mut tx) = setup();
    let path = dir.path().join("ams8000_0001");
    tx.append(&edit("not for the replacement")).unwrap();
    let archived = dir.path().join("old.db");
    fs::rename(&path, &archived).unwrap();
    fs::copy(&archived, &path).unwrap();
    assert!(tx
        .save(&request())
        .unwrap_err()
        .to_string()
        .contains("identity"));
    assert_eq!(tx.pending(), 1);
    assert_eq!(fs::read(path).unwrap(), fs::read(archived).unwrap());
}
