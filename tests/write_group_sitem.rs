//! A `GPITEM`'s `GPREF` and `SITEM` set by name, as E3D 3.1 sets them from PML
//! (AF-20; parity cases `tools/e3d/parity_cases/references/gpitem-*`,
//! `gprfty-*`, `gpref-*`, measured 2026-12-06):
//!
//! - `GPREF =<ref>` is accepted although the dictionary export does not list
//!   `GPREF`, and lands in the template's implicit slot;
//! - `SITEM <ref>` writes the same record (`GPRFTY` 0 leaves no field);
//! - `SITEM ILEA TUBE OF <component>` stores the component in `GPREF` and the
//!   `TUBI` noun hash 710633 as an explicit `GPRFTY`, and only where a tube of
//!   1 mm or more leaves the component, which the stored `SPAMAP` says by its
//!   `k` 1 entry; E3D refuses the others ("Implied tube does not exist");
//! - `SITEM` back to an element withdraws the `GPRFTY`.

mod common;

use common::write_fixture::{DbCopy, AMS8000};
use common::{ATTLIB, DESVIR};
use e3d_attlib::db1_hash;
use e3d_io::record::element::ParsedElement;
use e3d_io::record::explicit::ExplicitValue;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::write::{Dictionary, SessionClock, SessionRequest, Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;
const DICTIONARY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/catalog/noun_attr_fields.json");

/// EQUI `/1-LNR-Q005-PJ` of `ams8000_0001`.
const EQUI: RefNo = RefNo::new(24384, 24776);
/// ELBO 1 of a branch of `ams8000_0001`: a 312 mm implied tube leaves it.
const ELBO_WITH_TUBE: RefNo = RefNo::new(24384, 26231);
/// ELBO 3 of the same branch: E3D finds no tube leaving it.
const ELBO_WITHOUT_TUBE: RefNo = RefNo::new(24384, 26239);

fn request() -> SessionRequest<'static> {
    let at = SessionDate { year: 2026, month: 12, day: 6, hour: 17, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment: "e3d-io AF-20 GPITEM SITEM", clock: Some(SessionClock::fixed(at, at)) }
}

fn provider() -> TemplateProvider {
    TemplateProvider::open(DESVIR, Some(DESIGN_TEMPLATE_TYPE)).expect("desvir")
}

fn parsed(path: &std::path::Path, refno: RefNo) -> ParsedElement {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    let view = engine.find_element(refno).expect("read").expect("exists");
    ParsedElement::parse_as(&view.raw_bytes, engine.text_format()).expect("parse")
}

/// `GPREF` from the implicit slot `GPITEM`'s template gives it (wide offset 11).
fn gpref_of(path: &std::path::Path, item: RefNo) -> Option<RefNo> {
    let mut provider = provider();
    let template = provider.template_for(db1_hash("GPITEM")).expect("template").expect("GPITEM");
    let offset = template
        .attrs
        .iter()
        .find(|attr| attr.hash == db1_hash("GPREF"))
        .map(|attr| attr.wide.location.word_offset())
        .expect("GPREF in the template");
    e3d_io::record::attrs::read_refno(&parsed(path, item).implicit_data, offset)
}

fn gprfty_of(path: &std::path::Path, item: RefNo) -> Option<ExplicitValue> {
    parsed(path, item)
        .explicit_attributes
        .iter()
        .find(|attr| attr.hash == db1_hash("GPRFTY"))
        .map(|attr| attr.value.clone())
}

#[test]
fn gpref_and_sitem_are_set_as_e3d_sets_them() {
    if common::missing(&[AMS8000, DESVIR, ATTLIB, DICTIONARY]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let dictionary = Dictionary::read(DICTIONARY).expect("dictionary");
    assert!(dictionary.entry(db1_hash("GPREF")).is_none(), "the export does not list GPREF");
    assert_eq!(db1_hash("TUBI"), 710_633, "the GPRFTY E3D wrote for an implied tube");
    let mut prov = provider();

    let (by_gpref, by_sitem, tube) = {
        let mut tx = Transaction::open(&copy.path, &mut prov).expect("open tx").with_dictionary(&dictionary);
        let world = tx.world().expect("world").expect("a WORL");
        let gpwl = tx.insert_gpwl(world, "/E3DIO-AF20").expect("gpwl");
        let gpset = tx.insert_gpset(gpwl, "/E3DIO-AF20/SET").expect("gpset");
        let mut item = || tx.insert(gpset, db1_hash("GPITEM"), None, |_, _| Ok(())).expect("gpitem");
        let (by_gpref, by_sitem, tube, refused) = (item(), item(), item(), item());

        tx.set(by_gpref, "GPREF", &format!("={EQUI}")).expect("GPREF is set from PML");
        tx.set(by_sitem, "SITEM", &format!("={EQUI}")).expect("SITEM of an element");
        tx.set(tube, "SITEM", &format!("ILEA TUBE OF ={ELBO_WITH_TUBE}")).expect("SITEM of an implied tube");

        for (value, what) in [
            (format!("il tub of ={ELBO_WITHOUT_TUBE}"), "no tube of 1 mm leaves this ELBO"),
            (format!("ILEA TUBE OF ={EQUI}"), "an EQUI is not a branch component"),
        ] {
            assert!(
                matches!(tx.set(refused, "SITEM", &value), Err(TransactionError::NoImpliedTube { .. })),
                "{what}: refused as E3D refuses it"
            );
        }
        tx.commit(&request()).expect("commit");
        assert_eq!(gpref_of(&copy.path, refused), Some(RefNo::new(0, 0)), "a refused SITEM writes nothing");
        (by_gpref, by_sitem, tube)
    };

    assert_eq!(gpref_of(&copy.path, by_gpref), Some(EQUI));
    assert_eq!(gprfty_of(&copy.path, by_gpref), None);
    assert_eq!(gpref_of(&copy.path, by_sitem), Some(EQUI), "SITEM of an element is GPREF");
    assert_eq!(gprfty_of(&copy.path, by_sitem), None, "GPRFTY 0 leaves no field");
    assert_eq!(gpref_of(&copy.path, tube), Some(ELBO_WITH_TUBE), "GPREF is the component the tube leaves");
    assert_eq!(gprfty_of(&copy.path, tube), Some(ExplicitValue::Integer(710_633)));

    {
        let mut tx = Transaction::open(&copy.path, &mut prov).expect("open tx").with_dictionary(&dictionary);
        tx.set(tube, "SITEM", &format!("={EQUI}")).expect("back to an element");
        tx.commit(&request()).expect("commit");
    }
    assert_eq!(gpref_of(&copy.path, tube), Some(EQUI));
    assert_eq!(gprfty_of(&copy.path, tube), None, "an element's GPRFTY 0 withdraws the field");
}
