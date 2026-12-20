use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use e3d_io::mdb::DesignTarget;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::write::{PageFile, ProjectContext, ProjectOpenConfig};
use e3d_io::RefNo;
use serde_json::{json, Value};
use project_write_fixture::file_sha256 as sha256;

#[path = "common/project_write_fixture.rs"]
mod project_write_fixture;
#[cfg(windows)]
#[path = "common/windows_byte_lock.rs"]
mod windows_byte_lock;

fn setup_sandbox() -> Option<(tempfile::TempDir, PathBuf)> {
    let dir = project_write_fixture::legacy_sandbox()?;
    let schema = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
    Some((dir, schema))
}

fn verified_journal(root: &Path, report: &Value) -> Value {
    let log = Path::new(report["journal"].as_str().unwrap());
    let before = sha256(log);
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .arg("--journal")
        .arg(log)
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(out.status.success(), "{result}");
    assert_eq!(result["status"], "verified");
    assert_eq!(result["replay_allowed"], false);
    assert_eq!(sha256(log), before);
    result
}

struct CliRun {
    code: i32,
    stdout: String,
    stderr: String,
    report: Option<Value>,
}

fn run_project_apply(
    sandbox_root: &Path,
    schema: &Path,
    target: Option<&str>,
    ops: &Value,
    extra: &[&str],
) -> CliRun {
    run_project_apply_in(
        &project_write_fixture::project_roots(sandbox_root),
        schema,
        target,
        ops,
        extra,
    )
}

fn run_project_apply_in(
    roots: &[PathBuf],
    schema: &Path,
    target: Option<&str>,
    ops: &Value,
    extra: &[&str],
) -> CliRun {
    let sandbox_root = &roots[0];
    let ops_path = sandbox_root.join("ops.json");
    let report_path = sandbox_root.join("report.json");
    let _ = fs::remove_file(&report_path);
    fs::write(&ops_path, serde_json::to_string_pretty(ops).unwrap()).unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
    cmd.arg("project-apply");
    for root in roots {
        cmd.arg("--root").arg(root);
    }
    cmd.arg("--project")
        .arg("AMS")
        .arg("--mdb")
        .arg("/ALL")
        .arg("--schema")
        .arg(schema)
        .arg("--ops")
        .arg(&ops_path)
        .arg("--report")
        .arg(&report_path);
    if let Some(t) = target {
        cmd.arg("--target").arg(t);
    }
    for arg in extra {
        cmd.arg(arg);
    }
    let output = cmd.output().expect("execute e3d-write");
    let report = report_path
        .exists()
        .then(|| serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap());
    CliRun {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        report,
    }
}

#[test]
fn cli_refuses_zone_ambiguous_multi_extent_and_bad_spec_cleanly() {
    let Some((dir, schema)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let before_8000 = sha256(&db8000);
    let before_7999 = sha256(&db7999);

    let zone_run = run_project_apply(
        dir.path(),
        &schema,
        Some("/1RX03-MSUP"),
        &json!({ "kind": "create_branch", "name": "/CLI-BAD-ZONE" }),
        &[],
    );
    assert_eq!(zone_run.code, 1, "{}", zone_run.stderr);
    assert!(zone_run.stderr.contains("PIPE"), "{}", zone_run.stderr);
    assert!(zone_run.report.as_ref().unwrap()["error"]["message"]
        .as_str()
        .unwrap()
        .contains("PIPE"));
    assert_eq!(sha256(&db8000), before_8000);

    let amb_run = run_project_apply(
        dir.path(),
        &schema,
        Some("/MDS/HANGERS"),
        &json!({ "kind": "create_branch", "name": "/CLI-AMBIG" }),
        &[],
    );
    assert_eq!(amb_run.code, 1);
    assert!(
        amb_run.stderr.contains("重名") || amb_run.stderr.contains("MDS/HANGERS"),
        "{}",
        amb_run.stderr
    );

    let bad_bore_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24383/66458"),
        &json!({
            "kind": "create_branch",
            "name": "/CLI-BAD-BORE",
            "pspe": "/UAC1",
            "head": { "mode": "explicit", "pos": [0, 0, 0], "dir": [1, 0, 0], "bore": 9999.0 }
        }),
        &[],
    );
    assert_eq!(bad_bore_run.code, 1);
    assert!(
        bad_bore_run.stderr.contains("9999") || bad_bore_run.stderr.contains("候选"),
        "{}",
        bad_bore_run.stderr
    );
    assert_eq!(sha256(&db7999), before_7999);

    let db8000_ext2 = dir.path().join("AvevaMarineSample/ams000/ams8000_0002");
    fs::copy(&db8000, &db8000_ext2).unwrap();
    let multi_ext_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24384/2516"),
        &json!({ "kind": "create_branch", "name": "/CLI-MULTI-EXT" }),
        &[],
    );
    let _ = fs::remove_file(&db8000_ext2);
    assert_eq!(multi_ext_run.code, 1);
    assert!(multi_ext_run.stderr.contains("extent"), "{}", multi_ext_run.stderr);
    assert_eq!(sha256(&db8000), before_8000);
}

fn connected_branch() -> Value {
    json!({
        "kind": "create_branch",
        "name": "/CLI-PEER-LOCK-TEST",
        "head": { "mode": "connect_to", "target": "24381/57710", "ppoint": 1, "write_peer_cref": true },
        "tail": { "mode": "explicit", "pos": [12000.0, 9341.29, -4004.8], "dir": [-1.0, 0.0, 0.0], "bore": 65.0, "con": "FBD" }
    })
}

#[test]
fn report_conflicts_refuse_both_project_databases_before_staging() {
    let (dir, _) = project_write_fixture::phase3_sandbox(&[
        "amssys",
        "ams7999_0001",
        "ams7997_0001",
        "ams5052_0001",
        "ams5053_0001",
    ]);
    let primary = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let peer = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let ops = dir.path().join("ops.json");
    fs::write(&ops, connected_branch().to_string()).unwrap();
    let before = [sha256(&primary), sha256(&peer)];
    let hard_link = dir.path().join("peer.json");
    fs::hard_link(&peer, &hard_link).unwrap();
    let check = |report: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
            .arg("project-apply")
            .arg("--root")
            .arg(dir.path())
            .args([
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--target",
                "24383/66458",
            ])
            .arg("--ops")
            .arg(&ops)
            .arg("--dry-run")
            .arg("--report")
            .arg(report)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", report.display());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(&*report.to_string_lossy()), "{stderr}");
        assert!(stderr.contains("No database write attempted"), "{stderr}");
    };
    for report in [&primary, &peer, &hard_link, &ops] {
        check(report);
    }
    assert_eq!(
        fs::read_to_string(&ops).unwrap(),
        connected_branch().to_string()
    );
    fs::write(&ops, "{").unwrap();
    check(&primary);
    check(&peer);
    assert_eq!(fs::read_to_string(&ops).unwrap(), "{");
    assert_eq!([sha256(&primary), sha256(&peer)], before);
}

#[test]
fn cli_refuses_active_lock_and_respects_peer_policy() {
    let Some((dir, schema)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let before_8000 = sha256(&db8000);
    let before_7999 = sha256(&db7999);
    let before_7997 = sha256(&db7997);

    let mut lock_8000 = PageFile::open(&db8000).unwrap();
    lock_8000.lock_for_write().unwrap();
    let locked_primary = run_project_apply(
        dir.path(),
        &schema,
        Some("24384/2516"),
        &json!({ "kind": "create_branch", "name": "/CLI-LOCKED-PRIMARY" }),
        &[],
    );
    drop(lock_8000);
    assert_eq!(locked_primary.code, 1);
    assert_eq!(sha256(&db8000), before_8000);

    let conn_ops = connected_branch();
    let mut lock_7997 = PageFile::open(&db7997).unwrap();
    lock_7997.lock_for_write().unwrap();

    let refuse_peer = run_project_apply(
        dir.path(),
        &schema,
        Some("24383/66458"),
        &conn_ops,
        &["--peer-policy", "require-both"],
    );
    assert_eq!(refuse_peer.code, 1);
    assert_eq!(sha256(&db7999), before_7999);
    assert_eq!(sha256(&db7997), before_7997);

    let one_way = run_project_apply(
        dir.path(),
        &schema,
        Some("24383/66458"),
        &conn_ops,
        &["--peer-policy", "allow-one-way"],
    );
    drop(lock_7997);
    assert_eq!(one_way.code, 0, "{}", one_way.stderr);
    let rep = one_way.report.unwrap();
    assert_eq!(rep["one_way_notices"].as_array().unwrap().len(), 1);
    let verified = verified_journal(dir.path(), &rep);
    assert_eq!(verified["one_way"][0]["status"], "allowed_one_way");
    assert_eq!(verified["databases"].as_array().unwrap().len(), 1);
    assert_eq!(sha256(&db7997), before_7997);
}

#[test]
fn cli_dry_run_and_real_commit_write_branch_members_and_peer_cref() {
    let Some((dir, schema)) = setup_sandbox() else {
        return;
    };
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    // A previous writer may have left bytes after LASTSP in either file.
    // Exercise both rollback and a real commit against exactly that state.
    for (path, len) in [(&db7999, 2048 + 17), (&db7997, 2048)] {
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(&vec![0xa5; len])
            .unwrap();
    }
    let before_7999 = sha256(&db7999);
    let before_7997 = sha256(&db7997);

    let ops = json!({
        "kind": "create_branch",
        "parent": "24383/66458",
        "name": "/CLI-PROJ-BRAN",
        "head": { "mode": "connect_to", "target": "24381/57710", "ppoint": 1, "write_peer_cref": true },
        "tail": { "mode": "explicit", "pos": [12000.0, 9341.29, -4004.8], "dir": [-1.0, 0.0, 0.0], "bore": 65.0, "con": "FBD" },
        "members": [
            {
                "noun": "ELBO",
                "pos": [10800.0, 9341.29, -4004.8],
                "ori": [0.0, 0.0, 0.0],
                "arrive": 1,
                "leave": 2,
                "spec_query": { "type": "ELBO", "bore": 65.0, "answers": { "STYP": "ELA" } }
            }
        ]
    });

    let dry = run_project_apply(dir.path(), &schema, None, &ops, &["--dry-run"]);
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    let dry_rep = dry.report.unwrap();
    assert_eq!(dry_rep["dry_run"], json!(true));
    assert!(dry_rep["commit"].is_null());
    assert!(dry_rep["selected_hstu"].is_object());
    assert_eq!(sha256(&db7999), before_7999);
    assert_eq!(sha256(&db7997), before_7997);

    let commit = run_project_apply(
        dir.path(),
        &schema,
        None,
        &ops,
        &["--user", "clitest", "--comment", "cli-commit"],
    );
    assert_eq!(commit.code, 0, "{}\n{}", commit.stdout, commit.stderr);
    let rep = commit.report.unwrap();
    assert_eq!(rep["dry_run"], json!(false));
    assert_eq!(rep["peer_commits"].as_array().unwrap().len(), 1);
    let bran_str = rep["branch"].as_str().unwrap();
    let bran = DesignTarget::parse(bran_str).unwrap();
    let DesignTarget::RefNo(bran_refno) = bran else {
        panic!("expected RefNo branch");
    };

    let cfg = ProjectOpenConfig::new(
        project_write_fixture::project_roots(dir.path()),
        "AMS",
        "/ALL",
        schema.clone(),
    );
    let ctx = ProjectContext::open(&cfg).unwrap();
    let bran_el = ctx.db_set.element(bran_refno);
    assert_eq!(
        bran_el.stored_name().unwrap().as_deref(),
        Some("/CLI-PROJ-BRAN")
    );
    assert_eq!(
        bran_el.attribute("HREF").unwrap(),
        Some(DescriptorValue::RefNo(RefNo::new(24381, 57710)))
    );
    assert_eq!(
        ctx.db_set.element(RefNo::new(24381, 57710)).attribute("CREF").unwrap(),
        Some(DescriptorValue::RefNo(bran_refno))
    );
}

#[test]
fn cli_supports_kind_batch_array_batch_and_rejects_bad_field_types() {
    let Some((dir, schema)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let before_8000 = sha256(&db8000);

    let bad_bool_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24383/66458"),
        &json!({
            "kind": "create_branch",
            "name": "/CLI-BAD-BOOL",
            "head": {
                "mode": "connect_to",
                "target": "24381/57710",
                "ppoint": 1,
                "write_peer_cref": "false"
            }
        }),
        &[],
    );
    assert_eq!(bad_bool_run.code, 1);
    assert!(bad_bool_run.stderr.contains("boolean"), "{}", bad_bool_run.stderr);
    assert_eq!(sha256(&db8000), before_8000);

    let kind_batch_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24384/2516"),
        &json!({
            "kind": "batch",
            "ops": [
                {
                    "op": "insert",
                    "owner": "24384/2516",
                    "noun": "BRAN",
                    "name": "/CLI-KIND-BATCH-BRAN"
                }
            ]
        }),
        &[],
    );
    assert_eq!(
        kind_batch_run.code, 0,
        "{}\n{}",
        kind_batch_run.stdout, kind_batch_run.stderr
    );

    let array_batch_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24384/2516"),
        &json!([
            {
                "op": "insert",
                "owner": "24384/2516",
                "noun": "BRAN",
                "name": "/CLI-ARRAY-BATCH-BRAN"
            }
        ]),
        &[],
    );
    assert_eq!(
        array_batch_run.code, 0,
        "{}\n{}",
        array_batch_run.stdout, array_batch_run.stderr
    );

    let bad_move_run = run_project_apply(
        dir.path(),
        &schema,
        Some("24384/2516"),
        &json!({
            "kind": "batch",
            "ops": [
                {
                    "op": "insert",
                    "id": "b1",
                    "owner": "24384/2516",
                    "noun": "BRAN",
                    "name": "/CLI-MOVE-TEST"
                },
                {
                    "op": "move",
                    "refno": "@b1",
                    "owner": "/1RX03-MSUP"
                }
            ]
        }),
        &[],
    );
    assert_eq!(bad_move_run.code, 1);
    let rep = bad_move_run.report.unwrap();
    assert!(rep["error"]["message"].as_str().unwrap().contains("PIPE"));

    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let before_7999 = sha256(&db7999);
    let before_bad_query_8000 = sha256(&db8000);
    for bad_spec_query in [
        json!({ "type": "ELBO", "bore": 65.0, "answers": "ELA" }),
        json!({ "type": "ELBO", "bores": [], "answers": { "STYP": "ELA" } }),
        json!({ "type": "ELBO", "bores": "bad", "bore": 65.0, "answers": { "STYP": "ELA" } }),
    ] {
        let bad_query_run = run_project_apply(
            dir.path(),
            &schema,
            Some("24383/66458"),
            &json!({
                "kind": "create_branch",
                "name": "/CLI-BAD-SPEC-QUERY",
                "members": [
                    {
                        "noun": "ELBO",
                        "pos": [10800.0, 9341.29, -4004.8],
                        "spec_query": bad_spec_query
                    }
                ]
            }),
            &[],
        );
        assert_eq!(
            bad_query_run.code, 1,
            "malformed spec_query must be rejected: {:?}",
            bad_spec_query
        );
    }
    assert_eq!(sha256(&db7999), before_7999);
    assert_eq!(sha256(&db8000), before_bad_query_8000);
}

mod phase3_refusals {
    use super::{
        fs, json, DescriptorValue, DesignTarget, PageFile, Path, PathBuf, ProjectContext,
        ProjectOpenConfig, RefNo, Value,
    };
    use e3d_io::record::template::TemplateProvider;
    use e3d_io::spatial::SpatialPolicy;
    use e3d_io::write::{
        BranchCreateSpec, BranchEndSpec, ProjectWriteError, SessionRequest, Transaction,
        TransactionError, WriteError,
    };

    const PIPE: RefNo = RefNo::new(24383, 66458);
    const TEE: RefNo = RefNo::new(24381, 179315);
    const PRIMARY: &str = "ams7999_0001";
    const PEER: &str = "ams7997_0001";

    struct Fixture {
        dir: tempfile::TempDir,
        config: ProjectOpenConfig,
        source: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            // Frozen parity corpus, never the installed project. In particular the CLI gets
            // no second root that could resolve a missing writable DB to the live project.
            let (dir, source) = super::project_write_fixture::phase3_sandbox(&[
                "amssys",
                PRIMARY,
                PEER,
                "ams5052_0001",
                "ams5053_0001",
            ]);
            let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
            let config = ProjectOpenConfig::new(vec![dir.path().into()], "AMS", "/ALL", schema);
            Self {
                dir,
                config,
                source,
            }
        }

        fn db(&self, name: &str) -> PathBuf {
            self.dir.path().join("AvevaMarineSample/ams000").join(name)
        }

        fn verify_unchanged(&self) {
            for name in [PRIMARY, PEER] {
                // Compare every byte, including physical EOF and any appended staging pages.
                // Avoid assert_eq! on large byte arrays: it would dump the entire DB on failure.
                assert!(
                    fs::read(self.db(name)).unwrap() == fs::read(self.source.join(name)).unwrap(),
                    "{name} differs from its frozen input after refusal"
                );
            }
        }

        fn apply(&self, ops: &Value, extra: &[&str]) -> super::CliRun {
            super::run_project_apply_in(
                &self.config.roots,
                &self.config.schema,
                Some("24383/66458"),
                ops,
                extra,
            )
        }

        fn assert_cli_refused(&self, expected: &ProjectWriteError) {
            let run = self.apply(
                &json!({"kind":"create_branch","name":"/E3DIO-X2-REFUSED"}),
                &[],
            );
            assert_eq!(run.code, 1, "{}", run.stderr);
            let report = run.report.unwrap();
            assert_eq!(report["error"]["message"], expected.to_string());
            assert!(report["error"]["op"].is_null());
        }
    }

    #[test]
    fn batch_tracks_attr_names_through_set_delete_and_reuse() {
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let ops = json!({"ops":[
            {"op":"insert","owner":PIPE.to_string(),"noun":"BRAN","attrs":{"NAME":"/E3DIO-LIVE-A"}},
            {"op":"set","refno":"/E3DIO-LIVE-A","attrs":{"NAME":"/E3DIO-LIVE-B"}},
            {"op":"delete","refno":"/E3DIO-LIVE-B"},
            {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN"},
            {"op":"set","refno":"@b","attrs":{"name":"  |/E3DIO-LIVE-A|  "}},
            {"op":"rename","refno":"/E3DIO-LIVE-A","name":"/E3DIO-LIVE-C"}
        ]});
        let dry = fixture.apply(&ops, &["--dry-run"]);
        assert_eq!(dry.code, 0, "{}", dry.stderr);
        fixture.verify_unchanged();

        let run = fixture.apply(&ops, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let report = run.report.unwrap();
        let ops = &report["ops"];
        assert_eq!(ops[0]["refno"], ops[1]["refno"]);
        assert_eq!(ops[0]["refno"], ops[2]["refno"]);
        assert_eq!(ops[3]["refno"], ops[4]["refno"]);
        assert_eq!(ops[3]["refno"], ops[5]["refno"]);
        let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
        assert_eq!(
            db.session().sesno,
            report["commit"]["previous"]["sesno"].as_u64().unwrap() as u32 + 1
        );
        assert!(db.find_by_name("/E3DIO-LIVE-A").unwrap().is_none());
        assert!(db.find_by_name("/E3DIO-LIVE-B").unwrap().is_none());
        let branch = db.find_by_name("/E3DIO-LIVE-C").unwrap().unwrap();
        assert_eq!(branch.to_string(), ops[3]["refno"]);
        assert_eq!(
            db.find_element(branch).unwrap().unwrap().header().owner,
            PIPE
        );
        assert_eq!(
            super::sha256(&fixture.db(PEER)),
            super::sha256(&fixture.source.join(PEER))
        );
    }

    #[test]
    fn batch_attr_names_preserve_hierarchy_and_retire_old_names() {
        let fixture = Fixture::new();
        for (last, expected) in [
            (
                json!({"op":"insert","owner":"/E3DIO-LIVE-B","noun":"BRAN"}),
                "不能挂在 BRAN 下",
            ),
            (
                json!({"op":"delete","refno":"/E3DIO-LIVE-A"}),
                "/E3DIO-LIVE-A",
            ),
        ] {
            let ops = json!({"ops":[
                {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN","name":"/E3DIO-LIVE-A"},
                {"op":"set","refno":"@b","attrs":{"NAME":"/E3DIO-LIVE-B"}},
                last
            ]});
            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 1, "{}", run.stderr);
            assert!(run.stderr.contains(expected), "{}", run.stderr);
            fixture.verify_unchanged();
        }
    }

    #[test]
    fn batch_attr_name_shadows_a_peer_without_routing_writes_to_it() {
        let fixture = Fixture::new();
        let other = "ams8000_0001";
        fs::copy(fixture.source.join(other), fixture.db(other)).unwrap();
        let alias = "/1RX03-MSUP";
        let foreign = json!({"ops":[{"op":"set","refno":alias,"attrs":{}}]});
        let refused = fixture.apply(&foreign, &[]);
        assert_eq!(refused.code, 1, "{}", refused.stderr);
        assert!(refused.stderr.contains("多个设计库"), "{}", refused.stderr);
        fixture.verify_unchanged();

        let ops = json!({"ops":[
            {"op":"insert","owner":PIPE.to_string(),"noun":"BRAN","attrs":{"name":"  '/1RX03-MSUP' "}},
            {"op":"rename","refno":alias,"name":"/E3DIO-LOCAL-BRAN"}
        ]});
        let run = super::run_project_apply_in(
            &fixture.config.roots,
            &fixture.config.schema,
            None,
            &ops,
            &[],
        );
        assert_eq!(run.code, 0, "{}", run.stderr);
        let mut db = e3d_io::ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
        let local = db.find_by_name("/E3DIO-LOCAL-BRAN").unwrap().unwrap();
        assert_eq!(run.report.unwrap()["ops"][1]["refno"], local.to_string());
        assert_eq!(
            super::sha256(&fixture.db(other)),
            super::sha256(&fixture.source.join(other))
        );
    }

    #[test]
    fn batch_rejection_identifies_the_op_after_rename_or_cancellation() {
        let fixture = Fixture::new();
        for (change, last) in [
            (
                json!({"op":"delete","refno":"@b"}),
                json!({"op":"set","refno":"@b","attrs":{}}),
            ),
            (
                json!({"op":"delete","refno":"@b"}),
                json!({"op":"set","refno":"@b","attrs":{"NAME":"/E3DIO-LIVE-B"}}),
            ),
            (
                json!({"op":"delete","refno":"@b"}),
                json!({"op":"insert","owner":"@b","noun":"ELBO"}),
            ),
            (
                json!({"op":"rename","refno":"@b","name":"/E3DIO-LIVE-B"}),
                json!({"op":"delete","refno":"/E3DIO-LIVE-A"}),
            ),
        ] {
            let ops = json!({"ops":[
                {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN","name":"/E3DIO-LIVE-A"},
                change, last
            ]});
            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 1, "{}", run.stderr);
            assert_eq!(run.report.unwrap()["error"]["op"], 2, "{}", run.stderr);
            fixture.verify_unchanged();
        }
    }

    #[test]
    fn batch_refuses_ambiguous_stored_names_even_with_a_routing_hint() {
        let files = ["amssys", "ams7326_0001", "ams7327_0001"];
        let (dir, source) = super::project_write_fixture::phase3_sandbox(&files);
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
        let roots = [dir.path().to_path_buf()];
        let requested = json!({"op":"set","refno":"/MDS/HANGERS","attrs":{}});
        let exact = json!({"op":"set","refno":"23710/1","attrs":{}});
        let dry =
            super::run_project_apply_in(&roots, &schema, None, &json!([exact]), &["--dry-run"]);
        assert_eq!(dry.code, 0, "{}", dry.stderr);
        for (target, ops) in [
            (None, json!([requested])),
            (Some("23710/1"), json!([requested])),
            (None, json!([exact, requested])),
            (
                None,
                json!([{"op":"reorder","refno":"23710/1","at":{"after":"/MDS/HANGERS"}}]),
            ),
        ] {
            let run = super::run_project_apply_in(&roots, &schema, target, &ops, &[]);
            assert_eq!(run.code, 1, "{}", run.stderr);
            assert!(
                run.stderr.contains("重名")
                    && run.stderr.contains("23710/1")
                    && run.stderr.contains("23711/1"),
                "{}",
                run.stderr
            );
            for file in &files[1..] {
                assert_eq!(
                    super::sha256(&dir.path().join("AvevaMarineSample/ams000").join(file)),
                    super::sha256(&source.join(file))
                );
            }
        }
    }

    #[test]
    fn empty_branch_cache_follows_the_written_head_tube() {
        use e3d_io::index::{read_spamap, SpamapRead};
        use e3d_io::session::DbView;
        use e3d_io::write::record::RecordDraft;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let catalogue = "ams7000_0001";
        fs::copy(fixture.source.join(catalogue), fixture.db(catalogue)).unwrap();
        let case: Value = serde_json::from_str(include_str!(
            "../tools/e3d/project_parity_cases/b-empty-bran-spamap/project.json"
        ))
        .unwrap();
        let mut skew = case["ops"].clone();
        skew["tail"]["pos"][1] = json!(10000.0);
        let mut reversed = case["ops"].clone();
        reversed["tail"]["dir"] = reversed["head"]["dir"].clone();
        let mut short = case["ops"].clone();
        short["tail"]["pos"][0] = json!(10000.5);
        let mut head_only = case["ops"].clone();
        head_only.as_object_mut().unwrap().remove("tail");
        for (label, ops, has_tube) in [
            ("skew", skew, false),
            ("reversed", reversed, false),
            ("short", short, false),
            ("head_only", head_only, false),
            ("straight", case["ops"].clone(), true),
        ] {
            fs::copy(fixture.source.join(PRIMARY), fixture.db(PRIMARY)).unwrap();
            let dry = fixture.apply(&ops, &["--dry-run"]);
            assert_eq!(dry.code, 0, "{label}: {}", dry.stderr);
            fixture.verify_unchanged();

            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 0, "{label}: {}", run.stderr);
            let report = run.report.unwrap();
            let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
            let branch = db.find_by_name(ops["name"].as_str().unwrap()).unwrap().unwrap();
            assert_eq!(report["branch"], branch.to_string());
            assert_eq!(report["commit"]["written"]["sesno"], db.session().sesno);
            let mut view = DbView::open(fixture.db(PRIMARY)).unwrap();
            let SpamapRead::Table { table, .. } = read_spamap(&mut view).unwrap() else {
                panic!("missing SPAMAP for {label}");
            };
            let registered = table.entries().iter().any(|e| e.refno() == branch && e.k() == 1);
            assert_eq!(registered, has_tube, "{label}");

            let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
            let record = RecordDraft::from_record_bytes(&raw).unwrap();
            assert!(record.members().is_empty());
            assert_eq!(
                record.explicit_words(e3d_attlib::db1_hash("CACHID")),
                has_tube.then(|| (0x0C00, vec![1])),
                "{label}"
            );
        }
    }

    #[test]
    fn batch_deletes_a_new_elbow_before_publishing_the_branch() {
        use e3d_io::record::element::ParsedElement;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let ops = json!({"ops":[
            {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN","name":"/CANCEL-BRAN"},
            {"op":"insert","id":"e","owner":"@b","noun":"ELBO","name":"/CANCEL-ELBO",
             "attrs":{"SPRE":"=13245/838941","LSTU":"=13245/838807","ARRI":"1","LEAV":"2"},
             "aabb":[0,0,0,10,10,10]},
            {"op":"delete","refno":"@e"}
        ]});
        let dry = fixture.apply(&ops, &["--dry-run"]);
        assert_eq!(dry.code, 0, "{}", dry.stderr);
        fixture.verify_unchanged();
        let run = fixture.apply(&ops, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let report = run.report.unwrap();
        let id = |index: usize| {
            let id = report["ops"][index]["refno"].as_str().unwrap();
            let DesignTarget::RefNo(id) = DesignTarget::parse(id).unwrap() else {
                panic!("invalid RefNo")
            };
            id
        };
        let branch = id(0);
        let elbow = id(1);
        assert_eq!(id(2), elbow);
        assert!(report["spatial"]["elements"]
            .get(elbow.to_string())
            .is_none());
        let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
        assert_eq!(
            db.session().sesno,
            report["commit"]["previous"]["sesno"].as_u64().unwrap() as u32 + 1
        );
        assert_eq!(db.find_by_name("/CANCEL-BRAN").unwrap(), Some(branch));
        assert!(db.find_by_name("/CANCEL-ELBO").unwrap().is_none());
        assert!(db.find_element(elbow).unwrap().is_none());
        let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
        let record = ParsedElement::parse_as(&raw, db.text_format()).unwrap();
        assert_eq!(record.owner, PIPE);
        assert!(record.members.is_empty());
        let draft = e3d_io::write::record::RecordDraft::from_record_bytes(&raw).unwrap();
        assert_eq!(
            draft.explicit_words(e3d_attlib::db1_hash("CACHID")),
            Some((0x0C00, vec![1]))
        );
    }

    #[test]
    fn cancelled_elbows_raise_only_the_surviving_new_branch_once() {
        use e3d_io::write::record::RecordDraft;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let ops = json!({"ops":[
            {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN","name":"/X5-KEPT"},
            {"op":"insert","owner":"@b","noun":"ELBO","id":"e1"},
            {"op":"insert","owner":"@b","noun":"ELBO","id":"e2"},
            {"op":"delete","refno":"@e1"},
            {"op":"delete","refno":"@e2"},
            {"op":"insert","id":"gone","owner":PIPE.to_string(),"noun":"BRAN","name":"/X5-GONE"},
            {"op":"insert","owner":"@gone","noun":"ELBO","id":"e3"},
            {"op":"delete","refno":"@e3"},
            {"op":"delete","refno":"@gone"},
            {"op":"insert","id":"bare","owner":PIPE.to_string(),"noun":"BRAN","name":"/X5-BARE"},
            {"op":"insert","id":"fit","owner":PIPE.to_string(),"noun":"BRAN","name":"/X5-FIT"},
            {"op":"insert","owner":"@fit","noun":"ELBO","id":"e4"},
            {"op":"insert","owner":"@fit","noun":"ELBO","id":"e5"},
            {"op":"delete","refno":"@e4"}
        ]});
        let run = fixture.apply(&ops, &["--spatial", "off"]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
        assert!(db.find_by_name("/X5-GONE").unwrap().is_none());
        for (name, members, raised) in [
            ("/X5-KEPT", 0, true),
            ("/X5-BARE", 0, false),
            ("/X5-FIT", 1, true),
        ] {
            let branch = db.find_by_name(name).unwrap().unwrap();
            let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
            let record = RecordDraft::from_record_bytes(&raw).unwrap();
            assert_eq!(record.members().len(), members, "{name}");
            assert_eq!(
                record.explicit_words(e3d_attlib::db1_hash("CACHID")),
                raised.then(|| (0x0C00, vec![1])),
                "{name}"
            );
        }
    }

    fn x5_ends() -> Value {
        json!({"HPOS":"10000 9341.29 -4004.8","HDIR":"1 0 0","HBOR":"65","HCON":"FBD",
               "TPOS":"12000 9341.29 -4004.8","TDIR":"-1 0 0","TBOR":"65","TCON":"FBD","HSTU":"=13245/838807"})
    }

    fn x5_elbow(label: &str) -> Value {
        json!({"op":"insert","id":"e","owner":"@b","noun":"ELBO","name":format!("/E3DIO-X5-{label}-ELBO"),
               "attrs":{"SPRE":"=13245/838941","LSTU":"=13245/838807","ARRI":"1","LEAV":"2",
                        "POS":"10800 9341.29 -4004.8","ORI":"0 0 0"}})
    }

    #[test]
    fn x5_empty_branches_without_and_with_cancelled_members() {
        use e3d_io::write::record::RecordDraft;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let catalogue = "ams7000_0001";
        fs::copy(fixture.source.join(catalogue), fixture.db(catalogue)).unwrap();
        let mut no_tube = x5_ends();
        no_tube.as_object_mut().unwrap().remove("HSTU");
        let mut empty_header = None;
        // The generic batch must set the endpoint flags itself. V2 retains the
        // original low-level input, V2E and V3A match E3D's actual flags.
        let mut straight = x5_ends();
        straight["LHEA"] = json!("true");
        straight["LTAI"] = json!("true");
        for (label, attrs, cancel, raised) in [
            ("V1", json!({}), false, false),
            ("V2", x5_ends(), false, false),
            ("V2H", no_tube, false, false),
            ("V2E", straight.clone(), false, true),
            ("V3A", straight, true, true),
            ("V3B", json!({}), true, true),
        ] {
            fs::copy(fixture.source.join(PRIMARY), fixture.db(PRIMARY)).unwrap();
            let name = format!("/E3DIO-X5-{label}-BRAN");
            let mut ops = vec![json!({"op":"insert","id":"b","owner":PIPE.to_string(),
                                     "noun":"BRAN","name":name,"attrs":attrs})];
            if cancel {
                ops.extend([x5_elbow(label), json!({"op":"delete","refno":"@e"})]);
            }
            let ops = json!({"ops":ops});
            let dry = fixture.apply(&ops, &["--dry-run"]);
            assert_eq!(dry.code, 0, "{label}: {}", dry.stderr);
            fixture.verify_unchanged();
            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 0, "{label}: {}", run.stderr);
            let report = run.report.unwrap();
            let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
            assert_eq!(report["commit"]["written"]["sesno"], db.session().sesno);
            let branch = db.find_by_name(&name).unwrap().unwrap();
            assert_eq!(report["ops"][0]["refno"], branch.to_string());
            let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
            let record = RecordDraft::from_record_bytes(&raw).unwrap();
            assert_eq!(record.owner, PIPE);
            assert!(record.members().is_empty(), "{label}");
            assert_eq!(
                record.explicit_words(e3d_attlib::db1_hash("CACHID")),
                raised.then(|| (0x0C00, vec![1])),
                "{label}"
            );
            let header = record.implicit()[10];
            assert_eq!(header & 0x3fff, 0, "{label}");
            let base = *empty_header.get_or_insert(header);
            assert_eq!(header, base + if raised { 3 << 14 } else { 0 }, "{label}");
            let ctx = ProjectContext::open(&fixture.config).unwrap();
            let tube = ctx.db_set.element(branch).attribute("HSTU").unwrap();
            let expected = if attrs.get("HSTU").is_some() {
                RefNo::new(13245, 838807)
            } else {
                RefNo::new(0, 0)
            };
            assert_eq!(tube, Some(DescriptorValue::RefNo(expected)), "{label}");
            if cancel {
                assert_eq!(report["ops"][1]["refno"], report["ops"][2]["refno"]);
                assert!(db
                    .find_by_name(&format!("/E3DIO-X5-{label}-ELBO"))
                    .unwrap()
                    .is_none());
            }
        }
    }

    #[test]
    fn first_head_tube_on_a_saved_empty_branch_initializes_the_cache_once() {
        use e3d_io::index::{read_spamap, SpamapRead};
        use e3d_io::session::DbView;
        use e3d_io::write::record::RecordDraft;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let catalogue = "ams7000_0001";
        fs::copy(fixture.source.join(catalogue), fixture.db(catalogue)).unwrap();
        let mut ends = x5_ends();
        let tube = ends.as_object_mut().unwrap().remove("HSTU").unwrap();
        ends["LHEA"] = json!("true");
        ends["LTAI"] = json!("true");
        let name = "/E3DIO-X5-LATE-TUBE";
        let create = json!({"op":"insert","owner":PIPE.to_string(),"noun":"BRAN","name":name,"attrs":ends});
        let set = |attrs: Value| json!({"op":"set","refno":name,"attrs":attrs});
        for (op, has_tube) in [
            (create, false),
            (set(json!({"DESC":"before tube"})), false),
            (set(json!({"HSTU":tube})), true),
            (set(json!({"TPOS":"13000 9341.29 -4004.8"})), true),
            (set(json!({"DESC":"after tube"})), true),
        ] {
            let ops = json!({"ops":[op]});
            let before = super::sha256(&fixture.db(PRIMARY));
            let preview = fixture.apply(&ops, &["--dry-run"]);
            assert_eq!(preview.code, 0, "{}", preview.stderr);
            assert_eq!(super::sha256(&fixture.db(PRIMARY)), before);
            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 0, "{}", run.stderr);
            let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
            let branch = db.find_by_name(name).unwrap().unwrap();
            let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
            let record = RecordDraft::from_record_bytes(&raw).unwrap();
            assert!(record.members().is_empty());
            let mut view = DbView::open(fixture.db(PRIMARY)).unwrap();
            let SpamapRead::Table { table, .. } = read_spamap(&mut view).unwrap() else {
                panic!("missing SPAMAP");
            };
            let head = table.entries().iter().any(|e| e.refno() == branch && e.k() == 1);
            assert_eq!(head, has_tube, "{ops}");
            assert_eq!(
                record.explicit_words(e3d_attlib::db1_hash("CACHID")),
                has_tube.then(|| (0x0C00, vec![1])),
                "{ops}"
            );
        }
    }

    #[test]
    fn committed_elbow_then_delete_advances_the_branch_cachid() {
        use e3d_io::write::record::RecordDraft;
        use e3d_io::ReadOnlyEngine;

        let fixture = Fixture::new();
        let catalogue = "ams7000_0001";
        fs::copy(fixture.source.join(catalogue), fixture.db(catalogue)).unwrap();
        let ops = json!({"ops":[
            {"op":"insert","id":"b","owner":PIPE.to_string(),"noun":"BRAN","name":"/E3DIO-X5-FIT-BRAN",
             "attrs":x5_ends()},
            x5_elbow("FIT")
        ]});
        let run = fixture.apply(&ops, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let report = run.report.unwrap();
        let first = report["commit"]["written"]["sesno"].as_u64().unwrap() as u32;
        let read_branch = |sesno| {
            let mut db = ReadOnlyEngine::open(fixture.db(PRIMARY)).unwrap();
            assert_eq!(db.session().sesno, sesno);
            let branch = db.find_by_name("/E3DIO-X5-FIT-BRAN").unwrap().unwrap();
            assert_eq!(report["ops"][0]["refno"], branch.to_string());
            let raw = db.find_element(branch).unwrap().unwrap().raw_bytes;
            let record = RecordDraft::from_record_bytes(&raw).unwrap();
            assert_eq!(record.owner, PIPE);
            let cache = record.explicit_words(e3d_attlib::db1_hash("CACHID"));
            (record.members().to_vec(), cache, db)
        };
        let (members, cache, mut db) = read_branch(first);
        let elbow = db.find_by_name("/E3DIO-X5-FIT-ELBO").unwrap().unwrap();
        assert_eq!(members, [elbow]);
        assert_eq!(cache, Some((0x0C00, vec![1])));
        drop(db);

        let delete = json!({"ops":[{"op":"delete","refno":elbow.to_string()}]});
        let run = fixture.apply(&delete, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let (members, cache, mut db) = read_branch(first + 1);
        assert!(members.is_empty());
        assert!(db.find_by_name("/E3DIO-X5-FIT-ELBO").unwrap().is_none());
        assert!(db.find_element(elbow).unwrap().is_none());
        assert_eq!(cache, Some((0x0C00, vec![2])));
    }

    #[test]
    fn copied_report_must_match_the_actual_session_bytes() {
        let fixture = Fixture::new();
        let root = fixture.dir.path();
        let original = fixture.apply(&super::connected_branch(), &[]);
        assert_eq!(original.code, 0, "{}", original.stderr);
        let report = original.report.unwrap();
        let saved = root.join("original.json");
        fs::write(&saved, report.to_string()).unwrap();
        let check = |path: &Path, ok: bool| {
            let result = std::process::Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
                .arg("verify-recovery")
                .arg("--root")
                .arg(root)
                .arg("--report")
                .arg(path)
                .output()
                .unwrap();
            let evidence: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(result.status.success(), ok, "{evidence}");
            evidence
        };
        check(&saved, true);
        for db in [PRIMARY, PEER] {
            fs::copy(fixture.source.join(db), fixture.db(db)).unwrap();
        }
        let mut changed = super::connected_branch();
        changed["tail"]["pos"][0] = json!(12100.0);
        let second = fixture.apply(&changed, &[]);
        assert_eq!(second.code, 0, "{}", second.stderr);
        let new_report = second.report.unwrap();
        assert_eq!(report["branch"], new_report["branch"]);
        assert_eq!(report["commit"]["written"], new_report["commit"]["written"]);
        let verified = check(&root.join("report.json"), true);
        let mismatch = check(&saved, false);
        assert_eq!(mismatch["primary"]["session_status"], "content_mismatch");
        assert_eq!(
            verified["primary"]["actual_sha256"],
            new_report["primary_appended_sha256"]
        );
        assert_eq!(
            verified["peers"][0]["actual_sha256"],
            new_report["peer_commits"][0]["appended_sha256"]
        );
        let mut bad_peer = new_report;
        bad_peer["peer_commits"][0]["appended_sha256"] = json!("0".repeat(64));
        fs::write(&saved, bad_peer.to_string()).unwrap();
        assert_eq!(
            check(&saved, false)["peers"][0]["session_status"],
            "content_mismatch"
        );
    }

    #[test]
    fn branch_extras_cannot_override_connections_or_explicit_fields() {
        let fixture = Fixture::new();
        for (key, value) in [
            ("hReF", "24381/179315"),
            ("TREF", "24381/179315"),
            ("HPOS", "0 0 0"),
            ("HCON", "CLO"),
            ("LTAI", "false"),
            ("NAME", "/E3DIO-OTHER"),
            ("HSTU", "0/0"),
            ("PSPE", "0/0"),
        ] {
            let mut ops = super::connected_branch();
            ops["extra_attrs"] = json!({(key):value});
            let run = fixture.apply(&ops, &[]);
            assert_eq!(run.code, 1, "accepted {key}: {}", run.stdout);
            let message = run.report.unwrap()["error"]["message"]
                .as_str()
                .unwrap()
                .to_owned();
            assert!(
                message.contains("extra_attrs") && message.contains(key),
                "{message}"
            );
            fixture.verify_unchanged();
        }
        let ops = json!({"kind":"create_branch","extra_attrs":{"href":"24381/57710"}});
        let run = fixture.apply(&ops, &["--dry-run"]);
        assert_eq!(run.code, 1, "{}", run.stdout);
        assert!(run.stderr.contains("href"), "{}", run.stderr);
        fixture.verify_unchanged();
    }

    #[test]
    fn branch_member_extras_cannot_replace_the_member_pose() {
        let fixture = Fixture::new();
        let mut ops = super::connected_branch();
        ops["members"] = json!([{
            "noun":"ELBO","pos":[10800.0,9341.29,-4004.8],"extra_attrs":{"pos":"0 0 0"}
        }]);
        let run = fixture.apply(&ops, &["--dry-run", "--spatial", "off"]);
        assert_eq!(run.code, 1, "{}", run.stdout);
        assert!(
            run.stderr.contains("members[0].extra_attrs") && run.stderr.contains("pos"),
            "{}",
            run.stderr
        );
        fixture.verify_unchanged();
    }

    #[test]
    fn branch_shared_peer_has_one_cref_write_and_unrelated_extras_survive() {
        let fixture = Fixture::new();
        let mut ops = super::connected_branch();
        ops["tail"] = ops["head"].clone();
        ops["extra_attrs"] = json!({"DESC":"shared target"});
        let run = fixture.apply(&ops, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let report = run.report.unwrap();
        assert_eq!(report["peer_commits"][0]["targets"], json!(["24381/57710"]));
        let journal = super::verified_journal(fixture.dir.path(), &report);
        assert_eq!(journal["connections"].as_array().unwrap().len(), 3);
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        let id = ctx
            .resolve_target(&DesignTarget::Name("/CLI-PEER-LOCK-TEST".into()))
            .unwrap()
            .refno;
        assert_eq!(report["branch"], id.to_string());
        let element = ctx.db_set.element(id);
        assert_eq!(
            element.attribute("DESC").unwrap(),
            Some(DescriptorValue::Text("shared target".into()))
        );
        assert_eq!(
            element.attribute("HREF").unwrap(),
            element.attribute("TREF").unwrap()
        );
    }

    #[test]
    fn explicit_branch_ends_must_have_a_usable_direction() {
        let fixture = Fixture::new();
        for (side, flags) in [("head", &["--dry-run"][..]), ("tail", &[])] {
            let mut ops = super::connected_branch();
            ops[side] = json!({"mode":"explicit","pos":[10000.0,9341.29,-4004.8],
                "dir":[0,0,0],"bore":65.0,"con":"FBD"});
            let run = fixture.apply(&ops, flags);
            assert_eq!(run.code, 1, "accepted {side} with a zero direction");
            assert!(
                run.stderr.contains(&format!("{side}.dir")),
                "{}",
                run.stderr
            );
            fixture.verify_unchanged();
        }
        let mut ops = super::connected_branch();
        ops["tail"]["dir"] = json!([-4, 0, 0]);
        let run = fixture.apply(&ops, &["--dry-run"]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        fixture.verify_unchanged();
    }

    #[test]
    fn explicit_branch_geometry_is_validated_for_rust_callers_without_spatial_checks() {
        let mut fixture = Fixture::new();
        fixture.config.spatial = SpatialPolicy::Off;
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        let mut spec = BranchCreateSpec::default();
        for (field, pos, dir, bore) in [
            ("pos", [0., f64::NAN, 1.], [1., 0., 0.], 65.0),
            ("dir", [0.; 3], [0., f64::INFINITY, 0.], 65.0),
            ("dir", [0.; 3], [0.; 3], 65.0),
            ("bore", [0.; 3], [1., 0., 0.], -1.0),
            ("bore", [0.; 3], [1., 0., 0.], f64::NAN),
        ] {
            spec.tail = BranchEndSpec::Explicit {
                pos_mm: pos,
                dir,
                bore_mm: bore,
                connection: None,
            };
            let err = ctx
                .create_branch(
                    &DesignTarget::RefNo(PIPE),
                    &spec,
                    &fixture.config,
                    &request(),
                    false,
                )
                .expect_err("invalid explicit tail geometry");
            assert!(err.to_string().contains(&format!("tail.{field}")), "{err}");
        }
        spec.tail = BranchEndSpec::Unset;
        let mut member = e3d_io::write::BranchMemberSpec::new("ELBO", [f64::NAN, 0., 0.]);
        for (field, pos, ori) in [
            ("pos", [f64::NAN, 0., 0.], None),
            ("ori", [0.; 3], Some([0., f64::INFINITY, 0.])),
        ] {
            member.pos_mm = pos;
            member.ori_deg = ori;
            spec.members = vec![member.clone()];
            let err = ctx
                .create_branch(
                    &DesignTarget::RefNo(PIPE),
                    &spec,
                    &fixture.config,
                    &request(),
                    false,
                )
                .expect_err("invalid member geometry");
            assert!(
                err.to_string().contains(&format!("members[0].{field}")),
                "{err}"
            );
        }
        fixture.verify_unchanged();
    }

    #[test]
    fn occupied_cref_refuses_a_second_branch_in_both_policies() {
        let fixture = Fixture::new();
        let mut ops = super::connected_branch();
        let first = fixture.apply(&ops, &[]);
        assert_eq!(first.code, 0, "{}", first.stderr);
        let report = first.report.unwrap();
        let branch = report["branch"].as_str().unwrap();
        let base = report["commit"]["previous"]["sesno"].to_string();
        let hashes = || [PRIMARY, PEER].map(|name| super::sha256(&fixture.db(name)));
        let before = hashes();
        ops["name"] = json!("/E3DIO-SECOND-BRANCH");
        for options in [
            &["--dry-run"][..],
            &[],
            &["--peer-policy", "allow-one-way"],
            &["--base", &base, "--on-clash", "writer-wins"],
        ] {
            let run = fixture.apply(&ops, options);
            assert_eq!(run.code, 1, "accepted {options:?}: {}", run.stdout);
            assert!(
                run.stderr.contains("CREF")
                    && run.stderr.contains("24381/57710")
                    && run.stderr.contains(branch),
                "{}",
                run.stderr
            );
            assert_eq!(hashes(), before);
        }
        // A busy peer does not cancel the fact that this nozzle is occupied.
        let mut lock = e3d_io::write::PageFile::open(fixture.db(PEER)).unwrap();
        lock.lock_for_write().unwrap();
        for options in [
            &["--peer-policy", "allow-one-way", "--dry-run"][..],
            &["--peer-policy", "allow-one-way"],
            &["--peer-policy", "allow-one-way", "--base", &base, "--on-clash", "writer-wins"],
            &[],
        ] {
            let run = fixture.apply(&ops, options);
            assert_eq!(run.code, 1, "accepted occupied, locked peer {options:?}: {}", run.stdout);
            assert!(run.stderr.contains("CREF") && run.stderr.contains("24381/57710")
                    && run.stderr.contains(branch), "{}", run.stderr);
            assert_eq!(hashes(), before);
        }
        drop(lock);
        // The caller can explicitly opt out of the reciprocal update.
        ops["head"]["write_peer_cref"] = json!(false);
        let skip = fixture.apply(&ops, &[]);
        assert_eq!(skip.code, 0, "{}", skip.stderr);
        assert_eq!(skip.report.unwrap()["peer_commits"], json!([]));
        assert_eq!(super::sha256(&fixture.db(PEER)), before[1]);
    }

    #[test]
    fn explicitly_omitted_peer_is_reported_without_touching_it() {
        let fixture = Fixture::new();
        let peer = fixture.db(PEER);
        let before = super::sha256(&peer);
        let mut ops = super::connected_branch();
        ops["head"]["write_peer_cref"] = json!(false);
        let run = fixture.apply(&ops, &[]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        let report = run.report.unwrap();
        assert_eq!(report["head_connection"]["write_peer_cref"], false);
        assert_eq!(report["peer_commits"], json!([]));
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .arg("verify-recovery")
            .arg("--root")
            .arg(fixture.dir.path())
            .arg("--report")
            .arg(fixture.dir.path().join("report.json"))
            .output()
            .unwrap();
        let verified: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(result.status.success(), "{verified}");
        assert_eq!(verified["one_way_notices"][0]["status"], "not_requested");
        let journal = super::verified_journal(fixture.dir.path(), &report);
        assert_eq!(journal["one_way"][0]["status"], "not_requested");
        assert_eq!(super::sha256(&peer), before);
    }

    #[cfg(windows)]
    #[test]
    fn cli_reports_primary_and_peer_page_zero_write_failures() {
        use super::windows_byte_lock::RawByteLock;
        use e3d_io::session::DbView;

        let fixture = Fixture::new();
        let primary = fixture.db(PRIMARY);
        let peer = fixture.db(PEER);
        let target = RefNo::new(24381, 57710);
        let before_cref = ProjectContext::open(&fixture.config)
            .unwrap()
            .db_set
            .element(target)
            .attribute("CREF")
            .unwrap();
        let latest = |path: &Path| DbView::open(path).unwrap().session().sesno;
        let base = latest(&primary);
        let peer_base = latest(&peer);
        let before_peer = super::sha256(&peer);

        // A shared lock on one byte of LSPGNO allows the sentinel, staging,
        // and page-0 reads. Only publishing the chosen file is refused.
        let fail_publish = |path: &Path| {
            let _lock = RawByteLock::acquire(path, 0x28, false);
            let run = fixture.apply(&super::connected_branch(), &[]);
            assert_eq!(run.code, 1, "{}", run.stderr);
            let report = run.report.unwrap();
            assert!(report["error"]["op"].is_null());
            assert!(run
                .stderr
                .contains(report["error"]["message"].as_str().unwrap()));
            let recovery = &report["recovery"];
            assert_eq!(recovery["primary_dbno"], 7999, "{report}");
            assert_eq!(recovery["parent_pipe"], "24383/66458");
            assert_eq!(recovery["head_connection"]["target"], "24381/57710");
            assert_eq!(recovery["tail_connection"], Value::Null);
            assert_eq!(
                Path::new(recovery["primary_path"].as_str().unwrap()),
                primary
            );
            assert_eq!(recovery["primary_sesno"], base + 1);
            assert_eq!(
                recovery["primary_appended_sha256"].as_str().unwrap().len(),
                64
            );
            assert_eq!(recovery["rollback_failures"], json!([]));
            assert_eq!(recovery["committed_peers"], json!([]));
            recovery.clone()
        };
        let uncertain = fail_publish(&primary);
        assert_eq!(uncertain["kind"], "primary_commit_uncertain");
        assert_eq!(uncertain["primary_status"], "verify");
        assert!(uncertain["failed_peer"].is_null());
        assert_eq!(
            uncertain["unattempted_peers"][0]["targets"],
            json!(["24381/57710"])
        );
        assert_eq!(
            uncertain["unattempted_peers"][0]["appended_sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        assert_eq!(latest(&primary), base);
        assert_eq!(super::sha256(&peer), before_peer);

        let partial = fail_publish(&peer);
        assert_eq!(partial["kind"], "partial_commit");
        assert_eq!(partial["primary_status"], "committed");
        assert_eq!(partial["failed_peer"]["dbno"], 7997);
        assert_eq!(
            Path::new(partial["failed_peer"]["path"].as_str().unwrap()),
            peer
        );
        assert_eq!(partial["failed_peer"]["staged_sesno"], peer_base + 1);
        assert_eq!(
            partial["failed_peer"]["appended_sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        assert_eq!(partial["failed_peer"]["targets"], json!(["24381/57710"]));
        assert_eq!(partial["unattempted_peers"], json!([]));
        assert_eq!(latest(&primary), base + 1);
        assert_eq!(latest(&peer), peer_base);
        let actual = DesignTarget::parse(partial["branch"].as_str().unwrap()).unwrap();
        let DesignTarget::RefNo(branch) = actual else {
            panic!("expected BRAN RefNo")
        };
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        assert_eq!(
            ctx.db_set.element(branch).attribute("HREF").unwrap(),
            Some(DescriptorValue::RefNo(target))
        );
        assert_ne!(before_cref, Some(DescriptorValue::RefNo(branch)));
        assert_eq!(
            ctx.db_set.element(target).attribute("CREF").unwrap(),
            before_cref
        );
    }

    #[cfg(windows)]
    #[test]
    fn failed_peer_reports_the_reminted_branch_from_a_historical_base() {
        use super::windows_byte_lock::RawByteLock;

        let fixture = Fixture::new();
        let primary = fixture.db(PRIMARY);
        let peer = fixture.db(PEER);
        let original_bucket = PageFile::open(&primary).unwrap().read_page(1).unwrap();
        let first = fixture.apply(
            &json!({"kind": "create_branch", "name": "/CLI-TAKEN-BRAN"}),
            &["--spatial", "off"],
        );
        assert_eq!(first.code, 0, "{}", first.stderr);
        let first = first.report.unwrap();
        let base = first["commit"]["previous"]["sesno"]
            .as_u64()
            .unwrap()
            .to_string();
        // Recreate a stale allocator only on this disposable copy: the base
        // would issue the same number that the first branch now occupies.
        {
            let mut file = PageFile::open(&primary).unwrap();
            file.lock_for_write().unwrap();
            assert_ne!(file.read_page(1).unwrap(), original_bucket);
            file.write_page(1, &original_bucket).unwrap();
            file.sync().unwrap();
        }
        let snapshot = fixture.dir.path().join("pre-merge");
        fs::copy(&primary, &snapshot).unwrap();
        let apply = || fixture.apply(&super::connected_branch(), &["--base", &base]);
        let success = apply();
        assert_eq!(success.code, 0, "{}", success.stderr);
        let success = success.report.unwrap();
        assert_ne!(success["branch"], first["branch"]);
        assert_eq!(
            success["commit"]["reminted"],
            json!([{
                "given": first["branch"], "written": success["branch"]
            }])
        );

        // Same starting bytes, this time with the peer's publication blocked.
        fs::copy(snapshot, &primary).unwrap();
        fs::copy(fixture.source.join(PEER), &peer).unwrap();
        let _lock = RawByteLock::acquire(&peer, 0x28, false);
        let failed = apply();
        assert_eq!(failed.code, 1, "{}", failed.stderr);
        let report = failed.report.unwrap();
        let recovery = &report["recovery"];
        assert_eq!(recovery["kind"], "partial_commit");
        assert_eq!(recovery["branch"], success["branch"]);
        for key in ["parent_pipe", "head_connection", "tail_connection"] {
            assert_eq!(recovery[key], success[key], "{key}");
        }
        assert_eq!(
            recovery["primary_sesno"],
            success["commit"]["written"]["sesno"]
        );
        let DesignTarget::RefNo(actual) =
            DesignTarget::parse(recovery["branch"].as_str().unwrap()).unwrap()
        else {
            panic!("expected BRAN RefNo")
        };
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        assert_eq!(
            ctx.db_set.element(actual).stored_name().unwrap().as_deref(),
            Some("/CLI-PEER-LOCK-TEST")
        );
    }

    #[cfg(windows)]
    #[test]
    fn failed_peer_restore_is_fatal_even_when_one_way_writes_are_allowed() {
        use super::windows_byte_lock::RawByteLock;
        use e3d_io::session::DbView;

        let fixture = Fixture::new();
        let primary = fixture.db(PRIMARY);
        let peer = fixture.db(PEER);
        let page = DbView::open(&peer).unwrap().session().end.page + 2;
        let size = PageFile::open(&peer).unwrap().page_size().bytes();
        // The shared lock permits saving the old bytes but blocks both the
        // second staged page and its restoration. Earlier writes must be undone.
        let offset = u64::from(page) * size as u64;
        fs::OpenOptions::new()
            .write(true)
            .open(&peer)
            .unwrap()
            .set_len(offset + 17)
            .unwrap();
        let before = super::sha256(&peer);
        let _lock = RawByteLock::acquire(&peer, offset, false);
        for policy in ["allow-one-way", "require-both"] {
            let run = fixture.apply(&super::connected_branch(), &["--peer-policy", policy]);
            assert_eq!(run.code, 1, "{policy}: {}", run.stderr);
            let report = run.report.unwrap();
            let recovery = &report["recovery"];
            assert_eq!(recovery["kind"], "rollback_failed", "{report}");
            let page_label = format!("page {page}:");
            assert!(recovery["cause"].as_str().unwrap().contains(&page_label));
            let failures = recovery["rollback_failures"].as_array().unwrap();
            assert_eq!(failures.len(), 1);
            assert_eq!(failures[0]["dbno"], 7997);
            assert_eq!(Path::new(failures[0]["path"].as_str().unwrap()), peer);
            assert!(failures[0]["message"]
                .as_str()
                .unwrap()
                .contains(&page_label));
            assert_eq!(super::sha256(&peer), before);
            assert!(fs::read(&primary).unwrap() == fs::read(fixture.source.join(PRIMARY)).unwrap());
        }
    }

    fn request() -> SessionRequest<'static> {
        SessionRequest {
            user: "e3dio",
            comment: "phase-3 refusal regression",
            clock: None,
        }
    }

    fn primary_refusal(ctx: &ProjectContext, fixture: &Fixture) -> ProjectWriteError {
        ctx.create_branch(
            &DesignTarget::RefNo(PIPE),
            &BranchCreateSpec {
                name: Some("/E3DIO-X2-REFUSED".into()),
                ..Default::default()
            },
            &fixture.config,
            &request(),
            false,
        )
        .expect_err("primary database must refuse a real commit")
    }

    #[test]
    fn locked_tee_tail_refuses_both_databases() {
        let fixture = Fixture::new();
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        assert_eq!(
            ctx.db_set.element(TEE).element_type().unwrap().trim(),
            "TEE"
        );
        let peer = fixture.db(PEER);
        let mut lock = PageFile::open(&peer).unwrap();
        lock.lock_for_write().unwrap();
        // The P3 TEE and P-points match the native d-conn-pt-tee parity case.
        let spec = BranchCreateSpec {
            name: Some("/E3DIO-X2-LOCKED-TEE".into()),
            head: BranchEndSpec::Explicit {
                pos_mm: [42643.72, -19357.3, 1602.31],
                dir: [0.0, 0.0, -1.0],
                bore_mm: 65.0,
                connection: Some("FBD".into()),
            },
            tail: BranchEndSpec::ConnectTo {
                target: DesignTarget::RefNo(TEE),
                ppoint: Some(3),
                write_peer_cref: true,
            },
            ..Default::default()
        };
        let err = ctx
            .create_branch(
                &DesignTarget::RefNo(PIPE),
                &spec,
                &fixture.config,
                &request(),
                false,
            )
            .expect_err("RequireBoth must roll back a locked TEE tail");
        assert!(
            matches!(&err, ProjectWriteError::Transaction(TransactionError::Write(
            WriteError::Locked { path })) if path == &peer),
            "unexpected refusal: {err:?}"
        );
        fixture.verify_unchanged();
    }

    #[cfg(windows)] // Windows enforces this bit for a write-mode open.
    #[test]
    fn project_apply_refuses_readonly_target() {
        let fixture = Fixture::new();
        let mut ctx = ProjectContext::open(&fixture.config).unwrap();
        let binding = ctx
            .binding
            .databases
            .iter_mut()
            .find(|db| db.declared.dbno == PIPE.dbno())
            .unwrap();
        assert!(binding.declared.access.writable());
        // Exercise the logical ACCESSDB=Read gate separately from the physical file bit.
        binding.declared.access.access = Some("Read".to_owned());
        let logical = primary_refusal(&ctx, &fixture);
        assert!(
            matches!(&logical, ProjectWriteError::ReadOnlyDb { dbno, .. } if *dbno == PIPE.dbno()),
            "unexpected logical refusal: {logical:?}"
        );
        fixture.verify_unchanged();
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        let path = fixture.db(PRIMARY);
        let original = fs::metadata(&path).unwrap().permissions();
        let mut readonly = original.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        // Reset even on panic so the temporary project can be removed on Windows.
        struct Restore(PathBuf, fs::Permissions);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.0, self.1.clone());
            }
        }
        let _restore = Restore(path.clone(), original);
        let err = primary_refusal(&ctx, &fixture);
        assert!(
            matches!(&err, ProjectWriteError::Transaction(TransactionError::Write(
            WriteError::Io { path: p, source })) if p == &path && source.kind() == std::io::ErrorKind::PermissionDenied),
            "unexpected physical read-only refusal: {err:?}"
        );
        fixture.assert_cli_refused(&err);
        fixture.verify_unchanged();
    }

    #[cfg_attr(
        not(windows),
        ignore = "requires frozen AMS and the E3D 3.1 schema binaries"
    )]
    #[test]
    fn project_apply_refuses_lrefo_target() {
        let fixture = Fixture::new();
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        let db = &ctx.binding.bound_db(PIPE.dbno()).unwrap().declared;
        assert!(db.access.writable());
        let db_element = db.element;
        let sys_template = ctx.schema.template("SYST").unwrap();
        drop(ctx);
        // Persist the DB declaration in the disposable SYS, not just an in-memory flag:
        // the CLI is a separate process and must rediscover LREFO itself.
        let mut templates = TemplateProvider::open(&sys_template, None).unwrap();
        let mut tx = Transaction::open(fixture.db("amssys"), &mut templates)
            .unwrap()
            .with_spatial(SpatialPolicy::Off);
        tx.set_value(db_element, "LREFO", &DescriptorValue::Bool(true))
            .unwrap();
        tx.commit(&request()).expect("set LREFO on disposable SYS");
        let ctx = ProjectContext::open(&fixture.config).unwrap();
        let db = &ctx.binding.bound_db(PIPE.dbno()).unwrap().declared;
        assert!(
            db.access.reference_only && db.access.access.is_none(),
            "{:?}",
            db.access
        );
        let err = primary_refusal(&ctx, &fixture);
        assert!(
            matches!(&err, ProjectWriteError::ReadOnlyDb { dbno, name }
            if *dbno == PIPE.dbno() && name == &db.name),
            "unexpected LREFO refusal: {err:?}"
        );
        fixture.assert_cli_refused(&err);
        fixture.verify_unchanged();
    }
}
