//! Batches pinned by `tests/golden/off_compat_phase4.json`
//! (`.kiro/specs/write-path-phase-4-branch-spamap/`, task 1.2, Property 16).
//!
//! Recorded with `tools/golden/record.ps1` on `db448d8` (0.5.0 behaviour, no
//! `Transaction::mount_catalogue` yet), fixed `SessionRequest.clock`, on the
//! pinned samples (`common::sample_roots::PINNED_DIR`). Each test is one
//! configuration of requirement 6.2 / 6.9 / 7.7 / 8.7 / 10.8:
//!
//! - Spatial_Policy Off, a batch that writes Branch_Elements (a BRAN and its
//!   members): the file must stay byte-for-byte 0.5.0's.
//! - No Catalogue_Source mounted, default Spatial_Policy, a Recompute_Set
//!   without any Branch_Element.
//! - The same batch, kept as the "catalogue mounted" control: at `db448d8` it
//!   is identical to the previous one (there is nothing to mount yet). Task 9.5
//!   adds the mount and must keep the recorded hash.
//!
//! The golden check itself runs when each `DbCopy` is dropped
//! (`tests/common/golden.rs`); a copy is named by this crate, the test and
//! its sequence number, so the test names and the order copies are made in
//! must not change.
mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;
use common::write_fixture::{DbCopy, AMS8000};
use e3d_attlib::db1_hash;
use e3d_io::engine::ScanTier;
use e3d_io::record::element::ParsedElement;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::Transaction;
use e3d_io::{ReadOnlyEngine, RefNo};
use spatial_write::*;

/// The lowest-numbered BRAN that lists at least two 0-member children, and
/// the first two of those children in its member list. Chosen by refno order
/// so every run takes the same tree.
fn bran_with_two_leaves(engine: &mut ReadOnlyEngine) -> (RefNo, RefNo, RefNo) {
    let bran = db1_hash("BRAN");
    let mut leaves = std::collections::BTreeSet::new();
    let mut brans = Vec::new();
    for element in engine.scan_elements(ScanTier::Full).expect("scan") {
        let element = element.expect("element");
        if element.parsed.as_ref().is_some_and(|p| p.members.is_empty()) {
            leaves.insert(element.refno);
        }
        if element.noun_hash == bran {
            brans.push(element.refno);
        }
    }
    brans.sort();
    let text = engine.text_format();
    for owner in brans {
        let view = engine.find_element(owner).unwrap().unwrap();
        let parsed = ParsedElement::parse_as(&view.raw_bytes, text).unwrap();
        let listed: Vec<RefNo> = parsed.members.iter().copied().filter(|m| leaves.contains(m)).collect();
        if listed.len() >= 2 {
            return (owner, listed[0], listed[1]);
        }
    }
    panic!("no BRAN with two leaf members");
}

/// Off, writing Branch_Elements: the BRAN's DESC changes, one member is
/// deleted and an ATTA is inserted at the end of its member list.
#[test]
fn off_batch_writing_a_branch_tree() {
    let copy = DbCopy::of(AMS8000);
    let (bran, _kept, gone) = bran_with_two_leaves(&mut ReadOnlyEngine::open(&copy.path).unwrap());
    let before = table(&copy.path);
    let mut templates = provider();
    let mut tx = Transaction::open(&copy.path, &mut templates).unwrap().with_spatial(SpatialPolicy::Off);
    tx.set(bran, "DESC", "phase 4 off compatibility").unwrap();
    tx.delete(gone).unwrap();
    tx.insert(bran, db1_hash("ATTA"), None, |_, _| Ok(())).unwrap();
    tx.commit(&request()).unwrap();
    assert_eq!(table(&copy.path), before, "Off leaves the SPAMAP table as found");
}

/// The batch both no-Branch_Element configurations write: a BOX into a fresh
/// ZONE under the default Spatial_Policy.
fn box_batch(mount: bool) {
    let (copy, zone) = fixture();
    let mut templates = provider();
    let mut tx = Transaction::open(&copy.path, &mut templates).unwrap();
    if mount {
        let schema = e3d_io::schema::SchemaPack::open_version(
            e3d_io::schema::bundled_schema_root(),
            "e3d31",
        )
        .expect("bundled schema opens");
        let paths = common::catalogue::catalogue_paths()
            .expect("catalogue fixtures installed for Property 16");
        for cat in &paths {
            tx.mount_catalogue(cat, &schema).expect("mount catalogue");
        }
        assert_eq!(tx.catalogues().len(), paths.len());
    }
    let r = insert_box(&mut tx, zone, 301.0);
    tx.commit(&request()).unwrap();
    assert_eq!(entries(&copy.path, r).len(), 1, "the BOX is registered");
}

/// No Catalogue_Source, Recompute_Set without Branch_Element.
#[test]
fn unmounted_batch_without_branch_elements() {
    box_batch(false);
}

/// The same batch, kept as the "catalogue mounted" control.
#[test]
fn mounted_control_batch_without_branch_elements() {
    box_batch(true);
}
