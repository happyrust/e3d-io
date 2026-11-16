//! write-path-commit-parity: a commit writes the same commit-time fields
//! `core.dll` writes — page 0's counters land their post-commit values
//! (`sub_5AE38B0` n418-419 clears `CLCCNT` / `HCCNT` at the commit point,
//! then the flush re-bumps: `CLCCNT` ← this session's dispatched claims ops
//! (inserts + deletes), `EXPNG` is the expunge counter a plain save leaves
//! alone, `HCCNT` stays 0 for a planned append), and the new session page's
//! words 17..24 (`TRANSA` / SessionPackage blob stretch) plus the tail's
//! `RUNUM` / `MEMEXT` / `MEMPPS` / `LINKPS` are written as zero rather than
//! carried over from the previous session page.
//!
//! The fixtures are the installed E3D 3.1 samples; a machine without them
//! reports a skip. Each test plants non-zero values in the superseded page
//! first, so a regression to byte-for-byte carry-over fails no matter what
//! the sample currently holds.

mod common;

use std::fs;

use common::write_fixture::{page_word, DbCopy, AMS8000};
use common::DESVIR;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::DbView;
use e3d_io::write::{
    write_element_session_with, write_empty_session, ElementWrite, RecordDraft, SessionClock,
    SessionRequest, WriteOptions,
};

fn fixed_clock() -> SessionClock {
    SessionClock::fixed(
        e3d_io::session::SessionDate {
            year: 2026,
            month: 11,
            day: 16,
            hour: 14,
            minute: 25,
            second: 20,
            millisecond: 0,
        },
        e3d_io::session::SessionDate {
            year: 2026,
            month: 11,
            day: 16,
            hour: 6,
            minute: 25,
            second: 20,
            millisecond: 919,
        },
    )
}

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

fn request() -> SessionRequest<'static> {
    SessionRequest {
        user: "e3dio",
        comment: "e3d-io commit-parity probe",
        clock: Some(fixed_clock()),
    }
}

/// The copy's page size in bytes, from page 0's own `PGSIZE` word.
fn page_bytes(copy: &DbCopy) -> usize {
    4 * page_word(&copy.original, 2048, 0, 13) as usize
}

/// Overwrite `word` of `page` in `bytes` (big-endian).
fn put_word(bytes: &mut [u8], page_bytes: usize, page: usize, word: usize, value: u32) {
    let at = page * page_bytes + word * 4;
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// An empty session dispatches no claims ops and raises no high water:
/// `CLCCNT` and `HCCNT` come back zero even when the superseded page 0
/// stated non-zero, while `EXPNG` — the expunge counter only
/// `db_expunge_user` bumps — is preserved verbatim (a plain save does not
/// touch it: measured on a real E3D save, 2667 → 2667).
#[test]
fn commit_counters_on_an_empty_session() {
    let copy = DbCopy::of(AMS8000);
    let pb = page_bytes(&copy);
    let mut bytes = copy.current_bytes();
    put_word(&mut bytes, pb, 0, 94, 0xDEAD_BEEF);
    put_word(&mut bytes, pb, 0, 95, 0xABCD_1234);
    put_word(&mut bytes, pb, 0, 96, 0xCAFE_BABE);
    fs::write(&copy.path, &bytes).expect("plant non-zero counters");

    write_empty_session(&copy.path, &request()).expect("commit an empty session");

    let after = copy.current_bytes();
    assert_eq!(
        page_word(&after, pb, 0, 94),
        0,
        "CLCCNT: an empty session dispatches no claims ops"
    );
    assert_eq!(
        page_word(&after, pb, 0, 96),
        0,
        "HCCNT: a planned append raises no high water"
    );
    assert_eq!(
        page_word(&after, pb, 0, 95),
        0xABCD_1234,
        "EXPNG is the expunge counter — preserved"
    );
}

/// `CLCCNT` lands the session's dispatched claims ops — one per element
/// added or removed, the way core's claims-manager handlers count them
/// (measured on real E3D saves: one new EQUI → 1, two → 2, one new BOX
/// under an existing EQUI → 1; an owner's member-list update dispatches no
/// op of its own). A BOX inserted under a ZONE plus the ZONE's member-list
/// update is exactly one inserted element → CLCCNT 1, and an update-only
/// session lands 0.
#[test]
fn commit_clccnt_counts_element_inserts_and_deletes() {
    if common::missing(&[DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let pb = page_bytes(&copy);

    let (zone_refno, fresh_word1) = {
        let mut engine = e3d_io::ReadOnlyEngine::open(&copy.path).expect("open");
        let zone_hash = e3d_attlib::db1_hash("ZONE");
        let mut zone = None;
        let mut max_word1 = 0u32;
        for element in engine
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .expect("scan")
        {
            let element = element.expect("header");
            max_word1 = max_word1.max(element.refno.word1);
            if zone.is_none() && element.noun_hash == zone_hash {
                zone = Some(element.refno);
            }
        }
        (zone.expect("the sample has a ZONE"), max_word1 + 9000)
    };

    let mut provider = TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir");
    let box_template = provider
        .template_for(e3d_attlib::db1_hash("BOX"))
        .expect("load box")
        .expect("box template")
        .clone();
    let mut implicit = vec![0u32; 11];
    implicit.extend_from_slice(&box_template.defaults.implicit);
    let new_box = RecordDraft::new(
        e3d_io::RefNo::new(zone_refno.word0, fresh_word1),
        box_template.noun_hash,
        zone_refno,
        implicit,
        vec![],
        vec![],
    )
    .expect("box draft");
    let grown_zone = {
        let mut engine = e3d_io::ReadOnlyEngine::open(&copy.path).expect("open");
        let view = engine
            .find_element(zone_refno)
            .expect("read zone")
            .expect("zone exists");
        let mut draft = RecordDraft::from_record_bytes(&view.raw_bytes).expect("zone draft");
        draft.push_member(new_box.refno);
        draft
    };

    write_element_session_with(
        &copy.path,
        &request(),
        &[
            ElementWrite::Insert(new_box),
            ElementWrite::Update(grown_zone),
        ],
        &[],
        WriteOptions {
            templates: Some(&mut provider),
        },
    )
    .expect("commit a one-claim session");

    let after = copy.current_bytes();
    assert_eq!(
        page_word(&after, pb, 0, 94),
        1,
        "one inserted element → CLCCNT 1"
    );

    // An update-only session dispatches no claims op: core's NEW-EQUI save
    // landed 1 for the insert, not 2 for insert + owner member update.
    let copy2 = DbCopy::of(AMS8000);
    let zone_update_only = {
        let mut engine = e3d_io::ReadOnlyEngine::open(&copy2.path).expect("open");
        let view = engine
            .find_element(zone_refno)
            .expect("read zone")
            .expect("zone exists");
        RecordDraft::from_record_bytes(&view.raw_bytes).expect("zone draft")
    };
    write_element_session_with(
        &copy2.path,
        &request(),
        &[ElementWrite::Update(zone_update_only)],
        &[],
        WriteOptions {
            templates: Some(&mut provider),
        },
    )
    .expect("commit an update-only session");
    let pb2 = page_bytes(&copy2);
    assert_eq!(
        page_word(&copy2.current_bytes(), pb2, 0, 94),
        0,
        "an update-only session → CLCCNT 0"
    );
}

/// Words 17..24 and the tail words 505/506/507/510 of the new session page
/// must come back zero even when the superseded session page stated
/// non-zero (`MEMEXT` 1 and a real `RUNUM` are exactly what a
/// `Saving Meta Data` / `SavePicture` session leaves).
#[test]
fn commit_writes_session_tail_zeroes() {
    let copy = DbCopy::of(AMS8000);
    let pb = page_bytes(&copy);
    let previous_page = DbView::open(&copy.path)
        .expect("open the copy")
        .session()
        .page
        .page as usize;
    let mut bytes = copy.current_bytes();
    for word in 17..25 {
        put_word(
            &mut bytes,
            pb,
            previous_page,
            word,
            0xAAAA_0000 + word as u32,
        );
    }
    for word in [505usize, 506, 507, 510] {
        put_word(
            &mut bytes,
            pb,
            previous_page,
            word,
            0xBBBB_0000 + word as u32,
        );
    }
    fs::write(&copy.path, &bytes).expect("plant non-zero tail words");

    let report = write_empty_session(&copy.path, &request()).expect("commit an empty session");

    let after = copy.current_bytes();
    let new_page = report.written.page.page as usize;
    for word in 17..25 {
        assert_eq!(
            page_word(&after, pb, new_page, word),
            0,
            "session page word {word} must be written zero, not carried over"
        );
    }
    for word in [505usize, 506, 507, 510] {
        assert_eq!(
            page_word(&after, pb, new_page, word),
            0,
            "session tail word {word} must be written zero, not carried over"
        );
    }

    // The reader sees the same zeroes.
    let view = DbView::open(&copy.path).expect("reopen the committed copy");
    let tail = view.session().tail.expect("tail words fit the page");
    assert_eq!(tail.runum, 0);
    assert_eq!(tail.memext, 0);
    assert_eq!(tail.mempps, 0);
    assert_eq!(tail.linkps, 0);
}
