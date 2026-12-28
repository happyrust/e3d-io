//! End the process without unwinding, then inspect its independent project
//! from a fresh descriptor process. No production fault hook or replay.
use super::*;

pub(super) fn plan(cfg: &ProjectOpenConfig, state: &Path, kind: &str) -> (PathBuf, Vec<u32>) {
    let ctx = ProjectContext::open(cfg).unwrap();
    let (target, action) = if kind == "reconnect" {
        (
            DesignTarget::parse("/IO-EQUIP-065/B1").unwrap(),
            ProjectConnection::ReconnectNozzle {
                spec: ReconnectSpec {
                    end: NozzleEnd::Tail,
                    expected_old: DesignTarget::RefNo(RefNo::new(24381, 57801)),
                    new: DesignTarget::RefNo(RefNo::new(24381, 57803)),
                },
            },
        )
    } else {
        let target = DesignTarget::RefNo(RefNo::new(24381, 57802));
        let cp = ctx.evaluate_connection_point(&target, Some(1)).unwrap();
        let mut branch = BranchCreateSpec {
            name: Some("/INTERRUPTED-TEST/B1".into()),
            head: BranchEndSpec::ConnectTo {
                target,
                ppoint: Some(1),
                write_peer_cref: true,
            },
            tail: BranchEndSpec::Explicit {
                pos_mm: std::array::from_fn(|i| cp.world_pos_mm[i] + 2000. * cp.world_dir[i]),
                dir: cp.world_dir.map(|v| -v),
                bore_mm: cp.bore_mm,
                connection: cp.connection,
            },
            ..Default::default()
        };
        let pspe = DesignTarget::Name("/UAC1".into());
        if kind == "branch" {
            branch.pspe = Some(pspe);
            (
                DesignTarget::Name("/IO-EQUIP-065".into()),
                ProjectConnection::CreateBranch {
                    spec: Box::new(branch),
                },
            )
        } else {
            (
                DesignTarget::RefNo(RefNo::new(24384, 47)),
                ProjectConnection::CreatePipe {
                    spec: Box::new(PipeCreateSpec {
                        name: "/INTERRUPTED-TEST".into(),
                        pspe,
                        branch,
                    }),
                    additional: vec![],
                },
            )
        }
    };
    let receipt = ProjectContext::preview_project_connection(
        cfg,
        &target,
        &action,
        state,
        "test",
        "managed cut",
    )
    .unwrap();
    let ordered = connection::order(&receipt).unwrap();
    assert_eq!(ordered, [8000, 7997]);
    (PathBuf::from(string(&receipt, "plan").unwrap()), ordered)
}

#[test]
#[ignore = "isolated full AMS/ACP/SCB Windows copy and matching descriptor"]
fn interrupted_managed_connections() {
    let source = checked(&PathBuf::from(
        std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap(),
    ))
    .unwrap();
    let schema = checked(&Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31")).unwrap();
    if let Ok(selector) = std::env::var(CHILD) {
        let home = std::env::current_dir().unwrap();
        let (kind, cut) = selector.split_once('/').unwrap();
        assert_eq!(fs::read_to_string(home.join("selected")).unwrap(), selector);
        if kind == "copy" {
            run_copy_child(&source, &home, &schema, cut);
        }
        run_child(&source, &home, &schema, kind, cut);
    }
    let reader = std::env::var_os("E3DIO_TEST_RECOVERY_CLI").unwrap();
    let cfg = ProjectOpenConfig::new(vec![source.clone()], "AMS", "/ALL", &schema);
    let start = Snapshot::open(&cfg, None).unwrap();
    for (kind, cut, status) in [
        ("pipe", "backup-primary", "not_committed"),
        ("reconnect", "marker-primary", "not_committed"),
        ("branch", "appended-primary", "indeterminate"),
        ("pipe", "project_staged", "not_committed"),
        ("pipe", "bucket_synced", "not_committed"),
        ("reconnect", "journal_tail-peer", "indeterminate"),
        ("branch", "committed-primary", "partial"),
        ("pipe", "published-primary", "partial"),
        ("reconnect", "publishing-peer", "partial"),
        ("reconnect", "committed-peer", "indeterminate"),
        ("branch", "published-peer", "indeterminate"),
        ("pipe", "project_verified", "indeterminate"),
        ("reconnect", "cleared-primary", "indeterminate"),
        ("branch", "cleared-peer", "verified"),
        ("branch", "io-append-sync-peer", "not_committed"),
        ("reconnect", "io-descriptor-short-peer", "indeterminate"),
        ("reconnect", "io-descriptor-sync-primary", "partial"),
        ("reconnect", "io-descriptor-sync-peer", "indeterminate"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let home = checked(tmp.path()).unwrap();
        let selection = format!("{kind}/{cut}");
        fs::write(home.join("selected"), &selection).unwrap();
        let worker = Command::new(std::env::current_exe().unwrap())
            .current_dir(&home)
            .env(CHILD, &selection)
            .args([
                "--ignored",
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert_eq!(
            worker.status.code(),
            Some(if cut.starts_with("io-") { 87 } else { CODE }),
            "{selection} {} {}",
            String::from_utf8_lossy(&worker.stdout),
            String::from_utf8_lossy(&worker.stderr)
        );
        let root = home.join("copy");
        let receipt = checked(&PathBuf::from(
            fs::read_to_string(home.join("receipt")).unwrap(),
        ))
        .unwrap();
        assert!(receipt.starts_with(home.join("receipts")));
        let log = receipt.with_file_name("journal.jsonl");
        let digest = hash(&log).unwrap();
        let probe = Command::new(&reader)
            .arg("verify-recovery")
            .arg("--root")
            .arg(&root)
            .arg("--schema")
            .arg(&schema)
            .arg("--journal")
            .arg(&log)
            .output()
            .unwrap();
        let answer: Value = serde_json::from_slice(&probe.stdout).unwrap();
        assert_eq!(answer["replay_allowed"], false);
        assert_eq!(answer["status"], status, "{selection}: {answer}");
        assert_eq!(
            probe.status.code(),
            Some(if status == "verified" { 0 } else { 2 })
        );
        if cut == "bucket_synced" {
            assert_eq!(answer["databases"][0]["state"], "bucket_synced");
            assert_eq!(answer["databases"][0]["old_head_visible"], true);
        }
        let mut incident = Vec::new();
        for (i, n) in [8000, 7997].into_iter().enumerate() {
            let db = root.join(start.relative(n).unwrap());
            let marker = storage::pending(&db).unwrap();
            let expected_mark = match cut {
                "backup-primary" | "cleared-peer" => false,
                "marker-primary" => i == 0,
                "cleared-primary" => i == 1,
                _ => true,
            };
            assert_eq!(marker.exists(), expected_mark, "{selection} {n}");
            if expected_mark {
                assert!(PageFile::connection_writer(&db).is_err());
            }
            let current = hash(&db).unwrap();
            if !answer["databases"].is_null() {
                assert_eq!(answer["databases"][i]["sha256"], current);
                assert_eq!(answer["databases"][i]["pending_marker"], expected_mark);
                let actual = ReadOnlyEngine::open(&db).unwrap().session().sesno;
                assert_eq!(answer["databases"][i]["session"], actual);
            }
            if status == "partial" {
                assert_eq!(answer["databases"][i]["state"] == "published", i == 0);
            }
            incident.push((db, current, marker, expected_mark));
        }
        let output = home.join("before");
        let restored = restore_project_backups(&root, &log, &schema, &output);
        if status == "indeterminate" || cut == "backup-primary" {
            assert!(restored.is_err() && !output.exists(), "{selection}");
        } else {
            let restored = restored.unwrap();
            assert_eq!(restored["source_status"], status);
            for n in [8000, 7997] {
                assert_eq!(
                    hash(&output.join(format!("db-{n}.db"))).unwrap(),
                    start.design(n).unwrap().fingerprint().unwrap()["sha256"]
                );
            }
        }
        if cut == "published-primary" {
            let folder = home.join("complete");
            let full = restore_project_copy(&root, &log, &schema, &folder).unwrap();
            assert_eq!(full["source_status"], "partial");
            let restored = Snapshot::open(
                &ProjectOpenConfig::new(vec![folder], "AMS", "/ALL", &schema),
                None,
            )
            .unwrap();
            assert_eq!(restored.manifest, start.manifest);
        }
        assert!(ProjectContext::commit_project_connection(&root, &receipt).is_err());
        assert_eq!(hash(&log).unwrap(), digest);
        for (db, original, marker, present) in incident {
            assert_eq!(hash(&db).unwrap(), original);
            assert_eq!(marker.exists(), present);
        }
        let event = json!({"status":status,"operation_id":receipt.parent().unwrap().file_name().unwrap().to_str().unwrap(),
            "journal_sha256":digest, "databases":answer["databases"], "replay_allowed":answer["replay_allowed"],
            "restored":output.is_dir(), "full_project":home.join("complete").is_dir()});
        eprintln!("managed-cut {selection}: {event}");
    }
    for cut in ["exit", "replacement"] {
        let tmp = tempfile::tempdir().unwrap();
        let home = checked(tmp.path()).unwrap();
        let selection = format!("copy/{cut}");
        fs::write(home.join("selected"), &selection).unwrap();
        let worker = Command::new(std::env::current_exe().unwrap())
            .current_dir(&home)
            .env(CHILD, &selection)
            .args([
                "--ignored",
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert_eq!(
            worker.status.code(),
            Some(if cut == "exit" { CODE } else { 88 }),
            "{selection} {}",
            String::from_utf8_lossy(&worker.stderr)
        );
        let output = home.join("published");
        assert!(output.is_dir());
        let plan = checked(&PathBuf::from(
            fs::read_to_string(home.join("receipt")).unwrap(),
        ))
        .unwrap();
        assert!(plan.starts_with(home.join("receipts")));
        let journal = plan.with_file_name("journal.jsonl");
        let log = storage::read_log(&journal).unwrap();
        assert_eq!(log.last().unwrap()["phase"], "project_verified");
        let digest = hash(&journal).unwrap();
        let probe = Command::new(&reader)
            .arg("verify-recovery")
            .arg("--root")
            .arg(&output)
            .arg("--schema")
            .arg(&schema)
            .arg("--journal")
            .arg(&journal)
            .output()
            .unwrap();
        let result: Value = serde_json::from_slice(&probe.stdout).unwrap();
        assert_eq!(probe.status.code(), Some(2));
        assert_eq!(result["status"], "indeterminate");
        assert_eq!(result["replay_allowed"], false);
        assert_eq!(result["finalised"], false);
        let databases = result["databases"].as_array().unwrap();
        assert_eq!(databases.len(), 2);
        assert!(databases
            .iter()
            .all(|d| d["publication_confirmed"] == true && d["pending_marker"] == false));
        let refused = home.join("forbidden");
        assert!(restore_project_copy(&output, &journal, &schema, &refused).is_err());
        assert!(restore_project_backups(&output, &journal, &schema, &refused).is_err());
        assert!(ProjectContext::export_project_connection_copy(&source, &plan, &refused).is_err());
        assert!(!refused.exists());
        assert_eq!(hash(&journal).unwrap(), digest);
        let event = json!({"status":result["status"],"operation_id":result["operation_id"],
            "journal_sha256":digest,"databases":result["databases"],"replay_allowed":result["replay_allowed"],
            "restored":false, "full_project":false});
        eprintln!("managed-cut {selection}: {event}");
    }
    start.recheck(&source).unwrap();
}

// Simulate a lost final confirmation and a same-byte replacement of a
// nonparticipant in the small window after the output becomes visible.
fn run_copy_child(source: &Path, home: &Path, schema: &Path, cut: &str) -> ! {
    let cfg = ProjectOpenConfig::new(vec![source.to_owned()], "AMS", "/ALL", schema);
    let destination = home.join("published");
    let (receipt, _) = plan(&cfg, &home.join("receipts"), "reconnect");
    fs::write(home.join("receipt"), receipt.to_str().unwrap()).unwrap();
    let victim = destination.join("SCB/scb000/scbcom");
    let saved = home.join("original-scbcom");
    let stop = cut == "exit";
    storage::on_sync_for_test(move |phase, _| {
        if phase == "copy_visible" {
            if stop {
                std::process::exit(CODE)
            }
            fs::rename(&victim, &saved).unwrap();
            fs::copy(&saved, &victim).unwrap();
        }
    });
    let result = ProjectContext::export_project_connection_copy(source, &receipt, &destination);
    let Err(ProjectWriteError::MoveUncertain { journal, reason }) = result else {
        panic!("unconfirmed copy not detected: {result:?}");
    };
    assert_eq!(journal, receipt.with_file_name("journal.jsonl"));
    assert!(reason.contains("file identity changed"), "{reason}");
    assert_eq!(
        hash(&home.join("original-scbcom")).unwrap(),
        hash(&destination.join("SCB/scb000/scbcom")).unwrap()
    );
    std::process::exit(88)
}
