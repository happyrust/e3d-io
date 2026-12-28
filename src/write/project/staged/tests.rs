use super::*;
use crate::meta::descriptor::at::{EXT_NO, LATEST_SES_PGNO};
use crate::page::PageSize;
use crate::session::DbView;
use crate::write::{
    create_database, stage_empty_session, CreateRequest, SessionClock, SessionRequest,
};
use std::fs;
use std::path::Path;

const PIPE: RefNo = RefNo::new(8202, 16);
const BRANCH: RefNo = RefNo::new(8202, 17);

fn stage(dir: &Path, dbno: u32) -> StagedSession {
    let path = dir.join(dbno.to_string());
    let clock = SessionClock::now(0);
    create_database(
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
    .unwrap();
    stage_empty_session(
        path,
        &SessionRequest {
            user: "test",
            comment: "staged",
            clock: Some(clock),
        },
    )
    .unwrap()
}

fn staged(dir: &Path) -> StagedBranch {
    let mut branch = StagedBranch::new(10, BRANCH, stage(dir, 10));
    for dbno in [20, 30] {
        branch.add_peer(dbno, vec![RefNo::new(8192 + dbno, 42)], stage(dir, dbno));
    }
    branch
}

// Simulate a different writer publishing a session after staging. The new
// pointer must prevent both commit and rollback from changing that file.
fn move_page_zero(dir: &Path, dbno: u32) -> Vec<u8> {
    let path = dir.join(dbno.to_string());
    let mut bytes = fs::read(&path).unwrap();
    let page = (bytes.len() / 2048 - 1) as u32;
    bytes[LATEST_SES_PGNO..LATEST_SES_PGNO + 4].copy_from_slice(&page.to_be_bytes());
    fs::write(path, &bytes).unwrap();
    bytes
}

fn session(dir: &Path, dbno: u32) -> u32 {
    DbView::open(dir.join(dbno.to_string()))
        .unwrap()
        .session()
        .sesno
}

#[test]
fn changed_extent_blocks_commit_and_rollback_even_with_the_same_page_number() {
    for commit in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let staged = stage(tmp.path(), 10);
        let path = tmp.path().join("10");
        let mut bytes = fs::read(&path).unwrap();
        bytes[EXT_NO..EXT_NO + 4].copy_from_slice(&2u32.to_be_bytes());
        fs::write(&path, &bytes).unwrap();

        let result = if commit {
            staged.commit().map(|_| ())
        } else {
            staged.rollback()
        };
        assert!(matches!(
            result,
            Err(WriteError::MultiExtent { ext: 2, .. })
        ));
        assert!(fs::read(&path).unwrap() == bytes);
    }
}

#[test]
fn dry_run_keeps_going_after_peer_rollback_failure_and_reports_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let branch = staged(dir);
    let moved = move_page_zero(dir, 20);
    let err = branch.rollback(Ok(())).unwrap_err();
    let ProjectWriteError::Rollback {
        cause: None,
        failures,
    } = err
    else {
        panic!("{err}")
    };
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].dbno, 20);
    assert_eq!(failures[0].path, dir.join("20"));
    assert!(matches!(failures[0].error, WriteError::Moved { .. }));
    assert!(fs::read(dir.join("20")).unwrap() == moved);
    for dbno in [10, 30] {
        assert_eq!(session(dir, dbno), 2);
        assert_eq!(
            fs::metadata(dir.join(dbno.to_string())).unwrap().len(),
            (moved.len() - 2048) as u64
        );
    }
}

#[test]
fn refused_stage_preserves_the_cause_and_all_failed_rollbacks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let branch = staged(dir);
    move_page_zero(dir, 20);
    move_page_zero(dir, 10);
    let original = ProjectWriteError::DbUnbound {
        dbno: 40,
        name: "refused".into(),
    };
    let err = branch.rollback::<()>(Err(original)).unwrap_err();
    let text = err.to_string();
    assert!(
        text.contains("refused") && text.contains("库 20") && text.contains("库 10"),
        "{text}"
    );
    let ProjectWriteError::Rollback {
        cause: Some(cause),
        failures,
    } = err
    else {
        panic!("{err}")
    };
    assert!(matches!(
        *cause,
        ProjectWriteError::DbUnbound { dbno: 40, .. }
    ));
    assert_eq!(
        failures.iter().map(|f| f.dbno).collect::<Vec<_>>(),
        [20, 10]
    );
    assert_eq!(session(dir, 30), 2);
}

#[test]
fn failed_append_and_peer_rollback_share_one_failure_list() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut branch = staged(dir);
    branch.primary.file.fail_next_sync = true;
    let path = dir.join("40");
    let io = |why| WriteError::Io {
        path: path.clone(),
        source: std::io::Error::other(why),
    };
    let failure = ProjectWriteError::transaction_failed(
        40,
        &path,
        TransactionError::Write(WriteError::AppendRollback {
            append: Box::new(io("append failed")),
            rollback: Box::new(io("restore failed")),
        }),
    );
    let err = branch.rollback::<()>(Err(failure)).unwrap_err();
    let ProjectWriteError::Rollback {
        cause: Some(cause),
        failures,
    } = err
    else {
        panic!("{err}")
    };
    assert!(matches!(
        *cause,
        ProjectWriteError::Transaction(TransactionError::Write(WriteError::Io { .. }))
    ));
    assert!(cause.to_string().contains("append failed"));
    assert_eq!(
        failures.iter().map(|f| f.dbno).collect::<Vec<_>>(),
        [40, 10]
    );
    assert!(failures[0].error.to_string().contains("restore failed"));
    assert!(failures[1]
        .error
        .to_string()
        .contains("injected sync failure"));
}

#[test]
fn primary_failure_rolls_back_only_peers_and_preserves_the_primary_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let branch = staged(dir);
    let primary = move_page_zero(dir, 10);
    let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
    assert!(matches!(
        err,
        ProjectWriteError::Write(WriteError::Moved { .. })
    ));
    assert!(fs::read(dir.join("10")).unwrap() == primary);
    for name in ["20", "30"] {
        assert_eq!(
            fs::metadata(dir.join(name)).unwrap().len(),
            (primary.len() - 2048) as u64
        );
    }
}

#[test]
fn bucket_sync_failure_leaves_page_zero_and_all_peers_unpublished() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut branch = staged(dir);
    // Force the same two-sync path as a transaction raising a bucket.
    branch.primary.page1 = Some(branch.primary.file.read_page(1).unwrap());
    branch.primary.file.fail_next_sync = true;
    let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
    assert!(matches!(
        err,
        ProjectWriteError::Write(WriteError::Io { .. })
    ));
    for dbno in [10, 20, 30] {
        assert_eq!(session(dir, dbno), 2);
    }
}

#[test]
fn primary_sync_error_can_leave_a_visible_session_but_no_peer_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut branch = staged(dir);
    branch.primary.file.fail_next_sync = true;
    let error = branch.commit(PIPE, None, None, &[]).unwrap_err();
    let ProjectWriteError::PrimaryCommitUncertain {
        primary_dbno: 10,
        primary_sesno: 3,
        source,
        recovery,
    } = error
    else {
        panic!("{error}")
    };
    assert!(matches!(
        source,
        WriteError::CommitUncertain { sesno: 3, .. }
    ));
    assert_eq!(session(dir, 10), 3, "page 0 is already visible");
    assert!(recovery.failed_peer.is_none());
    assert!(recovery.committed_peers.is_empty());
    assert_eq!(
        recovery
            .unattempted_peers
            .iter()
            .map(|p| p.dbno)
            .collect::<Vec<_>>(),
        [20, 30]
    );
    for dbno in [20, 30] {
        assert_eq!(session(dir, dbno), 2);
    }
}

#[test]
fn peer_sync_error_leaves_its_published_session_intact_and_reports_skipped_connections() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut branch = staged(dir);
    branch.peers[0].1.file.fail_next_sync = true;
    let notice = OneWayPeerNotice {
        target: RefNo::new(8232, 42),
        dbno: 40,
        reason: "locked".into(),
    };
    let error = branch
        .commit(PIPE, None, None, std::slice::from_ref(&notice))
        .unwrap_err();
    let ProjectWriteError::PartialCommit {
        failed_peer_dbno: 20,
        recovery,
        detail,
        ..
    } = error
    else {
        panic!("{error}")
    };
    assert!(detail.contains("injected sync failure"));
    assert_eq!(recovery.one_way_notices, [notice]);
    assert_eq!(session(dir, 10), 3);
    assert_eq!(session(dir, 20), 3, "page 0 is already visible");
    assert_eq!(session(dir, 30), 2);
}

#[test]
fn peer_rollback_sync_error_is_reported_even_after_successful_truncation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut branch = staged(dir);
    branch.peers[0].1.file.fail_next_sync = true;
    let err = branch.rollback(Ok(())).unwrap_err();
    assert!(err.to_string().contains("injected sync failure"));
    let ProjectWriteError::Rollback { failures, .. } = err else {
        panic!("{err}")
    };
    assert_eq!(failures[0].dbno, 20);
    for dbno in [10, 20, 30] {
        assert_eq!(session(dir, dbno), 2);
    }
}

#[test]
fn first_peer_failure_reports_the_unattempted_peer_and_any_cleanup_error() {
    for fail_rollback in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let branch = staged(dir);
        let failed = move_page_zero(dir, 20);
        if fail_rollback {
            move_page_zero(dir, 30);
        }
        let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
        let ProjectWriteError::PartialCommit {
            primary_dbno: 10,
            primary_sesno: 3,
            committed_peers,
            failed_peer_dbno: 20,
            recovery,
            ..
        } = err
        else {
            panic!("{err}")
        };
        assert!(committed_peers.is_empty());
        assert_eq!(session(dir, 10), 3);
        assert!(fs::read(dir.join("20")).unwrap() == failed);
        assert_eq!(recovery.branch, BRANCH);
        assert_eq!(recovery.parent_pipe, PIPE);
        let peer = recovery.failed_peer.unwrap();
        assert_eq!(peer.targets, [RefNo::new(8212, 42)]);
        assert_eq!(peer.staged_sesno, 3);
        assert_eq!(recovery.unattempted_peers.len(), 1);
        assert_eq!(recovery.unattempted_peers[0].dbno, 30);
        assert_eq!(
            recovery.unattempted_peers[0].targets,
            [RefNo::new(8222, 42)]
        );
        if fail_rollback {
            assert_eq!(recovery.rollback_failures[0].dbno, 30);
        } else {
            assert!(recovery.rollback_failures.is_empty());
            assert_eq!(session(dir, 30), 2);
            assert_eq!(
                fs::metadata(dir.join("30")).unwrap().len(),
                (failed.len() - 2048) as u64
            );
        }
    }
}

#[test]
fn second_peer_failure_retains_the_first_peer_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let branch = staged(dir);
    move_page_zero(dir, 30);
    let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
    let ProjectWriteError::PartialCommit {
        committed_peers,
        failed_peer_dbno: 30,
        recovery,
        ..
    } = err
    else {
        panic!("{err}")
    };
    assert_eq!(committed_peers, [20]);
    assert_eq!(recovery.committed_peers[0].commit.written.sesno, 3);
    assert_eq!(recovery.committed_peers[0].targets, [RefNo::new(8212, 42)]);
    assert_eq!(session(dir, 10), 3);
    assert_eq!(session(dir, 20), 3);
    assert!(recovery.unattempted_peers.is_empty());
    assert!(recovery.rollback_failures.is_empty());
}

fn journaled(dir: &Path, path: &Path) -> StagedBranch {
    use crate::write::project::ProjectJournal;
    staged(dir).rollback(Ok(())).unwrap();
    let targets = std::collections::BTreeMap::from([
        (20, (dir.join("20"), vec![RefNo::new(8212, 42)])),
        (30, (dir.join("30"), vec![RefNo::new(8222, 42)])),
    ]);
    let journal = ProjectJournal::begin(
        Some(path),
        false,
        "create_branch",
        crate::write::PeerWritePolicy::RequireBoth,
        &dir.join("10"),
        &targets,
    )
    .unwrap();
    let restage = |n: u32| {
        stage_empty_session(
            dir.join(n.to_string()),
            &SessionRequest {
                user: "test",
                comment: "staged",
                clock: None,
            },
        )
        .unwrap()
    };
    let mut batch = StagedBranch::new(10, BRANCH, restage(10));
    for n in [20, 30] {
        batch.add_peer(n, targets[&n].1.clone(), restage(n));
    }
    batch.journal = journal;
    batch.write_cref = [true, true];
    batch
}

fn point(dbno: u32) -> ResolvedConnectionPoint {
    ResolvedConnectionPoint {
        target: RefNo::new(8192 + dbno, 42),
        dbno,
        noun: "NOZZ".into(),
        ppoint_number: 1,
        world_pos_mm: [0.; 3],
        world_dir: [1., 0., 0.],
        bore_mm: 65.,
        connection: None,
    }
}

#[test]
fn journal_precedes_each_publication_and_tracks_peer_failure() {
    use crate::write::project::{read_journal, ProjectJournal};
    for failed in [0, 20, 30] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("recovery.jsonl");
        let mut batch = journaled(dir, &path);
        assert_eq!(read_journal(&path).unwrap().len(), 1);
        if failed != 0 {
            batch
                .peers
                .iter_mut()
                .find(|(p, _)| p.dbno == failed)
                .unwrap()
                .1
                .file
                .fail_next_sync = true;
        }
        let res = batch.commit(PIPE, Some(&point(20)), Some(&point(30)), &[]);
        let rows = read_journal(&path).unwrap();
        assert_eq!(rows[1]["phase"], "project_staged");
        let expected = &rows[1]["data"]["databases"];
        assert_eq!(expected.as_array().unwrap().len(), 3);
        assert_eq!(rows[1]["data"]["references"].as_array().unwrap().len(), 4);
        assert_eq!(session(dir, 10), 3);
        if failed == 0 {
            assert!(res.is_ok());
            assert_eq!(rows.len(), 8);
            assert_eq!(rows[7]["phase"], "published");
        } else {
            assert!(
                matches!(res,Err(ProjectWriteError::PartialCommit{failed_peer_dbno,..}) if failed_peer_dbno==failed)
            );
            assert_eq!(rows.last().unwrap()["phase"], "publishing");
            assert_eq!(rows.last().unwrap()["data"]["dbno"], failed);
            if failed == 20 {
                assert_eq!(session(dir, 30), 2)
            }
            if failed == 30 {
                assert_eq!(session(dir, 20), 3)
            }
        }
        let original = fs::read(&path).unwrap();
        assert!(ProjectJournal::begin(
            Some(&path),
            false,
            "create_branch",
            crate::write::PeerWritePolicy::RequireBoth,
            &dir.join("10"),
            &Default::default()
        )
        .is_err());
        assert_eq!(original, fs::read(&path).unwrap());
    }
}

#[test]
fn journal_rechecks_the_original_physical_tail_under_the_staging_lock() {
    use crate::write::project::{read_journal, ProjectJournal};
    use std::io::Write;
    for drift in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("10");
        stage(dir.path(), 10).rollback().unwrap();
        let mut tail = fs::OpenOptions::new().append(true).open(&path).unwrap();
        tail.write_all(&[0x71; 513]).unwrap();
        let log = dir.path().join("journal.jsonl");
        let journal = ProjectJournal::begin(
            Some(&log),
            false,
            "create_branch",
            crate::write::PeerWritePolicy::RequireBoth,
            &path,
            &Default::default(),
        )
        .unwrap();
        if drift {
            tail.write_all(&[0x73]).unwrap();
        }
        drop(tail);
        let before = fs::read(&path).unwrap();
        let primary = stage_empty_session(
            &path,
            &SessionRequest {
                user: "test",
                comment: "commit",
                clock: None,
            },
        )
        .unwrap();
        let mut batch = StagedBranch::new(10, BRANCH, primary);
        batch.journal = journal;
        let result = batch.commit(PIPE, None, None, &[]);
        if drift {
            assert!(matches!(result, Err(ProjectWriteError::Journal(_))));
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(read_journal(&log).unwrap().len(), 1);
        } else {
            result.unwrap();
            assert_eq!(read_journal(&log).unwrap().len(), 4);
        }
    }
}

#[test]
fn published_scan_requires_its_own_marker_and_database_handle() {
    use crate::write::{equipment::storage, integrity::DesignFile};
    let dir = tempfile::tempdir().unwrap();
    let a = stage(dir.path(), 10);
    let b = stage(dir.path(), 20);
    let path = storage::checked(a.file.path()).unwrap();
    let other = storage::checked(b.file.path()).unwrap();
    let design = DesignFile::new(&path);
    let marker = storage::PendingMarker::create(&path, b"owned").unwrap();
    let foreign = storage::PendingMarker::create(&other, b"foreign").unwrap();
    assert!(design.open_unlocked(10).is_err());
    assert!(design.open_for_scan(10, Some((a.file.handle(), &foreign))).is_err());
    assert!(design.open_for_scan(10, Some((b.file.handle(), &marker))).is_err());
    design.open_for_scan(10, Some((a.file.handle(), &marker))).unwrap();
    let pending = storage::pending(&path).unwrap();
    #[cfg(windows)]
    {
        assert!(fs::remove_file(&pending).is_err());
        assert!(fs::write(&pending, b"other").is_err());
    }
    #[cfg(unix)]
    {
        fs::remove_file(&pending).unwrap();
        assert!(design.open_for_scan(10, Some((a.file.handle(), &marker))).is_err());
        fs::write(&pending, b"owned").unwrap();
        assert!(design.open_for_scan(10, Some((a.file.handle(), &marker))).is_err());
        assert!(marker.finish().is_err());
        fs::remove_file(&pending).unwrap();
    }
    #[cfg(not(unix))]
    marker.finish().unwrap();
    foreign.finish().unwrap();
    design.open_unlocked(10).unwrap();
    a.rollback().unwrap();
    b.rollback().unwrap();
}

#[test]
fn second_peer_error_keeps_primary_and_first_peer_but_restores_third() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut branch = staged(root);
    branch.add_peer(40, vec![RefNo::new(8232, 42)], stage(root, 40));
    let original = session(root, 40);
    let initial = [10, 20].map(|n| session(root, n));
    branch.peers[1].1.file.fail_next_sync = true;
    let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
    let ProjectWriteError::PartialCommit {
        committed_peers,
        failed_peer_dbno,
        recovery,
        ..
    } = err
    else {
        panic!("expected partial commit, got {err}");
    };
    assert_eq!(committed_peers, vec![20]);
    assert_eq!(failed_peer_dbno, 30);
    assert_eq!(recovery.failed_peer.as_ref().unwrap().dbno, 30);
    assert_eq!(recovery.unattempted_peers.len(), 1);
    assert_eq!(recovery.unattempted_peers[0].dbno, 40);
    assert!(recovery.rollback_failures.is_empty());
    assert_eq!(session(root, 10), initial[0] + 1);
    assert_eq!(session(root, 20), initial[1] + 1);
    assert_eq!(session(root, 40), original);
}

#[test]
fn every_failed_peer_keeps_only_its_confirmed_prefix() {
    for peer_count in [2usize, 3] {
        for failing in 0..peer_count {
            let home = tempfile::tempdir().unwrap();
            let root = home.path();
            let mut branch = staged(root);
            if peer_count == 3 {
                branch.add_peer(40, vec![RefNo::new(8232, 42)], stage(root, 40));
            }
            let order = [20u32, 30, 40];
            let participants = &order[..peer_count];
            let start = session(root, 10);
            let prior: Vec<_> = participants.iter().map(|n| session(root, *n)).collect();
            branch.peers[failing].1.file.fail_next_sync = true;
            let err = branch.commit(PIPE, None, None, &[]).unwrap_err();
            let ProjectWriteError::PartialCommit {
                committed_peers,
                failed_peer_dbno,
                recovery,
                ..
            } = err
            else {
                panic!("expected a partial commit, got {err}")
            };
            assert_eq!(committed_peers, participants[..failing]);
            assert_eq!(failed_peer_dbno, participants[failing]);
            assert_eq!(
                recovery.failed_peer.as_ref().unwrap().dbno,
                failed_peer_dbno
            );
            assert!(recovery.rollback_failures.is_empty());
            assert_eq!(
                recovery
                    .unattempted_peers
                    .iter()
                    .map(|p| p.dbno)
                    .collect::<Vec<_>>(),
                participants[failing + 1..]
            );
            assert_eq!(session(root, 10), start + 1);
            for (idx, &n) in participants.iter().enumerate() {
                if idx != failing {
                    assert_eq!(session(root, n), prior[idx] + u32::from(idx < failing));
                }
            }
        }
    }
}

#[cfg(windows)]
#[path = "../../../../tests/common/windows_byte_lock.rs"]
mod windows_byte_lock;

#[cfg(windows)]
#[test]
fn journal_write_failure_is_not_a_failed_peer_commit() {
    use crate::write::equipment::storage;
    use crate::write::project::read_journal;
    use std::cell::RefCell;
    use windows_byte_lock::RawByteLock;

    for (after, trigger, phase, database, count, rows) in [
        ("committed", 10, "published", 10, 0, 3),
        ("published", 10, "publishing", 20, 0, 4),
        ("committed", 20, "published", 20, 1, 5),
        ("published", 20, "publishing", 30, 1, 6),
        ("committed", 30, "published", 30, 2, 7),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("recovery.jsonl");
        let batch = journaled(dir, &path);
        let log = path.clone();
        let held = RefCell::new(None);
        storage::on_sync_for_test(move |event, n| {
            if (event, n) == (after, Some(trigger)) {
                let offset = fs::metadata(&log).unwrap().len();
                held.replace(Some(RawByteLock::acquire(&log, offset, false)));
            }
        });
        let err = batch
            .commit(PIPE, Some(&point(20)), Some(&point(30)), &[])
            .unwrap_err();
        storage::on_sync_for_test(|_, _| {});
        let records = read_journal(&path).unwrap();
        assert_eq!(records.len(), rows, "{phase} {database}");
        assert_eq!(session(dir, 10), 3);
        for (i, n) in [20, 30].into_iter().enumerate() {
            assert_eq!(session(dir, n), 2 + u32::from(i < count));
        }
        let ProjectWriteError::PublicationJournal {
            primary_dbno: 10,
            primary_sesno: 3,
            operation_id,
            journal,
            phase: failed_phase,
            dbno,
            recovery,
            ..
        } = err
        else {
            panic!("expected journal failure, got {err}")
        };
        assert_eq!(&*operation_id, records[0]["data"]["operation_id"]);
        assert_eq!(&*journal, path.canonicalize().unwrap());
        assert_eq!((failed_phase, dbno), (phase, database));
        assert!(recovery.failed_peer.is_none());
        assert!(recovery.rollback_failures.is_empty());
        let committed: Vec<_> = recovery.committed_peers.iter().map(|p| p.dbno).collect();
        let pending: Vec<_> = recovery.unattempted_peers.iter().map(|p| p.dbno).collect();
        assert_eq!(committed, [20, 30][..count]);
        assert_eq!(pending, [20, 30][count..]);
    }
}
