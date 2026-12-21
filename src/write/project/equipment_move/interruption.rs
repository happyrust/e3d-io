//! Stop a child without unwinding any stages, then verify its files from a
//! fresh process. The child can publish only into its own newly-created copy.
use super::*;
use std::process::Command;

const CHILD: &str = "E3DIO_TEST_PUBLICATION_STOP";
const CODE: i32 = 86;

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
    let stop = cut.to_owned();
    storage::on_sync_for_test(move |phase, dbno| {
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
    let result = if mode == "move" {
        ProjectContext::commit_equipment_move_across_databases(&project, &plan)
    } else {
        ProjectContext::commit_project_change(&project, &plan)
    };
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
        run_child(&source, &home, &schema, mode, cut);
    }
    for mode in ["change", "move"] {
        let prefix = if mode == "change" { "project" } else { "move" };
        for (cut, expected) in [
            ("published-primary", "partial"),
            ("prepared", "not_committed"),
            ("backed_up", "not_committed"),
            ("staged", "not_committed"),
            ("publishing-primary", "not_committed"),
            ("committed-primary", "partial"),
            ("publishing-peer", "partial"),
            ("committed-peer", "indeterminate"),
            ("published-peer", "indeterminate"),
            ("verified", "indeterminate"),
        ] {
            let stop = if cut.contains('-') {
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
            if expected == "indeterminate" {
                let projected = before[2]["data"]["expected"].as_array().unwrap();
                assert_eq!(projected.len(), 2);
                for ((digest, marker), plan) in original.iter().zip(projected) {
                    assert_eq!(digest, string(plan, "sha256").unwrap());
                    assert!(marker.is_some());
                }
            }
            let actual = match (&checked, mode, cut) {
                (Err(ProjectWriteError::InvalidMove(reason)), _, "verified") => {
                    assert_eq!(
                        reason,
                        "unresolved pending operation or unrelated repository"
                    );
                    eprintln!("verified journal, pending markers retained: {mode}");
                    "indeterminate"
                }
                (
                    Err(ProjectWriteError::InvalidMove(reason)),
                    "change",
                    "committed-peer" | "published-peer",
                ) => {
                    assert_eq!(reason, "missing final publication confirmation");
                    eprintln!("published without final confirmation: {mode}/{stop}");
                    "indeterminate"
                }
                (Ok(v), "move", "committed-peer" | "published-peer") => {
                    assert_eq!(v["replay_allowed"], false);
                    assert_eq!(v["finalised"], false);
                    let dbs = v["databases"].as_array().unwrap();
                    assert_eq!(dbs.len(), 2);
                    assert!(dbs.iter().all(|db| db["state"] == "published"));
                    eprintln!("published without final confirmation: {mode}/{stop}");
                    string(v, "status").unwrap()
                }
                (Ok(v), _, _) if expected != "indeterminate" => {
                    assert_eq!(v["replay_allowed"], false);
                    string(v, "status").unwrap()
                }
                _ => panic!("unexpected recovery result for {mode}/{stop}: {checked:?}"),
            };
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
            if cut == "published-primary" {
                use std::io::{Read, Seek, SeekFrom, Write};
                let peer = recovery::entry_path(&root, &participants[1]).unwrap();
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
                for offset in [size * 2 + 37, (end + 1) * size + 17] {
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
