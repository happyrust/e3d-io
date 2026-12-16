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

#[test]
fn moving_a_member_out_then_deleting_its_former_owner_preserves_the_member() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let child = record(&before.path, r(24_776)).expect("EQUI").members()[0];
    let Some(copy) = session(|tx| {
        tx.move_to(child, r(24_780), MemberPosition::Last).expect("move out");
        tx.delete(r(24_776)).expect("delete former owner");
    }) else {
        return;
    };
    assert!(record(&copy.path, r(24_776)).is_none(), "former owner deleted");
    assert!(record(&copy.path, child).is_some(), "moved member survives");
    assert!(record(&copy.path, r(24_780)).expect("new owner").members().contains(&child));
}

#[test]
fn inserting_a_member_then_deleting_its_owner_cancels_the_insert() {
    let mut inserted = RefNo::new(0, 0);
    let Some(copy) = session(|tx| {
        inserted = tx.insert(r(24_776), db1_hash("BOX"), Some("/E3DIO-H1-CANCEL"), |_, _| Ok(())).expect("insert");
        tx.delete(r(24_776)).expect("delete owner");
    }) else {
        return;
    };
    assert!(record(&copy.path, r(24_776)).is_none());
    assert!(record(&copy.path, inserted).is_none());
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    assert_eq!(engine.find_by_name("/E3DIO-H1-CANCEL").expect("name lookup"), None);
}

#[test]
fn deleting_a_member_then_deleting_its_owner_succeeds() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let child = record(&before.path, r(24_776)).expect("EQUI").members()[0];
    let Some(copy) = session(|tx| {
        tx.delete(child).expect("delete child");
        tx.delete(r(24_776)).expect("delete owner");
    }) else {
        return;
    };
    assert!(record(&copy.path, child).is_none());
    assert!(record(&copy.path, r(24_776)).is_none());
}

#[test]
fn moving_a_member_into_an_owner_then_deleting_that_owner_deletes_both() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let child = record(&before.path, r(24_776)).expect("EQUI").members()[0];
    let Some(copy) = session(|tx| {
        tx.move_to(child, r(24_780), MemberPosition::Last).expect("move in");
        tx.delete(r(24_780)).expect("delete destination owner");
    }) else {
        return;
    };
    assert!(record(&copy.path, r(24_780)).is_none());
    assert!(record(&copy.path, child).is_none());
    assert!(!record(&copy.path, r(24_776)).expect("former owner").members().contains(&child));
}

#[test]
fn reordering_then_moving_or_deleting_clears_stale_reorder_state() {
    let Some(copy) = session(|tx| {
        let eq1 = tx.insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(())).expect("eq1");
        let eq2 = tx.insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(())).expect("eq2");
        let sube1 = tx.insert(eq1, db1_hash("SUBE"), None, |_, _| Ok(())).expect("sube1");
        let sube2 = tx.insert(eq2, db1_hash("SUBE"), None, |_, _| Ok(())).expect("sube2");
        let _b1 = tx.insert(sube1, db1_hash("BOX"), None, |_, _| Ok(())).expect("b1");
        let _b2 = tx.insert(sube2, db1_hash("BOX"), None, |_, _| Ok(())).expect("b2");
    }) else {
        return;
    };
    let zone_members = record(&copy.path, r(47)).expect("ZONE").members().to_vec();
    let eq2 = zone_members[zone_members.len() - 1];
    let eq1 = zone_members[zone_members.len() - 2];
    let sube1 = record(&copy.path, eq1).expect("eq1").members()[0];
    let sube1_before = cachid(&copy.path, sube1);
    let eq1_before = cachid(&copy.path, eq1);

    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.reorder(sube1, MemberPosition::First).expect("reorder sube1");
    tx.move_to(sube1, eq2, MemberPosition::Last).expect("move sube1 to eq2");
    tx.reorder(r(24_780), MemberPosition::First).expect("reorder eq24780");
    tx.delete(r(24_780)).expect("delete eq24780");
    tx.commit(&request()).expect("commit");

    assert!(record(&copy.path, r(24_780)).is_none());
    assert_eq!(record(&copy.path, sube1).expect("sube1").owner, eq2);
    assert_eq!(cachid(&copy.path, sube1), raised(sube1_before));
    assert_eq!(cachid(&copy.path, eq1), eq1_before);
}

#[test]
fn deleting_grou_or_ancestor_after_reference_edit_commits_and_keeps_target() {
    let Some(before) = (!common::missing(&[AMS8000, DESVIR])).then(|| DbCopy::of(AMS8000)) else { return };
    let site = record(&before.path, r(47)).expect("ZONE").owner;
    let world = record(&before.path, site).expect("SITE").owner;
    let target = record(&before.path, r(24_776)).expect("EQUI").members()[0];

    let mut gpwl_ancestor = RefNo::new(0, 0);
    let mut g_old = RefNo::new(0, 0);
    let mut g_direct = RefNo::new(0, 0);
    let Some(copy) = session(|tx| {
        gpwl_ancestor = tx.insert(world, db1_hash("GPWL"), None, |_, _| Ok(())).expect("gpwl_ancestor");
        g_old = tx.insert(gpwl_ancestor, db1_hash("GROU"), None, |_, _| Ok(())).expect("g_old");
        let gpwl_direct = tx.insert(world, db1_hash("GPWL"), None, |_, _| Ok(())).expect("gpwl_direct");
        g_direct = tx.insert(gpwl_direct, db1_hash("GROU"), None, |_, _| Ok(())).expect("g_direct");
    }) else {
        return;
    };

    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    tx.add_reference_member(g_old, target, MemberPosition::Last).expect("ref g_old");
    let g_new = tx.insert(gpwl_ancestor, db1_hash("GROU"), None, |_, _| Ok(())).expect("g_new");
    tx.add_reference_member(g_new, target, MemberPosition::Last).expect("ref g_new");
    tx.delete(gpwl_ancestor).expect("delete ancestor");
    tx.add_reference_member(g_direct, target, MemberPosition::Last).expect("ref g_direct");
    tx.delete(g_direct).expect("delete g_direct");
    tx.commit(&request()).expect("commit");

    assert!(record(&copy.path, gpwl_ancestor).is_none());
    assert!(record(&copy.path, g_old).is_none());
    assert!(record(&copy.path, g_new).is_none());
    assert!(record(&copy.path, g_direct).is_none());
    assert!(record(&copy.path, target).is_some());
}

#[test]
fn cancelling_a_new_subtree_with_references_leaves_no_names_or_members() {
    let mut cancelled = Vec::new();
    let mut group = None;
    let Some(copy) = session(|tx| {
        let world = tx.world().unwrap().unwrap();
        let gpwl = tx.insert_gpwl(world, "/CANCEL-GPWL").unwrap();
        let set = tx.insert_gpset(gpwl, "/CANCEL-SET").unwrap();
        let grou = tx
            .insert(gpwl, db1_hash("GROU"), None, |_, _| Ok(()))
            .unwrap();
        let eq = tx
            .insert(r(47), db1_hash("EQUI"), Some("/CANCEL-EQ"), |_, _| Ok(()))
            .unwrap();
        let child = tx
            .insert(eq, db1_hash("BOX"), Some("/CANCEL-CHILD"), |_, _| Ok(()))
            .unwrap();
        let item = tx
            .insert_gpset_member(set, child, MemberPosition::Last)
            .unwrap()
            .item();
        tx.add_reference_member(grou, child, MemberPosition::Last)
            .unwrap();
        tx.add_reference_member(grou, item, MemberPosition::Last)
            .unwrap();
        let indirect = tx
            .insert_gpset_member(set, item, MemberPosition::Last)
            .unwrap()
            .item();
        tx.delete(eq).unwrap();
        cancelled = vec![eq, child, item, indirect];
        group = Some((grou, set));
        for &id in &cancelled {
            assert!(!tx.contains(id).unwrap());
        }
        assert_eq!(tx.find_by_name("/CANCEL-CHILD").unwrap(), None);
        assert!(tx.rename(child, "/TOO-LATE").is_err());
        let replacement = tx
            .insert(r(47), db1_hash("EQUI"), Some("/CANCEL-EQ"), |_, _| Ok(()))
            .unwrap();
        assert_eq!(tx.find_by_name("/CANCEL-EQ").unwrap(), Some(replacement));
        assert!(!cancelled.contains(&replacement));
    }) else {
        return;
    };
    let (grou, set) = group.unwrap();
    for id in cancelled {
        assert!(record(&copy.path, id).is_none());
        assert!(!record(&copy.path, r(47)).unwrap().members().contains(&id));
    }
    for id in [grou, set] {
        assert!(record(&copy.path, id).unwrap().members().is_empty());
    }
    let mut db = ReadOnlyEngine::open(&copy.path).unwrap();
    assert!(db.find_by_name("/CANCEL-CHILD").unwrap().is_none());
    assert!(db.find_by_name("/CANCEL-EQ").unwrap().is_some());
}

#[test]
fn cancelling_a_new_anchor_preserves_the_position_of_surviving_siblings() {
    let mut expected = None;
    let Some(copy) = session(|tx| {
        let parent = tx
            .insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(()))
            .unwrap();
        let mut add = || {
            tx.insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))
                .unwrap()
        };
        let anchor = add();
        let last = add();
        let after = add();
        let before = add();
        tx.reorder(after, MemberPosition::After(anchor)).unwrap();
        tx.reorder(before, MemberPosition::Before(anchor)).unwrap();
        tx.delete(anchor).unwrap();
        assert!(tx.reorder(last, MemberPosition::After(anchor)).is_err());
        expected = Some((parent, [before, after, last]));
    }) else {
        return;
    };
    let (parent, members) = expected.unwrap();
    assert_eq!(record(&copy.path, parent).unwrap().members(), members);
}

#[test]
fn cancelling_an_insert_only_batch_never_touches_the_stored_owner() {
    let mut gone = None;
    let Some(copy) = session(|tx| {
        let id = tx
            .insert(r(24_776), db1_hash("BOX"), Some("/CANCEL-ONLY"), |_, _| {
                Ok(())
            })
            .unwrap();
        tx.set_aabb(id, [1., 2., 3., 4., 5., 6.]).unwrap();
        tx.delete(id).unwrap();
        gone = Some(id);
        assert!(!tx.contains(id).unwrap());
        assert!(tx.insert(id, db1_hash("BOX"), None, |_, _| Ok(())).is_err());
        assert!(tx.reserve_refno(id).is_err());
        assert!(tx.delete(id).is_err());
    }) else {
        return;
    };
    let mut db = ReadOnlyEngine::open(&copy.path).unwrap();
    assert!(db.find_element(gone.unwrap()).unwrap().is_none());
    assert!(db.find_by_name("/CANCEL-ONLY").unwrap().is_none());
    let newest = db.session().sesno;
    let delta = db.diff_sessions(newest - 1, newest).unwrap();
    let counts = delta.tally();
    assert_eq!(
        (counts.inserted, counts.modified, counts.deleted),
        (0, 0, 0)
    );
}

#[test]
fn siblings_keep_their_positions_when_a_new_anchor_moves_elsewhere() {
    let mut expected = None;
    let Some(copy) = session(|tx| {
        let first = tx
            .insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(()))
            .unwrap();
        let second = tx
            .insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(()))
            .unwrap();
        let anchor = tx
            .insert(first, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        let last = tx
            .insert(first, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        let next = tx
            .insert(first, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        tx.reorder(next, MemberPosition::After(anchor)).unwrap();
        tx.move_to(anchor, second, MemberPosition::First).unwrap();
        assert!(tx.reorder(last, MemberPosition::After(anchor)).is_err());
        expected = Some((first, second, anchor, next, last));
    }) else {
        return;
    };
    let (first, second, anchor, next, last) = expected.unwrap();
    assert_eq!(record(&copy.path, first).unwrap().members(), [next, last]);
    assert_eq!(record(&copy.path, second).unwrap().members(), [anchor]);
    assert_eq!(record(&copy.path, anchor).unwrap().owner, second);
}

#[test]
fn deleting_a_reordered_stored_anchor_keeps_the_siblings_new_position() {
    let mut state = None;
    let Some(copy) = session(|tx| {
        let parent = tx
            .insert(r(47), db1_hash("EQUI"), None, |_, _| Ok(()))
            .unwrap();
        let first = tx
            .insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        let anchor = tx
            .insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        let next = tx
            .insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))
            .unwrap();
        state = Some((parent, first, anchor, next));
    }) else {
        return;
    };
    let (parent, first, anchor, next) = state.unwrap();
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).unwrap();
    let mut tx = Transaction::open(&copy.path, &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    tx.reorder(anchor, MemberPosition::First).unwrap();
    tx.reorder(next, MemberPosition::After(anchor)).unwrap();
    tx.delete(anchor).unwrap();
    tx.commit(&request()).unwrap();
    assert_eq!(record(&copy.path, parent).unwrap().members(), [next, first]);
    assert!(record(&copy.path, anchor).is_none());
}
