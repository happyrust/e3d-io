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

fn database(dir: &Path, dbno: u32, build: impl FnOnce(&mut Transaction<'_>, RefNo)) -> String {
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
    let commit = tx
        .commit(&SessionRequest {
            user: "test",
            comment: "test",
            clock: Some(clock),
        })
        .unwrap();
    let bytes = fs::read(&commit.path).unwrap();
    let start = (commit.previous.end.page as usize + 1) * 2048;
    let end = (commit.written.end.page as usize + 1) * 2048;
    let digest = format!("{:x}", Sha256::digest(&bytes[start..end]));
    assert_eq!(commit.appended_sha256, digest);
    digest
}

fn fixture(tail: Option<RefNo>) -> (tempfile::TempDir, Value) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("copy/ams000");
    fs::create_dir_all(&dir).unwrap();
    let primary = database(&dir, 7999, |tx, world| {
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
    let mut peers = Vec::new();
    for (id, cref) in [(HEAD, Some(BRANCH)), (TAIL, tail)] {
        let hash = database(&dir, id.dbno(), |tx, world| {
            tx.insert_with_refno(world, db1_hash("NOZZ"), None, id, |_, _| Ok(()))
                .unwrap();
            if let Some(cref) = cref {
                tx.set_value(id, "CREF", &DescriptorValue::RefNo(cref))
                    .unwrap();
            }
        });
        peers.push(peer(id, hash));
    }
    (root, success(primary, peers))
}

fn peer(id: RefNo, hash: String) -> Value {
    json!({"dbno": id.dbno(), "path": format!(r"C:\original\ams000\ams{}_0001", id.dbno()),
           "appended_sha256":hash, "targets": [id.to_string()], "written_sesno": 3, "previous_sesno": 2})
}

fn success(primary: String, peers: Vec<Value>) -> Value {
    json!({
        "error": null, "dry_run": false, "peer_policy": "require-both",
        "primary_dbno": 7999, "primary_appended_sha256":primary, "primary_path": "/original/ams000/ams7999_0001",
        "branch": BRANCH.to_string(), "parent_pipe": PIPE.to_string(),
        "commit": {"written":{"sesno":3}, "reminted": [{"given":OLD.to_string(),"written":BRANCH.to_string()}]},
        "head_connection": {"target":HEAD.to_string(), "dbno":7997},
        "tail_connection": {"target":TAIL.to_string(), "dbno":7998},
        "peer_commits": peers, "one_way_notices":[]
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
    let (root, committed) = fixture(Some(BRANCH));
    let hashes = || {
        [7997, 7998, 7999].map(|n| {
            Sha256::digest(fs::read(root.path().join(format!("copy/ams000/ams{n}_0001"))).unwrap())
        })
    };
    let before = hashes();
    let result = verify(root.path(), &committed, true);
    assert_eq!(result["primary"]["branch"], "24383/101744");
    assert_eq!(result["primary"]["actual_parent_pipe"], "24383/66458");
    assert_eq!(result["primary"]["href"], "24381/57710");
    assert_eq!(result["primary"]["tref"], "24382/57711");
    assert_eq!(
        result["peers"][0]["targets"][0]["actual_cref"],
        "24383/101744"
    );
    assert_eq!(result["peers"][1]["targets"][0]["status"], "matched");
    assert_eq!(verify(root.path(), &committed, true), result);
    assert_eq!(hashes(), before);
}

fn pending(commit: &Value) -> Value {
    let mut item = commit.clone();
    let fields = item.as_object_mut().unwrap();
    fields.remove("previous_sesno");
    let sesno = fields.remove("written_sesno").unwrap();
    fields.insert("staged_sesno".into(), sesno);
    item
}

fn recovery(success: &Value, kind: &str) -> Value {
    let uncertain = kind == "primary_commit_uncertain";
    let peers = &success["peer_commits"];
    json!({
        "dry_run":false, "peer_policy":"require-both",
        "error":{"op":null,"message":"publish failed"},
        "recovery":{
            "kind":kind, "primary_status":if uncertain {"verify"} else {"committed"},
            "primary_dbno":7999, "primary_path":"ams7999_0001", "primary_sesno":3,
            "primary_appended_sha256":success["primary_appended_sha256"],
            "branch":BRANCH.to_string(), "parent_pipe":PIPE.to_string(),
            "head_connection":success["head_connection"],
            "tail_connection":success["tail_connection"],
            "committed_peers":[],
            "failed_peer":if uncertain {Value::Null} else {pending(&peers[0])},
            "unattempted_peers":if uncertain {vec![pending(&peers[0]), pending(&peers[1])]} else {vec![pending(&peers[1])]},
            "one_way_notices":[], "rollback_failures":[]
        }
    })
}

fn second_peer_failure(success: &Value) -> Value {
    let mut report = recovery(success, "partial_commit");
    let data = &mut report["recovery"];
    let peers = &success["peer_commits"];
    data["committed_peers"] = json!([peers[0]]);
    data["failed_peer"] = pending(&peers[1]);
    data["unattempted_peers"] = json!([]);
    report
}

#[test]
fn primary_uncertainty_does_not_assume_an_attempt_published_a_session() {
    let (root, committed) = fixture(None);
    let mut report = recovery(&committed, "primary_commit_uncertain");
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
fn journal_failure_before_a_peer_preserves_the_unattempted_set() {
    let (root, committed) = fixture(Some(BRANCH));
    for count in 0..=1 {
        let mut report = recovery(&committed, "partial_commit");
        let d = &mut report["recovery"];
        let peers = committed["peer_commits"].as_array().unwrap();
        d["committed_peers"] = json!(&peers[..count]);
        d["failed_peer"] = Value::Null;
        d["unattempted_peers"] = json!(peers[count..].iter().map(pending).collect::<Vec<_>>());
        let reply = verify(root.path(), &report, false);
        assert_eq!(reply["primary"]["status"], "matched", "{reply}");
        assert_eq!(reply["status"], "unverified");
        assert_eq!(reply["replay_allowed"], false);
        assert_eq!(reply["peers"].as_array().unwrap().len(), 2);
        for (i, peer) in reply["peers"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                peer["phase"],
                if i < count {
                    "committed"
                } else {
                    "unattempted"
                }
            );
            assert_eq!(peer["targets"][0]["status"], "matched");
        }
    }
}

#[test]
fn partial_commit_rejects_missing_or_contradictory_peer_roles() {
    let (root, committed) = fixture(Some(BRANCH));
    for bad in ["missing", "empty", "duplicate", "wrong-type"] {
        let mut report = recovery(&committed, "partial_commit");
        let d = &mut report["recovery"];
        match bad {
            "missing" => {
                d.as_object_mut().unwrap().remove("failed_peer");
            }
            "empty" => {
                d["failed_peer"] = Value::Null;
                d["unattempted_peers"] = json!([]);
            }
            "duplicate" => d["committed_peers"] = json!([committed["peer_commits"][0]]),
            _ => d["failed_peer"] = json!(false),
        }
        let reply = verify(root.path(), &report, false);
        assert_eq!(reply["status"], "indeterminate", "{bad}: {reply}");
        assert_eq!(reply["replay_allowed"], false);
    }
}

#[test]
fn first_and_later_peer_failure_show_each_cref_and_the_last_published_session() {
    let (root, committed) = fixture(Some(OLD));
    let mut report = recovery(&committed, "partial_commit");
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
    let report = second_peer_failure(&committed);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["peers"][0]["phase"], "committed");
    assert_eq!(result["peers"][1]["phase"], "failed");
    assert_eq!(result["peers"][1]["targets"][0]["status"], "conflict");
    let (matching, matching_commit) = fixture(Some(BRANCH));
    let mut report = second_peer_failure(&matching_commit);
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
    let (root, committed) = fixture(Some(BRANCH));
    let mut report = second_peer_failure(&committed);
    let data = &mut report["recovery"];
    data["head_connection"] = committed["tail_connection"].clone();
    data["tail_connection"] = committed["head_connection"].clone();
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "conflict");
    for key in ["head_connection", "tail_connection"] {
        report["recovery"].as_object_mut().unwrap().remove(key);
        verify(root.path(), &report, false);
    }
}

#[test]
fn rollback_only_reports_databases_and_never_guesses_a_branch() {
    let (root, _) = fixture(None);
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
    let (root, committed) = fixture(Some(BRANCH));
    for path in [
        "missing_file",
        "../ams7999_0001",
        r"..\ams7999_0001",
        "ams7998_0001",
    ] {
        let mut report = committed.clone();
        report["primary_path"] = json!(path);
        let result = verify(root.path(), &report, false);
        assert_eq!(result["primary"]["status"], "indeterminate");
        assert!(result["primary"]["reason"].is_string());
    }
    let dir = root.path().join("copy/ams000");
    fs::copy(dir.join("ams7999_0001"), root.path().join("ams7999_0001")).unwrap();
    let result = verify(root.path(), &committed, false);
    assert_eq!(result["primary"]["status"], "indeterminate");
    let mut wrong = committed.clone();
    wrong["peer_commits"][0]["dbno"] = json!(7998);
    assert_eq!(verify(&dir, &wrong, false)["status"], "indeterminate");
    fs::write(dir.join("ams7997_0002"), b"invalid extent").unwrap();
    let result = verify(&dir, &committed, false);
    assert_eq!(result["peers"][0]["targets"][0]["status"], "indeterminate");
}

#[test]
fn advanced_sessions_owners_and_swapped_ends_cannot_pass_on_a_matching_cref() {
    let (root, committed) = fixture(Some(BRANCH));
    for (key, id) in [("parent_pipe", OLD), ("branch", OLD)] {
        let mut report = committed.clone();
        report[key] = json!(id.to_string());
        verify(root.path(), &report, false);
    }
    let mut report = committed.clone();
    report["head_connection"] = committed["tail_connection"].clone();
    report["tail_connection"] = committed["head_connection"].clone();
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
    let result = verify(root.path(), &committed, false);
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
    let primary = database(root.path(), 7999, |tx, world| {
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
    let mut report = success(primary, vec![]);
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
    let (outside, committed) = fixture(Some(BRANCH));
    let empty = tempfile::tempdir().unwrap();
    let mut report = committed.clone();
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
    let (root, committed) = fixture(Some(BRANCH));
    let mut report = committed.clone();
    report["commit"]["written"]["page"] = json!(999);
    verify(root.path(), &report, false);
    let mut report = committed.clone();
    report["commit"]["reminted"][0]["given"] = json!(BRANCH.to_string());
    report["commit"]["reminted"][0]["written"] = json!(OLD.to_string());
    verify(root.path(), &report, false);
    let mut report = committed.clone();
    report["peer_commits"] = json!([committed["peer_commits"][0]]);
    let result = verify(root.path(), &report, false);
    assert_eq!(
        result["primary"]["unreported_targets"],
        json!(["24382/57711"])
    );
    let mut report = second_peer_failure(&committed);
    report["recovery"]["rollback_failures"] = json!([
        {"dbno":7998,"path":"ams7998_0001","message":"cleanup failed"}
    ]);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["rollback_failures"][0]["actual_sesno"], 3);
}

#[test]
fn explicitly_omitted_cref_is_distinct_from_a_missing_peer_report() {
    let (root, committed) = fixture(None);
    let mut report = committed.clone();
    report["peer_commits"] = json!([committed["peer_commits"][0]]);
    report["tail_connection"]["write_peer_cref"] = json!(false);
    let result = verify(root.path(), &report, true);
    assert_eq!(result["one_way_notices"][0]["status"], "not_requested");
    assert_eq!(result["one_way_notices"][0]["target"], TAIL.to_string());
    report["tail_connection"]["write_peer_cref"] = json!(true);
    verify(root.path(), &report, false);
    report["tail_connection"]["write_peer_cref"] = json!("false");
    verify(root.path(), &report, false);
    report["tail_connection"]["write_peer_cref"] = json!(false);
    report["peer_commits"] = committed["peer_commits"].clone();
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
            let primary = database(dir.path(), 7999, |tx, world| {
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
            let peers = if local {
                Vec::new()
            } else {
                vec![peer(HEAD, database(dir.path(), 7997, add_nozzle))]
            };
            let committed = success(primary, peers);
            for requested in [true, false] {
                let mut report = committed.clone();
                for (key, request) in [
                    ("head_connection", requested),
                    ("tail_connection", !requested),
                ] {
                    report[key] = json!({"target":target.to_string(),"dbno":target.dbno(),"write_peer_cref":request});
                }
                let result = verify(dir.path(), &report, !missing);
                if !local && !missing {
                    let mut legacy = report.clone();
                    legacy["head_connection"]["write_peer_cref"] = json!(true);
                    legacy["tail_connection"]["write_peer_cref"] = json!(true);
                    legacy["peer_commits"][0]["targets"] =
                        json!([target.to_string(), target.to_string()]);
                    let checked = verify(dir.path(), &legacy, true);
                    assert_eq!(checked["peers"][0]["targets"].as_array().unwrap().len(), 1);
                }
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

#[test]
fn missing_or_invalid_session_digests_never_verify_a_logical_match() {
    let (root, committed) = fixture(Some(BRANCH));
    for mut report in [committed.clone(), second_peer_failure(&committed)] {
        let (data, peer) = if report.get("recovery").is_some() {
            (&mut report["recovery"], "committed_peers")
        } else {
            (&mut report, "peer_commits")
        };
        data[peer][0]
            .as_object_mut()
            .unwrap()
            .remove("appended_sha256");
        let missing_peer = verify(root.path(), &report, false);
        assert_eq!(missing_peer["primary"]["content_status"], "matched");
        assert_eq!(missing_peer["peers"][0]["content_status"], "not_recorded");
        assert_eq!(missing_peer["peers"][0]["targets"][0]["status"], "matched");
    }
    let mut legacy = committed;
    legacy
        .as_object_mut()
        .unwrap()
        .remove("primary_appended_sha256");
    let result = verify(root.path(), &legacy, false);
    assert_eq!(result["primary"]["content_status"], "not_recorded");
    assert_eq!(result["primary"]["actual_parent_pipe"], PIPE.to_string());
    for invalid in [json!(null), json!("0".repeat(63)), json!("z".repeat(64))] {
        legacy["primary_appended_sha256"] = invalid;
        assert_eq!(
            verify(root.path(), &legacy, false)["status"],
            "indeterminate"
        );
    }
}

fn advance_without_creating_branch(
    root: &Path,
    dbno: u32,
    edit: bool,
) -> e3d_io::write::CommitReport {
    let path = root.join(format!("copy/ams000/ams{dbno}_0001"));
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
    if edit {
        tx.rename(BRANCH, "/OLD-BRANCH-RENAMED").unwrap();
    }
    tx.commit(&SessionRequest {
        user: "test",
        comment: "later",
        clock: None,
    })
    .unwrap()
}

#[test]
fn a_matching_session_digest_cannot_claim_an_existing_branch_as_new() {
    for edit in [false, true] {
        let (root, mut report) = fixture(Some(BRANCH));
        let later = advance_without_creating_branch(root.path(), 7999, edit);
        report["primary_appended_sha256"] = json!(later.appended_sha256);
        report["commit"]["written"] =
            json!({"sesno":later.written.sesno,"page":later.written.page.page});
        report["commit"]["previous"] =
            json!({"sesno":later.previous.sesno,"page":later.previous.page.page});
        report["commit"]["reminted"] = json!([]);
        let result = verify(root.path(), &report, false);
        assert_eq!(result["primary"]["content_status"], "matched");
        assert_eq!(result["primary"]["status"], "conflict");
        assert_eq!(result["primary"]["previously_indexed"], true);
    }
}

#[test]
fn a_matching_session_digest_cannot_claim_an_unchanged_peer_as_written() {
    let (root, mut report) = fixture(Some(BRANCH));
    let later = advance_without_creating_branch(root.path(), 7997, false);
    let peer = &mut report["peer_commits"][0];
    peer["previous_sesno"] = json!(later.previous.sesno);
    peer["written_sesno"] = json!(later.written.sesno);
    peer["appended_sha256"] = json!(later.appended_sha256);
    let result = verify(root.path(), &report, false);
    assert_eq!(result["primary"]["status"], "matched");
    assert_eq!(result["peers"][0]["content_status"], "matched");
    assert_eq!(
        result["peers"][0]["targets"][0]["actual_cref"],
        BRANCH.to_string()
    );
    assert_eq!(
        result["peers"][0]["targets"][0]["written_in_session"],
        false
    );
    assert_eq!(result["peers"][0]["status"], "unverified");
}

#[test]
fn contradictory_session_history_cannot_verify_a_matching_digest() {
    let (root, committed) = fixture(Some(BRANCH));
    let path = root.path().join("copy/ams000/ams7999_0001");
    let current = e3d_io::ReadOnlyEngine::open(&path).unwrap();
    let prior = e3d_io::ReadOnlyEngine::open_at(&path, 2u32).unwrap();
    let end = current.session().end.page;
    let start = prior.session().end.page + 1;
    let mut complete = committed.clone();
    complete["commit"]["written"] = json!({"sesno":3, "page":end, "end":end});
    complete["commit"]["previous"] = json!({
        "sesno":2, "page":prior.session().page.page, "end":start-1
    });
    complete["commit"]["appended_pages"] = json!((start..=end).collect::<Vec<_>>());
    complete["commit"]["base_sesno"] = json!(2);
    complete["commit"]["merged_onto"] = Value::Null;
    let mut fake_merge = complete.clone();
    fake_merge["commit"]["base_sesno"] = json!(1);
    fake_merge["commit"]["merged_onto"] = json!(2);
    verify(root.path(), &fake_merge, false);
    verify(root.path(), &complete, true);
    for (key, value) in [
        ("/commit/previous/sesno", json!(1)),
        ("/commit/previous/page", json!(1)),
        ("/commit/previous/end", json!(end)),
        ("/commit/previous", json!("invalid")),
        ("/commit/written/end", json!(end - 1)),
        ("/commit/appended_pages", json!([end])),
        ("/commit/appended_pages", json!([null])),
        ("/peer_commits/0/previous_sesno", json!(1)),
        ("/peer_commits/0/previous_sesno", json!("2")),
    ] {
        let mut altered = complete.clone();
        *altered.pointer_mut(key).unwrap() = value;
        verify(root.path(), &altered, false);
    }
    let mut incomplete = complete.clone();
    incomplete["commit"]["previous"]
        .as_object_mut()
        .unwrap()
        .remove("end");
    verify(root.path(), &incomplete, false);
    // The stderr fallback omits the page list, but retains all session bounds.
    complete["commit"]
        .as_object_mut()
        .unwrap()
        .remove("appended_pages");
    verify(root.path(), &complete, true);
    let mut partial = second_peer_failure(&committed);
    partial["recovery"]["committed_peers"][0]["previous_sesno"] = json!(9);
    verify(root.path(), &partial, false);
}

#[test]
fn mismatched_endpoint_noun_or_extra_cref_targets_cannot_verify() {
    let (root, mut report) = fixture(Some(BRANCH));
    report["head_connection"]["noun"] = json!("NOZZ");
    verify(root.path(), &report, true);
    for mut altered in [report.clone(), second_peer_failure(&report)] {
        let data = if altered.get("recovery").is_some() {
            &mut altered["recovery"]
        } else {
            &mut altered
        };
        data["head_connection"]["noun"] = json!("TEE");
        let result = verify(root.path(), &altered, false);
        assert_eq!(result["peers"][0]["targets"][0]["status"], "conflict");
    }
    report["peer_commits"][0]["targets"] = json!([HEAD.to_string(), HEAD.to_string()]);
    verify(root.path(), &report, false);
}
