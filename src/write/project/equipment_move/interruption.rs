//! Stop a child without unwinding any stages, then verify its files from a
//! fresh process. The child can publish only into its own newly-created copy.
use super::*;
use std::process::Command;

mod managed;

const CHILD: &str = "E3DIO_TEST_PUBLICATION_STOP";
const CODE: i32 = 86;

#[derive(Clone, Copy)]
enum Fault {
    AppendSync,
    DescriptorShort,
    DescriptorSync,
}

std::thread_local! {
    static FAULT: std::cell::Cell<Option<(u32, Fault)>> = const { std::cell::Cell::new(None) };
}

// Only the child running the selected operation can arm this one-shot fault.
pub(super) fn inject(mut file: PageFile, dbno: u32, publishing: bool) -> PageFile {
    FAULT.with(|slot| {
        if let Some((n, fault)) = slot.get() {
            if n == dbno && publishing != matches!(fault, Fault::AppendSync) {
                slot.set(None);
                match fault {
                    Fault::DescriptorShort => file.short_write_at = Some(0),
                    Fault::AppendSync | Fault::DescriptorSync => file.fail_next_sync = true,
                }
            }
        }
    });
    file
}

fn run_child(source: &Path, home: &Path, schema: &Path, mode: &str, cut: &str) -> ! {
    let source = checked(source).unwrap();
    let home = checked(home).unwrap();
    assert!(!home.starts_with(&source) && !source.starts_with(&home));
    let project = home.join("copy");
    let state = home.join("receipts");
    assert!(!project.exists() && !state.exists());
    let input = ProjectOpenConfig::new(vec![source], "AMS", "/ALL", schema);
    let original = Snapshot::open(&input, None).unwrap();
    original.copy_to(&project).unwrap();
    let cfg = ProjectOpenConfig::new(vec![checked(&project).unwrap()], "AMS", "/ALL", schema);
    let (plan, order) = match mode {
        "branch" | "pipe" | "reconnect" => managed::plan(&cfg, &state, mode),
        "change" => {
            let target = DesignTarget::parse("/IO-EQUIP-065/B1").unwrap();
            let intent = ProjectChange::DisconnectBranchEnd {
                head: true,
                expected_old: RefNo::new(24381, 57710),
            };
            let result =
                ProjectContext::preview_project_change(&cfg, &target, intent, &state).unwrap();
            let plan = PathBuf::from(string(&result, "plan").unwrap());
            let order = change::order(&change::load(&plan).unwrap()).unwrap();
            (plan, order)
        }
        "move" => {
            let target = DesignTarget::RefNo(RefNo::new(24381, 57737));
            let r = ProjectContext::preview_equipment_move(&cfg, &target, [0., 0., 50.], &state)
                .unwrap();
            (r.path, r.databases)
        }
        _ => unreachable!(),
    };
    assert_eq!(order.len(), 2);
    fs::write(home.join("receipt"), plan.to_str().unwrap()).unwrap();
    let injection = cut.strip_prefix("io-").map(|spec| {
        let (event, role) = spec.rsplit_once('-').unwrap();
        let n = order[match role {
            "primary" => 0,
            "peer" => 1,
            _ => panic!("unknown fault participant"),
        }];
        let fault = match event {
            "append-sync" => Fault::AppendSync,
            "descriptor-short" => Fault::DescriptorShort,
            "descriptor-sync" => Fault::DescriptorSync,
            _ => panic!("unknown fault"),
        };
        FAULT.with(|slot| slot.set(Some((n, fault))));
        n
    });
    let stop = cut.to_owned();
    // A connection plan is rechecked on disposable files first. Interrupt
    // the publication, not a same-named sync point inside that preview.
    let active = std::cell::Cell::new(!matches!(mode, "branch" | "pipe" | "reconnect"));
    storage::on_sync_for_test(move |phase, dbno| {
        if phase == "project_prepared" {
            active.set(true);
        }
        if !active.get() {
            return;
        }
        let name = match dbno {
            Some(n) if order.first() == Some(&n) => format!("{phase}-primary"),
            Some(n) if order.get(1) == Some(&n) => format!("{phase}-peer"),
            Some(_) => panic!("unknown participant"),
            None => phase.to_owned(),
        };
        if name == stop {
            std::process::exit(CODE);
        }
    });
    let result = match mode {
        "move" => ProjectContext::commit_equipment_move_across_databases(&project, &plan),
        "change" => ProjectContext::commit_project_change(&project, &plan),
        _ => ProjectContext::commit_project_connection(&project, &plan),
    };
    if let Some(n) = injection {
        assert!(FAULT.with(|slot| slot.get().is_none()));
        let Err(ProjectWriteError::MoveUncertain { journal, reason }) = result else {
            panic!("expected uncertain result after {cut}: {result:?}");
        };
        assert_eq!(journal, plan.parent().unwrap().join("journal.jsonl"));
        assert!(
            reason.contains(if cut.contains("short") {
                "write zero"
            } else {
                "injected sync failure"
            }) || (cut.contains("short") && reason.contains("failed to write whole buffer")),
            "unexpected cause for {cut}: {reason}"
        );
        fs::write(
            home.join("fault.json"),
            serde_json::to_vec(&json!({
                "fault":cut, "dbno":n, "status":"indeterminate","reason":reason,
                "journal_sha256":hash(&journal).unwrap()
            }))
            .unwrap(),
        )
        .unwrap();
        std::process::exit(87);
    }
    panic!("did not stop at {cut}: {result:?}");
}

#[test]
#[ignore = "needs isolated AMS+ACP+SCB inputs and space for one complete private copy"]
fn interrupted_project_publication() {
    let source = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap());
    let schema = checked(&Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31")).unwrap();
    if let Ok(args) = std::env::var(CHILD) {
        let (mode, cut) = args.split_once('/').unwrap();
        let home = std::env::current_dir().unwrap();
        if cut == "restore-visible" {
            let home = checked(&home).unwrap();
            let receipt = PathBuf::from(fs::read_to_string(home.join("receipt")).unwrap());
            assert!(receipt.starts_with(&home));
            let journal = receipt.parent().unwrap().join("journal.jsonl");
            storage::on_sync_for_test(|phase, _| {
                if phase == "restore-published" {
                    std::process::exit(CODE);
                }
            });
            let result = restore_project_backups(&home.join("copy"), &journal, &schema,
                &home.join("restore-visible"));
            panic!("restore did not stop at publication: {result:?}");
        }
        run_child(&source, &home, &schema, mode, cut);
    }
    for mode in ["change", "move"] {
        let prefix = if mode == "change" { "project" } else { "move" };
        for (cut, expected) in [
            ("published-primary", "partial"),
            ("prepared", "not_committed"),
            ("copying", "not_committed"),
            ("journal_tail-primary", "indeterminate"),
            ("journal_tail-peer", "indeterminate"),
            ("backup-primary", "not_committed"),
            ("backup-peer", "not_committed"),
            ("marked", "not_committed"),
            ("appended-primary", "indeterminate"),
            ("appended-peer", "indeterminate"),
            ("cleared-primary", "indeterminate"),
            ("cleared-peer", "verified"),
            ("backed_up", "not_committed"),
            ("staged", "not_committed"),
            ("publishing-primary", "not_committed"),
            ("committed-primary", "partial"),
            ("publishing-peer", "partial"),
            ("committed-peer", "indeterminate"),
            ("published-peer", "indeterminate"),
            ("verified", "indeterminate"),
        ] {
            let stop = if cut.contains('-') || matches!(cut, "marked" | "copying") {
                cut.to_owned()
            } else {
                format!("{prefix}_{cut}")
            };
            let home = tempfile::tempdir().unwrap();
            let base = checked(home.path()).unwrap();
            let child = Command::new(std::env::current_exe().unwrap())
                .current_dir(&base)
                .env(CHILD, format!("{mode}/{stop}"))
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert_eq!(
                child.status.code(),
                Some(CODE),
                "{mode}/{stop}: {} {}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            let receipt = PathBuf::from(fs::read_to_string(base.join("receipt")).unwrap());
            assert!(receipt.starts_with(&base));
            let journal = receipt.parent().unwrap().join("journal.jsonl");
            let root = base.join("copy");
            // Optional end-to-end run against the descriptor built from this tree.
            if let Some(exe) = std::env::var_os("E3DIO_TEST_RECOVERY_CLI") {
                let out = Command::new(exe)
                    .arg("verify-recovery")
                    .arg("--root")
                    .arg(&root)
                    .arg("--schema")
                    .arg(&schema)
                    .arg("--journal")
                    .arg(&journal)
                    .output()
                    .unwrap();
                assert_eq!(
                    out.status.code(),
                    Some(if expected == "verified" { 0 } else { 2 })
                );
                let report: Value = serde_json::from_slice(&out.stdout).unwrap();
                assert_eq!(report["status"], expected, "{mode}/{stop}: {report}");
                assert_eq!(report["replay_allowed"], false);
                if cut.starts_with("journal_tail-") {
                    assert!(string(&report, "reason")
                        .unwrap()
                        .contains("incomplete journal tail"));
                } else {
                    assert_eq!(report["databases"].as_array().unwrap().len(), 2);
                }
                eprintln!("cli {mode}/{stop}: {report}");
            }
            if cut.starts_with("journal_tail-") {
                let bytes = fs::read(&journal).unwrap();
                let last = bytes.iter().rposition(|b| *b == b'\n').unwrap();
                assert!(last + 1 < bytes.len());
                assert!(storage::read_log(&journal)
                    .unwrap_err()
                    .to_string()
                    .contains("incomplete journal tail"));
                let first: Value =
                    serde_json::from_slice(bytes.split(|b| *b == b'\n').next().unwrap()).unwrap();
                let participants = first["item"]["data"]["databases"].as_array().unwrap();
                assert_eq!(participants.len(), 2);
                let snapshot = || {
                    participants
                        .iter()
                        .map(|entry| {
                            let db = recovery::entry_path(&root, entry).unwrap();
                            let marker = storage::pending(&db).unwrap();
                            let number = ReadOnlyEngine::open(&db).unwrap().session().sesno;
                            (hash(&db).unwrap(), fs::read(marker).unwrap(), number)
                        })
                        .collect::<Vec<_>>()
                };
                let prior = snapshot();
                for (i, (_, _, session)) in prior.iter().enumerate() {
                    let published = i == 0 && cut == "journal_tail-peer";
                    assert_eq!(
                        *session,
                        number(&participants[i]["source"], "session").unwrap()
                            + u32::from(published)
                    );
                }
                let error = if mode == "change" {
                    verify_project_change(&root, &journal, &schema)
                } else {
                    verify_equipment_move(&root, &journal, Some(&schema))
                }
                .unwrap_err();
                assert!(
                    error.to_string().contains("incomplete journal tail"),
                    "{error}"
                );
                let output = base.join("invalid-tail");
                assert!(restore_project_backups(&root, &journal, &schema, &output).is_err());
                assert!(!output.exists());
                let retry = if mode == "change" {
                    ProjectContext::commit_project_change(&root, &receipt)
                } else {
                    ProjectContext::commit_equipment_move_across_databases(&root, &receipt)
                };
                assert!(retry.is_err());
                assert_eq!(prior, snapshot());
                assert_eq!(fs::read(&journal).unwrap(), bytes);
                eprintln!("cut {mode}/{stop}: indeterminate");
                continue;
            }
            let before = storage::read_log(&journal).unwrap();
            let participants = before[0]["data"]["databases"].as_array().unwrap();
            let capture = || {
                participants
                    .iter()
                    .map(|r| {
                        let file = recovery::entry_path(&root, r).unwrap();
                        let marker = storage::pending(&file).unwrap();
                        (hash(&file).unwrap(), fs::read(&marker).ok())
                    })
                    .collect::<Vec<_>>()
            };
            let original = capture();
            let checked = if mode == "change" {
                verify_project_change(&root, &journal, &schema)
            } else {
                verify_equipment_move(&root, &journal, Some(&schema))
            };
            // Do not treat an unrelated read or parsing failure as evidence
            // of an incomplete publication. Both databases must have reached
            // their projected bytes before either final cut is accepted.
            if cut.starts_with("appended-") {
                assert_eq!(before.len(), 2);
                assert!(original.iter().all(|(_, m)| m.is_some()));
                for (i, (digest, _)) in original.iter().enumerate() {
                    assert_eq!(
                        digest == string(&participants[i]["source"], "sha256").unwrap(),
                        cut == "appended-primary" && i == 1
                    );
                }
            } else if expected == "indeterminate" || cut == "cleared-peer" {
                let projected = before[2]["data"]["expected"].as_array().unwrap();
                assert_eq!(projected.len(), 2);
                for (i, ((digest, marker), plan)) in original.iter().zip(projected).enumerate() {
                    assert_eq!(digest, string(plan, "sha256").unwrap());
                    assert_eq!(
                        marker.is_some(),
                        cut != "cleared-peer" && (cut != "cleared-primary" || i == 1)
                    );
                }
            }
            let report = checked
                .as_ref()
                .unwrap_or_else(|e| panic!("{mode}/{stop}: {e}"));
            let actual = string(report, "status").unwrap();
            assert_eq!(report["replay_allowed"], false);
            let databases = report["databases"].as_array().unwrap();
            assert_eq!(databases.len(), participants.len());
            for (i, (row, (digest, marker))) in databases.iter().zip(&original).enumerate() {
                let source = &participants[i]["source"];
                assert_eq!(row["dbno"], source["dbno"]);
                assert_eq!(row["sha256"], *digest);
                assert_eq!(row["pending_marker"], marker.is_some());
                for (flag, phase) in [
                    ("publication_attempted", "publishing"),
                    ("publication_confirmed", "published"),
                ] {
                    assert_eq!(row[flag], before.iter().any(|entry| {
                        entry["phase"] == phase && entry["data"]["dbno"] == row["dbno"]
                    }));
                }
                let db = recovery::entry_path(&root, &participants[i]).unwrap();
                let observed = ReadOnlyEngine::open(&db).unwrap().session().sesno;
                assert_eq!(row["session"], observed);
                assert_eq!(
                    row["old_head_visible"],
                    observed == number(source, "session").unwrap()
                );
                assert_eq!(
                    row["append_verified"],
                    matches!(string(row, "state").unwrap(), "staged" | "published")
                );
                if row["state"] == "published" {
                    assert_eq!(row["sha256"], before[2]["data"]["expected"][i]["sha256"]);
                    assert_eq!(observed, number(source, "session").unwrap() + 1);
                } else {
                    assert_eq!(row["page1_changed"], false);
                }
            }
            if expected == "indeterminate" {
                let reason = if cut.starts_with("appended-") {
                    assert_eq!(databases[0]["state"], "indeterminate");
                    "unconfirmed append before staged record"
                } else {
                    assert!(databases.iter().all(|v| v["state"] == "published"));
                    if matches!(cut, "verified" | "cleared-primary") {
                        assert_eq!(report["finalised"], true);
                        "pending marker cleanup incomplete"
                    } else {
                        assert_eq!(report["finalised"], false);
                        "missing final publication confirmation"
                    }
                };
                assert_eq!(report["reason"], reason);
                let output = base.join("uncertain");
                assert!(restore_project_backups(&root, &journal, &schema, &output).is_err());
                assert!(restore_project_copy(&root, &journal, &schema, &output).is_err());
                assert!(!output.exists());
            }
            eprintln!("cut {mode}/{stop}: {actual}");
            assert_eq!(actual, expected, "{mode}/{stop}: {checked:?}");
            if matches!(
                cut,
                "staged"
                    | "publishing-primary"
                    | "published-primary"
                    | "committed-primary"
                    | "publishing-peer"
            ) {
                assert_eq!(checked.as_ref().unwrap()["databases"][1]["state"], "staged");
                assert!(original.iter().all(|(_, m)| m.is_some()));
            }
            let replay = if mode == "change" {
                ProjectContext::commit_project_change(&root, &receipt)
            } else {
                ProjectContext::commit_equipment_move_across_databases(&root, &receipt)
            };
            assert!(replay.is_err());
            assert_eq!(capture(), original);
            assert_eq!(storage::read_log(&journal).unwrap(), before);
            if cut == "copying" {
                assert_eq!(before.len(), 1);
                let dir = receipt.parent().unwrap();
                let mut unfinished = 0;
                for entry in fs::read_dir(dir).unwrap() {
                    let file = entry.unwrap();
                    if file.path().extension().is_some_and(|v| v == "copy") {
                        let size = file.metadata().unwrap().len();
                        assert!(
                            size > 0 && size < participants[0]["source"]["bytes"].as_u64().unwrap()
                        );
                        unfinished += 1;
                    }
                    assert!(!file.file_name().to_string_lossy().starts_with("backup-"));
                }
                assert_eq!(unfinished, 1);
                for (row, (digest, marker)) in participants.iter().zip(&original) {
                    assert_eq!(digest, string(&row["source"], "sha256").unwrap());
                    assert!(marker.is_none());
                }
                let out = base.join("unconfirmed");
                assert!(restore_project_backups(&root, &journal, &schema, &out).is_err());
                assert!(!out.exists());
            }
            if cut.starts_with("backup-") {
                let files = receipt.parent().unwrap();
                assert_eq!(before.len(), 1);
                for (i, participant) in participants.iter().enumerate() {
                    let backup = files.join(format!(
                        "backup-{}.db",
                        number(participant, "dbno").unwrap()
                    ));
                    assert_eq!(backup.exists(), i == 0 || cut == "backup-peer");
                    if backup.exists() {
                        assert_eq!(hash(&backup).unwrap(), original[i].0);
                    }
                }
                let out = base.join("early");
                assert!(restore_project_backups(&root, &journal, &schema, &out).is_err());
                assert!(!out.exists());
            }
            if before.len() >= 2 && expected != "indeterminate" {
                let output = base.join("preimages");
                let restored = restore_project_backups(&root, &journal, &schema, &output).unwrap();
                assert_eq!(restored["source_status"], expected);
                assert_eq!(
                    restored["databases"].as_array().unwrap().len(),
                    participants.len()
                );
                for participant in participants {
                    let dbno = number(participant, "dbno").unwrap();
                    let file = output.join(format!("db-{dbno}.db"));
                    let expected = &participant["source"];
                    assert_eq!(hash(&file).unwrap(), expected["sha256"]);
                    assert_eq!(
                        ReadOnlyEngine::open(file).unwrap().session().sesno,
                        number(expected, "session").unwrap()
                    );
                }
                assert!(restore_project_backups(&root, &journal, &schema, &output).is_err());
                assert_eq!(capture(), original);
                assert_eq!(storage::read_log(&journal).unwrap(), before);
                eprintln!("restored {mode}/{stop}: both old sessions verified");
            }
            if cut == "published-primary" {
                use std::io::{Read, Seek, SeekFrom, Write};
                let interrupted = base.join("restore-visible");
                let child = Command::new(std::env::current_exe().unwrap())
                    .current_dir(&base)
                    .env(CHILD, format!("{mode}/restore-visible"))
                    .args(["--ignored", "--exact", std::thread::current().name().unwrap(), "--nocapture"])
                    .output().unwrap();
                assert_eq!(child.status.code(), Some(CODE), "{}", String::from_utf8_lossy(&child.stderr));
                assert!(restore_project_backups(&root, &journal, &schema, &interrupted).is_err());
                let retry = base.join("restore-retry");
                let saved = restore_project_backups(&root, &journal, &schema, &retry).unwrap();
                assert_eq!(saved["replay_allowed"], false);
                for dbno in [7997, 8000] {
                    let name = format!("db-{dbno}.db");
                    let expected = hash(&receipt.parent().unwrap().join(format!("backup-{dbno}.db"))).unwrap();
                    for dir in [&interrupted, &retry] {
                        assert_eq!(hash(&dir.join(&name)).unwrap(), expected);
                    }
                }
                assert_eq!(capture(), original);
                assert_eq!(storage::read_log(&journal).unwrap(), before);
                eprintln!("restore-interruption {mode}: occupied target refused, fresh retry matched both inputs");
                let peer = recovery::entry_path(&root, &participants[1]).unwrap();
                let refuse = |output: &Path| {
                    assert!(restore_project_backups(&root, &journal, &schema, output).is_err());
                    assert!(!output.exists());
                    assert_eq!(capture(), original);
                };
                refuse(&root.join("do-not-write-here"));
                refuse(&receipt.parent().unwrap().join("bad-output"));
                // A partial commit still has the original marker pair. Only the two
                // verified backups may replace records in the recovered project.
                let recovered = base.join("original-project");
                let unexpected = root.join(".unrelated.e3dio-pending");
                fs::write(&unexpected, b"not our operation").unwrap();
                assert!(restore_project_copy(&root, &journal, &schema, &recovered).is_err());
                assert!(!recovered.exists());
                assert_eq!(fs::read(&unexpected).unwrap(), b"not our operation");
                fs::remove_file(unexpected).unwrap();
                let dep = root.join("SCB/scb000/scbcom");
                let saved = fs::read(&dep).unwrap();
                let mut bad_bytes = saved.clone();
                *bad_bytes.last_mut().unwrap() ^= 1;
                fs::write(&dep, &bad_bytes).unwrap();
                assert!(restore_project_copy(&root, &journal, &schema, &recovered).is_err());
                assert!(!recovered.exists());
                fs::write(&dep, &saved).unwrap();
                // A byte-for-byte replacement after the directory becomes visible
                // must leave the output in place and require manual inspection.
                let swapped = base.join("swapped-output");
                let full = mode == "change";
                let rel = if full {
                    "SCB/scb000/scbcom"
                } else {
                    "restore.json"
                };
                let target = swapped.join(rel);
                let saved_copy = base.join("original-file");
                let victim = target.clone();
                let saved_path = saved_copy.clone();
                storage::on_sync_for_test(move |phase, _| {
                    if phase == "restore-published" {
                        fs::rename(&victim, &saved_path).unwrap();
                        fs::copy(&saved_path, &victim).unwrap();
                    }
                });
                let attempt = if full {
                    restore_project_copy
                } else {
                    restore_project_backups
                };
                let outcome = attempt(&root, &journal, &schema, &swapped);
                storage::on_sync_for_test(|_, _| {});
                assert!(
                    matches!(outcome, Err(ProjectWriteError::MoveUncertain { journal: ref j, .. }) if *j == journal)
                );
                assert_eq!(fs::read(&target).unwrap(), fs::read(&saved_copy).unwrap());
                assert_eq!(capture(), original);
                assert_eq!(storage::read_log(&journal).unwrap(), before);
                eprintln!("replacement {mode}/{stop}: {rel} unconfirmed, output retained");
                let restored = restore_project_copy(&root, &journal, &schema, &recovered).unwrap();
                assert_eq!(restored["source_status"], "partial");
                assert_eq!(restored["replay_allowed"], false);
                let plan = if mode == "change" {
                    change::load(&receipt).unwrap()
                } else {
                    load_plan(&receipt).unwrap()
                };
                let config =
                    ProjectOpenConfig::new(vec![recovered.clone()], "AMS", "/ALL", &schema);
                let snapshot = Snapshot::open(&config, None).unwrap();
                assert_eq!(snapshot.manifest, plan["dependencies"]);
                for participant in participants {
                    let n = number(participant, "dbno").unwrap();
                    let db = snapshot.design(n).unwrap();
                    assert_eq!(
                        db.fingerprint().unwrap()["session"],
                        participant["source"]["session"]
                    );
                    assert!(!storage::pending(&db.path).unwrap().exists());
                }
                assert_eq!(capture(), original);
                assert_eq!(storage::read_log(&journal).unwrap(), before);
                assert_eq!(restored["journal_sha256"], hash(&journal).unwrap());
                assert_eq!(restored["plan_sha256"], hash(&receipt).unwrap());
                let hashes: BTreeMap<_, _> = snapshot.manifest["files"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(path, info)| (path, &info["sha256"]))
                    .collect();
                let digest = storage::hex(&serde_json::to_vec(&hashes).unwrap());
                let proof = json!({"receipt":restored, "manifest_sha256":digest});
                eprintln!("full-proof {mode}/{stop}: {proof}");
                eprintln!(
                    "full-project {mode}/{stop}: {} files match, source unchanged",
                    restored["files"]
                );
                let backup = receipt.parent().unwrap().join(format!(
                    "backup-{}.db",
                    number(&participants[0], "dbno").unwrap()
                ));
                let flip = || {
                    let mut f = fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&backup)
                        .unwrap();
                    let mut b = [0];
                    f.seek(SeekFrom::End(-1)).unwrap();
                    f.read_exact(&mut b).unwrap();
                    f.seek(SeekFrom::End(-1)).unwrap();
                    f.write_all(&[b[0] ^ 1]).unwrap();
                    f.sync_all().unwrap();
                };
                flip();
                refuse(&base.join("damaged"));
                assert!(
                    restore_project_copy(&root, &journal, &schema, &base.join("damaged-full"))
                        .is_err()
                );
                assert!(!base.join("damaged-full").exists());
                flip();
                assert_eq!(hash(&backup).unwrap(), participants[0]["source"]["sha256"]);
                eprintln!("recovery {mode}: verified original backup set, damaged and overlapping copies refused");
                let marker = storage::pending(&peer).unwrap();
                let verify = || {
                    if mode == "change" {
                        verify_project_change(&root, &journal, &schema)
                    } else {
                        verify_equipment_move(&root, &journal, Some(&schema))
                    }
                };
                let old = fs::read(&marker).unwrap();
                fs::write(&marker, b"other operation").unwrap();
                assert!(verify().is_err());
                fs::write(&marker, old).unwrap();
                {
                    let primary = recovery::entry_path(&root, &participants[0]).unwrap();
                    let marker = storage::pending(&primary).unwrap();
                    let old = fs::read(&marker).unwrap();
                    fs::write(&marker, b"other operation").unwrap();
                    assert!(verify().is_err());
                    fs::write(&marker, old).unwrap();
                }
                let prior = &participants[1]["source"];
                let size = u64::from(number(prior, "page_size").unwrap());
                let end = u64::from(number(prior, "end").unwrap());
                for offset in [size + 37, size * 2 + 37, (end + 1) * size + 17] {
                    let patch = || {
                        let mut f = fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(&peer)
                            .unwrap();
                        f.seek(SeekFrom::Start(offset)).unwrap();
                        let mut byte = [0];
                        f.read_exact(&mut byte).unwrap();
                        f.seek(SeekFrom::Start(offset)).unwrap();
                        f.write_all(&[byte[0] ^ 1]).unwrap();
                        f.sync_all().unwrap();
                    };
                    patch();
                    assert!(
                        verify().is_err(),
                        "unexpectedly accepted changed byte at {offset}"
                    );
                    patch();
                }
                // Even if the projected append digest is updated to include a
                // broken back-pointer, the session must extend the old head.
                let mut expected = before[2]["data"]["expected"][1].clone();
                let page = u64::from(number(&expected, "page").unwrap());
                let pointer = page * size + crate::session::at::LAST_SES_PGNO as u64;
                let mut file = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&peer)
                    .unwrap();
                let mut old_pointer = [0u8; 4];
                file.seek(SeekFrom::Start(pointer)).unwrap();
                file.read_exact(&mut old_pointer).unwrap();
                file.seek(SeekFrom::Start(pointer)).unwrap();
                file.write_all(&[0; 4]).unwrap();
                file.sync_all().unwrap();
                use sha2::{Digest, Sha256};
                let mut digest = Sha256::new();
                file.seek(SeekFrom::Start((end + 1) * size)).unwrap();
                let length = (page - end) * size;
                assert_eq!(
                    std::io::copy(&mut (&file).take(length), &mut digest).unwrap(),
                    length
                );
                expected["appended_sha256"] = json!(format!("{:x}", digest.finalize()));
                let reason = recovery::check_append(&peer, prior, &expected).unwrap_err();
                assert!(reason.to_string().contains("does not extend"));
                file.seek(SeekFrom::Start(pointer)).unwrap();
                file.write_all(&old_pointer).unwrap();
                // Truncate only the private peer and restore the one byte
                // before checking the full-file fingerprints again.
                let len = file.metadata().unwrap().len();
                file.seek(SeekFrom::End(-1)).unwrap();
                let mut last = [0];
                file.read_exact(&mut last).unwrap();
                file.set_len(len - 1).unwrap();
                file.sync_all().unwrap();
                drop(file);
                assert!(verify().is_err());
                let mut file = fs::OpenOptions::new().append(true).open(&peer).unwrap();
                file.write_all(&last).unwrap();
                file.sync_all().unwrap();
                drop(file);
                assert_eq!(verify().unwrap()["status"], "partial");
                assert_eq!(capture(), original);
            }
        }
    }
}

/// Exercise the cleanup that runs when IO returns an error, in contrast with
/// the abrupt exits in interrupted_project_publication.
#[test]
#[ignore = "requires isolated AMS, ACP and SCB, a matching descriptor and writable scratch"]
fn publication_storage_faults() {
    let source = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap());
    let schema = checked(&Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31")).unwrap();
    if let Ok(args) = std::env::var(CHILD) {
        let (mode, cut) = args.split_once('/').unwrap();
        run_child(
            &source,
            &std::env::current_dir().unwrap(),
            &schema,
            mode,
            cut,
        );
    }
    let cli = std::env::var_os("E3DIO_TEST_RECOVERY_CLI").unwrap();
    for mode in ["change", "move"] {
        for event in ["descriptor-short", "descriptor-sync", "append-sync"] {
            for role in ["primary", "peer"] {
                let cut = format!("io-{event}-{role}");
                let label = format!("{mode}/{cut}");
                let tmp = tempfile::tempdir().unwrap();
                let base = checked(tmp.path()).unwrap();
                let child = Command::new(std::env::current_exe().unwrap())
                    .current_dir(&base)
                    .env(CHILD, &label)
                    .args([
                        "--ignored",
                        "--exact",
                        std::thread::current().name().unwrap(),
                        "--nocapture",
                    ])
                    .output()
                    .unwrap();
                assert_eq!(
                    child.status.code(),
                    Some(87),
                    "{label}: {}",
                    String::from_utf8_lossy(&child.stderr)
                );
                let fault: Value =
                    serde_json::from_slice(&fs::read(base.join("fault.json")).unwrap()).unwrap();
                let plan = PathBuf::from(fs::read_to_string(base.join("receipt")).unwrap());
                assert!(plan.starts_with(&base));
                let journal = plan.parent().unwrap().join("journal.jsonl");
                let root = base.join("copy");
                let records = storage::read_log(&journal).unwrap();
                let participants = records[0]["data"]["databases"].as_array().unwrap();
                assert_eq!(participants.len(), 2);
                assert_eq!(
                    fault["dbno"],
                    participants[usize::from(role == "peer")]["dbno"]
                );
                assert_eq!(fault["fault"], cut);
                let snapshot = || {
                    participants
                        .iter()
                        .map(|row| {
                            let path = recovery::entry_path(&root, row).unwrap();
                            let marker = storage::pending(&path).unwrap();
                            let backup =
                                journal.with_file_name(format!("backup-{}.db", row["dbno"]));
                            (
                                hash(&path).unwrap(),
                                fs::read(marker).unwrap(),
                                hash(&backup).unwrap(),
                            )
                        })
                        .collect::<Vec<_>>()
                };
                let original = snapshot();
                let out = Command::new(&cli)
                    .arg("verify-recovery")
                    .arg("--root")
                    .arg(&root)
                    .arg("--schema")
                    .arg(&schema)
                    .arg("--journal")
                    .arg(&journal)
                    .output()
                    .unwrap();
                let report: Value = serde_json::from_slice(&out.stdout).unwrap();
                let append = event == "append-sync";
                let published = if append {
                    0
                } else if role == "primary" {
                    1
                } else {
                    2
                };
                let expected = ["not_committed", "partial", "indeterminate"][published];
                assert_eq!(out.status.code(), Some(2));
                assert_eq!(report["status"], expected, "{label}: {report}");
                assert_eq!(report["operation_id"], records[0]["data"]["operation_id"]);
                assert_eq!(records.len(), [2, 4, 6][published]);
                assert_eq!(report["replay_allowed"], false);
                assert_eq!(report["finalised"], false);
                let rows = report["databases"].as_array().unwrap();
                assert_eq!(rows.len(), 2);
                for (i, row) in rows.iter().enumerate() {
                    let prior = &participants[i]["source"];
                    let path = recovery::entry_path(&root, &participants[i]).unwrap();
                    let visible = ReadOnlyEngine::open(&path).unwrap().session().sesno;
                    let old = number(prior, "session").unwrap();
                    assert_eq!(visible, old + u32::from(i < published));
                    assert_eq!(
                        ReadOnlyEngine::open_at(&path, old).unwrap().session().sesno,
                        old
                    );
                    assert_eq!(row["session"], visible);
                    assert_eq!(row["old_head_visible"], i >= published);
                    assert_eq!(row["publication_attempted"], i < published);
                    assert_eq!(row["publication_confirmed"], i + 1 < published);
                    assert_eq!(row["pending_marker"], true);
                    assert_eq!(row["page1_changed"], false);
                    assert_eq!(row["sha256"], original[i].0);
                    assert_eq!(original[i].2, prior["sha256"]);
                    if i < published {
                        assert_eq!(row["sha256"], records[2]["data"]["expected"][i]["sha256"]);
                    } else {
                        assert_eq!(row["sha256"], prior["sha256"]);
                    }
                }
                let retry = if mode == "change" {
                    ProjectContext::commit_project_change(&root, &plan)
                } else {
                    ProjectContext::commit_equipment_move_across_databases(&root, &plan)
                };
                assert!(retry.is_err());
                let output = base.join("prior");
                let restore = restore_project_backups(&root, &journal, &schema, &output);
                if published == 2 {
                    assert!(restore.is_err() && !output.exists());
                } else {
                    let receipt = restore.unwrap();
                    assert_eq!(receipt["operation_id"], report["operation_id"]);
                    assert_eq!(receipt["replay_allowed"], false);
                    for row in participants {
                        let old = output.join(format!("db-{}.db", row["dbno"]));
                        assert_eq!(hash(&old).unwrap(), row["source"]["sha256"]);
                        assert_eq!(
                            ReadOnlyEngine::open(old).unwrap().session().sesno,
                            number(&row["source"], "session").unwrap()
                        );
                    }
                }
                assert_eq!(snapshot(), original);
                assert_eq!(hash(&journal).unwrap(), fault["journal_sha256"]);
                let record = json!({"fault":fault,"readback":report,"restored":published!=2,
                    "originals":participants.iter().map(|row| json!({"dbno":row["dbno"],
                    "session":row["source"]["session"],"sha256":row["source"]["sha256"]})).collect::<Vec<_>>()});
                eprintln!("storage-fault {label}: {record}");
            }
        }
    }
}
