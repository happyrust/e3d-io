//! `UNIPAR`, the units of an element's design parameters, written with `DESP`
//! as E3D 3.1 writes them (AF-6, parity case attrs/desp-real-array): `DESP 10
//! 20 30` on EQUI 24384/24776 leaves `UNIPAR [NONE NONE NONE]` right before
//! `DESP` (docs/evidence/2026-09-21-e3d-tty-gate-write-path.md, and the live
//! run of the parity case).

mod common;

use std::path::Path;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::record::RecordDraft;
use e3d_io::write::{SessionClock, SessionRequest, Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};

const EQUI: RefNo = RefNo { word0: 24_384, word1: 24_776 };
const WORD_ARRAY: u16 = 7 << 10;

fn request() -> SessionRequest<'static> {
    let d = SessionDate { year: 2026, month: 12, day: 6, hour: 12, minute: 0, second: 0, millisecond: 0 };
    SessionRequest { user: "e3dio", comment: "e3d-io unipar", clock: Some(SessionClock::fixed(d, d)) }
}

fn record(path: &Path, refno: RefNo) -> RecordDraft {
    let mut engine = ReadOnlyEngine::open(path).expect("open");
    let view = engine.find_element(refno).expect("read").expect("the element");
    RecordDraft::from_record_bytes(&view.raw_bytes).expect("parse")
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

fn none_units(n: usize) -> Vec<u32> {
    let mut data = vec![n as u32];
    data.extend(std::iter::repeat_n(db1_hash("NONE"), n));
    data
}

#[test]
fn desp_brings_unipar_of_none_right_before_it() {
    let Some(copy) = session(|tx| tx.set(EQUI, "DESP", "10 20 30").expect("DESP")) else { return };
    let after = record(&copy.path, EQUI);
    assert_eq!(after.explicit_words(db1_hash("UNIPAR")), Some((WORD_ARRAY, none_units(3))));
    let order: Vec<u32> = after.parse_explicit_fields().into_iter().map(|f| f.0).collect();
    assert_eq!(&order[order.len() - 2..], &[db1_hash("UNIPAR"), db1_hash("DESP")], "{order:?}");
}

#[test]
fn unipar_follows_the_final_desp_count() {
    let Some(copy) = session(|tx| {
        tx.set(EQUI, "DESP", "10 20 30").expect("DESP");
        tx.set(EQUI, "DESP", "1 2").expect("DESP again");
    }) else {
        return;
    };
    assert_eq!(record(&copy.path, EQUI).explicit_words(db1_hash("UNIPAR")), Some((WORD_ARRAY, none_units(2))));
}

#[test]
fn a_desp_given_with_units_is_refused() {
    if common::missing(&[AMS8000, DESVIR]) {
        return;
    }
    let copy = DbCopy::of(AMS8000);
    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open");
    let refused = tx.set(EQUI, "DESP", "10mm 20 30");
    assert!(matches!(refused, Err(TransactionError::Value { .. })), "{refused:?}");
}

#[test]
fn unsetting_or_emptying_desp_clears_unipar() {
    let Some(copy) = session(|tx| tx.set(EQUI, "DESP", "10 20 30").expect("DESP")) else { return };
    assert!(record(&copy.path, EQUI).explicit_words(db1_hash("UNIPAR")).is_some());

    let mut templates = TemplateProvider::open(DESVIR, Some(0x000B_0692)).expect("desvir");
    {
        let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
        tx.set(EQUI, "DESP", "unset").expect("unset DESP");
        tx.commit(&request()).expect("commit unset");
    }
    let after_unset = record(&copy.path, EQUI);
    assert_eq!(after_unset.explicit_words(db1_hash("DESP")), None);
    assert_eq!(after_unset.explicit_words(db1_hash("UNIPAR")), None);

    {
        let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
        tx.set(EQUI, "DESP", "5 6").expect("set DESP again");
        tx.commit(&request()).expect("commit set");
    }
    assert!(record(&copy.path, EQUI).explicit_words(db1_hash("UNIPAR")).is_some());

    {
        let mut tx = Transaction::open(&copy.path, &mut templates).expect("open").with_spatial(SpatialPolicy::Off);
        tx.set_value(EQUI, "DESP", &DescriptorValue::RealArray(Vec::new())).expect("empty DESP");
        tx.commit(&request()).expect("commit empty");
    }
    let after_empty = record(&copy.path, EQUI);
    assert_eq!(after_empty.explicit_words(db1_hash("DESP")), None);
    assert_eq!(after_empty.explicit_words(db1_hash("UNIPAR")), None);
}
