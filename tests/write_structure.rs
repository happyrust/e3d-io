//! Structure operations as E3D 3.1 writes them (parity cases
//! `tools/e3d/parity_cases/structure`): `DELETE` takes the whole subtree, and a
//! carrier that changes its place in a member list raises its own `CACHID`.

mod common;

use std::path::Path;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::record::RecordDraft;
use e3d_io::write::{MemberPosition, SessionClock, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

const CACHID: u32 = 0x03BF_50D7;

fn r(word1: u32) -> RefNo {
    RefNo::new(24_384, word1)
}

fn request() -> SessionRequest<'static> {
    let d = SessionDate { year: 2026, month: 12, day: 6, hour: 12, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment: "e3d-io structure", clock: Some(SessionClock::fixed(d, d)) }
}

fn record(path: &Path, refno: RefNo) -> Option<RecordDraft> {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    engine.find_element(refno).expect("read").map(|view| RecordDraft::from_record_bytes(&view.raw_bytes).expect("parse"))
}

fn cachid(path: &Path, refno: RefNo) -> Option<u32> {
    record(path, refno).expect("the element").explicit_words(CACHID).map(|(_, words)| words[0])
}

fn raised(before: Option<u32>) -> Option<u32> {
    Some(before.map_or(1, |value| value + 1))
}

fn session(edit: impl FnOnce(&mut Transaction<'_>)) -> Option<DbCopy> {
    if common::missing(&[AMS8000, DESVIR]) {
        return None;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    edit(&mut tx);
    tx.commit(&request()).expect("commit");
    Some(copy)
}

/// structure/delete-with-members: STRU 24384/48 and its fourteen descendants.
#[test]
fn deleting_an_element_deletes_its_subtree() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let before = DbCopy::of(AMS8000);
    let mut subtree = vec![r(48)];
    let mut at = 0;
    while at < subtree.len() {
        let members = record(&before.path, subtree[at]).expect("member").members().to_vec();
        subtree.extend(members);
        at += 1;
    }
    assert!(subtree.len() > 1, "STRU 48 has descendants");
    let Some(copy) = session(|tx| tx.delete(r(48)).expect("delete")) else { return };
    for refno in &subtree {
        assert!(record(&copy.path, *refno).is_none(), "{refno} is gone");
    }
    assert!(!record(&copy.path, r(47)).expect("ZONE").members().contains(&r(48)));
}

/// structure/reorder: EQUI 24384/24780 moved to the head of its ZONE.
#[test]
fn a_reordered_carrier_raises_itself() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let start = cachid(&before.path, r(24_780));
    let Some(copy) = session(|tx| tx.reorder(r(24_780), MemberPosition::First).expect("reorder")) else { return };
    assert_eq!(cachid(&copy.path, r(24_780)), raised(start));
}

/// structure/move-primary: EQUI 24384/24780 moved under ZONE 24384/47.
#[test]
fn a_moved_carrier_raises_itself() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let start = cachid(&before.path, r(24_780));
    let Some(copy) = session(|tx| tx.move_to(r(24_780), r(47), MemberPosition::First).expect("move")) else { return };
    assert_eq!(cachid(&copy.path, r(24_780)), raised(start));
    assert_eq!(record(&copy.path, r(47)).expect("ZONE").members().first(), Some(&r(24_780)));
}

/// Reordering a BOX, which is no carrier, raises the EQUI it belongs to, as
/// E3D 3.1 does (parity case `structure/reorder-box`, AF-14).
#[test]
fn a_reordered_box_raises_its_equi() {
    let Some(copy) = session(|tx| {
        tx.insert(r(24_776), db1_hash("BOX"), None, |_, _| Ok(())).expect("insert");
    }) else {
        return;
    };
    let first = record(&copy.path, r(24_776)).expect("EQUI").members()[0];
    let mid = cachid(&copy.path, r(24_776));
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.reorder(first, MemberPosition::Last).expect("reorder");
    tx.commit(&request()).expect("commit");
    assert_eq!(cachid(&copy.path, r(24_776)), raised(mid), "a reordered BOX raises its EQUI");
    assert_eq!(cachid(&copy.path, first), None, "and gets no CACHID itself");
}
