//! A saved straight branch changes its nozzle five times. Only the location of
//! the two CREFs varies; each participating database must advance exactly once.
#[path = "common/project_write_fixture.rs"]
#[allow(dead_code)]
mod fixture;

use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{ProjectContext, ProjectOpenConfig, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAIN: u32 = 8000;
const DATABASES: [u32; 3] = [MAIN, 7997, 7999];

fn database(root: &Path, db: u32) -> PathBuf {
    root.join(format!("AvevaMarineSample/ams000/ams{db}_0001"))
}

// Under an unrotated SITE and ZONE these DN65 nozzles have P1 at POS and face west.
fn setup<const N: usize>(
    cfg: &ProjectOpenConfig,
    db: u32,
    positions: [u32; N],
) -> (RefNo, [RefNo; N]) {
    let path = database(&cfg.roots[0], db);
    let world = ReadOnlyEngine::open(&path)
        .unwrap()
        .world()
        .unwrap()
        .unwrap()
        .refno;
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut tx = Transaction::open(path, &mut templates).unwrap();
    let ctx = ProjectContext::open(cfg).unwrap();
    for cat in &ctx.catalogue_paths {
        tx.mount_catalogue(cat, &ctx.schema).unwrap();
    }
    let site = tx
        .insert(world, db1_hash("SITE"), None, |_, _| Ok(()))
        .unwrap();
    let zone = tx
        .insert(site, db1_hash("ZONE"), None, |_, _| Ok(()))
        .unwrap();
    let equipment = tx
        .insert(zone, db1_hash("EQUI"), None, |_, _| Ok(()))
        .unwrap();
    let nozzles = positions.map(|x| {
        let id = tx
            .insert(equipment, db1_hash("NOZZ"), None, |_, _| Ok(()))
            .unwrap();
        tx.set(id, "CATR", "=13244/217728").unwrap();
        tx.set(id, "HEIG", "192.5").unwrap();
        tx.set(id, "POS", &format!("{x} 3000 2000")).unwrap();
        id
    });
    tx.commit(&SessionRequest {
        user: "test",
        comment: "reconnect layout",
        clock: None,
    })
    .unwrap();
    (zone, nozzles)
}

fn apply(root: &Path, target: RefNo, spec: &Value, out: &Path, dry: bool) -> Value {
    let ops = out.join("ops.json");
    let report = out.join("report.json");
    fs::write(&ops, spec.to_string()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_e3d-write"));
    command
        .args(["project-apply", "--root"])
        .arg(root)
        .args([
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--schema",
            "schema/e3d31",
            "--target",
        ])
        .arg(target.to_string())
        .arg("--ops")
        .arg(ops)
        .arg("--report")
        .arg(&report);
    if dry {
        command.arg("--dry-run");
    }
    let run = command.output().unwrap();
    assert!(
        run.status.success(),
        "{spec}: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let receipt: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(receipt["dry_run"], dry);
    assert_eq!(receipt["primary_dbno"], MAIN);
    receipt
}

fn verify(root: &Path, mode: &str, path: &Path) {
    let response = Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .args(["verify-recovery", "--root"])
        .arg(root)
        .args(["--schema", "schema/e3d31", mode])
        .arg(path)
        .output()
        .unwrap();
    let verdict: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert!(response.status.success(), "{mode}: {verdict}");
    assert_eq!(verdict["status"], "verified");
    assert_eq!(verdict["replay_allowed"], false);
    assert_eq!(
        verdict["reconnect_checks"]["ports"],
        json!({"old":"matched","new":"matched","fixed":"not_applicable"})
    );
    for check in [
        "history",
        "references",
        "geometry",
        "catalogue",
        "spatial",
        "port_geometry",
        "publication",
    ] {
        assert_eq!(
            verdict["reconnect_checks"][check], "matched",
            "{mode}: {verdict}"
        );
    }
}

fn state(root: &Path) -> [(u32, Vec<u8>); 3] {
    DATABASES.map(|db| {
        let path = database(root, db);
        (
            ReadOnlyEngine::open(&path).unwrap().session().sesno,
            fixture::file_sha256(&path).to_vec(),
        )
    })
}

fn exercise(end: &str, managed: bool) {
    let sandbox = fixture::legacy_sandbox().expect("AMS");
    let root = sandbox.path();
    if managed {
        fixture::complete_design_set(root);
    }
    let cfg = ProjectOpenConfig::new(vec![root.to_owned()], "AMS", "/ALL", "schema/e3d31");
    let (zone, [first, second]) = setup(&cfg, MAIN, [1100, 1200]);
    let (_, [third, fourth]) = setup(&cfg, 7999, [1300, 1400]);
    let (_, [last]) = setup(&cfg, 7997, [1500]);
    // Put 7999 before 7997 to distinguish endpoint order from peer publication order.
    let route = [
        (first, 1100),
        (second, 1200),
        (third, 1300),
        (fourth, 1400),
        (last, 1500),
    ];
    let expected_peers: [&[u32]; 5] = [&[], &[7999], &[7999], &[7997, 7999], &[7997]];
    let free = json!({"mode":"explicit","pos":[0,3000,2000],"dir":[1,0,0],"bore":65,"con":"FBD"});
    let attached =
        json!({"mode":"connect_to","target":first.to_string(),"ppoint":1,"write_peer_cref":true});
    let (head, tail) = if end == "head" {
        (attached, free)
    } else {
        (free, attached)
    };
    let spec = json!({
        "kind":"create_pipe","name":"/RECONNECT","pspe":"/UAC1",
        "branch":{"name":"/RECONNECT/B1","head":head,"tail":tail}
    });
    let created = apply(
        root,
        zone,
        &spec,
        tempfile::tempdir().unwrap().path(),
        false,
    );
    let branch = ProjectContext::open(&cfg)
        .unwrap()
        .db_set
        .find_by_name(MAIN, "/RECONNECT/B1")
        .unwrap()
        .unwrap();
    assert_eq!(created["branch"], branch.to_string());
    let links = |(expected, x): (RefNo, u32)| {
        let current = ProjectContext::open(&cfg).unwrap();
        let get = |id, key: &str| current.db_set.element(id).get_ref(key).unwrap();
        assert_eq!(get(branch, "HREF"), (end == "head").then_some(expected));
        assert_eq!(get(branch, "TREF"), (end == "tail").then_some(expected));
        let (h, t) = if end == "head" { (x, 0) } else { (0, x) };
        let element = current.db_set.element(branch);
        for (key, pos) in [("HPOS", h), ("TPOS", t)] {
            assert_eq!(
                element.get_position(key).unwrap(),
                Some([f64::from(pos), 3000., 2000.]),
                "{end} {expected} {key}"
            );
        }
        for &(id, _) in &route {
            assert_eq!(get(id, "CREF"), (id == expected).then_some(branch), "{id}");
        }
    };
    links(route[0]);
    for (i, peers) in expected_peers.into_iter().enumerate() {
        let (old, _) = route[i];
        let (new, x) = route[(i + 1) % route.len()];
        let spec = json!({
            "kind":"reconnect_nozzle","end":end,"expected_old":old.to_string(),"new":new.to_string()
        });
        let before = state(root);
        if managed {
            use e3d_io::mdb::DesignTarget;
            use e3d_io::write::project::verify_project_connection;
            use e3d_io::write::{NozzleEnd, ProjectConnection, ReconnectSpec};
            let state_dir = tempfile::tempdir().unwrap();
            let op = ProjectConnection::ReconnectNozzle {
                spec: ReconnectSpec {
                    end: if end == "head" {
                        NozzleEnd::Head
                    } else {
                        NozzleEnd::Tail
                    },
                    expected_old: DesignTarget::RefNo(old),
                    new: DesignTarget::RefNo(new),
                },
            };
            let preview = ProjectContext::preview_project_connection(
                &cfg,
                &DesignTarget::RefNo(branch),
                &op,
                state_dir.path(),
                "test",
                "mixed",
            )
            .unwrap();
            assert_eq!(state(root), before);
            let plan = Path::new(preview["plan"].as_str().unwrap());
            let saved = ProjectContext::commit_project_connection(root, plan).unwrap();
            let journal = Path::new(saved["journal"].as_str().unwrap());
            let proof =
                verify_project_connection(root, journal, Path::new("schema/e3d31")).unwrap();
            assert_eq!(proof["status"], "verified");
            let expected = std::iter::once(MAIN)
                .chain(peers.iter().copied())
                .collect::<Vec<_>>();
            for receipt in [&preview, &saved, &proof] {
                let ids = receipt["databases"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v["dbno"].as_u64().unwrap() as u32)
                    .collect::<Vec<_>>();
                assert_eq!(ids, expected);
            }
            links((new, x));
            let after = state(root);
            for (j, n) in DATABASES.into_iter().enumerate() {
                if expected.contains(&n) {
                    assert_eq!(after[j].0, before[j].0 + 1);
                } else {
                    assert_eq!(after[j], before[j]);
                }
            }
            eprintln!("verified managed {end}: {} -> {}", old.dbno(), new.dbno());
            continue;
        }
        let preview = apply(
            root,
            branch,
            &spec,
            tempfile::tempdir().unwrap().path(),
            true,
        );
        assert!(preview.get("journal").is_none());
        assert_eq!(state(root), before);
        let out = tempfile::tempdir().unwrap();
        let written = apply(root, branch, &spec, out.path(), false);
        assert_eq!(written["branch"], branch.to_string());
        assert_eq!(
            preview["new_position_mm"],
            json!([f64::from(x), 3000., 2000.])
        );
        assert_eq!(written["new_position_mm"], preview["new_position_mm"]);
        assert_ne!(written["new_position_mm"], written["old_position_mm"]);
        assert_eq!(written["old_nozzle"], old.to_string());
        assert_eq!(written["new_nozzle"], new.to_string());
        assert_eq!(
            written["peer_commits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["dbno"].as_u64().unwrap() as u32)
                .collect::<Vec<_>>(),
            peers
        );
        let after = state(root);
        for (i, db) in DATABASES.into_iter().enumerate() {
            if db == MAIN || peers.contains(&db) {
                assert_eq!(after[i].0, before[i].0 + 1);
            } else {
                assert_eq!(after[i], before[i]);
            }
        }
        assert_eq!(written["commit"]["written"]["sesno"], after[0].0);
        let journal = Path::new(written["journal"].as_str().unwrap());
        let events = e3d_io::write::project::read_journal(journal).unwrap();
        let order = events
            .iter()
            .filter(|r| r["phase"] == "published")
            .map(|r| r["data"]["dbno"].as_u64().unwrap() as u32);
        assert!(
            order.eq(std::iter::once(MAIN).chain(peers.iter().copied())),
            "{events:?}"
        );
        links((new, x));
        verify(root, "--report", &out.path().join("report.json"));
        verify(root, "--journal", journal);
        eprintln!("verified {end}: {} -> {}", old.dbno(), new.dbno());
    }
}

#[test]
fn reconnect_head_between_local_and_remote_nozzles() {
    exercise("head", false)
}

#[test]
fn reconnect_tail_between_local_and_remote_nozzles() {
    exercise("tail", false)
}

#[test]
#[ignore = "Independent complete Windows MDB"]
fn managed_reconnects_reuse_local_writers_and_order_two_external_peers() {
    for end in ["head", "tail"] {
        exercise(end, true);
    }
}
