//! `DELETE` takes along what holds the deleted element by reference in the
//! same file, as E3D 3.1 does (AF-21, AF-22; parity cases
//! `tools/e3d/parity_cases/references/gpref-delete-target`,
//! `grou-delete-member`, `ref16-change-delete`, measured 2026-12-06):
//!
//! - a `GPITEM` whose `GPREF` is the deleted element is deleted, and leaves
//!   its `GPSET`;
//! - the deleted element leaves every `GROU` list that holds it;
//! - a `GPITEM` whose `GPREF` this transaction moved elsewhere stays.

mod common;

use common::write_fixture::{DbCopy, AMS8000};
use common::{ATTLIB, DESVIR};
use e3d_attlib::db1_hash;
use e3d_io::record::element::ParsedElement;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::write::{MemberPosition, SessionClock, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;
/// EQUI `/1-LNR-Q005-PJ` of `ams8000_0001` and its leaf BOX.
const EQUI: RefNo = RefNo::new(24384, 24776);
const BOX: RefNo = RefNo::new(24384, 24777);

fn request() -> SessionRequest<'static> {
    let at = SessionDate { year: 2026, month: 12, day: 6, hour: 18, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment: "e3d-io AF-21 AF-22 delete holders", clock: Some(SessionClock::fixed(at, at)) }
}

fn provider() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir")
}

fn exists(path: &std::path::Path, refno: RefNo) -> bool {
    ReadOnlyEngine::open(path).expect("open").find_element(refno).expect("read").is_some()
}

fn members(path: &std::path::Path, refno: RefNo) -> Vec<RefNo> {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    let view = engine.find_element(refno).expect("read").expect("exists");
    ParsedElement::parse_as(&view.raw_bytes, engine.text_format()).expect("parse").members
}

struct Holders {
    gpwl: RefNo,
    gpset: RefNo,
    item: RefNo,
    grou: RefNo,
}

/// GPWL > GPSET > GPITEM (GPREF the BOX) and GPWL > GROU holding the EQUI and
/// the BOX, committed as the base the cases start from.
fn holders(path: &std::path::Path, prov: &mut TemplateProvider) -> Holders {
    let mut tx = Transaction::open(path, prov).expect("open tx");
    let world = tx.world().expect("world").expect("a WORL");
    let gpwl = tx.insert_gpwl(world, "/E3DIO-AF21").expect("gpwl");
    let gpset = tx.insert_gpset(gpwl, "/E3DIO-AF21/SET").expect("gpset");
    let item = tx.insert_gpset_member(gpset, BOX, MemberPosition::Last).expect("gpitem").item();
    let grou = tx.insert(gpwl, db1_hash("GROU"), Some("/E3DIO-AF22"), |_, _| Ok(())).expect("grou");
    tx.add_reference_member(grou, EQUI, MemberPosition::Last).expect("EQUI in the GROU");
    tx.add_reference_member(grou, BOX, MemberPosition::Last).expect("BOX in the GROU");
    tx.commit(&request()).expect("commit");
    Holders { gpwl, gpset, item, grou }
}

#[test]
fn delete_takes_the_gpitem_of_its_target_and_its_place_in_every_grou() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);
    assert_eq!(members(&copy.path, held.gpset), vec![held.item]);
    assert_eq!(members(&copy.path, held.grou), vec![EQUI, BOX]);

    let mut tx = Transaction::open(&copy.path, &mut prov).expect("open tx");
    tx.delete(BOX).expect("delete the BOX");
    tx.commit(&request()).expect("commit");

    assert!(!exists(&copy.path, BOX));
    assert!(!exists(&copy.path, held.item), "the GPITEM of the BOX is deleted with it");
    assert!(members(&copy.path, held.gpset).is_empty(), "and leaves its GPSET");
    assert_eq!(members(&copy.path, held.grou), vec![EQUI], "the BOX leaves the GROU");
    assert!(exists(&copy.path, EQUI));
}

#[test]
fn a_gpitem_moved_off_the_target_in_the_same_batch_stays() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);

    let mut tx = Transaction::open(&copy.path, &mut prov).expect("open tx");
    tx.set(held.item, "GPREF", &format!("={EQUI}")).expect("GPREF to the EQUI");
    tx.delete(BOX).expect("delete the BOX");
    tx.commit(&request()).expect("commit");

    assert!(exists(&copy.path, held.item), "the GPITEM no longer points at the BOX");
    assert_eq!(members(&copy.path, held.gpset), vec![held.item]);
}

#[test]
fn references_changed_after_the_first_delete_follow_the_latest_target() {
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);
    let mut tx = Transaction::open(&copy.path, &mut prov).unwrap()
        .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
    let insert = |tx: &mut Transaction<'_>| {
        tx.insert(EQUI, db1_hash("BOX"), None, |_, _| Ok(())).unwrap()
    };
    let first = insert(&mut tx);
    let target = insert(&mut tx);
    let last = insert(&mut tx);
    tx.delete(first).unwrap();
    let group = tx.insert(held.gpwl, db1_hash("GROU"), None, |_, _| Ok(())).unwrap();
    tx.add_reference_member(group, target, MemberPosition::Last).unwrap();
    tx.add_reference_member(group, last, MemberPosition::Last).unwrap();
    tx.set(held.item, "GPREF", &target.to_string()).unwrap();
    tx.delete(BOX).unwrap();
    tx.remove_reference_member(group, target).unwrap();
    tx.add_reference_member(group, target, MemberPosition::First).unwrap();
    tx.delete(target).unwrap();
    tx.commit(&request()).unwrap();
    assert!(!exists(&copy.path, held.item));
    assert_eq!(members(&copy.path, group), vec![last]);
    assert_eq!(members(&copy.path, held.grou), vec![EQUI]);
    assert!(members(&copy.path, held.gpset).is_empty());
}

#[test]
fn a_gpitem_inserted_in_the_same_batch_is_not_inserted() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);

    let mut tx = Transaction::open(&copy.path, &mut prov).expect("open tx");
    let other = tx.insert_gpset(held.gpwl, "/E3DIO-AF21/OTHER").expect("gpset");
    let fresh = tx.insert_gpset_member(other, BOX, MemberPosition::Last).expect("gpitem").item();
    tx.delete(BOX).expect("delete the BOX");
    tx.commit(&request()).expect("commit");

    assert!(!exists(&copy.path, fresh), "a GPITEM of the BOX made in this batch is dropped");
    assert!(members(&copy.path, other).is_empty());
    assert!(!exists(&copy.path, held.item));
}

#[test]
fn deleting_ancestor_of_inserted_child_in_grou_succeeds_without_touching_grou() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);

    let mut tx = Transaction::open(&copy.path, &mut prov)
        .expect("open tx")
        .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
    let fresh_box = tx.insert(EQUI, db1_hash("BOX"), None, |_, _| Ok(())).expect("fresh box");
    tx.add_reference_member(held.grou, fresh_box, MemberPosition::Last).expect("add fresh box to GROU");
    tx.delete(EQUI).expect("delete EQUI");
    tx.commit(&request()).expect("commit");

    assert!(!exists(&copy.path, EQUI));
    assert!(!exists(&copy.path, fresh_box));
    assert!(exists(&copy.path, held.grou));
    assert!(!members(&copy.path, held.grou).contains(&fresh_box));
}

#[test]
fn removing_readding_and_deleting_grou_member_clears_it_from_grou() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut prov = provider();
    let held = holders(&copy.path, &mut prov);

    let mut tx = Transaction::open(&copy.path, &mut prov)
        .expect("open tx")
        .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
    tx.remove_reference_member(held.grou, BOX).expect("remove BOX");
    tx.add_reference_member(held.grou, BOX, MemberPosition::Last).expect("re-add BOX");
    tx.delete(BOX).expect("delete BOX");
    tx.commit(&request()).expect("commit");

    assert!(!exists(&copy.path, BOX));
    assert_eq!(members(&copy.path, held.grou), vec![EQUI]);
}
