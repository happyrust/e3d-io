//! A late one-way branch must invalidate a pending nozzle removal even when
//! the target database has no new session and CREF still reads as empty.
#[allow(dead_code)]
#[path = "common/project_write_fixture.rs"]
mod fixture;

use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{SessionRequest, Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::json;
use std::{fs, process::Command};

#[test]
fn external_one_way_connection_created_after_delete_was_staged_is_refused() {
    let dir = fixture::phase3_sandbox(&[
        "ams8000_0001",
        "amssys",
        "amscom",
        "ams7999_0001",
        "ams7997_0001",
        "ams5052_0001",
        "ams5053_0001",
    ])
    .0;
    let root = dir.path();
    let design = root.join("AvevaMarineSample/ams000");
    let equipment = design.join("ams7997_0001");
    let pipes = design.join("ams7999_0001");
    let nozzle = RefNo::new(24381, 57710);
    let original = fixture::file_sha256(&equipment);
    let previous = ReadOnlyEngine::open(&pipes).unwrap().session().sesno;
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut remove = Transaction::open_managed_at(
        &equipment,
        e3d_io::session::SessionSelector::Latest,
        &mut templates,
    )
    .unwrap();
    remove.bind_design_peer(7999, &pipes);
    remove.delete(nozzle).unwrap();
    let body = json!({"kind":"create_branch","name":"/LATE-INBOUND-ONLY",
        "head":{"mode":"connect_to","target":"24381/57710","ppoint":1,"write_peer_cref":false},
        "tail":{"mode":"explicit","pos":[12000.,9341.29,-4004.8],"dir":[-1.,0.,0.],"bore":65.,"con":"FBD"}});
    let ops = root.join("late.json");
    fs::write(&ops, body.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .args(["project-apply", "--root"])
        .arg(root)
        .args([
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            "24383/66458",
            "--schema",
            "schema/e3d31",
            "--ops",
        ])
        .arg(&ops)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        ReadOnlyEngine::open(&pipes).unwrap().session().sesno,
        previous + 1
    );
    assert_eq!(fixture::file_sha256(&equipment), original);
    let published = fixture::file_sha256(&pipes);
    let err = remove
        .commit(&SessionRequest {
            user: "test",
            comment: "must not delete",
            clock: None,
        })
        .unwrap_err();
    assert!(
        matches!(&err, TransactionError::Integrity{detail} if detail.contains("incoming") && detail.contains("HREF")),
        "{err}"
    );
    assert_eq!(fixture::file_sha256(&equipment), original);
    assert_eq!(fixture::file_sha256(&pipes), published);
    assert!(ReadOnlyEngine::open(&equipment)
        .unwrap()
        .find_element(nozzle)
        .unwrap()
        .is_some());
}
