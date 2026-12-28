//! Exercise both the Rust and CLI publication paths on an independent complete MDB.
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(name: &str, args: &[&str], code: i32) -> Value {
    let out = Command::new(if name == "verify-recovery" {
        env!("CARGO_BIN_EXE_e3d-descriptor")
    } else {
        env!("CARGO_BIN_EXE_e3d-write")
    })
    .arg(name)
    .args(args)
    .output()
    .unwrap();
    let message = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(code),
        "{name}: {message} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "bad {name} result {message} {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(value["replay_allowed"], false);
    value
}

#[test]
fn refuses_unreviewed_writes_before_opening_any_directory() {
    for (name, args) in [
        (
            "project-connection-commit",
            vec!["--root", "absent", "--plan", "absent"],
        ),
        (
            "project-connection-commit",
            vec![
                "--in-place",
                "--in-place",
                "--root",
                "absent",
                "--plan",
                "absent",
            ],
        ),
        (
            "project-connection-copy",
            vec![
                "--in-place",
                "--root",
                "absent",
                "--plan",
                "absent",
                "--output",
                "absent",
            ],
        ),
        (
            "project-connection-preview",
            vec!["--peer-policy", "allow-one-way"],
        ),
        ("project-connection-preview", vec!["--spatial", "off"]),
        ("project-connection-preview", vec!["--base", "1214"]),
    ] {
        let row = run(name, &args, 1);
        assert_eq!(row["status"], "refused");
        assert!(row["reason"].as_str().is_some_and(|s| s.contains("--")));
    }
}

fn arg(path: &Path) -> &str {
    path.to_str().unwrap()
}
fn source() -> PathBuf {
    PathBuf::from(
        std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").expect("complete local MDB required"),
    )
}
fn schema() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31")
}
fn preview(root: &Path, target: &str, ops: Value, state: &Path) -> Value {
    let file = state.join("ops.json");
    fs::write(&file, ops.to_string()).unwrap();
    let row = run(
        "project-connection-preview",
        &[
            "--root",
            arg(root),
            "--schema",
            arg(&schema()),
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            target,
            "--ops",
            arg(&file),
            "--state-dir",
            arg(state),
        ],
        0,
    );
    assert_eq!(row["status"], "previewed");
    assert!(!Path::new(row["plan"].as_str().unwrap())
        .with_file_name("preview")
        .exists());
    assert_eq!(row["format"], "project/5");
    assert!(!Path::new(row["plan"].as_str().unwrap())
        .with_file_name("journal.jsonl")
        .exists());
    row
}
#[test]
#[ignore = "Requires independent AMS + ACP + SCB Windows project and disk space"]
fn reconnect_copy_is_verified_and_restores_preimages() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source();
    let dst = tmp.path().join("delivered");
    let row = preview(
        &src,
        "/IO-EQUIP-065/B1",
        json!({"kind":"reconnect_nozzle","end":"tail","expected_old":"24381/57801","new":"24381/57803"}),
        tmp.path(),
    );
    let plan = row["plan"].as_str().unwrap();
    let receipt = run(
        "project-connection-copy",
        &["--root", arg(&src), "--plan", plan, "--output", arg(&dst)],
        0,
    );
    let log = receipt["journal"].as_str().unwrap();
    let verified = run(
        "verify-recovery",
        &[
            "--root",
            arg(&dst),
            "--schema",
            arg(&schema()),
            "--journal",
            log,
        ],
        0,
    );
    assert_eq!(verified["status"], "verified");
    assert_eq!(verified["journal_format"], "project/5");
    assert_eq!(verified["operation_id"], row["operation_id"]);
    assert_eq!(verified["databases"][0]["dbno"], 8000);
    assert_eq!(verified["databases"][1]["dbno"], 7997);
    let dest = tmp.path().join("dbs");
    let restored = run(
        "project-restore-copy",
        &[
            "--root",
            arg(&dst),
            "--schema",
            arg(&schema()),
            "--journal",
            log,
            "--output",
            arg(&dest),
        ],
        0,
    );
    assert_eq!(restored["status"], "restored_copy");
    for n in [7997, 8000] {
        let db = format!("AvevaMarineSample/ams000/ams{n}_0001");
        assert_eq!(sha(&src.join(&db)), sha(&dest.join(format!("db-{n}.db"))));
        assert_ne!(sha(&src.join(&db)), sha(&dst.join(&db)));
    }
}
fn sha(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    std::io::copy(&mut fs::File::open(path).unwrap(), &mut hasher).unwrap();
    format!("{:x}", hasher.finalize())
}

fn private_copy(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for item in fs::read_dir(from).unwrap() {
        let item = item.unwrap();
        let dst = to.join(item.file_name());
        let kind = item.file_type().unwrap();
        if kind.is_dir() {
            private_copy(&item.path(), &dst);
        } else {
            assert!(kind.is_file());
            fs::copy(item.path(), dst).unwrap();
        }
    }
}

fn hashes(root: &Path) -> std::collections::BTreeMap<PathBuf, String> {
    fn collect(root: &Path, base: &Path, output: &mut std::collections::BTreeMap<PathBuf, String>) {
        for item in fs::read_dir(root).unwrap() {
            let file = item.unwrap();
            let path = file.path();
            if file.file_type().unwrap().is_dir() {
                collect(&path, base, output);
            } else {
                assert!(file.file_type().unwrap().is_file());
                output.insert(path.strip_prefix(base).unwrap().to_owned(), sha(&path));
            }
        }
    }
    let mut result = std::collections::BTreeMap::new();
    collect(root, root, &mut result);
    result
}

fn new_connected(root: &Path, pipe: bool) -> (&'static str, Value) {
    use e3d_io::mdb::DesignTarget;
    use e3d_io::write::{ProjectContext, ProjectOpenConfig};
    let cfg = ProjectOpenConfig::new(vec![root.to_owned()], "AMS", "/ALL", schema());
    let ctx = ProjectContext::open(&cfg).unwrap();
    let peer = "24381/57802";
    let cp = ctx
        .evaluate_connection_point(&DesignTarget::parse(peer).unwrap(), Some(1))
        .unwrap();
    let tip: [f64; 3] = std::array::from_fn(|i| cp.world_pos_mm[i] + cp.world_dir[i] * 2000.);
    let mut branch = json!({"name":"/MANAGED-CONNECT/B1",
        "head":{"mode":"connect_to","target":peer,"ppoint":1,"write_peer_cref":true},
        "tail":{"mode":"explicit","pos":tip,"dir":cp.world_dir.map(|v|-v),"bore":cp.bore_mm,"con":cp.connection}});
    if pipe {
        (
            "24384/47",
            json!({"kind":"create_pipe","name":"/MANAGED-CONNECT","pspe":"/UAC1","branch":branch}),
        )
    } else {
        branch["pspe"] = json!("/UAC1");
        branch["kind"] = json!("create_branch");
        ("/IO-EQUIP-065", branch)
    }
}

fn check_publication(kind: &str, in_place: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let src = source();
    let dst = tmp.path().join("delivered");
    if in_place {
        private_copy(&src, &dst);
    }
    let input = if in_place { &dst } else { &src };
    let before = hashes(input);
    let (target, ops) = match kind {
        "create_pipe" => new_connected(input, true),
        "create_branch" => new_connected(input, false),
        "reconnect_nozzle" => (
            "/IO-EQUIP-065/B1",
            json!({"kind":"reconnect_nozzle","end":"tail","expected_old":"24381/57801","new":"24381/57803"}),
        ),
        _ => unreachable!(),
    };
    let plan = preview(input, target, ops, tmp.path());
    let path = plan["plan"].as_str().unwrap();
    assert_eq!(before, hashes(input));
    assert_eq!(plan["impact"]["kind"], kind);
    let payload = fs::read(path).unwrap();
    fs::write(path, b"{}").unwrap();
    run(
        "project-connection-commit",
        &["--root", arg(input), "--plan", path, "--in-place"],
        1,
    );
    fs::write(path, &payload).unwrap();
    if kind == "reconnect_nozzle" && in_place {
        let old: Value = serde_json::from_slice(&payload).unwrap();
        for (pointer, replacement) in [
            ("/action/spec/end", json!("Head")),
            ("/impact/ports/new/refno", json!("24381/57802")),
            ("/impact/route_before/0/HPOS", json!(["9", "8", "7"])),
            (
                "/readback/branches/0/records/0/fields/TPOS",
                json!(["9", "8", "7"]),
            ),
            ("/databases/0/append_pages", json!(99)),
            ("/backup_bytes", json!(1)),
            ("/copy_bytes", json!(1)),
            ("/catalogue_inputs/0/file_id", json!("other")),
        ] {
            let mut changed = old.clone();
            *changed.pointer_mut(pointer).unwrap() = replacement;
            let scratch = Path::new(path).with_file_name("edit.json");
            fs::write(&scratch, serde_json::to_vec_pretty(&changed).unwrap()).unwrap();
            let renamed = scratch.with_file_name(format!("connection-{}.json", sha(&scratch)));
            fs::rename(scratch, &renamed).unwrap();
            let refused = run(
                "project-connection-commit",
                &["--root", arg(input), "--plan", arg(&renamed), "--in-place"],
                1,
            );
            assert_eq!(refused["status"], "refused", "{pointer}");
            assert!(
                !renamed.with_file_name("journal.jsonl").exists(),
                "{pointer}"
            );
            assert!(!renamed.with_file_name("preview").exists());
            fs::remove_file(renamed).unwrap();
        }
        assert_eq!(before, hashes(input));
    }
    assert!(!Path::new(path).with_file_name("journal.jsonl").exists());
    let row = if in_place {
        run(
            "project-connection-commit",
            &["--root", arg(input), "--plan", path, "--in-place"],
            0,
        )
    } else {
        run(
            "project-connection-copy",
            &["--root", arg(input), "--plan", path, "--output", arg(&dst)],
            0,
        )
    };
    let journal = row["journal"].as_str().unwrap();
    let verify = |code| {
        run(
            "verify-recovery",
            &[
                "--root",
                arg(&dst),
                "--schema",
                arg(&schema()),
                "--journal",
                journal,
            ],
            code,
        )
    };
    let proof = verify(0);
    assert_eq!(proof["status"], "verified");
    assert_eq!(proof["journal_format"], "project/5");
    assert_eq!(proof["operation_id"], plan["operation_id"]);
    assert_eq!(proof["databases"].as_array().unwrap().len(), 2);
    for (i, n) in [8000, 7997].into_iter().enumerate() {
        let db = &proof["databases"][i];
        assert_eq!(db["dbno"], n);
        assert_eq!(db["state"], "published");
        assert_eq!(db["session"], plan["databases"][i]["written"]);
        assert_eq!(db["publication_attempted"], true);
        assert_eq!(db["publication_confirmed"], true);
        assert_eq!(db["pending_marker"], false);
        let file = format!("AvevaMarineSample/ams000/ams{n}_0001");
        assert_eq!(sha(&dst.join(&file)), db["sha256"]);
        assert_eq!(
            sha(&Path::new(journal).with_file_name(format!("backup-{n}.db"))),
            before[Path::new(&file)]
        );
    }
    let log_digest = sha(Path::new(journal));
    let retry = run(
        "project-connection-commit",
        &["--root", arg(input), "--plan", path, "--in-place"],
        2,
    );
    assert_eq!(retry["status"], "indeterminate");
    assert_eq!(sha(Path::new(journal)), log_digest);
    let after = hashes(&dst);
    let changed: Vec<_> = after
        .iter()
        .filter(|(p, v)| before.get(*p) != Some(*v))
        .map(|(p, _)| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(changed, ["ams7997_0001", "ams8000_0001"]);
    if !in_place {
        assert_eq!(before, hashes(input));
    }
    if kind == "reconnect_nozzle" && in_place {
        let dest = tmp.path().join("restored");
        let restore = |code| {
            run(
                "project-restore-copy",
                &[
                    "--root",
                    arg(&dst),
                    "--schema",
                    arg(&schema()),
                    "--journal",
                    journal,
                    "--output",
                    arg(&dest),
                    "--full-project",
                ],
                code,
            )
        };
        let restore_proof = restore(0);
        assert_eq!(restore_proof["status"], "restored_project");
        assert_eq!(hashes(&dest), before);
        restore(1);
        let log = fs::read(journal).unwrap();
        let mut short = log.clone();
        short.pop();
        fs::write(journal, short).unwrap();
        assert_eq!(verify(2)["status"], "indeterminate");
        fs::write(journal, &log).unwrap();
        let backup = Path::new(journal).with_file_name("backup-7997.db");
        let reserved = tmp.path().join("kept");
        fs::rename(&backup, &reserved).unwrap();
        fs::write(&backup, b"damaged").unwrap();
        assert_eq!(verify(2)["status"], "indeterminate");
        let bad = tmp.path().join("bad");
        run(
            "project-restore-copy",
            &[
                "--root",
                arg(&dst),
                "--schema",
                arg(&schema()),
                "--journal",
                journal,
                "--output",
                arg(&bad),
            ],
            1,
        );
        assert!(!bad.exists());
        fs::remove_file(&backup).unwrap();
        fs::rename(reserved, &backup).unwrap();
        assert_eq!(verify(0)["status"], "verified");
        assert_eq!(hashes(&dst), after);
    }
    eprintln!(
        "managed {kind} in_place={in_place}: {} files, {} bytes backed up",
        before.len(),
        plan["backup_bytes"]
    );
}

#[test]
#[ignore = "Independent complete Windows MDB"]
fn reconnect_in_place_restores_the_complete_project() {
    check_publication("reconnect_nozzle", true);
}
#[test]
#[ignore = "Independent complete Windows MDB"]
fn create_pipe_copy_and_in_place() {
    for inplace in [false, true] {
        check_publication("create_pipe", inplace);
    }
}
#[test]
#[ignore = "Independent complete Windows MDB"]
fn create_branch_copy_and_in_place() {
    for inplace in [false, true] {
        check_publication("create_branch", inplace);
    }
}

#[test]
#[ignore = "Independent complete Windows MDB"]
fn tee_uses_local_third_port_and_stale_plan_cannot_be_published() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source();
    let dir = tmp.path().join("copy");
    private_copy(&src, &dir);
    let tee: Value = serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let row = preview(&dir, "24384/47", tee.clone(), tmp.path());
    assert_eq!(row["databases"].as_array().unwrap().len(), 1);
    let trunk = &row["impact"]["branches"][0];
    let spur = &row["impact"]["branches"][1];
    assert_eq!(spur["head"]["target"], trunk["members"][0]);
    assert_eq!(spur["head"]["point"], 3);
    let plan = row["plan"].as_str().unwrap();
    let commit = |code| {
        run(
            "project-connection-commit",
            &["--root", arg(&dir), "--plan", plan, "--in-place"],
            code,
        )
    };
    let other = dir.join("SCB/scb000/scbcom");
    let bytes = fs::read(&other).unwrap();
    fs::write(&other, b"changed preview dependency").unwrap();
    assert_eq!(commit(1)["status"], "refused");
    assert!(!Path::new(plan).with_file_name("journal.jsonl").exists());
    fs::write(&other, bytes).unwrap();
    let res = commit(0);
    let log = res["journal"].as_str().unwrap();
    assert_eq!(
        run(
            "verify-recovery",
            &[
                "--root",
                arg(&dir),
                "--schema",
                arg(&schema()),
                "--journal",
                log
            ],
            0
        )["status"],
        "verified"
    );
    let db = dir.join("AvevaMarineSample/ams000/ams8000_0001");
    let mut engine = e3d_io::ReadOnlyEngine::open(db).unwrap();
    let tee = engine.find_by_name("/IO-TEE-65/B1/T1").unwrap().unwrap();
    let link = engine.find_by_name("/IO-TEE-65/B2").unwrap().unwrap();
    assert_eq!(tee.to_string(), trunk["members"][0]);
    assert_eq!(link.to_string(), spur["branch"]);
    let cfg = e3d_io::write::ProjectOpenConfig::new(vec![dir], "AMS", "/ALL", schema());
    let ctx = e3d_io::write::ProjectContext::open(&cfg).unwrap();
    assert_eq!(ctx.db_set.element(tee).get_ref("CREF").unwrap(), Some(link));
    assert_eq!(ctx.db_set.element(link).get_ref("HREF").unwrap(), Some(tee));
}

#[test]
fn connection_preview_refuses_batch_duplicate_keys_and_one_way() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("ops.json");
    let state = tmp.path().join("state");
    for raw in [
        r#"{"kind":"batch","ops":[]}"#,
        r#"{"kind":"create_pipe","kind":"create_branch"}"#,
        r#"{"kind":"create_branch","head":{"mode":"connect_to","target":"24381/57801","write_peer_cref":false},"tail":{"mode":"explicit","pos":[1,2,3],"dir":[0,1,0],"bore":65}}"#,
        r#"{"kind":"reconnect_nozzle","end":"head","new":"24381/57802"}"#,
        r#"{"kind":"create_branch","head":{"mode":"explicit","pos":[1,2,3],"pos_mm":[2,2,3]}}"#,
    ] {
        fs::write(&path, raw).unwrap();
        let report = run(
            "project-connection-preview",
            &[
                "--root",
                "absent",
                "--schema",
                "absent",
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--target",
                "24384/47",
                "--ops",
                arg(&path),
                "--state-dir",
                arg(&state),
            ],
            1,
        );
        assert_eq!(report["status"], "refused");
        assert!(!state.exists());
        #[cfg(windows)]
        assert!(
            !report["reason"].as_str().unwrap().contains("os error"),
            "{report}"
        );
    }
}
