//! A second writer must be refused until commit, rollback or drop.
//! Windows also has to interoperate with the E3D QXMO sentinel.

mod common;
#[cfg(windows)]
#[path = "common/windows_byte_lock.rs"]
mod windows_byte_lock;

use common::write_fixture::{DbCopy, AMS8000};
use e3d_io::session::DbView;
use e3d_io::write::{write_empty_session, PageFile, SessionRequest};
use e3d_io::write::{SessionClock, WriteError};
use e3d_io::session::SessionDate;

fn clock() -> SessionClock {
    SessionClock::fixed(
        SessionDate { year: 2026, month: 9, day: 22, hour: 16, minute: 0, second: 0, millisecond: 0 },
        SessionDate { year: 2026, month: 9, day: 22, hour: 8, minute: 0, second: 0, millisecond: 0 },
    )
}

#[test]
fn a_write_is_refused_while_the_file_is_in_write_mode_and_succeeds_once_it_is_free() {
    if common::missing(&[AMS8000]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let request = SessionRequest { user: "e3dio", comment: "e3d-io S7 lock", clock: Some(clock()) };

    let base_sesno = DbView::open(&copy.path).unwrap().session().sesno;

    // Another handle holds the write lock.
    let mut holder = PageFile::open(&copy.path).expect("open holder");
    holder.lock_for_write().expect("holder takes the write-mode lock");

    // A write now is refused at once, and not a byte changes.
    match write_empty_session(&copy.path, &request) {
        Err(WriteError::Locked { .. }) => {}
        other => panic!("a write into a file in write mode must be refused as Locked, got {other:?}"),
    }
    assert_eq!(copy.current_bytes(), copy.original, "a refused write changes no bytes");
    assert_eq!(
        DbView::open(&copy.path).unwrap().session().sesno,
        base_sesno,
        "the session is still the base one"
    );

    // Dropping the holder lets the next writer commit.
    drop(holder);
    let report = write_empty_session(&copy.path, &request).expect("the write succeeds once the lock is free");
    assert_eq!(report.written.sesno, base_sesno + 1, "the empty session committed");
    assert_ne!(copy.current_bytes(), copy.original, "and the file moved on");
}

#[test]
fn a_missing_second_extent_blocks_staging_and_late_publication() {
    let copy = DbCopy::of(AMS8000);
    let third = copy.path.with_file_name("ams8000_0003");
    let req = SessionRequest { user: "test", comment: "orphan volume", clock: Some(clock()) };
    let base = DbView::open(&copy.path).unwrap().session().clone();
    let staged = e3d_io::write::stage_empty_session(&copy.path, &req).unwrap();
    let before = copy.current_bytes();
    std::fs::write(&third, b"orphan").unwrap();
    let result = staged.commit();
    assert!(matches!(result, Err(WriteError::MultiExtent { ext: 3, .. })), "{result:?}");
    let next = write_empty_session(&copy.path, &req);
    assert!(matches!(next, Err(WriteError::MultiExtent { ext: 3, .. })), "{next:?}");
    assert_eq!(DbView::open(&copy.path).unwrap().session(), &base);
    assert_eq!(std::fs::read(&third).unwrap(), b"orphan");
    assert_eq!(copy.current_bytes(), before);
}

#[test]
fn a_late_recovery_marker_blocks_publication_even_after_a_successful_stage() {
    let copy = DbCopy::of(AMS8000);
    let req = SessionRequest { user: "test", comment: "late marker", clock: Some(clock()) };
    let base = DbView::open(&copy.path).unwrap().session().clone();
    let staged = e3d_io::write::stage_empty_session(&copy.path, &req).unwrap();
    let before = copy.current_bytes();
    let marker = copy.path.with_file_name(".ams8000_0001.e3dio-pending");
    std::fs::write(&marker, b"foreign operation").unwrap();
    let result = staged.commit();
    assert!(matches!(&result, Err(WriteError::Io { source, .. })
        if source.to_string().contains("unresolved")), "{result:?}");
    assert_eq!(DbView::open(&copy.path).unwrap().session(), &base);
    assert_eq!(std::fs::read(&marker).unwrap(), b"foreign operation");
    assert_eq!(copy.current_bytes(), before);
}

/// Two staged sessions cannot be open on one file at once: the second is
/// refused while the first holds the lock, and goes through after it commits.
#[test]
fn staging_holds_the_lock_until_it_commits() {
    if common::missing(&[AMS8000]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let request = SessionRequest { user: "e3dio", comment: "e3d-io S7 staged lock", clock: Some(clock()) };

    let staged = e3d_io::write::stage_empty_session(&copy.path, &request).expect("stage the first");
    // A second write while the first is staged (uncommitted) is refused.
    match write_empty_session(&copy.path, &request) {
        Err(WriteError::Locked { .. }) => {}
        other => panic!("a staged session holds the lock, so a second write is Locked, got {other:?}"),
    }
    // Commit the first (releasing the lock), then the second write goes through.
    let base = staged.previous().sesno;
    staged.commit().expect("commit the first");
    let report = write_empty_session(&copy.path, &request).expect("the second write after the first commits");
    assert_eq!(report.written.sesno, base + 2, "two sessions committed in turn");
}

#[test]
fn rollback_releases_the_write_lock_and_preserves_the_original_bytes() {
    if common::missing(&[AMS8000]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let request = SessionRequest { user: "e3dio", comment: "e3d-io rollback lock", clock: Some(clock()) };
    let staged = e3d_io::write::stage_empty_session(&copy.path, &request).expect("stage first");
    let mut second = PageFile::open(&copy.path).expect("second handle");
    assert!(matches!(second.lock_for_write(), Err(WriteError::Locked { .. })));
    staged.rollback().expect("roll back");
    second.lock_for_write().expect("rollback released the lock");
    assert_eq!(copy.current_bytes(), copy.original);
}

#[cfg(windows)]
#[test]
fn raw_windows_lock_at_qxmo_offset_refuses_write_and_brief_offset_does_not() {
    use windows_byte_lock::RawByteLock;

    const QXMO_OFFSET: u64 = 0x7FFF_FFF2_FFFF_FFFF;
    const BRIEF_OFFSET: u64 = 0x7FFF_FFF6_FFFF_FFFF;
    if common::missing(&[AMS8000]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let request = SessionRequest { user: "e3dio", comment: "e3d-io P0 qxmo lock", clock: Some(clock()) };
    let base_sesno = DbView::open(&copy.path).unwrap().session().sesno;

    // A lock on `FHLOCK (BRIEF)` (`0x7FFFFFF6FFFFFFFF`) must not block writes.
    let brief_lock = RawByteLock::acquire(&copy.path, BRIEF_OFFSET, true);
    let first = write_empty_session(&copy.path, &request).expect("BRIEF offset does not block writes");
    assert_eq!(first.written.sesno, base_sesno + 1);
    drop(brief_lock);

    // An exclusive lock on `FHSWIT` `QXMO` (`0x7FFFFFF2FFFFFFFF`) must block writes immediately.
    let after_first = copy.current_bytes();
    let qxmo_lock = RawByteLock::acquire(&copy.path, QXMO_OFFSET, true);
    match write_empty_session(&copy.path, &request) {
        Err(WriteError::Locked { .. }) => {}
        other => panic!("QXMO offset lock must refuse write as Locked, got {other:?}"),
    }
    assert_eq!(copy.current_bytes(), after_first, "a refused write changes no bytes");
    drop(qxmo_lock);

    let second = write_empty_session(&copy.path, &request).expect("write succeeds after QXMO unlock");
    assert_eq!(second.written.sesno, base_sesno + 2);
}
