//! Read-only verification of copied project databases, without a live project.
use e3d_attlib::db1_hash;
use e3d_io::page::PageSize;
use e3d_io::record::{descriptor::DescriptorValue, template::TemplateProvider};
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{create_database, CreateRequest, SessionClock, SessionRequest, Transaction};
use e3d_io::RefNo;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::Command;

const PIPE: RefNo = RefNo::new(24383, 66458);
const BRANCH: RefNo = RefNo::new(24383, 101744);
const OLD: RefNo = RefNo::new(24383, 101743);
const HEAD: RefNo = RefNo::new(24381, 57710);
const TAIL: RefNo = RefNo::new(24382, 57711);

fn database(dir: &Path, dbno: u32, build: impl FnOnce(&mut Transaction<'_>, RefNo)) {
    let path = dir.join(format!("ams{dbno}_0001"));
    let clock = SessionClock::now(0);
    let world = create_database(
        &path,
        &CreateRequest {
            db_type: "DESI",
            dbno,
            page_size: PageSize::from_header_words(512).unwrap(),
            format: 1,
            sub_type: 0,
            user: "test",
            creation_info: "test",
            created: clock,
            initial_elements: clock,
        },
    )
    .unwrap()
    .world;
    let mut templates = TemplateProvider::open(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/schema/e3d31/binaries/desvir.dat"
        ),
        None,
    )
    .unwrap();
    let mut tx = Transaction::open(path, &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    build(&mut tx, world);
    tx.commit(&SessionRequest {
        user: "test",
        comment: "test",
        clock: Some(clock),
    })
    .unwrap();
}

fn fixture(tail: Option<RefNo>) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("copy/ams000");
    fs::create_dir_all(&dir).unwrap();
    database(&dir, 7999, |tx, world| {
        tx.insert_with_refno(world, db1_hash("PIPE"), None, PIPE, |_, _| Ok(()))
            .unwrap();
        for id in [OLD, BRANCH] {
            tx.insert_with_refno(PIPE, db1_hash("BRAN"), None, id, |_, _| Ok(()))
                .unwrap();
        }
        tx.set_value(BRANCH, "HREF", &DescriptorValue::RefNo(HEAD))
            .unwrap();
        tx.set_value(BRANCH, "TREF", &DescriptorValue::RefNo(TAIL))
            .unwrap();
    });
    for (id, cref) in [(HEAD, Some(BRANCH)), (TAIL, tail)] {
        database(&dir, id.dbno(), |tx, world| {
            tx.insert_with_refno(world, db1_hash("NOZZ"), None, id, |_, _| Ok(()))
                .unwrap();
            if let Some(cref) = cref {
                tx.set_value(id, "CREF", &DescriptorValue::RefNo(cref))
                    .unwrap();
            }
        });
    }
    root
}

fn peer(id: RefNo) -> Value {
    json!({"dbno": id.dbno(), "path": format!(r"C:\original\ams000\ams{}_0001", id.dbno()),
           "targets": [id.to_string()], "written_sesno": 3, "previous_sesno": 2})
}

fn success() -> Value {
    json!({
        "error": null, "dry_run": false, "peer_policy": "require-both",
        "primary_dbno": 7999, "primary_path": "/original/ams000/ams7999_0001",
        "branch": BRANCH.to_string(), "parent_pipe": PIPE.to_string(),
        "commit": {"written":{"sesno":3}, "reminted": [{"given":OLD.to_string(),"written":BRANCH.to_string()}]},
        "head_connection": {"target":HEAD.to_string(), "dbno":7997},
        "tail_connection": {"target":TAIL.to_string(), "dbno":7998},
        "peer_commits": [peer(HEAD),peer(TAIL)], "one_way_notices":[]
    })
}

fn verify(root: &Path, report: &Value, expected_success: bool) -> Value {
    let path = root.join("report.json");
    fs::write(&path, serde_json::to_vec(report).unwrap()).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .arg("verify-recovery")
        .arg("--root")
        .arg(root)
        .arg("--report")
        .arg(&path)
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&run.stdout)
        .unwrap_or_else(|e| panic!("{e} {}", String::from_utf8_lossy(&run.stderr)));
    assert_eq!(run.status.success(), expected_success, "{result:#}");
    assert_eq!(
        result["status"] == "verified",
        expected_success,
        "{result:#}"
    );
    result
}

#[test]
fn copied_project_uses_the_final_branch_and_stays_byte_identical() {
    let root = fixture(Some(BRANCH));
    let hashes = || {
        [7997, 7998, 7999].map(|n| {
            Sha256::digest(fs::read(root.path().join(format!("copy/ams000/ams{n}_0001"))).unwrap())
        })
    };
    let before = hashes();
    let result = verify(root.path(), &success(), true);
    assert_eq!(result["primary"]["branch"], "24383/101744");
    assert_eq!(result["primary"]["actual_parent_pipe"], "24383/66458");
    assert_eq!(result["primary"]["href"], "24381/57710");
    assert_eq!(result["primary"]["tref"], "24382/57711");
    assert_eq!(
        result["peers"][0]["targets"][0]["actual_cref"],
        "24383/101744"
    );
    assert_eq!(result["peers"][1]["targets"][0]["status"], "matched");
    assert_eq!(verify(root.path(), &success(), true), result);
    assert_eq!(hashes(), before);
}

fn pending(id: RefNo) -> Value {
    json!({"dbno":id.dbno(), "path":format!("ams{}_0001",id.dbno()), "targets":[id.to_string()], "staged_sesno":3})
}

fn recovery(kind: &str) -> Value {
    let uncertain = kind == "primary_commit_uncertain";
    json!({
        "dry_run":false, "peer_policy":"require-both",
        "error":{"op":null,"message":"publish failed"},
        "recovery":{
            "kind":kind, "primary_status":if uncertain {"verify"} else {"committed"},
            "primary_dbno":7999, "primary_path":"ams7999_0001", "primary_sesno":3,
            "branch":BRANCH.to_string(), "parent_pipe":PIPE.to_string(),
            "head_connection": {"target":HEAD.to_string(), "dbno":7997},
            "tail_connection": {"target":TAIL.to_string(), "dbno":7998},
            "committed_peers":[],
            "failed_peer":if uncertain {Value::Null} else {pending(HEAD)},
            "unattempted_peers":if uncertain {vec![pending(HEAD), pending(TAIL)]} else {vec![pending(TAIL)]},
            "one_way_notices":[], "rollback_failures":[]
        }
    })
}

#[test]
fn primary_uncertainty_does_not_assume_an_attempt_published_a_session() {
    let root = fixture(None);
    let mut report = recovery("primary_commit_uncertain");
    report["recovery"]["primary_sesno"] = json!(4);
    report["recovery"]["branch"] = json!("24383/101745");
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "missing");
    assert_eq!(result["primary"]["actual_sesno"], 3);
    assert_eq!(result["primary"]["session_status"], "behind");
    assert_eq!(result["peers"].as_array().unwrap().len(), 2);
    assert_eq!(result["peers"][0]["phase"], "unattempted");
    assert_eq!(
        result["peers"][1]["targets"][0]["status"], "missing",
        "{result:#}"
    );
    report["recovery"]["branch"] = json!(BRANCH.to_string());
    report["recovery"]["primary_sesno"] = json!(3);
    report["recovery"]["unattempted_peers"] = json!([]);
    report["recovery"]["one_way_notices"] = json!([
        {"dbno":7997, "target":HEAD.to_string(),"reason":"locked"},
        {"dbno":7998, "target":TAIL.to_string(),"reason":"locked"}
    ]);
    report["peer_policy"] = json!("allow-one-way");
    let verified = verify(root.path(), &report, true);
    assert_eq!(verified["one_way_notices"].as_array().unwrap().len(), 2);
    assert_eq!(verified["peers"], json!([]));
}

#[test]
fn first_and_later_peer_failure_show_each_cref_and_the_last_published_session() {
    let root = fixture(Some(OLD));
    let mut report = recovery("partial_commit");
    report["recovery"]["unattempted_peers"][0]["staged_sesno"] = json!(4);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "matched");
    assert_eq!(result["peers"][0]["phase"], "failed");
    assert_eq!(result["peers"][0]["targets"][0]["status"], "matched");
    assert_eq!(result["peers"][1]["phase"], "unattempted");
    assert_eq!(result["peers"][1]["session_status"], "behind");
    assert_eq!(result["peers"][1]["targets"][0]["status"], "conflict");
    assert_eq!(
        result["peers"][1]["targets"][0]["actual_cref"],
        "24383/101743"
    );
    report["recovery"]["committed_peers"] = json!([peer(HEAD)]);
    report["recovery"]["failed_peer"] = pending(TAIL);
    report["recovery"]["unattempted_peers"] = json!([]);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["peers"][0]["phase"], "committed");
    assert_eq!(result["peers"][1]["phase"], "failed");
    assert_eq!(result["peers"][1]["targets"][0]["status"], "conflict");
    let matching = fixture(Some(BRANCH));
    verify(matching.path(), &report, true);
    report["recovery"]
        .as_object_mut()
        .unwrap()
        .remove("parent_pipe");
    let legacy = verify(matching.path(), &report, false);
    assert_eq!(legacy["primary"]["status"], "indeterminate");
    assert!(legacy["primary"]["reason"]
        .as_str()
        .unwrap()
        .contains("parent_pipe"));
}

#[test]
fn recovery_needs_directional_evidence_even_if_all_peer_crefs_match() {
    let root = fixture(Some(BRANCH));
    let mut report = recovery("partial_commit");
    let data = &mut report["recovery"];
    data["committed_peers"] = json!([peer(HEAD)]);
    data["failed_peer"] = pending(TAIL);
    data["unattempted_peers"] = json!([]);
    data["head_connection"] = success()["tail_connection"].clone();
    data["tail_connection"] = success()["head_connection"].clone();
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "conflict");
    for key in ["head_connection", "tail_connection"] {
        report["recovery"].as_object_mut().unwrap().remove(key);
        verify(root.path(), &report, false);
    }
}

#[test]
fn rollback_only_reports_databases_and_never_guesses_a_branch() {
    let root = fixture(None);
    let rollback = json!({"kind":"rollback_failed","cause":null, "rollback_failures":[
        {"dbno":7998, "path":"ams7998_0001","message":"rollback failed"},
        {"dbno":7997, "path":"unavailable","message":"rollback failed"}
    ]});
    let result = verify(
        root.path(),
        &json!({"recovery":rollback, "dry_run":true}),
        false,
    );
    assert_eq!(result["status"], "indeterminate");
    assert_eq!(result["rollback_failures"][0]["actual_sesno"], 3);
    assert!(result["rollback_failures"][1]["reason"].is_string());
    assert!(result.get("primary").is_none() && result.get("peers").is_none());
}

#[test]
fn wrong_or_ambiguous_paths_and_db_numbers_cannot_verify() {
    let root = fixture(Some(BRANCH));
    for path in [
        "missing_file",
        "../ams7999_0001",
        r"..\ams7999_0001",
        "ams7998_0001",
    ] {
        let mut report = success();
        report["primary_path"] = json!(path);
        let result = verify(root.path(), &report, false);
        assert_eq!(result["primary"]["status"], "indeterminate");
        assert!(result["primary"]["reason"].is_string());
    }
    let dir = root.path().join("copy/ams000");
    fs::copy(dir.join("ams7999_0001"), root.path().join("ams7999_0001")).unwrap();
    let result = verify(root.path(), &success(), false);
    assert_eq!(result["primary"]["status"], "indeterminate");
    let mut wrong = success();
    wrong["peer_commits"][0]["dbno"] = json!(7998);
    assert_eq!(verify(&dir, &wrong, false)["status"], "indeterminate");
    fs::write(dir.join("ams7997_0002"), b"invalid extent").unwrap();
    let result = verify(&dir, &success(), false);
    assert_eq!(result["peers"][0]["targets"][0]["status"], "indeterminate");
}

#[test]
fn advanced_sessions_owners_and_swapped_ends_cannot_pass_on_a_matching_cref() {
    let root = fixture(Some(BRANCH));
    for (key, id) in [("parent_pipe", OLD), ("branch", OLD)] {
        let mut report = success();
        report[key] = json!(id.to_string());
        verify(root.path(), &report, false);
    }
    let mut report = success();
    report["head_connection"] = success()["tail_connection"].clone();
    report["tail_connection"] = success()["head_connection"].clone();
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "conflict");
    for dbno in [7999, 7997] {
        e3d_io::write::write_empty_session(
            root.path().join(format!("copy/ams000/ams{dbno}_0001")),
            &SessionRequest {
                user: "other",
                comment: "later session",
                clock: None,
            },
        )
        .unwrap();
    }
    let result = verify(root.path(), &success(), false);
    assert_eq!(result["primary"]["actual_sesno"], 4);
    assert_eq!(result["peers"][0]["actual_sesno"], 4);
    assert_eq!(result["primary"]["session_status"], "advanced");
    assert_eq!(result["peers"][0]["session_status"], "advanced");
    assert_eq!(result["peers"][0]["targets"][0]["status"], "matched");
}

#[test]
fn invalid_and_dry_run_reports_are_not_success_evidence() {
    let root = tempfile::tempdir().unwrap();
    for invalid in [
        json!({}),
        json!({"error":null, "commit":{"written":{"sesno":3}}}),
        json!({"dry_run":true}),
    ] {
        let result = verify(root.path(), &invalid, false);
        assert_eq!(result["status"], "indeterminate");
    }
}

#[test]
fn local_connections_and_empty_branches_do_not_require_external_peers() {
    let root = tempfile::tempdir().unwrap();
    let local = [RefNo::new(24383, 201), RefNo::new(24383, 202)];
    database(root.path(), 7999, |tx, world| {
        tx.insert_with_refno(world, db1_hash("PIPE"), None, PIPE, |_, _| Ok(()))
            .unwrap();
        for id in [OLD, BRANCH] {
            tx.insert_with_refno(PIPE, db1_hash("BRAN"), None, id, |_, _| Ok(()))
                .unwrap();
        }
        for (key, id) in ["HREF", "TREF"].into_iter().zip(local) {
            tx.insert_with_refno(world, db1_hash("NOZZ"), None, id, |_, _| Ok(()))
                .unwrap();
            tx.set_value(id, "CREF", &DescriptorValue::RefNo(BRANCH))
                .unwrap();
            tx.set_value(BRANCH, key, &DescriptorValue::RefNo(id))
                .unwrap();
        }
    });
    let mut report = success();
    report["peer_commits"] = json!([]);
    for (key, id) in ["head_connection", "tail_connection"]
        .into_iter()
        .zip(local)
    {
        report[key] = json!({"target":id.to_string(),"dbno":7999});
    }
    let result = verify(root.path(), &report, true);
    assert_eq!(
        result["primary"]["local_targets"].as_array().unwrap().len(),
        2
    );
    report["branch"] = json!(OLD.to_string());
    report["commit"]["reminted"] = json!([]);
    report["head_connection"] = Value::Null;
    report["tail_connection"] = Value::Null;
    let result = verify(root.path(), &report, true);
    assert!(result["primary"]["href"].is_null() && result["primary"]["tref"].is_null());
}

#[test]
fn paths_in_the_report_do_not_grant_access_to_another_project() {
    let outside = fixture(Some(BRANCH));
    let empty = tempfile::tempdir().unwrap();
    let mut report = success();
    report["primary_path"] = json!(outside.path().join("copy/ams000/ams7999_0001"));
    for (idx, dbno) in [7997, 7998].into_iter().enumerate() {
        report["peer_commits"][idx]["path"] =
            json!(outside.path().join(format!("copy/ams000/ams{dbno}_0001")));
    }
    let result = verify(empty.path(), &report, false);
    assert_eq!(result["primary"]["status"], "indeterminate");
    assert_eq!(result["peers"][0]["targets"][0]["status"], "indeterminate");
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("copy"), empty.path().join("link")).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(outside.path().join("copy"), empty.path().join("link"))
        .is_err()
    {
        return;
    }
    #[cfg(any(windows, unix))]
    verify(empty.path(), &report, false);
}

#[test]
fn inconsistent_or_incomplete_reports_are_not_accepted() {
    let root = fixture(Some(BRANCH));
    let mut report = success();
    report["commit"]["written"]["page"] = json!(999);
    verify(root.path(), &report, false);
    let mut report = success();
    report["commit"]["reminted"][0]["given"] = json!(BRANCH.to_string());
    report["commit"]["reminted"][0]["written"] = json!(OLD.to_string());
    verify(root.path(), &report, false);
    let mut report = success();
    report["peer_commits"] = json!([peer(HEAD)]);
    let result = verify(root.path(), &report, false);
    assert_eq!(
        result["primary"]["unreported_targets"],
        json!(["24382/57711"])
    );
    let mut report = recovery("partial_commit");
    report["recovery"]["committed_peers"] = json!([peer(HEAD)]);
    report["recovery"]["failed_peer"] = pending(TAIL);
    report["recovery"]["unattempted_peers"] = json!([]);
    report["recovery"]["rollback_failures"] = json!([
        {"dbno":7998,"path":"ams7998_0001","message":"cleanup failed"}
    ]);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["rollback_failures"][0]["actual_sesno"], 3);
}

#[test]
fn explicitly_omitted_cref_is_distinct_from_a_missing_peer_report() {
    let root = fixture(None);
    let mut report = success();
    report["peer_commits"] = json!([peer(HEAD)]);
    report["tail_connection"]["write_peer_cref"] = json!(false);
    let result = verify(root.path(), &report, true);
    assert_eq!(result["one_way_notices"][0]["status"], "not_requested");
    assert_eq!(result["one_way_notices"][0]["target"], TAIL.to_string());
    report["tail_connection"]["write_peer_cref"] = json!(true);
    verify(root.path(), &report, false);
    report["tail_connection"]["write_peer_cref"] = json!("false");
    verify(root.path(), &report, false);
    report["tail_connection"]["write_peer_cref"] = json!(false);
    report["peer_commits"] = json!([peer(HEAD), peer(TAIL)]);
    verify(root.path(), &report, false);
}

#[test]
fn same_target_needs_a_cref_if_either_end_requests_it() {
    for local in [true, false] {
        let target = if local { RefNo::new(24383, 201) } else { HEAD };
        for missing in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let add_nozzle = |tx: &mut Transaction<'_>, owner| {
                tx.insert_with_refno(owner, db1_hash("NOZZ"), None, target, |_, _| Ok(()))
                    .unwrap();
                if !missing {
                    tx.set_value(target, "CREF", &DescriptorValue::RefNo(BRANCH))
                        .unwrap();
                }
            };
            database(dir.path(), 7999, |tx, world| {
                tx.insert_with_refno(world, db1_hash("PIPE"), None, PIPE, |_, _| Ok(()))
                    .unwrap();
                tx.insert_with_refno(PIPE, db1_hash("BRAN"), None, BRANCH, |_, _| Ok(()))
                    .unwrap();
                for key in ["HREF", "TREF"] {
                    tx.set_value(BRANCH, key, &DescriptorValue::RefNo(target))
                        .unwrap();
                }
                if local {
                    add_nozzle(tx, world);
                }
            });
            if !local {
                database(dir.path(), 7997, add_nozzle);
            }
            for requested in [true, false] {
                let mut report = success();
                report["peer_commits"] = if local {
                    json!([])
                } else {
                    json!([peer(HEAD)])
                };
                for (key, request) in [
                    ("head_connection", requested),
                    ("tail_connection", !requested),
                ] {
                    report[key] = json!({"target":target.to_string(),"dbno":target.dbno(),"write_peer_cref":request});
                }
                let result = verify(dir.path(), &report, !missing);
                assert_eq!(result["one_way_notices"], json!([]));
                if local {
                    assert_eq!(
                        result["primary"]["local_targets"].as_array().unwrap().len(),
                        1
                    );
                }
            }
        }
    }
}
