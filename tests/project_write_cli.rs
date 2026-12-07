use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use e3d_io::mdb::DesignTarget;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::write::{PageFile, ProjectContext, ProjectOpenConfig};
use e3d_io::RefNo;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const ORIGINAL_AMS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample";
const ORIGINAL_ROOT: &str = r"D:\AVEVA\Projects\E3D3.1";

const SANDBOX_FILES: &[&str] = &[
    "amssys",
    "amscom",
    "ams1112_0001",
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams6890_0001",
    "ams7000_0001",
    "ams7326_0001",
    "ams7327_0001",
    "ams7742_0001",
    "ams7997_0001",
    "ams7998_0001",
    "ams7999_0001",
    "ams8000_0001",
];

fn setup_sandbox() -> Option<(tempfile::TempDir, PathBuf)> {
    let src = Path::new(ORIGINAL_AMS);
    if !src.join("ams000/amssys").exists() {
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let ams000 = dir.path().join("AvevaMarineSample").join("ams000");
    fs::create_dir_all(&ams000).ok()?;
    for name in SANDBOX_FILES {
        let from = src.join("ams000").join(name);
        if from.exists() {
            fs::copy(&from, ams000.join(name)).ok()?;
        }
    }
    let schema = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
    Some((dir, schema))
}

fn sha256(path: &Path) -> Vec<u8> {
    Sha256::digest(&fs::read(path).expect("read db bytes")).to_vec()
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
    let ops_path = sandbox_root.join("ops.json");
    let report_path = sandbox_root.join("report.json");
    let _ = fs::remove_file(&report_path);
    fs::write(&ops_path, serde_json::to_string_pretty(ops).unwrap()).unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
    cmd.arg("project-apply")
        .arg("--root")
        .arg(sandbox_root)
        .arg("--root")
        .arg(ORIGINAL_ROOT)
        .arg("--project")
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

    let conn_ops = json!({
        "kind": "create_branch",
        "name": "/CLI-PEER-LOCK-TEST",
        "head": { "mode": "connect_to", "target": "24381/57710", "ppoint": 1, "write_peer_cref": true },
        "tail": { "mode": "explicit", "pos": [12000.0, 9341.29, -4004.8], "dir": [-1.0, 0.0, 0.0], "bore": 65.0, "con": "FBD" }
    });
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
    assert_eq!(sha256(&db7997), before_7997);
}

#[test]
fn cli_dry_run_and_real_commit_write_branch_members_and_peer_cref() {
    let Some((dir, schema)) = setup_sandbox() else {
        return;
    };
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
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
        vec![dir.path().to_path_buf(), PathBuf::from(ORIGINAL_ROOT)],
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
