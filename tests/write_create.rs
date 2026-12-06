//! New elements as E3D 3.1 numbers them (parity cases
//! `tools/e3d/parity_cases/create`): one made under the WORLD goes into the
//! session's bucket, page 1's first unclaimed entry (AF-61; it replaces AF-10's
//! "first growing extent"), never the primary one that holds only WORLD and MNUM.

mod common;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{MemberPosition, SessionClock, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

/// create/site: E3D gave the new SITE 24384/26731, page 1's next number in
/// extent 24384, while the WORLD it sits under is 16192/0.
#[test]
fn a_site_under_the_world_is_numbered_in_a_growing_extent() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let world = ReadOnlyEngine::open(&copy.path).expect("open").descriptor().world_refno();
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
    let site = tx.insert(world, db1_hash("SITE"), Some("/E3DIO-A3-SITE"), |_, _| Ok(())).expect("insert");
    tx.reorder(site, MemberPosition::First).expect("first");
    let d = SessionDate { year: 2026, month: 12, day: 6, hour: 12, minute: 0, second: 0, millisecond: 0 };
    tx.commit(&SessionRequest { user: "e3dio", comment: "e3d-io create", clock: Some(SessionClock::fixed(d, d)) }).expect("commit");
    assert_ne!(site.word0, world.word0, "not the primary extent");
    assert_eq!(site.word0, 24_384);
    let mut engine = ReadOnlyEngine::open(&copy.path).expect("open");
    assert!(engine.find_element(site).expect("read").is_some());
    assert_eq!(engine.find_element(world).expect("read").expect("WORLD").header().owner, RefNo::new(0, 0));
}
