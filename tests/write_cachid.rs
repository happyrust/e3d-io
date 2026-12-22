//! The `CACHID` counter E3D 3.1 keeps on carrier elements, against the
//! transaction write path on `ams8000_0001` (`docs/evidence/2026-12-04-cachid.md`:
//! the parity cases smoke/delete-leaf and smoke/new-box, and the live scenarios
//! j to p). EQUI 24384/24776 holds BOX 24384/24777, EQUI 24384/24798 is a second
//! EQUI with a value, and STRU 24384/48 has none. The values are read before
//! each session: the pinned copy the tests write on predates the frozen sample
//! the parity cases start from (EQUI 24776 has 163 in the one, 174 in the other).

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

fn templates() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir")
}

fn request() -> SessionRequest<'static> {
    let d = SessionDate { year: 2026, month: 12, day: 4, hour: 12, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment: "e3d-io cachid", clock: Some(SessionClock::fixed(d, d)) }
}

fn record(path: &Path, refno: RefNo) -> RecordDraft {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    let view = engine.find_element(refno).expect("read").expect("the element");
    RecordDraft::from_record_bytes(&view.raw_bytes).expect("parse")
}

fn cachid(path: &Path, refno: RefNo) -> Option<u32> {
    record(path, refno).explicit_words(CACHID).map(|(type_code, words)| {
        assert_eq!((type_code, words.len()), (0x0C00, 1), "CACHID is one value word under type word 3072");
        words[0]
    })
}

fn field_order(path: &Path, refno: RefNo) -> Vec<u32> {
    record(path, refno).parse_explicit_fields().into_iter().map(|(hash, _, _)| hash).collect()
}

/// What the two EQUIs carry before the session.
struct Start {
    equi: u32,
    other: Option<u32>,
}

/// A fresh copy of the sample with one session `edit` builds committed on it,
/// and the two EQUIs' values before it.
fn session<T>(edit: impl FnOnce(&mut Transaction<'_>) -> T) -> Option<(DbCopy, T, Start)> {
    if common::missing(&[AMS8000, DESVIR]) {
        return None;
    }
    let copy = DbCopy::of(AMS8000);
    let start = Start {
        equi: cachid(&copy.path, r(24_776)).expect("EQUI 24776 carries a CACHID"),
        other: cachid(&copy.path, r(24_798)),
    };
    let mut templates = templates();
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    let made = edit(&mut tx);
    tx.commit(&request()).expect("commit");
    Some((copy, made, start))
}

/// smoke/delete-leaf: E3D writes 175 on the EQUI whose BOX was deleted.
#[test]
fn deleting_a_box_raises_its_equi() {
    let Some((copy, (), start)) = session(|tx| tx.delete(r(24_777)).expect("delete")) else { return };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi + 1));
    assert_eq!(cachid(&copy.path, r(24_798)), start.other, "an EQUI nothing touched keeps its value");
}

/// smoke/new-box: a BOX made at the head of the EQUI's member list.
#[test]
fn a_new_box_raises_its_equi() {
    let Some((copy, (), start)) = session(|tx| {
        let the_box = tx.insert(r(24_776), db1_hash("BOX"), None, |_, _| Ok(())).expect("insert");
        tx.set(the_box, "POS", "1000 2000 3000").expect("POS");
        tx.set(the_box, "XLEN", "300").expect("XLEN");
        tx.reorder(the_box, MemberPosition::First).expect("first");
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi + 1));
}

/// Scenario j: a child's name is no geometry, and the EQUI keeps its value.
#[test]
fn renaming_a_box_leaves_its_equi() {
    let Some((copy, (), start)) = session(|tx| tx.rename(r(24_777), "/AF3-J-BOX").expect("rename")) else { return };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi));
}

/// Renames n10 to n12 and AF-2 scenario e: the carrier's own name and
/// description are no trigger either.
#[test]
fn renaming_or_describing_the_equi_leaves_it() {
    let Some((copy, (), start)) = session(|tx| {
        tx.rename(r(24_776), "/AF3-N10").expect("rename");
        tx.set(r(24_776), "DESC", "af3").expect("DESC");
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi));
}

/// Scenario k: two geometry edits of one BOX in one session give one raise.
#[test]
fn two_edits_in_one_session_raise_once() {
    let Some((copy, (), start)) = session(|tx| {
        tx.set(r(24_777), "XLEN", "1000").expect("XLEN");
        tx.set(r(24_777), "XLEN", "1100").expect("XLEN");
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi + 1));
}

/// Two BOXes made under one EQUI in one session: still one raise.
#[test]
fn two_new_boxes_raise_once() {
    let Some((copy, (), start)) = session(|tx| {
        for _ in 0..2 {
            tx.insert(r(24_776), db1_hash("BOX"), None, |_, _| Ok(())).expect("insert");
        }
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi + 1));
}

/// Scenario l: a BOX moved between two EQUIs raises both (in the pinned copy
/// the second has no value yet, and gets 1).
#[test]
fn moving_a_box_raises_the_equi_it_left_and_the_one_it_joined() {
    let Some((copy, (), start)) =
        session(|tx| tx.move_to(r(24_777), r(24_798), MemberPosition::Last).expect("move")) else { return };
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi + 1));
    assert_eq!(cachid(&copy.path, r(24_798)), Some(start.other.map_or(1, |n| n + 1)));
}

/// Scenario m: a new EQUI with a BOX made under it in the same session is born
/// with 1, the field after `NAME`.
#[test]
fn a_new_equi_with_a_box_is_born_with_one() {
    let Some((copy, equi, _)) = session(|tx| {
        let equi = tx.insert(r(24_775), db1_hash("EQUI"), Some("/AF3-M"), |_, _| Ok(())).expect("EQUI");
        tx.insert(equi, db1_hash("BOX"), None, |_, _| Ok(())).expect("BOX");
        equi
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, equi), Some(1));
    assert_eq!(field_order(&copy.path, equi), [db1_hash("TYPEX"), db1_hash("NAME"), CACHID]);
}

/// Scenario o: only the nearest carrier moves. The new SUBE is born with 1 and
/// the EQUI above it keeps 174.
#[test]
fn a_box_under_a_new_sube_raises_only_the_sube() {
    let Some((copy, sube, start)) = session(|tx| {
        let sube = tx.insert(r(24_776), db1_hash("SUBE"), Some("/AF3-O"), |_, _| Ok(())).expect("SUBE");
        tx.insert(sube, db1_hash("BOX"), None, |_, _| Ok(())).expect("BOX");
        sube
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, sube), Some(1));
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi));
}

/// Scenario o2: an empty new carrier carries no `CACHID`, and making it is no
/// trigger for the carrier above.
#[test]
fn an_empty_new_sube_has_none_and_leaves_its_equi() {
    let Some((copy, sube, start)) = session(|tx| {
        tx.insert(r(24_776), db1_hash("SUBE"), None, |_, _| Ok(())).expect("SUBE")
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, sube), None);
    assert_eq!(cachid(&copy.path, r(24_776)), Some(start.equi));
}

/// Scenario p: E3D 3.1 keeps no `CACHID` on a STRU.
#[test]
fn a_new_frmw_leaves_its_stru_without_one() {
    let Some((copy, (), _)) = session(|tx| {
        tx.insert(r(48), db1_hash("FRMW"), Some("/AF3-P"), |_, _| Ok(())).expect("FRMW");
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, r(48)), None);
}

/// A carrier that has no `CACHID` gets 1 the first time it is triggered,
/// appended to its stream.
#[test]
fn an_absent_value_becomes_one_at_the_end_of_the_stream() {
    let Some((copy, equi, _)) = session(|tx| {
        tx.insert(r(24_775), db1_hash("EQUI"), Some("/AF3-ABSENT"), |_, _| Ok(())).expect("EQUI")
    }) else {
        return;
    };
    assert_eq!(cachid(&copy.path, equi), None, "an EQUI made with nothing under it has none");
    let mut templates = templates();
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.insert(equi, db1_hash("BOX"), None, |_, _| Ok(())).expect("BOX");
    tx.commit(&request()).expect("commit");
    assert_eq!(cachid(&copy.path, equi), Some(1));
    assert_eq!(field_order(&copy.path, equi).last(), Some(&CACHID));
}

/// AF-7, the red live run of attrs/int-numb on EQUI 24384/24776: E3D raises
/// the carrier when its own `NUMB` (dictionary `DCHC` 4) changes, and leaves
/// it for `PURP` (`DCHC` 0). The dictionary is what tells the two apart.
#[test]
fn the_carriers_own_dchc_4_attribute_raises_it() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let dictionary = e3d_io::write::Dictionary::read(concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/catalog/noun_attr_fields.json"))
        .expect("dictionary");
    for (name, value, raised) in [("NUMB", "42", true), ("PURP", "PIPE", false)] {
        let copy = DbCopy::of(AMS8000);
        let before = cachid(&copy.path, r(24_776)).expect("EQUI 24776 carries a CACHID");
        let mut templates = templates();
        let mut tx = Transaction::open(&copy.path, &mut templates)
            .expect("open")
            .with_spatial(SpatialPolicy::Off)
            .with_dictionary(&dictionary);
        tx.set(r(24_776), name, value).expect(name);
        tx.commit(&request()).expect("commit");
        let expected = if raised { before + 1 } else { before };
        assert_eq!(cachid(&copy.path, r(24_776)), Some(expected), "{name}");
    }
}

#[test]
fn reordering_a_large_structure_updates_its_entire_subtree_on_disk() {
    let copy = DbCopy::of(AMS8000);
    let mut provider = templates();
    let mut create = Transaction::open(&copy.path, &mut provider).unwrap().with_spatial(SpatialPolicy::Off);
    let structure = create.insert(r(24_775), db1_hash("STRU"), None, |_, _| Ok(())).unwrap();
    let mut sections = Vec::new();
    for _ in 0..100 {
        let frame = create.insert(structure, db1_hash("FRMW"), None, |_, _| Ok(())).unwrap();
        for _ in 0..100 {
            sections.push(create.insert(frame, db1_hash("SCTN"), None, |_, _| Ok(())).unwrap());
        }
    }
    create.insert(r(24_775), db1_hash("STRU"), None, |_, _| Ok(())).unwrap();
    let first = create.commit(&request()).unwrap();
    let mut change = Transaction::open(&copy.path, &mut provider).unwrap().with_spatial(SpatialPolicy::Off);
    change.reorder(structure, MemberPosition::First).unwrap();
    let second = change.commit(&request()).unwrap();
    assert_eq!(second.written.sesno, first.written.sesno + 1);
    for (session, expected) in [(first.written.sesno, 1), (second.written.sesno, 2)] {
        let mut db = ReadOnlyEngine::open_at(&copy.path, session).unwrap();
        let mut wrong = Vec::new();
        for &id in &sections {
            let view = db.find_element(id).unwrap().unwrap();
            let draft = RecordDraft::from_record_bytes(&view.raw_bytes).unwrap();
            if draft.explicit_words(CACHID) != Some((0x0C00, vec![expected])) {
                wrong.push(id);
            }
        }
        assert_eq!(wrong.len(), 0, "session {session}, first mismatch {:?}", wrong.first());
    }
}
