//! End-to-end project writes from a ZONE. Every test owns a disposable copy.
#[path = "common/project_write_fixture.rs"]
#[allow(dead_code)]
mod fixture;
use e3d_io::session::DbView;
use e3d_io::write::RecordDraft;
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn db(root: &Path, n: u32) -> PathBuf {
    root.join(format!("AvevaMarineSample/ams000/ams{n}_0001"))
}
fn state(root: &Path) -> Vec<(u32, Vec<u8>)> {
    [8000, 7997]
        .map(|n| {
            let f = db(root, n);
            (
                DbView::open(&f).unwrap().session().sesno,
                fixture::file_sha256(&f).to_vec(),
            )
        })
        .to_vec()
}
fn lstu(draft: &RecordDraft) -> Option<RefNo> {
    let mut provider =
        e3d_io::record::template::TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None)
            .unwrap();
    let template = provider.template_for(draft.noun_hash).unwrap().unwrap();
    e3d_io::write::reference_value(draft, template, e3d_attlib::db1_hash("LSTU"))
}
fn request(shape: &str) -> Value {
    let mut b = if shape == "straight" {
        json!({"name":"/CUSTOM/B1",
            "head":{"mode":"explicit","pos":[1000,2000,3000],"dir":[1,0,0],"bore":65,"con":"FBD"},
            "tail":{"mode":"explicit","pos":[4600,2000,3000],"dir":[-1,0,0],"bore":65,"con":"FBD"}})
    } else {
        serde_json::from_slice(&fs::read(format!("tools/e3d/demo_{shape}.json")).unwrap()).unwrap()
    };
    let pipe = b["name"]
        .as_str()
        .unwrap()
        .trim_end_matches("/B1")
        .to_owned();
    b.as_object_mut().unwrap().remove("kind");
    b.as_object_mut().unwrap().remove("pspe");
    json!({"kind":"create_pipe","name":pipe,"pspe":"/UAC1","branch":b})
}
fn run(root: &Path, spec: &Value, args: &[&str], ok: bool) -> Value {
    let out = tempfile::tempdir().unwrap();
    run_in(root, spec, args, ok, out.path())
}

fn run_in(root: &Path, spec: &Value, args: &[&str], ok: bool, out: &Path) -> Value {
    let default_target: &[&str] = if args.contains(&"--target") {
        &[]
    } else {
        &["--target", "24384/47"]
    };
    let ops = out.join("ops.json");
    let report = out.join("result.json");
    fs::write(&ops, spec.to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .arg("project-apply")
        .arg("--root")
        .arg(root)
        .args([
            "--schema",
            "schema/e3d31",
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
        ])
        .args(default_target)
        .arg("--ops")
        .arg(ops)
        .arg("--report")
        .arg(&report)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.success(),
        ok,
        "{} {}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    let data: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let journaled = matches!(
        spec["kind"].as_str(),
        Some("create_branch" | "create_pipe" | "reconnect_nozzle")
    );
    if ok && (!journaled || args.contains(&"--dry-run")) {
        assert!(data.get("journal").is_none(), "{data}");
    }
    if ok && journaled && !args.contains(&"--dry-run") {
        let verified = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .args(["verify-recovery", "--root"])
            .arg(root)
            .args(["--schema", "schema/e3d31", "--journal"])
            .arg(data["journal"].as_str().unwrap())
            .output()
            .unwrap();
        let evidence: Value = serde_json::from_slice(&verified.stdout).unwrap();
        assert!(verified.status.success(), "{evidence:#}");
        assert_eq!(evidence["replay_allowed"], false);
        assert_eq!(evidence["status"], "verified");
        if spec["kind"] == "reconnect_nozzle" {
            assert_eq!(evidence["reconnect_checks"]["references"], "matched");
            assert_eq!(evidence["reconnect_checks"]["geometry"], "matched");
        }
    }
    data
}
fn verify(root: &Path, r: &Value, ok: bool) -> Value {
    let report = tempfile::NamedTempFile::new().unwrap();
    fs::write(report.path(), r.to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .args(["--schema", "schema/e3d31", "--report"])
        .arg(report.path())
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        result.status.code(),
        Some(if ok { 0 } else { 2 }),
        "{report}"
    );
    assert_eq!(report["status"] == "verified", ok, "{report}");
    report
}
fn check(shape: &str, peers: bool) {
    let root = fixture::legacy_sandbox().expect("AMS");
    let root = root.path();
    let req = request(shape);
    let before = state(root);
    let preview = run(root, &req, &["--dry-run"], true);
    assert_eq!(before, state(root));
    assert!(preview["commit"].is_null());
    let r = run(root, &req, &[], true);
    for key in [
        "pipe",
        "zone",
        "parent_pipe",
        "branch",
        "members",
        "selected_hstu",
        "selected_members",
        "branch_entries",
    ] {
        assert_eq!(preview[key], r[key], "{key}");
    }
    assert_eq!(r["zone"], "24384/47");
    assert_eq!(r["pipe"], r["parent_pipe"]);
    assert_eq!(r["kind"], "create_pipe");
    assert_eq!(r["selected_hstu"]["name"], "/UAC1/CPP00124:P,65");
    let after = state(root);
    assert_eq!(after[0].0, before[0].0 + 1);
    if peers {
        assert_eq!(after[1].0, before[1].0 + 1);
        assert_eq!(r["peer_commits"][0]["targets"].as_array().unwrap().len(), 2);
    } else {
        assert_eq!(before[1], after[1]);
    }
    let mut engine = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    let pipe = engine
        .find_by_name(req["name"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let bran = engine
        .find_by_name(req["branch"]["name"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(r["pipe"], pipe.to_string());
    assert_eq!(r["branch"], bran.to_string());
    let mut read = |id| {
        RecordDraft::from_record_bytes(&engine.find_element(id).unwrap().unwrap().raw_bytes)
            .unwrap()
    };
    assert_eq!(read(RefNo::new(24384, 47)).members()[0], pipe);
    assert_eq!(read(pipe).members(), &[bran]);
    assert_eq!(read(bran).owner, pipe);
    assert_eq!(
        read(bran).members().len(),
        r["members"].as_array().unwrap().len()
    );
    if shape == "valve" {
        for i in [0, 1, 4, 5] {
            let m = engine
                .find_by_name(req["branch"]["members"][i]["name"].as_str().unwrap())
                .unwrap()
                .unwrap();
            let raw = engine.find_element(m).unwrap().unwrap().raw_bytes;
            let draft = RecordDraft::from_record_bytes(&raw).unwrap();
            assert!(
                lstu(&draft).is_none(),
                "no implied tube across a coincident face at member {i}"
            );
        }
    }
    verify(root, &r, true);
    for (field, v) in [
        ("zone", json!("24384/1")),
        ("pipe", r["branch"].clone()),
        ("members", json!([{"noun":"VALV","refno":"24384/47"}])),
    ] {
        let mut bad = r.clone();
        bad[field] = v;
        verify(root, &bad, false);
    }
    run(root, &req, &[], false);
    assert_eq!(after, state(root));
}
fn check_journal_rows(root: &Path, rows: Vec<Value>, ok: bool) -> Value {
    use sha2::{Digest, Sha256};
    let mut bytes = Vec::new();
    let mut previous = String::new();
    for mut item in rows {
        item["previous"] = json!(previous);
        previous = format!("{:x}", Sha256::digest(serde_json::to_vec(&item).unwrap()));
        serde_json::to_writer(&mut bytes, &json!({"digest":previous,"item":item})).unwrap();
        bytes.push(b'\n');
    }
    let changed = root.join("reordered.jsonl");
    fs::write(&changed, bytes).unwrap();
    e3d_io::write::project::read_journal(&changed).expect("valid journal chain");
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .args(["--schema", "schema/e3d31", "--journal"])
        .arg(&changed)
        .output()
        .unwrap();
    let evidence: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(if ok { 0 } else { 2 }), "{evidence}");
    assert_eq!(evidence["status"], if ok { "verified" } else { "indeterminate" });
    assert_eq!(evidence["replay_allowed"], false);
    evidence
}

#[test]
fn journal_binds_the_zone_branch_and_every_new_member() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let dir = tempfile::tempdir().unwrap();
    let report = run_in(root, &request("nozzle"), &[], true, dir.path());
    let before = state(root);
    let rows = e3d_io::write::project::read_journal(Path::new(report["journal"].as_str().unwrap())).unwrap();
    assert_eq!(rows[0]["data"]["format"], "project/3");
    assert_eq!(rows[0]["data"]["kind"], "create_pipe");
    let pipe = &rows[1]["data"]["pipe"];
    assert_eq!(pipe["zone"], report["zone"]);
    assert_eq!(pipe["refno"], report["pipe"]);
    assert_eq!(pipe["branches"][0]["branch"], report["branch"]);
    let members = pipe["branches"][0]["members"].as_array().unwrap();
    assert!(members.len() >= 2);
    for (actual, expected) in members.iter().zip(report["members"].as_array().unwrap()) {
        for key in ["refno", "noun"] {
            assert_eq!(actual[key], expected[key]);
        }
    }
    let got = check_journal_rows(root, rows.clone(), true);
    assert_eq!(got["hierarchy"]["status"], "matched");
    assert_eq!(got["hierarchy"]["members_checked"], members.len());
    assert_eq!(got["hierarchy"]["branches_checked"], 1);
    for fault in ["kind", "missing", "zone", "pipe", "branch", "absent", "duplicate", "wrong-noun", "order", "foreign"] {
        let mut bad = rows.clone();
        let data = &mut bad[1]["data"];
        let p = &mut data["pipe"];
        let list = p["branches"][0]["members"].as_array_mut().unwrap();
        match fault {
            "kind" => bad[0]["data"]["kind"] = json!("create_branch"),
            "missing" => { data.as_object_mut().unwrap().remove("pipe"); }
            "zone" => p["zone"] = json!("24384/46"),
            "pipe" => p["refno"] = report["branch"].clone(),
            "branch" => p["branches"][0]["branch"] = report["pipe"].clone(),
            "absent" => { list.pop(); }
            "duplicate" => list[1] = list[0].clone(),
            "wrong-noun" => list[0]["noun"] = json!("EQUI"),
            "order" => list.swap(0, 1),
            "foreign" => list[0]["refno"] = json!("24383/46"),
            _ => unreachable!(),
        }
        check_journal_rows(root, bad, false);
    }
    for version in ["project/1", "project/2"] {
        let mut old = rows.clone();
        let header = old[0]["data"].as_object_mut().unwrap();
        header.insert("format".into(), json!(version));
        header.remove("kind");
        if version == "project/1" {
            header.remove("peer_policy");
            for db in header["databases"].as_array_mut().unwrap() {
                db.as_object_mut().unwrap().remove("before_sha256");
            }
        }
        old[1]["data"].as_object_mut().unwrap().remove("pipe");
        let got = check_journal_rows(root, old, true);
        assert_eq!(got["hierarchy"]["status"], "legacy_limited");
        assert!(got["hierarchy"].get("members_checked").is_none());
    }
    assert_eq!(state(root), before);
}

#[test]
fn journal_checks_every_branch_position_in_a_new_pipe() {

    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let mut spec = request("straight");
    let straight = spec.as_object_mut().unwrap().remove("branch").unwrap();
    let mut branches = Vec::new();
    for i in 0..3 {
        let mut branch = straight.clone();
        branch["name"] = json!(format!("/CUSTOM/B{}", i + 1));
        for end in ["head", "tail"] {
            branch[end]["pos"][1] = json!(2000 + 500 * i);
        }
        branches.push(branch);
    }
    spec["branches"] = json!(branches);
    // run also verifies the original journal against the published databases.
    let out = tempfile::tempdir().unwrap();
    let result = run_in(root, &spec, &[], true, out.path());
    let before = state(root);
    let journal = Path::new(result["journal"].as_str().unwrap());
    let mut rows = e3d_io::write::project::read_journal(journal).unwrap();
    let refs = rows[1]["data"]["references"].as_array_mut().unwrap();
    assert_eq!(refs.len(), 6);
    // Preserve the first BRAN and all endpoint pairs. Only their order differs.
    refs[2..].rotate_left(2);
    let evidence = check_journal_rows(root, rows, false);
    assert!(evidence["reason"].as_str().unwrap().contains("branch order"));
    assert_eq!(state(root), before);
}

#[test]
fn zone_to_straight_in_one_savework() {
    check("straight", false);
}
#[test]
fn zone_to_nozzles_in_one_savework() {
    check("nozzle", true);
}
#[test]
fn zone_to_valve_in_one_savework() {
    check("valve", false);
}
#[test]
fn zone_to_elbow_in_one_savework() {
    check("elbow", false);
}

#[test]
fn malformed_routes_leave_all_design_databases_untouched() {
    let dir = fixture::legacy_sandbox().unwrap();
    let root = dir.path();
    let before = state(root);
    for (shape, pointer, value) in [
        ("straight", "/branch/tail/pos", json!([4600, 2001, 3000])),
        ("straight", "/branch/tail/dir", json!([1, 0, 0])),
        ("straight", "/branch/tail/bore", json!(40)),
        ("straight", "/branch/tail/pos", json!([1000, 2000, 3000])),
        ("straight", "/branch/name", json!("/CUSTOM")),
        (
            "valve",
            "/branch/members/2/pos",
            json!([51004, 50000, 50000]),
        ),
        ("valve", "/branch/members/2/arrive", json!(2)),
        ("elbow", "/branch/members/0/spec_query/type", json!("VALV")),
        ("elbow", "/branch/members/0/leave", json!(9)),
        ("elbow", "/branch/members/0/ori", json!([0, 0, 90])),
        (
            "nozzle",
            "/branch/members/4/pos",
            json!([8000, 11828.403026, -4004.8]),
        ),
    ] {
        let mut req = request(shape);
        *req.pointer_mut(pointer).unwrap() = value;
        let report = run(root, &req, &[], false);
        assert!(!report["error"].is_null(), "{shape} {pointer}: {report}");
    }
    assert_eq!(state(root), before);
}

#[test]
fn reducer_selects_the_actual_outlet_and_tee_connects_in_one_session() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let reducer: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_reducer.json")).unwrap();
    let r = run(root, &reducer, &[], true);
    assert_eq!(r["selected_hstu"]["name"], "/UAC1/CPP00172:P,100");
    let mut engine = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    let id = engine.find_by_name("/IO-REDU-100/B1/R1").unwrap().unwrap();
    let d = RecordDraft::from_record_bytes(&engine.find_element(id).unwrap().unwrap().raw_bytes)
        .unwrap();
    assert_eq!(lstu(&d), Some(RefNo::new(13245, 838807)));
    drop(engine);
    verify(root, &r, true);
    let tee: Value = serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let before = state(root);
    let mut misaligned = tee.clone();
    misaligned["branches"][1]["tail"]["pos"][0] = json!(13000);
    run(root, &misaligned, &[], false);
    let preview = run(root, &tee, &["--dry-run"], true);
    assert_eq!(before, state(root));
    let report = run(root, &tee, &[], true);
    assert_eq!(report["branches"], preview["branches"]);
    let mut engine = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    let mut lookup = |name| engine.find_by_name(name).unwrap().unwrap();
    let pipe = lookup("/IO-TEE-65");
    let first = lookup("/IO-TEE-65/B1");
    let second = lookup("/IO-TEE-65/B2");
    let d = RecordDraft::from_record_bytes(&engine.find_element(pipe).unwrap().unwrap().raw_bytes)
        .unwrap();
    assert_eq!(
        d.members(),
        &[second, first],
        "E3D NEW BRAN inserts at the front"
    );
    drop(engine);
    assert_eq!(report["branches"].as_array().unwrap().len(), 2);
    assert_eq!(
        report["branches"][1]["head_connection"]["target"],
        report["branches"][0]["members"][0]["refno"]
    );
    let after = state(root);
    assert_eq!(after[0].0, before[0].0 + 1);
    assert_eq!(after[1], before[1]);
    verify(root, &report, true);
    let mut bad = report.clone();
    bad["branches"][1]["head_connection"] = Value::Null;
    verify(root, &bad, false);
    let mut bad = report.clone();
    bad["branches"].as_array_mut().unwrap().pop();
    verify(root, &bad, false);
}

#[test]
fn existing_tee_rejects_run_ports_and_accepts_the_outlet() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let tee: Value = serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let trunk = json!({"kind":"create_pipe","name":"/IO-TEE-65","pspe":"/UAC1","branch":tee["branches"][0]});
    let created = run(root, &trunk, &[], true);
    let outlet = &created["members"][0]["refno"];
    let mut pipe =
        json!({"kind":"create_pipe","name":"/IO-SPUR","pspe":"/UAC1","branch":tee["branches"][1]});
    pipe["branch"]["name"] = json!("/IO-SPUR/B1");
    let before = state(root);
    for (number, x, dx) in [(1, 9500, 1), (2, 14500, -1)] {
        for reciprocal in [true, false] {
            let mut occupied = pipe.clone();
            let b = &mut occupied["branch"];
            b["head"]["ppoint"] = json!(number);
            b["head"]["write_peer_cref"] = json!(reciprocal);
            if !reciprocal {
                b["head"]["target"] = outlet.clone();
            }
            b["tail"]["pos"] = json!([x, 10000, 10000]);
            b["tail"]["dir"] = json!([dx, 0, 0]);
            for opts in [&["--dry-run"][..], &[][..]] {
                let refusal = run(root, &occupied, opts, false);
                let reason = refusal["error"]["message"].as_str().unwrap();
                assert!(
                    reason.contains(&format!("P{number}"))
                        && reason.contains(outlet.as_str().unwrap()),
                    "{reason}"
                );
                assert!(refusal["commit"].is_null());
                assert_eq!(state(root), before);
            }
        }
    }
    let preview = run(root, &pipe, &["--dry-run"], true);
    assert_eq!(state(root), before);
    assert_eq!(preview["head_connection"]["ppoint"], 3);
    pipe["branch"]["head"]["target"] = outlet.clone();
    let saved = run(root, &pipe, &[], true);
    assert_eq!(saved["head_connection"]["target"], *outlet);
    verify(root, &saved, true);
    let connected = state(root);
    pipe["name"] = json!("/IO-DUPLICATE");
    pipe["branch"]["name"] = json!("/IO-DUPLICATE/B1");
    pipe["branch"]["head"]["write_peer_cref"] = json!(false);
    for opts in [&["--dry-run"][..], &[][..]] {
        let refused = run(root, &pipe, opts, false);
        assert!(refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("CREF"));
        assert_eq!(state(root), connected);
    }
}

#[test]
fn one_way_connections_cannot_share_a_nozzle_between_branches() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let source: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let mut pipe = json!({"kind":"create_pipe","name":"/IO-DUAL","pspe":"/UAC1","branches":[source["branch"],source["branch"]]});
    for (i, branch) in pipe["branches"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        branch["name"] = json!(format!("/IO-DUAL/B{}", i + 1));
        for member in branch["members"].as_array_mut().unwrap() {
            member.as_object_mut().unwrap().remove("name");
        }
        branch["tail"] = json!({"mode":"explicit","pos":[3114.392535356683,-13150.270902140908,-3966.8],
                                "dir":[0.9980267284282716,0.0627905195293134,0.0],"bore":65,"con":"FBD"});
    }
    let before = state(root);
    for first in [false, true] {
        for second in [false, true] {
            pipe["branches"][0]["head"]["write_peer_cref"] = json!(first);
            pipe["branches"][1]["head"]["write_peer_cref"] = json!(second);
            for opts in [&["--dry-run"][..], &[][..]] {
                let refused = run(root, &pipe, opts, false);
                let reason = refused["error"]["message"].as_str().unwrap();
                assert!(
                    reason.contains("24381/57710") && reason.contains("multiple BRAN"),
                    "{reason}"
                );
                assert_eq!(state(root), before);
            }
        }
    }
    pipe["branches"].as_array_mut().unwrap().pop();
    pipe["branches"][0]["head"]["write_peer_cref"] = json!(false);
    let preview = run(root, &pipe, &["--dry-run"], true);
    assert_eq!(preview["head_connection"]["write_peer_cref"], false);
    assert_eq!(state(root), before);
}

#[test]
fn a_previous_one_way_reference_keeps_its_nozzle_reserved() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let mut pipe: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    for end in ["head", "tail"] {
        pipe["branch"][end]["write_peer_cref"] = json!(false);
    }
    let original = state(root);
    let first = run(root, &pipe, &[], true);
    let before = state(root);
    assert_eq!(before[1], original[1]);
    assert_eq!(before[0].0, original[0].0 + 1);
    assert!(first["peer_commits"].as_array().unwrap().is_empty());
    verify(root, &first, true);
    pipe["name"] = json!("/IO-SECOND");
    pipe["branch"]["name"] = json!("/IO-SECOND/B1");
    for member in pipe["branch"]["members"].as_array_mut().unwrap() {
        member.as_object_mut().unwrap().remove("name");
    }
    for (fixed, free, key) in [("head", "tail", "HREF"), ("tail", "head", "TREF")] {
        let mut second = pipe.clone();
        let port = &first[format!("{free}_connection")];
        second["branch"][free] = json!({"mode":"explicit","pos":port["world_pos_mm"],
            "dir":port["world_dir"],"bore":port["bore_mm"],"con":port["connection"]});
        for reciprocal in [false, true] {
            second["branch"][fixed]["write_peer_cref"] = json!(reciprocal);
            for opts in [&["--dry-run"][..], &[][..]] {
                let refused = run(root, &second, opts, false);
                let reason = refused["error"]["message"].as_str().unwrap();
                assert!(
                    reason.contains(key) && reason.contains(first["branch"].as_str().unwrap()),
                    "{reason}"
                );
                assert!(refused["commit"].is_null());
                assert_eq!(state(root), before);
            }
        }
    }
}

#[test]
fn reconnect_requires_exclusive_existing_endpoints() {
    for (end, old, new) in [
        ("head", "24381/57710", "24381/57711"),
        ("tail", "24381/57801", "24381/57802"),
    ] {
        for (shared, field) in [("head", "HREF"), ("tail", "TREF")] {
            let sandbox = fixture::legacy_sandbox().unwrap();
            let root = sandbox.path();
            let pipe: Value =
                serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
            let original = run(root, &pipe, &[], true);
            let target = original["branch"].as_str().unwrap();
            let request = reconnect_manifest(end, old, new);
            run(root, &request, &["--target", target, "--dry-run"], true);
            let point = &original[format!("{shared}_connection")];
            let pos: [f64; 3] = serde_json::from_value(point["world_pos_mm"].clone()).unwrap();
            let dir: [f64; 3] = serde_json::from_value(point["world_dir"].clone()).unwrap();
            let free: [f64; 3] = std::array::from_fn(|i| pos[i] + dir[i] * 2000.0);
            let explicit = json!({"mode":"explicit","pos":free,"dir":dir.map(|v| -v),
                                  "bore":point["bore_mm"],"con":point["connection"]});
            let mut other = json!({"kind":"create_branch","name":"/IO-SHARED/B2",
                                   "head":explicit,"tail":explicit,"members":[]});
            other[shared] = json!({"mode":"connect_to","target":point["target"],"ppoint":1,
                                   "write_peer_cref":false});
            let prior = state(root);
            let second = run(root, &other, &["--target", "/IO-EQUIP-065"], true);
            let before = state(root);
            assert_eq!(before[1], prior[1]);
            assert_eq!(before[0].0, prior[0].0 + 1);
            assert_eq!(second["peer_commits"], json!([]));
            for args in [
                vec!["--target", target, "--dry-run"],
                vec!["--target", target],
            ] {
                let out = tempfile::tempdir().unwrap();
                let refusal = run_in(root, &request, &args, false, out.path());
                let message = refusal["error"]["message"].as_str().unwrap();
                assert!(
                    message.contains(field)
                        && message.contains(second["branch"].as_str().unwrap())
                        && message.contains(point["target"].as_str().unwrap()),
                    "{message}"
                );
                assert!(refusal["commit"].is_null());
                if let Some(path) = refusal["journal"].as_str() {
                    assert!(!Path::new(path).exists());
                }
                assert_eq!(state(root), before);
            }
        }
    }
}

#[test]
fn reconnect_cannot_take_a_nozzle_reserved_by_a_one_way_branch() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let create: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let first = run(root, &create, &[], true);
    let target = first["branch"].as_str().unwrap();
    let request = reconnect_manifest("tail", "24381/57801", "24381/57802");
    let preview = run(root, &request, &["--target", target, "--dry-run"], true);
    let mut other = create;
    other["name"] = json!("/IO-RESERVED");
    let b = &mut other["branch"];
    b["name"] = json!("/IO-RESERVED/B1");
    let head = &first["head_connection"];
    b["head"] = json!({"mode":"explicit","pos":head["world_pos_mm"],"dir":head["world_dir"],
                       "bore":head["bore_mm"],"con":head["connection"]});
    b["tail"]["target"] = request["new"].clone();
    b["tail"]["write_peer_cref"] = json!(false);
    for member in b["members"].as_array_mut().unwrap() {
        member.as_object_mut().unwrap().remove("name");
    }
    b["members"][3]["pos"] = preview["member_position_mm"].clone();
    b["members"][2]["pos"] = preview["adjacent_move"]["position_mm"].clone();
    let occupied = run(root, &other, &[], true);
    let before = state(root);
    for opts in [
        vec!["--target", target, "--dry-run"],
        vec!["--target", target],
    ] {
        let refused = run(root, &request, &opts, false);
        let reason = refused["error"]["message"].as_str().unwrap();
        assert!(
            reason.contains("TREF") && reason.contains(occupied["branch"].as_str().unwrap()),
            "{reason}"
        );
        assert_eq!(state(root), before);
    }
}

#[test]
fn one_way_connections_cannot_claim_an_occupied_nozzle() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let mut spec: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    run(root, &spec, &[], true);
    let before = state(root);
    spec["name"] = json!("/IO-REPEAT");
    let b = &mut spec["branch"];
    b["name"] = json!("/IO-REPEAT/B1");
    for m in b["members"].as_array_mut().unwrap() {
        m.as_object_mut().unwrap().remove("name");
    }
    b["head"]["write_peer_cref"] = json!(false);
    b["tail"]["write_peer_cref"] = json!(false);
    for opts in [&["--dry-run"][..], &[][..]] {
        let refused = run(root, &spec, opts, false);
        let reason = refused["error"]["message"].as_str().unwrap();
        assert!(
            reason.contains("24381/57710") && reason.contains("CREF"),
            "{reason}"
        );
        assert_eq!(state(root), before);
    }
}

#[test]
fn pipe_rejects_conflicting_spec_and_endpoint_details_without_publishing() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let before = state(root);
    let mut wrong_tube = request("straight");
    wrong_tube["branch"]["hstu"] = json!("13245/839100");
    let mut alias = request("straight");
    alias["branch"]["head"]["bore_mm"] = json!(80);
    let mut fitting = request("elbow");
    fitting["branch"]["members"][0]["arrvie"] = json!(2);
    let mut wrong_noun = request("elbow");
    let member = &mut wrong_noun["branch"]["members"][0];
    member.as_object_mut().unwrap().remove("spec_query");
    member["spre"] = json!("13245/838941");
    member["noun"] = json!("VALV");
    let mut repeated = request("elbow");
    repeated["branch"]["members"][0]["spec_query"]["answers"]["styp"] = json!("ELA");
    let mut alias_tube = request("straight");
    alias_tube["branch"]["tail"]["connection"] = json!("FBH");
    let mut duplicate = request("straight");
    duplicate["branch"]["name"] = json!("/custom");
    let mut duplicate_port: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let mut third = duplicate_port["branches"][1].clone();
    third["name"] = json!("/IO-TEE-65/B3");
    duplicate_port["branches"]
        .as_array_mut()
        .unwrap()
        .push(third);
    let mut forged = request("elbow");
    forged["branch"]["members"][0]["extra_attrs"] = json!({"CREF":"=24384/47"});
    for spec in [
        wrong_tube,
        alias,
        fitting,
        wrong_noun,
        repeated,
        alias_tube,
        duplicate,
        duplicate_port,
        forged,
    ] {
        run(root, &spec, &["--dry-run"], false);
        assert_eq!(before, state(root));
    }
    let mut explicit = request("elbow");
    explicit["branch"]["hstu"] = json!("13245/838807");
    let m = &mut explicit["branch"]["members"][0];
    m.as_object_mut().unwrap().remove("spec_query");
    m["spre"] = json!("13245/838941");
    let res = run(root, &explicit, &[], true);
    verify(root, &res, true);
}

#[cfg(windows)]
#[path = "common/windows_byte_lock.rs"]
mod windows_byte_lock;

#[cfg(windows)]
#[test]
fn failed_pipe_publication_preserves_actual_owners_and_recovery_targets() {
    use windows_byte_lock::RawByteLock;
    for blocked in [8000, 7997] {
        let sandbox = fixture::legacy_sandbox().unwrap();
        let root = sandbox.path();
        let before = state(root);
        let mut first = request("straight");
        let nozzle = request("nozzle");
        let second = nozzle["branch"].clone();
        let one = first.as_object_mut().unwrap().remove("branch").unwrap();
        first["branches"] = json!([one, second]);
        let lock = RawByteLock::acquire(&db(root, blocked), 0x28, false);
        let report = run(root, &first, &[], false);
        drop(lock);
        let recovery = &report["recovery"];
        assert_eq!(recovery["operation"], "create_pipe", "{report}");
        assert_eq!(recovery["branches"].as_array().unwrap().len(), 2);
        assert_eq!(
            recovery["branches"][1]["members"].as_array().unwrap().len(),
            9
        );
        let after = state(root);
        assert_eq!(after[1].0, before[1].0);
        if blocked == 7997 {
            assert_eq!(recovery["kind"], "partial_commit");
            assert_eq!(after[0].0, before[0].0 + 1);
            assert_eq!(
                recovery["failed_peer"]["targets"].as_array().unwrap().len(),
                2
            );
            let mut read = ReadOnlyEngine::open(db(root, 8000)).unwrap();
            assert_eq!(
                recovery["branches"][1]["branch"],
                read.find_by_name("/IO-N-065/B1")
                    .unwrap()
                    .unwrap()
                    .to_string()
            );
        } else {
            assert_eq!(recovery["kind"], "primary_commit_uncertain");
            assert_eq!(after[0].0, before[0].0);
            assert_eq!(recovery["unattempted_peers"].as_array().unwrap().len(), 1);
        }
        verify(root, &report, false);
        if blocked == 7997 {
            let mut stopped = report.clone();
            let d = &mut stopped["recovery"];
            d["unattempted_peers"] = json!([d["failed_peer"].take()]);
            let reply = verify(root, &stopped, false);
            assert_eq!(reply["primary"]["session_status"], "matched", "{reply}");
            assert_eq!(reply["peers"][0]["phase"], "unattempted");
            assert_eq!(reply["peers"][0]["targets"].as_array().unwrap().len(), 2);
        }
        assert_eq!(after, state(root), "inspection is read-only");
    }
}

#[test]
fn historical_pipe_remints_all_created_owners_and_pending_tee_references() {
    use e3d_io::write::PageFile;
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let dbpath = db(root, 8000);
    let base = state(root)[0].0.to_string();
    let original = PageFile::open(&dbpath).unwrap().read_page(1).unwrap();
    let taken = run(root, &request("straight"), &[], true);
    {
        let mut page = PageFile::open(&dbpath).unwrap();
        page.lock_for_write().unwrap();
        page.write_page(1, &original).unwrap();
        page.sync().unwrap();
    }
    let spec: Value = serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let result = run(root, &spec, &["--base", &base], true);
    assert_ne!(taken["pipe"], result["pipe"]);
    assert!(result["commit"]["reminted"].as_array().unwrap().len() >= 2);
    assert_eq!(
        result["branches"][1]["head_connection"]["target"],
        result["members"][0]["refno"]
    );
    verify(root, &result, true);
}

fn batch(root: &Path, ops: Value, dry: bool, expected: bool) -> Value {
    run(
        root,
        &json!({"kind":"batch","ops":ops}),
        if dry { &["--dry-run"] } else { &[] },
        expected,
    )
}

#[test]
fn rename_resize_and_delete_leave_no_names_members_or_spatial_residue() {
    let dir = fixture::legacy_sandbox().unwrap();
    let root = dir.path();
    let r = run(root, &request("elbow"), &[], true);
    let original = state(root);
    let pipe = &r["pipe"];
    let branch = &r["branch"];
    let elbow = &r["members"][0]["refno"];
    let ops = json!([
        {"op":"set","refno":pipe,"attrs":{"NAME":"/IO-NEW","DESC":"moved"}},
        {"op":"set","refno":branch,"attrs":{"TPOS":"54000 53500 50000"}}
    ]);
    batch(root, ops.clone(), true, true);
    assert_eq!(state(root), original);
    batch(root, ops, false, true);
    let mut read = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    assert_eq!(read.find_by_name("/IO-L-065").unwrap(), None);
    assert_eq!(
        read.find_by_name("/IO-NEW").unwrap().unwrap().to_string(),
        pipe.as_str().unwrap()
    );
    let br = read.find_by_name("/IO-L-065/B1").unwrap().unwrap();
    let member = read.find_by_name("/IO-L-065/B1/E1").unwrap().unwrap();
    let id = read.find_by_name("/IO-NEW").unwrap().unwrap();
    assert_eq!(
        RecordDraft::from_record_bytes(&read.find_element(br).unwrap().unwrap().raw_bytes)
            .unwrap()
            .owner,
        id
    );
    assert_eq!(
        RecordDraft::from_record_bytes(&read.find_element(member).unwrap().unwrap().raw_bytes)
            .unwrap()
            .owner,
        br
    );
    drop(read);
    let before = state(root);
    let delete = json!([{"op":"delete","refno":elbow},{"op":"delete","refno":branch},{"op":"delete","refno":pipe}]);
    let rejected = batch(root, delete.clone(), true, false);
    assert!(rejected["error"]["message"].as_str().unwrap().contains("complete MDB"));
    assert_eq!(before, state(root));
    fixture::complete_design_set(root);
    batch(root, delete.clone(), true, true);
    assert_eq!(before, state(root));
    batch(root, delete, false, true);
    let after = state(root);
    assert_eq!(before[0].0 + 1, after[0].0);
    assert_eq!(before[1], after[1]);
    let mut read = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    for name in ["/IO-NEW", "/IO-L-065", "/IO-L-065/B1", "/IO-L-065/B1/E1"] {
        assert_eq!(read.find_by_name(name).unwrap(), None, "{name}");
    }
    let zone = read.find_element(RefNo::new(24384, 47)).unwrap().unwrap();
    assert!(!RecordDraft::from_record_bytes(&zone.raw_bytes)
        .unwrap()
        .members()
        .contains(&id));
    drop(read);
    for key in [id, br, member] {
        let result = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
            .args(["spamap", "--db"])
            .arg(db(root, 8000))
            .args(["--refno", &key.to_string()])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["entries"], json!([]), "{key}");
    }
}

#[test]
fn replace_and_reorder_valve_rebuilds_the_same_ports_and_spatial_keys() {
    let dir = fixture::legacy_sandbox().unwrap();
    let root = dir.path();
    let r = run(root, &request("valve"), &[], true);
    let members = &r["members"];
    let b = &r["branch"];
    let old = &members[3]["refno"];
    let mut engine = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    let name = "/IO-V-065/B1/V1";
    let old_ref = engine.find_by_name(name).unwrap().unwrap();
    let before =
        RecordDraft::from_record_bytes(&engine.find_element(old_ref).unwrap().unwrap().raw_bytes)
            .unwrap();
    let branch_id = before.owner;
    drop(engine);
    let ops = json!([
        {"op":"delete","refno":old},
        {"op":"insert","id":"replacement","owner":b,"noun":"VALV","attrs":{
            "NAME":name,"DELDSG":"FALSE","POS":"52000 50000 50000","POSI":"true","ORIL":"true",
            "ORI":"0 0 0","ARRI":"1","LEAV":"2","SPRE":"=13245/844877","LSTU":"=13245/838807"
        }},
        {"op":"reorder","refno":"@replacement","at":{"after":members[2]["refno"]}}
    ]);
    let prior = state(root);
    batch(root, ops.clone(), true, true);
    assert_eq!(prior, state(root));
    batch(root, ops, false, true);
    let mut engine = ReadOnlyEngine::open(db(root, 8000)).unwrap();
    let new_ref = engine.find_by_name(name).unwrap().unwrap();
    assert_ne!(new_ref, old_ref);
    let branch =
        RecordDraft::from_record_bytes(&engine.find_element(branch_id).unwrap().unwrap().raw_bytes)
            .unwrap();
    assert_eq!(branch.members().len(), 7);
    assert_eq!(branch.members()[3], new_ref);
    for (i, member) in branch.members().iter().enumerate() {
        if i != 3 {
            assert_eq!(member.to_string(), members[i]["refno"].as_str().unwrap());
        }
    }
    let new =
        RecordDraft::from_record_bytes(&engine.find_element(new_ref).unwrap().unwrap().raw_bytes)
            .unwrap();
    assert_eq!(new.owner, before.owner);
    assert_eq!(lstu(&new), lstu(&before));
    let extracted = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["extract", "--db"])
        .arg(db(root, 8000))
        .args(["--schema", "schema/e3d31", "--refno", &new_ref.to_string()])
        .output()
        .unwrap();
    assert!(extracted.status.success());
    let desc: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let deldsg = desc["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "DELDSG")
        .unwrap();
    // The template also reports FALSE for an absent value, but E3D Q ATT
    // reports "unset" unless the word was actually stored.
    assert_eq!(
        deldsg["status"]["kind"], "decoded_explicit",
        "explicit DELDSG"
    );
    assert_eq!(deldsg["value"]["text"], "FALSE");
    // A reminted valve sorts after F4 in the record index, but connects F2 and F3.
    // Inspect the persisted route, independently of the transaction's pending view.
    drop(engine);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"));
    cmd.arg("spamap-check")
        .arg("--input")
        .arg(db(root, 8000))
        .args([
            "--schema",
            "schema/e3d31",
            "--refno",
            b.as_str().unwrap(),
            "--rules",
            "confirmed",
        ]);
    for path in r["catalogues_mounted"].as_array().unwrap() {
        cmd.arg("--catalogue").arg(path.as_str().unwrap());
    }
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let checked: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(checked["errors"], json!([]));
    let database = &checked["databases"][0];
    assert_eq!(database["entries"], 11);
    assert_eq!(
        database["branch"]["tube"]["agree"], 7,
        "{}",
        database["branch"]["tube"]
    );
    assert_eq!(database["branch"]["tube"]["counterexamples"], 0);
    assert_eq!(database["flags"]["agree"], 11);
}

fn reconnect_manifest(end: &str, old: &str, new: &str) -> Value {
    json!({"kind":"reconnect_nozzle","end":end,"expected_old":old,"new":new})
}

fn refuse_fixed_damage(
    root: &Path,
    request: &Value,
    target: &str,
    dbno: u32,
    object: RefNo,
    attr: &str,
    value: &str,
) {
    use e3d_io::record::template::TemplateProvider;
    use e3d_io::spatial::SpatialPolicy;
    use e3d_io::write::{SessionRequest, Transaction};

    let path = db(root, dbno);
    let original = fs::read(&path).unwrap();
    let mut provider = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut tx = Transaction::open(&path, &mut provider)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.set(object, attr, value).unwrap();
    tx.commit(&SessionRequest {
        user: "test",
        comment: "damaged fixed endpoint",
        clock: None,
    })
    .unwrap();
    let before = state(root);
    for opts in [
        vec!["--target", target, "--dry-run"],
        vec!["--target", target],
    ] {
        let out = tempfile::tempdir().unwrap();
        let refused = run_in(root, request, &opts, false, out.path());
        let reason = refused["error"]["message"].as_str().unwrap();
        assert!(!reason.is_empty(), "{attr}");
        if attr == "CREF" {
            assert!(
                reason.contains("CREF") && reason.contains(&object.to_string()),
                "{reason}"
            );
        }
        assert!(refused["commit"].is_null());
        if let Some(path) = refused["journal"].as_str() {
            assert!(!Path::new(path).exists(), "{attr} created a journal");
        }
        assert!(!fs::read_dir(out.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".journal.jsonl")
        }));
        assert_eq!(state(root), before, "{object} {attr} {value}");
    }
    fs::write(path, original).unwrap();
}

#[test]
fn reconnect_refuses_damaged_fixed_nozzles_before_preview_or_save() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let create: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let created = run(root, &create, &[], true);
    let target = created["branch"].as_str().unwrap();
    let branch = RefNo::new(24384, target.split('/').nth(1).unwrap().parse().unwrap());
    let elbow = created["members"][0]["refno"].as_str().unwrap();
    for (end, old, new, fixed, prefix) in [
        ("tail", "24381/57801", "24381/57802", 57710, "H"),
        ("head", "24381/57710", "24381/57711", 57801, "T"),
    ] {
        let request = reconnect_manifest(end, old, new);
        let nozzle = RefNo::new(24381, fixed);
        let shifted = if prefix == "H" {
            "9751.37012783684 9362.016247349837 -4004.8"
        } else {
            "3139.3432035673895 -13148.701139152676 -3966.8"
        };
        run(root, &request, &["--target", target, "--dry-run"], true);
        for (object, key, value) in [
            (branch, "REF", "=24384/47"),
            (branch, "REF", &format!("={elbow}")),
            (branch, "POS", shifted),
            (branch, "BOR", "80"),
            (branch, "CON", "BWD"),
            (branch, "DIR", "0 0 1"),
            (branch, "POS", "0 0 0"),
            (nozzle, "CREF", "UNSET"),
            (nozzle, "CREF", "=24384/47"),
        ] {
            let (dbno, attr) = if object == branch {
                (8000, format!("{prefix}{key}"))
            } else {
                (7997, key.to_owned())
            };
            refuse_fixed_damage(root, &request, target, dbno, object, &attr, value);
        }
    }
}

fn tee_to_nozzle() -> Value {
    let mut tee: Value = serde_json::from_str(include_str!("../tools/e3d/pipe_tee.json")).unwrap();
    let equipment: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let route = &equipment["branch"];
    let pos = &route["members"][0]["pos"];
    let x = pos[0].as_f64().unwrap();
    let trunk = &mut tee["branches"][0];
    trunk["members"][0]["pos"] = pos.clone();
    trunk["head"]["pos"] = json!([x - 2000.0, pos[1], pos[2]]);
    trunk["tail"]["pos"] = json!([x + 2000.0, pos[1], pos[2]]);
    let spur = &mut tee["branches"][1];
    spur["members"] = json!(&route["members"].as_array().unwrap()[1..]);
    spur["tail"] = route["tail"].clone();
    tee
}

#[test]
fn reconnect_checks_the_fixed_tee_outlet_before_preview_or_save() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let created = run(root, &tee_to_nozzle(), &[], true);
    let spur = &created["branches"][1];
    let target = spur["branch"].as_str().unwrap();
    let fixed = &spur["head_connection"];
    assert_eq!(fixed["ppoint"], 3);
    let lookup = |name| {
        ReadOnlyEngine::open(db(root, 8000))
            .unwrap()
            .find_by_name(name)
            .unwrap()
            .unwrap()
    };
    let tee = lookup("/IO-TEE-65/B1/T1");
    let branch = lookup("/IO-TEE-65/B2");
    assert_eq!(fixed["target"], tee.to_string());
    let request = reconnect_manifest("tail", "24381/57801", "24381/57802");
    let before = state(root);
    run(root, &request, &["--target", target, "--dry-run"], true);
    assert_eq!(state(root), before);
    for (object, attr, value) in [
        (tee, "CREF", "UNSET"),
        (tee, "CREF", "=24384/47"),
        (tee, "ARRI", "3"),
        (tee, "LEAV", "3"),
        (branch, "HCON", "FBD"),
        (branch, "HPOS", "7528.578337 12657.440598 -3903.8"),
    ] {
        refuse_fixed_damage(root, &request, target, 8000, object, attr, value);
    }
    assert_eq!(state(root), before);
    let saved = run(root, &request, &["--target", target], true);
    assert_eq!(saved["other_end"], fixed["target"]);
    verify(root, &saved, true);
    let restored = run(
        root,
        &reconnect_manifest("tail", "24381/57802", "24381/57801"),
        &["--target", target],
        true,
    );
    verify(root, &restored, true);
}

#[test]
fn reconnect_preserves_an_explicit_free_end() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let mut pipe = tee_to_nozzle();
    let spur = &mut pipe["branches"][1];
    spur["head"] = json!({"mode":"explicit","pos":[7528.578337,12657.440598,-4004.8],"dir":[0,0,1],"bore":65,"con":"FBD"});
    let created = run(root, &pipe, &[], true);
    let target = created["branches"][1]["branch"].as_str().unwrap();
    let request = reconnect_manifest("tail", "24381/57801", "24381/57802");
    let before = state(root);
    run(root, &request, &["--target", target, "--dry-run"], true);
    assert_eq!(state(root), before);
    let saved = run(root, &request, &["--target", target], true);
    assert!(saved["other_end"].is_null());
    verify(root, &saved, true);
}

#[test]
fn existing_branch_reconnects_both_ways_and_rejects_stale_or_occupied_targets() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let create: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let created = run(root, &create, &[], true);
    let branch = created["branch"].as_str().unwrap();
    let name = "/IO-EQUIP-065/B1";
    let old = "24381/57801";
    let new = "24381/57803";
    let head = "24381/57710";
    let spec = reconnect_manifest("tail", old, new);
    let start = state(root);
    let preview = run(root, &spec, &["--target", name, "--dry-run"], true);
    assert_eq!(preview["branch"], branch);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["moved_member"], created["members"][3]["refno"]);
    assert_eq!(state(root), start);
    for bad in [
        reconnect_manifest("tail", head, new),
        reconnect_manifest("tail", old, old),
        reconnect_manifest("tail", old, head),
        reconnect_manifest("tail", old, branch),
        reconnect_manifest("head", old, new),
        reconnect_manifest("side", old, new),
        json!({"kind":"reconnect_nozzle","end":"tail","new":new}),
        json!({"kind":"reconnect_nozzle","end":"tail","new":new,"expected_old":old,"write_peer_cref":false}),
    ] {
        run(root, &bad, &["--target", branch], false);
        assert_eq!(start, state(root));
    }
    let output = tempfile::tempdir().unwrap();
    let written = run_in(root, &spec, &["--target", branch], true, output.path());
    assert_eq!(written["kind"], "reconnect_nozzle");
    assert_eq!(written["old_nozzle"], old);
    assert_eq!(written["new_nozzle"], new);
    assert_eq!(written["moved_member"], preview["moved_member"]);
    assert_eq!(written["commit"]["written"]["sesno"], start[0].0 + 1);
    assert_eq!(written["peer_commits"][0]["written_sesno"], start[1].0 + 1);
    let after = state(root);
    let checked = verify(root, &written, true);
    assert_eq!(checked["reconnect_checks"]["references"], "matched");
    assert_eq!(checked["reconnect_checks"]["geometry"], "matched");
    assert_eq!(checked["reconnect_checks"]["spatial"], "matched");
    assert!(checked["primary"]["spatial_changes"].as_u64().unwrap() > 0);
    let rows = e3d_io::write::project::read_journal(
        Path::new(written["journal"].as_str().unwrap()),
    ).unwrap();
    let logged = check_journal_rows(root, rows.clone(), true);
    assert_eq!(logged["reconnect_checks"]["references"], "matched");
    assert_eq!(logged["reconnect_checks"]["geometry"], "matched");
    assert_eq!(logged["reconnect_checks"]["spatial"], "matched");
    assert_eq!(logged["reconnect_checks"]["history"], "matched");
    assert_eq!(checked["reconnect_checks"]["history"], "matched");
    assert_eq!(logged["reconnect_checks"]["spatial_changes"], checked["primary"]["spatial_changes"]);
    let route = rows[1]["data"]["reconnect"]["route_before"].as_array().unwrap();
    assert!(route.len() > 1);
    for (index, attr) in [
        (0, "HDIR"), (0, "TBOR"), (0, "TCON"), (0, "HSTU"),
        (1, "SPRE"), (1, "LSTU"), (1, "POS"), (1, "ORI"), (1, "ARRI"),
    ] {
        let mut altered = rows.clone();
        altered[1]["data"]["reconnect"]["route_before"][index][attr] = json!("wrong");
        let result = check_journal_rows(root, altered, false);
        let checks = &result["reconnect_checks"];
        assert_eq!(checks["history"], "unconfirmed");
        assert_eq!(checks["geometry"], "matched");
        assert_eq!(checks["references"], "matched");
        assert_eq!(checks["spatial"], "matched");
        assert_eq!(checks["publication"], "matched");
        assert_eq!(checks["issues"][0]["check"], "history");
    }
    assert_eq!(rows[0]["data"]["reconnect_evidence"], "reconnect/2");
    assert_eq!(rows[1]["data"]["reconnect"]["format"], "reconnect/2");
    assert_eq!(logged["reconnect_checks"]["catalogue"],"matched");
    assert_eq!(checked["reconnect_checks"]["port_geometry"],"matched");
    for key in ["catalogues","old","new","fixed"] {
        let mut damaged = rows.clone();
        damaged[1]["data"]["reconnect"]["ports"][key] = json!("bad");
        let failed = check_journal_rows(root,damaged,false);
        assert_eq!(failed["reconnect_checks"]["history"],"matched");
        assert_eq!(failed["reconnect_checks"]["spatial"],"matched");
        let mut damaged = written.clone();
        damaged["reconnect_ports"][key] = json!("bad");
        let report = verify(root, &damaged, false);
        for result in [&failed, &report] {
            let checks = &result["reconnect_checks"];
            let catalogue = key == "catalogues";
            assert_eq!(checks["catalogue"], if catalogue { "unconfirmed" } else { "matched" });
            assert_eq!(checks["port_geometry"], "unconfirmed");
            assert_eq!(checks["issues"][0]["check"], if catalogue { "catalogue" } else { "port_geometry" });
            for role in ["old", "new", "fixed"] {
                let expected = if catalogue || role == key { "unconfirmed" } else { "matched" };
                assert_eq!(checks["ports"][role], expected, "{key} {role} {checks}");
            }
            assert_eq!(checks["ports"]["fixed"], checks["fixed_end"]["port_geometry"]);
            if !catalogue {
                assert_eq!(checks["issues"][0]["role"], key);
            }
        }
    }
    for field in ["reconnect_evidence", "reconnect_ports"] {
        let mut missing = written.clone();
        missing.as_object_mut().unwrap().remove(field);
        verify(root, &missing, false);
    }
    let mut v1 = rows.clone();
    v1[0]["data"]["reconnect_evidence"]=json!("reconnect/1");
    v1[1]["data"]["reconnect"]["format"]=json!("reconnect/1");
    v1[1]["data"]["reconnect"].as_object_mut().unwrap().remove("ports");
    let previous_log = check_journal_rows(root, v1, true);
    assert_eq!(previous_log["reconnect_checks"]["port_geometry"],"not_recorded");
    for role in ["old", "new", "fixed"] {
        assert_eq!(previous_log["reconnect_checks"]["ports"][role], "not_recorded");
    }
    let mut legacy = rows.clone();
    legacy[0]["data"].as_object_mut().unwrap().remove("reconnect_evidence");
    legacy[1]["data"].as_object_mut().unwrap().remove("reconnect");
    let old_log = check_journal_rows(root, legacy, true);
    assert_eq!(old_log["reconnect_checks"]["history"], "not_recorded");
    assert_eq!(old_log["reconnect_checks"]["geometry"], "not_recorded");
    assert_eq!(old_log["reconnect_checks"]["spatial"], "not_recorded");
    for field in ["missing", "version", "new_position_mm", "old_position_mm", "new_nozzle", "spatial", "omitted", "duplicate"] {
        let mut forged = rows.clone();
        let staged = &mut forged[1]["data"];
        let proof = &mut staged["reconnect"];
        match field {
            "missing" => { staged.as_object_mut().unwrap().remove("reconnect"); }
            "version" => proof["format"] = json!("reconnect/999"),
            "new_nozzle" => proof["change"]["new_nozzle"] = json!("24381/57737"),
            "spatial" => proof["spatial_changes"][0]["value"][1] = json!(123),
            "omitted" => proof["spatial_changes"] = json!([]),
            "duplicate" => {
                let duplicate = proof["spatial_changes"][0].clone();
                proof["spatial_changes"].as_array_mut().unwrap().push(duplicate);
            }
            _ => proof["change"][field][0] = json!("123.25"),
        }
        let refused = check_journal_rows(root, forged, false);
        assert_eq!(refused["status"], "indeterminate", "{field} {refused}");
        let checks = &refused["reconnect_checks"];
        if matches!(field, "spatial" | "duplicate" | "omitted") {
            assert_eq!(checks["spatial"], "unconfirmed");
            assert_eq!(checks["geometry"], "matched");
            assert_eq!(checks["history"], "matched");
            assert_eq!(checks["references"], "matched");
        } else if field.ends_with("_position_mm") {
            assert_eq!(checks["geometry"], "unconfirmed");
            assert_eq!(checks["spatial"], "matched");
            assert_eq!(checks["history"], "matched");
        }
        assert_eq!(refused["replay_allowed"], false);
    }
    for (id, replacement) in [(old, json!(branch)), (new, Value::Null)] {
        let mut damaged = rows.clone();
        let link = damaged[1]["data"]["references"].as_array_mut().unwrap().iter_mut()
            .find(|link| link["attribute"] == "CREF" && link["refno"] == id).unwrap();
        link["target"] = replacement;
        check_journal_rows(root, damaged, false);
    }
    let mut bad_pose = written.clone();
    bad_pose["member_position_mm"] = json!([1, 2, 3]);
    let refused = verify(root, &bad_pose, false);
    assert_ne!(refused["reconnect_checks"]["geometry"], "matched");
    for (field, bad) in [
        ("old_nozzle", json!(head)),
        ("new_nozzle", json!(old)),
        ("end", json!("head")),
        ("moved_member", Value::Null),
        ("new_position_mm", json!([1, 2, 3])),
    ] {
        let mut damaged = written.clone();
        damaged[field] = bad;
        verify(root, &damaged, false);
    }
    run(root, &spec, &["--target", branch], false);
    assert_eq!(state(root), after);
    let reversed = run(
        root,
        &reconnect_manifest("tail", new, old),
        &["--target", name],
        true,
    );
    verify(root, &reversed, true);
    verify(root, &written, false);
    assert_eq!(reversed["new_position_mm"], written["old_position_mm"]);
}
fn reversed_equipment() -> Value {
    let mut spec: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    spec["name"] = json!("/REVERSE");
    spec["branch"]["name"] = json!("/REVERSE/HEAD");
    let head = spec["branch"]["head"].take();
    spec["branch"]["head"] = spec["branch"]["tail"].take();
    spec["branch"]["tail"] = head;
    let members = spec["branch"]["members"].as_array_mut().unwrap();
    members.reverse();
    for (i, m) in members.iter_mut().enumerate() {
        let arrive = m["arrive"].take();
        m["arrive"] = m["leave"].take();
        m["leave"] = arrive;
        m["name"] = json!(format!("/REVERSE/E{i}"));
    }
    spec
}

#[test]
fn reconnect_head_uses_the_first_elbow_and_validates_the_whole_route() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let spec = reversed_equipment();
    let created = run(root, &spec, &[], true);
    let old = "24381/57801";
    let new = "24381/57803";
    let request = reconnect_manifest("head", old, new);
    let before = state(root);
    for options in [
        ["--peer-policy", "allow-one-way"],
        ["--spatial", "off"],
        ["--base", "1214"],
    ] {
        run(
            root,
            &request,
            &["--target", "/REVERSE/HEAD", options[0], options[1]],
            false,
        );
        assert_eq!(state(root), before);
    }
    let report = run(root, &request, &["--target", "/REVERSE/HEAD"], true);
    assert_eq!(report["moved_member"], created["members"][0]["refno"]);
    assert_eq!(report["other_end"], "24381/57710");
    assert_eq!(report["member_position_mm"][2], -5246.8);
    verify(root, &report, true);
}

#[cfg(windows)]
#[test]
fn reconnect_failure_identifies_which_database_must_be_checked() {
    use windows_byte_lock::RawByteLock;
    for blocked in [8000, 7997] {
        let sandbox = fixture::legacy_sandbox().unwrap();
        let root = sandbox.path();
        let create: Value =
            serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
        let pipe = run(root, &create, &[], true);
        let before = state(root);
        let original = fs::read(db(root, 7997)).unwrap();
        let r = reconnect_manifest("tail", "24381/57801", "24381/57803");
        let lock = RawByteLock::acquire(&db(root, blocked), 0x28, false);
        let report = run(
            root,
            &r,
            &["--target", pipe["branch"].as_str().unwrap()],
            false,
        );
        drop(lock);
        let rec = &report["recovery"];
        assert_eq!(rec["operation"], "reconnect_nozzle", "{report}");
        assert_eq!(rec["old_nozzle"], "24381/57801");
        assert_eq!(rec["new_nozzle"], "24381/57803");
        let after = state(root);
        if blocked == 7997 {
            assert_eq!(rec["kind"], "partial_commit");
            assert_eq!(
                rec["failed_peer"]["targets"],
                json!(["24381/57801", "24381/57803"])
            );
            assert_eq!(after[0].0, before[0].0 + 1);
        } else {
            assert_eq!(rec["kind"], "primary_commit_uncertain");
            assert_eq!(rec["unattempted_peers"][0]["dbno"], 7997);
            assert_eq!(after[0].0, before[0].0);
        }
        let bytes = fs::read(db(root, 7997)).unwrap();
        assert_eq!(after[1].0, before[1].0);
        // A failed page-zero write may leave staged bytes beyond the old end.
        assert!(bytes.starts_with(&original));
        if blocked == 8000 {
            assert_eq!(after[1], before[1]);
        } else {
            use sha2::{Digest, Sha256};
            let digest = format!("{:x}", Sha256::digest(&bytes[original.len()..]));
            assert_eq!(rec["failed_peer"]["appended_sha256"], digest);
        }
        let actual = verify(root, &report, false);
        assert_eq!(actual["operation"], "reconnect_nozzle");
        assert_eq!(actual["reconnect_checks"]["spatial"], "not_recorded");
        if blocked == 7997 {
            let mut stopped = report.clone();
            let data = &mut stopped["recovery"];
            data["unattempted_peers"] = json!([data["failed_peer"].take()]);
            let diagnosed = verify(root, &stopped, false);
            assert_eq!(diagnosed["operation"], "reconnect_nozzle", "{diagnosed}");
            assert_eq!(diagnosed["peers"][0]["phase"], "unattempted");
            assert_eq!(diagnosed["peers"][0]["session_status"], "behind");
            assert_eq!(diagnosed["primary"]["session_status"], "matched");
        }
        assert_eq!(
            actual["primary"]["session_status"],
            if blocked == 8000 { "behind" } else { "matched" }
        );
        assert_eq!(actual["peers"][0]["session_status"], "behind");
        assert_eq!(
            actual["peers"][0]["phase"],
            if blocked == 8000 {
                "unattempted"
            } else {
                "failed"
            }
        );
        assert_eq!(after, state(root));
    }
}

#[test]
fn reconnect_offset_moves_two_elbows_and_preserves_the_other_end() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let spec: Value =
        serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
    let created = run(root, &spec, &[], true);
    let target = ["--target", "/IO-EQUIP-065/B1"];
    // Native controls show that lowering only the terminal elbow produces
    // D410/E710. The neighbouring elbow must follow the horizontal offset.
    for (end, old, new, idx, expected) in [
        (
            "head",
            "24381/57710",
            "24381/57711",
            0,
            [7528.578337, 11890.263480162268, -5246.8],
        ),
        (
            "tail",
            "24381/57801",
            "24381/57802",
            3,
            [7528.578337, -12442.70566375248, -5246.8],
        ),
    ] {
        let before = state(root);
        let request = reconnect_manifest(end, old, new);
        let preview = run(
            root,
            &request,
            &["--target", "/IO-EQUIP-065/B1", "--dry-run"],
            true,
        );
        assert_eq!(before, state(root));
        assert_eq!(preview["moved_member"], created["members"][idx]["refno"]);
        let adjacent = if idx == 0 { 1 } else { 2 };
        assert_eq!(
            preview["adjacent_move"]["refno"],
            created["members"][adjacent]["refno"]
        );
        let p = &preview["adjacent_move"]["position_mm"];
        assert_eq!(p[0], 7528.578337);
        assert_eq!(p[2], -2200.0);
        assert_eq!(p[1].as_f64().unwrap(), expected[1], "native E3D coordinate");
        for (i, v) in expected.iter().enumerate() {
            assert!(
                (preview["member_position_mm"][i].as_f64().unwrap() - v).abs() < 1e-6,
                "{preview}"
            );
        }
        let commit = run(root, &request, &target, true);
        assert_eq!(commit["member_position_mm"], preview["member_position_mm"]);
        assert_eq!(
            commit["member_position_mm"][1].as_f64().unwrap(),
            expected[1]
        );
        verify(root, &commit, true);
        let saved = state(root);
        let first = &commit["branch_entries"][0];
        let owner = first["refno"].as_str().unwrap();
        let item = &first["entries"][0];
        let bucket = if item["action"] == "remove" { "removed" } else { "registered" };
        let index = commit["spatial"]["elements"][owner][bucket]
            .as_array().unwrap().iter().position(|e| e["key"] == item["key"]).unwrap();
        for case in ["missing", "off", "bounds", "both", "duplicate", "key", "omitted", "summary"] {
            let mut bad = commit.clone();
            match case {
                "missing" => { bad.as_object_mut().unwrap().remove("branch_entries"); }
                "off" => bad["spatial_policy"] = json!("off"),
                "bounds" => bad["branch_entries"][0]["entries"][0]["value"][0] = json!(42),
                "both" => {
                    bad["branch_entries"][0]["entries"][0]["value"][0] = json!(42);
                    bad["spatial"]["elements"][owner][bucket][index]["value"][0] = json!(42);
                }
                "duplicate" => bad["branch_entries"].as_array_mut().unwrap().push(first.clone()),
                "key" => bad["branch_entries"][0]["entries"][0]["k"] = json!(22),
                "omitted" => {
                    bad["branch_entries"].as_array_mut().unwrap().remove(0);
                    bad["spatial"]["elements"].as_object_mut().unwrap().remove(owner);
                }
                "summary" => bad["spatial"]["elements"][owner][bucket] = json!([]),
                _ => unreachable!(),
            }
            let result = verify(root, &bad, false);
            assert_eq!(result["replay_allowed"], false, "{case}");
            let checks = &result["reconnect_checks"];
            assert_eq!(checks["spatial"], "unconfirmed", "{case}");
            assert_eq!(checks["geometry"], "matched", "{case}");
            assert_eq!(checks["history"], "matched", "{case}");
            assert_eq!(checks["references"], "matched", "{case}");
            assert_eq!(checks["publication"], "matched", "{case}");
        }
        assert_eq!(state(root), saved);
        let mut forged = commit.clone();
        forged["member_position_mm"][0] = json!(7529.0);
        verify(root, &forged, false);
        for invalid in [
            Value::Null,
            json!({"refno":created["members"][idx]["refno"],"position_mm":expected}),
            json!({"refno":created["members"][adjacent]["refno"],"position_mm":[0,0,0]}),
        ] {
            let mut damaged = commit.clone();
            damaged["adjacent_move"] = invalid;
            verify(root, &damaged, false);
        }
        let mut missing = commit.clone();
        missing.as_object_mut().unwrap().remove("adjacent_move");
        verify(root, &missing, false);
        assert_eq!(state(root)[0].0, before[0].0 + 1);
        let undo = run(root, &reconnect_manifest(end, new, old), &target, true);
        verify(root, &undo, true);
        assert_eq!(undo["new_position_mm"], commit["old_position_mm"]);
    }
}

fn assert_reversed_turn(forward: &Value, undo: &Value, expected: [[f64; 3]; 2]) {
    assert_eq!(undo["new_nozzle"], forward["old_nozzle"]);
    assert_eq!(undo["member_position_mm"], json!(expected[0]));
    assert_eq!(undo["adjacent_move"]["position_mm"], json!(expected[1]));
    assert_eq!(undo["new_position_mm"], forward["old_position_mm"]);
    assert_eq!(undo["other_end"], forward["other_end"]);
    assert_eq!(
        undo["rotation"]["old_direction"],
        forward["rotation"]["new_direction"]
    );
    assert_eq!(
        undo["rotation"]["new_direction"],
        forward["rotation"]["old_direction"]
    );
    assert_eq!(
        undo["rotation"]["orientation_deg"],
        forward["rotation"]["old_orientation_deg"]
    );
    for (pos, xyz) in [
        &undo["member_position_mm"],
        &undo["adjacent_move"]["position_mm"],
    ]
    .into_iter()
    .zip(expected)
    {
        for (i, coord) in xyz.into_iter().enumerate() {
            assert!(
                (pos[i].as_f64().unwrap() - coord).abs() < 1e-6,
                "{pos} != {xyz:?}"
            );
        }
    }
}

/// A four-elbow DN65 run is already present in the two isolated projects.
/// Set E3DIO_ROTATE_SAMPLES to the paired head-offset/tail-offset project root.
#[test]
#[ignore = "requires E3DIO_ROTATE_SAMPLES from the two offset fixtures"]
fn rotates_to_another_nozzle_and_rejects_the_short_span() {
    let inputs = std::path::PathBuf::from(
        std::env::var_os("E3DIO_ROTATE_SAMPLES").expect("rotation fixtures"),
    );
    for (source, old, ok) in [
        ("head-offset", "24381/57801", false),
        ("tail-offset", "24381/57802", true),
    ] {
        let folder = inputs
            .join(source)
            .join("native")
            .join("AvevaMarineSample/ams000");
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dir = root.join("AvevaMarineSample/ams000");
        fs::create_dir_all(&dir).unwrap();
        for file in [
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
        ] {
            fs::copy(folder.join(file), dir.join(file)).unwrap();
        }
        check_rotated_tail(root, old, ok);
    }
}

// Start with the local engineering fixture. This covers the same two turns
// even when the original, independently edited offset projects are absent.
#[test]
fn rotated_tail_after_local_offsets_preserves_or_rejects_the_route() {
    for (end, from, to, tail, ok) in [
        ("head", "24381/57710", "24381/57711", "24381/57801", false),
        ("tail", "24381/57801", "24381/57802", "24381/57802", true),
    ] {
        let sandbox = fixture::legacy_sandbox().unwrap();
        let root = sandbox.path();
        let spec: Value =
            serde_json::from_str(include_str!("../tools/e3d/pipe_equipment.json")).unwrap();
        run(root, &spec, &[], true);
        let offset = run(
            root,
            &reconnect_manifest(end, from, to),
            &["--target", "/IO-EQUIP-065/B1"],
            true,
        );
        verify(root, &offset, true);
        check_rotated_tail(root, tail, ok);
    }
}

fn check_rotated_tail(root: &Path, old: &str, ok: bool) {
    let initial = state(root);
    let target = ["--target", "/IO-EQUIP-065/B1"];
    let req = reconnect_manifest("tail", old, "24381/57717");
    let preview = run(
        root,
        &req,
        &["--target", "/IO-EQUIP-065/B1", "--dry-run"],
        ok,
    );
    assert_eq!(state(root), initial);
    if !ok {
        assert!(
            preview["error"]["message"]
                .as_str()
                .unwrap()
                .contains("minimum"),
            "{preview}"
        );
        run(root, &req, &target, false);
        assert_eq!(state(root), initial);
        return;
    }
    let result = run(root, &req, &target, true);
    assert_eq!(result["rotation"], preview["rotation"]);
    assert_eq!(
        result["rotation"]["orientation_deg"],
        json!([90.0, 0.0, 124.0])
    );
    assert_eq!(result["moved_member"], "24384/26736");
    assert_eq!(result["adjacent_move"]["refno"], "24384/26735");
    for (i, x) in [7528.578337, 11630.96119049149, -4918.8].iter().enumerate() {
        assert!((result["member_position_mm"][i].as_f64().unwrap() - x).abs() < 1e-6);
    }
    let after = state(root);
    assert_eq!(after[0].0, initial[0].0 + 1);
    assert_eq!(after[1].0, initial[1].0 + 1);
    verify(root, &result, true);
    for field in [
        "orientation_deg",
        "old_direction",
        "new_direction",
        "old_orientation_deg",
    ] {
        let mut bad = result.clone();
        bad["rotation"][field] = json!([0, 0, 0]);
        verify(root, &bad, false);
    }
    let mut bad = result.clone();
    bad.as_object_mut().unwrap().remove("rotation");
    verify(root, &bad, false);
    run(root, &req, &target, false);
    assert_eq!(state(root), after);
    let undo = run(
        root,
        &reconnect_manifest("tail", "24381/57717", old),
        &target,
        true,
    );
    verify(root, &undo, true);
    assert_reversed_turn(
        &result,
        &undo,
        [
            [7528.578337, -12442.70566375248, -5246.8],
            [7528.578337, -12442.70566375248, -2200.],
        ],
    );
}

#[test]
fn reconnect_rotates_head_from_reversed_route() {
    let sandbox = fixture::legacy_sandbox().unwrap();
    let root = sandbox.path();
    let spec = reversed_equipment();
    let created = run(root, &spec, &[], true);
    let request = reconnect_manifest("head", "24381/57801", "24381/57717");
    let before = state(root);
    let preview = run(
        root,
        &request,
        &["--target", "/REVERSE/HEAD", "--dry-run"],
        true,
    );
    assert_eq!(before, state(root));
    assert_eq!(preview["moved_member"], created["members"][0]["refno"]);
    assert_eq!(
        preview["adjacent_move"]["refno"],
        created["members"][1]["refno"]
    );
    let committed = run(root, &request, &["--target", "/REVERSE/HEAD"], true);
    assert_eq!(committed["rotation"], preview["rotation"]);
    assert_eq!(
        committed["rotation"]["orientation_deg"],
        json!([90.0, 0.0, 124.0])
    );
    assert_eq!(committed["other_end"], "24381/57710");
    verify(root, &committed, true);
    let mut wrong = committed.clone();
    wrong["rotation"]["old_direction"] = wrong["rotation"]["new_direction"].clone();
    verify(root, &wrong, false);
    let undo = run(
        root,
        &reconnect_manifest("head", "24381/57717", "24381/57801"),
        &["--target", "/REVERSE/HEAD"],
        true,
    );
    verify(root, &undo, true);
    assert_reversed_turn(
        &committed,
        &undo,
        [
            [7528.578337, -12872.553871, -3966.8],
            [7528.578337, -12872.553871, -2200.],
        ],
    );
}
