use e3d_attlib::db1_hash;
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{
    create_database, rebuild, CreateRequest, SessionClock, SessionRequest, SpatialPolicy,
    Transaction,
};
use e3d_io::ReadOnlyEngine;
use std::fs;
use std::path::Path;
use std::process::Command;

fn fixture(path: &Path) {
    let now = SessionClock::now(0);
    create_database(
        path,
        &CreateRequest {
            db_type: "DESI",
            dbno: 7998,
            page_size: PageSize::from_header_words(512).unwrap(),
            format: 1,
            sub_type: 1,
            user: "test",
            creation_info: "test",
            created: now,
            initial_elements: now,
        },
    )
    .unwrap();
    let mut templates = TemplateProvider::open(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat"),
        None,
    )
    .unwrap();
    let mut tx = Transaction::open(path, &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let w = tx.world().unwrap().unwrap();
    let site = tx
        .insert(w, db1_hash("SITE"), Some("/RECOVER"), |draft, _| {
            draft.set_int_array_hunk(db1_hash("ARRAY"), &(0..1800).collect::<Vec<i32>>())?;
            Ok(())
        })
        .unwrap();
    tx.insert(site, db1_hash("ZONE"), Some("/UNIT"), |_, _| Ok(()))
        .unwrap();
    tx.commit(&SessionRequest {
        user: "test",
        comment: "unit",
        clock: None,
    })
    .unwrap();
}

#[test]
fn fresh_database_keeps_name_hierarchy_and_hunk_and_can_be_edited() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source");
    let out = dir.path().join("new");
    fixture(&src);
    let before = fs::read(&src).unwrap();
    let report = rebuild::rebuild(&src, &out).unwrap();
    assert_eq!(report["inventory"]["hunks"], 1);
    assert_eq!(report["inventory"]["records"], 4);
    assert_eq!(report["source_session"], 3);
    assert_eq!(report["output_session"], 2);
    assert_eq!(report, rebuild::verify(&src, &out).unwrap());
    let mut db = ReadOnlyEngine::open(&out).unwrap();
    let unit = db.find_by_name("/UNIT").unwrap().unwrap();
    let site = db.find_by_name("/RECOVER").unwrap().unwrap();
    assert_eq!(db.find_element(unit).unwrap().unwrap().header().owner, site);
    let draft = e3d_io::write::RecordDraft::from_record_bytes(
        &db.find_element(site).unwrap().unwrap().raw_bytes,
    )
    .unwrap();
    let value = e3d_io::record::hunk::read_hunk(
        db.pages_mut(),
        1,
        site,
        &draft.hunk_ref(db1_hash("ARRAY")).unwrap(),
    )
    .unwrap();
    assert_eq!(value, (0..1800).collect::<Vec<u32>>());
    drop(db);
    let mut templates = TemplateProvider::open(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat"),
        None,
    )
    .unwrap();
    let mut tx = Transaction::open(&out, &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let child = tx
        .insert(unit, db1_hash("EQUI"), Some("/P-102"), |_, _| Ok(()))
        .unwrap();
    assert_ne!(site, child);
    assert_ne!(unit, child);
    tx.commit(&SessionRequest {
        user: "test",
        comment: "handoff",
        clock: None,
    })
    .unwrap();
    assert_eq!(
        ReadOnlyEngine::open(&out)
            .unwrap()
            .find_by_name("/P-102")
            .unwrap(),
        Some(child)
    );
    assert!(rebuild::verify(&src, &out).is_err());
    assert_eq!(before, fs::read(&src).unwrap());
}

#[test]
fn refusal_does_not_replace_an_existing_or_pending_database() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("input");
    let out = dir.path().join("output");
    fixture(&src);
    fs::write(&out, b"existing").unwrap();
    assert!(rebuild::rebuild(&src, &out).is_err());
    assert!(rebuild::rebuild(&src, &src).is_err());
    assert_eq!(fs::read(&out).unwrap(), b"existing");
    let other = dir.path().join("other");
    fs::write(dir.path().join(".input.e3dio-pending"), b"stop").unwrap();
    assert!(rebuild::rebuild(&src, &other).is_err());
    assert!(!other.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn cli_refuses_corrupt_master_and_rejects_corrupt_output() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("input");
    let out = dir.path().join("output");
    fixture(&src);
    let cli = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_e3d-mdb"))
            .arg(action)
            .arg("--source")
            .arg(&src)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(cli("rebuild"));
    assert!(cli("verify-rebuild"));
    let mut data = fs::read(&out).unwrap();
    let at = data.windows(8).position(|v| v == b"/RECOVER").unwrap();
    data[at + 1] = b'X';
    fs::write(&out, data).unwrap();
    assert!(!cli("verify-rebuild"));
    let mut bytes = fs::read(&src).unwrap();
    bytes[20..24].copy_from_slice(&1u32.to_be_bytes());
    fs::write(&src, bytes).unwrap();
    let target = dir.path().join("new");
    assert!(rebuild::rebuild(&src, &target).is_err());
    assert!(!target.exists());
}
