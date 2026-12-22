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
fn disjoint_attributes_of_one_element_are_independently_savable() {
    let (dir, mut work) = setup();
    let db = dir.path().join("ams8000_0001");
    let first = work.append(&edit("first")).unwrap();
    let second = work
        .append(
            &json!({"ops":[{"op":"set","refno":"24384/24776","attrs":{"PURP":"TEST"}}]})
                .to_string(),
        )
        .unwrap();
    let original = description(&db, "24384/24776");
    work.save_batches(&[second], &request()).unwrap();
    assert_eq!(description(&db, "24384/24776"), original);
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), vec![first]);
    work.save(&request()).unwrap();
    assert_eq!(description(&db, "24384/24776"), "first");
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

#[test]
fn partial_save_respects_geometry_and_membership_dependencies() {
    let (dir, mut w) = setup();
    let file = dir.path().join("ams8000_0001");
    w.append(&json!({"ops":[
        {"op":"insert","owner":"24384/47","noun":"EQUI","name":"/WORK-EQ","id":"eq"},
        {"op":"insert","owner":"@eq","noun":"BOX","name":"/WORK-BOX","attrs":{"XLEN":"100","YLEN":"120","ZLEN":"140"}},
        {"op":"insert","owner":"@eq","noun":"CYLI","name":"/WORK-CYLI","attrs":{"DIAM":"30","HEIG":"80"}}
    ]}).to_string()).unwrap();
    assert!(w.find_by_name("/WORK-EQ").unwrap().is_some());
    assert!(e3d_io::ReadOnlyEngine::open(&file)
        .unwrap()
        .find_by_name("/WORK-EQ")
        .unwrap()
        .is_none());
    w.save(&request()).unwrap();
    let base = w.base_session();
    let a = w.find_by_name("/WORK-BOX").unwrap().unwrap();
    let b = w.find_by_name("/WORK-CYLI").unwrap().unwrap();
    let edit_box = w
        .append(
            &json!({"ops":[{"op":"set","refno":a.to_string(),"attrs":{"XLEN":"300"}}]}).to_string(),
        )
        .unwrap();
    let move_member = w
        .append(&json!({"ops":[{"op":"reorder","refno":b.to_string(),"at":"first"}]}).to_string())
        .unwrap();
    let zone = w.append(&on_zone("separate")).unwrap();
    let owner = w.find_by_name("/WORK-EQ").unwrap().unwrap();
    let unchanged = Sha256::digest(fs::read(&file).unwrap());
    let order = w.preview_element(owner, &request()).unwrap();
    assert_eq!(order.base.unwrap().members, [a, b]);
    assert_eq!(order.latest.unwrap().members, [a, b]);
    assert_eq!(order.working.unwrap().members, [b, a]);
    assert_eq!(order.new.unwrap().members, [b, a]);
    assert_eq!(unchanged, Sha256::digest(fs::read(&file).unwrap()));

    let baseline = fs::read(&file).unwrap();
    assert!(w
        .save_batches(&[edit_box], &request())
        .unwrap_err()
        .to_string()
        .contains("dependency"));
    assert!(baseline == fs::read(&file).unwrap());
    w.save_batches(&[edit_box, move_member], &request())
        .unwrap();
    assert_eq!(w.latest_session().unwrap(), base + 1);
    assert_eq!(w.pending_ids().collect::<Vec<_>>(), [zone]);
    w.save(&request()).unwrap();
    assert_eq!(description(&file, "24384/47"), "separate");
    assert_eq!(w.latest_session().unwrap(), base + 2);
}

#[test]
fn partial_reference_save_maintains_reverse_index_and_history() {
    let (dir, mut w) = setup();
    let path = dir.path().join("ams8000_0001");
    w.append(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    w.save(&request()).unwrap();
    let base = w.base_session();
    let target = w.find_by_name("/E3DIO-A6-SYS1").unwrap().unwrap();
    let refs = w.append(&json!({"ops":[{"op":"set","refno":"24384/24776","attrs":{"MDSYSF":"/E3DIO-A6-SYS1"}}]}).to_string()).unwrap();
    let other = w.append(&on_zone("independent")).unwrap();
    w.save_all_but(&[other], &request()).unwrap();
    let attr = e3d_attlib::db1_hash("MDSYSF");
    assert_eq!(w.pending_ids().collect::<Vec<_>>(), [other]);
    assert_ne!(refs, other);
    assert!(e3d_io::ReadOnlyEngine::open_at(&path, base)
        .unwrap()
        .referrers_of(attr, target)
        .unwrap()
        .is_empty());
    assert_eq!(
        e3d_io::ReadOnlyEngine::open(&path)
            .unwrap()
            .referrers_of(attr, target)
            .unwrap(),
        [e3d_io::RefNo::new(24384, 24776)]
    );
    w.save(&request()).unwrap();
    assert_eq!(description(&path, "24384/47"), "independent");
}

#[test]
fn default_refusal_preserves_local_work_and_writer_priority_is_explicit() {
    let (home, mut local) = setup();
    let db = home.path().join("ams8000_0001");
    let mut other = WorkingSession::open(&db, Path::new("schema/e3d31")).unwrap();
    let before = local.base_session();
    local.append(&edit("mine")).unwrap();
    other.append(&edit("theirs")).unwrap();
    other.save(&request()).unwrap();
    assert_eq!(local.latest_session().unwrap(), before + 1);
    assert_eq!(local.base_session(), before);
    let data = fs::read(&db).unwrap();
    assert!(local.save(&request()).is_err());
    assert!(data == fs::read(&db).unwrap());
    assert_eq!(local.pending(), 1);
    local
        .set_on_clash(e3d_io::write::OnClash::WriterWins)
        .unwrap();
    let report = local.save(&request()).unwrap();
    assert_eq!(report.merged_onto, Some(before + 1));
    assert_eq!(description(&db, "24384/24776"), "mine");
    assert_eq!(local.latest_session().unwrap(), before + 2);
    assert!(matches!(local.save(&request()), Err(WorkError::Empty)));
}

#[test]
fn late_recovery_markers_and_missing_extent_siblings_block_open_and_replay() {
    let (home, mut work) = setup();
    let db = home.path().join("ams8000_0001");
    let original = fs::read(&db).unwrap();
    work.append(&edit("one")).unwrap();
    for name in [
        ".ams8000_0001.e3dio-pending",
        "ams8000_0003",
        "ams8000_65536",
    ] {
        let obstacle = home.path().join(name);
        fs::write(&obstacle, b"unresolved").unwrap();
        assert!(
            WorkingSession::open(&db, Path::new("schema/e3d31")).is_err(),
            "{name}"
        );
        assert!(work.preview(&request()).is_err(), "{name}");
        assert!(work.save(&request()).is_err(), "{name}");
        assert_eq!(work.pending(), 1);
        assert!(original == fs::read(&db).unwrap());
        fs::remove_file(obstacle).unwrap();
    }
    let saved = work.save(&request()).unwrap();
    assert_eq!(saved.report.written.sesno, work.base_session());
}

#[test]
fn dropping_a_creator_cannot_retarget_a_numeric_operand() {
    for (name, payload) in [
        (
            "target",
            json!({"op":"set","refno":"24384/26731","attrs":{"DESC":"only-first"}}),
        ),
        (
            "owner",
            json!({"op":"insert","owner":"24384/26731","noun":"BOX"}),
        ),
        (
            "anchor",
            json!({"op":"insert","owner":"24384/47","noun":"EQUI","at":{"after":"24384/26731"}}),
        ),
    ] {
        let (dir, mut w) = setup();
        let db = dir.path().join("ams8000_0001");
        let before = Sha256::digest(fs::read(&db).unwrap());
        let first=w.append(&json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","name":"/WORK-FIRST"}]}).to_string()).unwrap();
        let second=w.append(&json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","name":"/WORK-SECOND"}]}).to_string()).unwrap();
        let last = w.append(&json!({"ops":[payload]}).to_string()).unwrap();
        let mark = w.mark();
        assert!(w.discard_batches(&[first]).is_err(), "{name}");
        assert_eq!(w.pending_ids().collect::<Vec<_>>(), [first, second, last]);
        w.restore(&mark).unwrap();
        assert_eq!(before, Sha256::digest(fs::read(&db).unwrap()));
        if name == "target" {
            w.save(&request()).unwrap();
            assert_eq!(description(&db, "24384/26731"), "only-first");
            assert_ne!(description(&db, "24384/26732"), "only-first");
        }
    }
}

#[test]
fn discarded_group_cannot_be_replaced_by_another_reference_array_target() {
    let (_dir, mut w) = setup();
    let mut setup: serde_json::Value = serde_json::from_str(include_str!(
        "../tools/e3d/parity_cases/references/ref17-set/setup.json"
    ))
    .unwrap();
    let groups = setup["ops"].as_array_mut().unwrap().split_off(2);
    w.append(&setup.to_string()).unwrap();
    let mut ids = Vec::new();
    for mut group in groups {
        group["owner"] = json!("/E3DIO-A6-SYGPAR");
        ids.push(w.append(&json!({"ops":[group]}).to_string()).unwrap());
    }
    w.append(
        &json!({"ops":[{"op":"set","refno":"24384/24776",
        "attrs":{"MDSYSF":"=24384/26733"}}]})
        .to_string(),
    )
    .unwrap();
    assert!(w.discard_batches(&ids[..1]).is_err());
    assert_eq!(w.pending(), 4);
    assert!(w.undo());
    w.discard_batches(&ids[..1]).unwrap();
    assert_eq!(w.pending(), 2);
    assert!(!w.redo());
}

#[test]
fn history_moves_validate_the_replayed_prefix_before_moving_the_cursor() {
    let (dir, mut work) = setup();
    let file = dir.path().join("ams8000_0001");
    let first = work.append(&edit("one")).unwrap();
    let mark = work.mark();
    let second = work.append(&on_zone("two")).unwrap();
    let end = work.mark();
    assert!(work.undo());
    let original = dir.path().join("previous.db");
    fs::rename(&file, &original).unwrap();
    fs::copy(&original, &file).unwrap();
    assert!(!work.redo());
    assert!(!work.undo());
    assert!(work.restore(&end).is_err());
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), [first]);
    fs::rename(&file, dir.path().join("replacement.db")).unwrap();
    fs::rename(&original, &file).unwrap();
    assert!(work.redo());
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), [first, second]);
    work.restore(&mark).unwrap();
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), [first]);
    work.restore(&end).unwrap();
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), [first, second]);
}

#[test]
fn pending_numeric_operands_survive_another_writers_allocation() {
    let (home, mut local) = setup();
    let path = home.path().join("ams8000_0001");
    let mut peer = WorkingSession::open(&path, Path::new("schema/e3d31")).unwrap();
    let insert = |name: &str| {
        json!({"ops":[{"op":"insert","owner":"24384/47","noun":"EQUI","name":name}]}).to_string()
    };
    local.append(&insert("/LOCAL-ALLOC")).unwrap();
    let provisional = local.find_by_name("/LOCAL-ALLOC").unwrap().unwrap();
    let second = local.append(
        &json!({"ops":[{"op":"set","refno":provisional.to_string(),"attrs":{"DESC":"only-local"}}]}).to_string()
    ).unwrap();
    let mark = local.mark();
    peer.append(&insert("/PEER-ALLOC")).unwrap();
    assert_eq!(peer.find_by_name("/PEER-ALLOC").unwrap(), Some(provisional));
    let latest = peer.save(&request()).unwrap().report.written.sesno;
    let before = Sha256::digest(fs::read(&path).unwrap());
    assert_eq!(local.latest_session().unwrap(), latest);
    assert_eq!(local.base_session(), latest - 1);
    assert_eq!(
        local.find_by_name("/LOCAL-ALLOC").unwrap(),
        Some(provisional)
    );
    assert_eq!(local.find_by_name("/PEER-ALLOC").unwrap(), None);
    assert!(local.undo());
    assert!(local.redo());
    local.restore(&mark).unwrap();
    assert_eq!(local.pending_ids().last(), Some(second));
    assert_eq!(local.preview(&request()).unwrap(), latest + 1);
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
    let names = local.preview_name("/LOCAL-ALLOC", &request()).unwrap();
    assert_eq!(
        (names.base, names.working, names.latest),
        (None, Some(provisional), None)
    );
    assert_eq!(
        (names.base_session, names.latest_session, names.new_session),
        (latest - 1, latest, latest + 1)
    );
    let who = local.preview_element(provisional, &request()).unwrap();
    assert!(who.base.is_none());
    let local_ref = who.working.as_ref().unwrap();
    let other_ref = who.latest.as_ref().unwrap();
    let projected = who.new.as_ref().unwrap();
    assert_eq!(local_ref.element.refno, provisional);
    assert_eq!(other_ref.element.refno, provisional);
    assert_eq!(projected.element.refno, names.new.unwrap());
    assert_eq!(who.reminted, names.reminted);
    let report = who.to_json();
    let desc = |key: &str| {
        &report[key]["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "DESC")
            .unwrap()["value"]
    };
    assert_eq!(desc("working"), "only-local");
    assert_eq!(desc("new"), "only-local");
    assert_ne!(desc("latest"), "only-local");
    let owner = local
        .preview_element(e3d_io::RefNo::new(24384, 47), &request())
        .unwrap();
    assert!(!owner.base.as_ref().unwrap().members.contains(&provisional));
    assert!(owner.working.unwrap().members.contains(&provisional));
    assert!(owner.latest.unwrap().members.contains(&provisional));
    let merged = owner.new.unwrap().members;
    assert!(merged.contains(&provisional) && merged.contains(&projected.element.refno));
    let peer_view = local.preview_name("/PEER-ALLOC", &request()).unwrap();
    assert_eq!((peer_view.base, peer_view.working), (None, None));
    assert_eq!(
        (peer_view.latest, peer_view.new),
        (Some(provisional), Some(provisional))
    );
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
    let saved = local.save(&request()).unwrap();
    assert_eq!(names.reminted, saved.reminted);
    let final_id = local.find_by_name("/LOCAL-ALLOC").unwrap().unwrap();
    assert_eq!(names.new, Some(final_id));
    assert_ne!(final_id, provisional);
    assert_eq!(saved.reminted, [(provisional, final_id)]);
    assert_eq!(saved.merged_onto, Some(latest));
    assert_eq!(
        local.find_by_name("/PEER-ALLOC").unwrap(),
        Some(provisional)
    );
    assert_eq!(description(&path, &final_id.to_string()), "only-local");
    assert_ne!(description(&path, &provisional.to_string()), "only-local");
    local.append(&insert("/NEXT-ALLOC")).unwrap();
    let next = local.find_by_name("/NEXT-ALLOC").unwrap().unwrap();
    assert_ne!(next, final_id);
    assert_ne!(next, provisional);
    assert!(local.save(&request()).unwrap().reminted.is_empty());
}

#[test]
fn four_views_draft_hunk_and_committed_hunk_are_decoded_without_writing() {
    let (dir, mut work) = setup();
    let path = dir.path().join("ams8000_0001");
    let id = e3d_io::RefNo::new(24384, 24776);
    assert!(matches!(
        work.preview_element(id, &request()),
        Err(WorkError::Empty)
    ));
    let hunk = |v: &str| {
        json!({"ops":[{"op":"set","refno":id.to_string(),
        "attrs":{"DESC":{"value":v,"hunk":true}}}]})
        .to_string()
    };
    let first = work.append(&hunk("preview hunk")).unwrap();
    let before = Sha256::digest(fs::read(&path).unwrap());
    let mark = work.mark();
    assert!(work
        .preview_element(e3d_io::RefNo::new(24381, 1), &request())
        .is_err());
    assert_eq!(work.pending_ids().collect::<Vec<_>>(), [first]);
    let views = work.preview_element(id, &request()).unwrap();
    let value = |v: &e3d_io::write::WorkElement| {
        v.element
            .find_attribute("DESC")
            .unwrap()
            .value
            .as_ref()
            .unwrap()
            .to_string()
    };
    assert_eq!(value(views.working.as_ref().unwrap()), "preview hunk");
    assert_eq!(value(views.new.as_ref().unwrap()), "preview hunk");
    assert_eq!(views.base, views.latest);
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
    work.restore(&mark).unwrap();
    work.save(&request()).unwrap();
    let before = Sha256::digest(fs::read(&path).unwrap());
    work.append(&hunk("next hunk")).unwrap();
    let after = work.preview_element(id, &request()).unwrap();
    assert_eq!(after.base, views.new);
    assert_eq!(after.base, after.latest);
    assert_eq!(value(after.working.as_ref().unwrap()), "next hunk");
    assert_eq!(value(after.new.as_ref().unwrap()), "next hunk");
    assert_eq!(before, Sha256::digest(fs::read(&path).unwrap()));
}

#[test]
fn projected_deletion_and_discard_keep_the_stored_record() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("test_0001");
    fs::copy("tests/fixtures/create/aps0101_0001", &db).unwrap();
    let mut work = WorkingSession::open(&db, Path::new("schema/e3d31")).unwrap();
    work.append(r#"{"ops":[{"op":"insert","owner":"/*","noun":"SITE","name":"/UNDO-SITE"}]}"#)
        .unwrap();
    work.save(&request()).unwrap();
    let before = fs::read(&db).unwrap();
    let id = work.find_by_name("/UNDO-SITE").unwrap().unwrap();
    work.append(&json!({"ops":[{"op":"delete","refno":id.to_string()}]}).to_string())
        .unwrap();
    let views = work.preview_element(id, &request()).unwrap();
    assert!(views.base.is_some());
    assert_eq!(views.base, views.latest);
    assert!(views.working.is_none() && views.new.is_none());
    work.discard().unwrap();
    assert_eq!(work.find_by_name("/UNDO-SITE").unwrap(), Some(id));
    assert_eq!(before, fs::read(db).unwrap());
}
