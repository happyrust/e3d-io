//! Read-only probe: the spec components (SPCO) whose catalogue component
//! (SCOM) holds an SSLC primitive in its geometry set (GMRE), across the
//! catalogue databases given.
//!
//! `cargo run --example sslc_components -- <catalogue db>...`

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_io::index::IndexCursor;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::session::DbView;
use e3d_io::{DbFilePin, DbSet, RefNo};

fn refno_attr(value: Option<DescriptorValue>) -> Option<RefNo> {
    match value {
        Some(DescriptorValue::RefNo(at)) if at.word0 != 0 || at.word1 != 0 => Some(at),
        _ => None,
    }
}

fn main() -> Result<(), String> {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries");
    let set = DbSet::with_attlib_file(pack.join("attlib.dat")).map_err(|e| e.to_string())?;
    let files: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let mut all = Vec::new();
    for file in &files {
        set.add_db(DbFilePin { file: file.clone(), template: pack.join("catvir.dat"), db_type: Some("CATA".into()), sesno: None })
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let mut view = DbView::open(file).map_err(|e| e.to_string())?;
        for record in IndexCursor::new(&mut view).walk() {
            all.push(record.map_err(|e| e.to_string())?.refno);
        }
    }
    let set = Arc::new(set);
    let noun = |refno: RefNo| set.element(refno).element_type().unwrap_or_default();
    let mut gmse_with_sslc = BTreeSet::new();
    for &refno in &all {
        if noun(refno) == "SSLC" {
            if let Ok(Some(owner)) = set.element(refno).owner() {
                gmse_with_sslc.insert(owner.refno());
            }
        }
    }
    let mut scoms = BTreeSet::new();
    for &refno in &all {
        let element = set.element(refno);
        if let Some(gmre) = refno_attr(element.attribute("GMRE").ok().flatten()) {
            if gmse_with_sslc.contains(&gmre) {
                scoms.insert(refno);
            }
        }
    }
    println!("GMSE holding an SSLC: {}; SCOM reaching one: {}", gmse_with_sslc.len(), scoms.len());
    for &refno in &all {
        let element = set.element(refno);
        if element.element_type().unwrap_or_default() != "SPCO" {
            continue;
        }
        if let Some(catr) = refno_attr(element.attribute("CATR").ok().flatten()) {
            if scoms.contains(&catr) {
                let name = element.stored_name().ok().flatten().unwrap_or_default();
                let gtype = set.element(catr).get_string("GTYP").ok().flatten().unwrap_or_default();
                println!("SPCO {refno} {name} -> SCOM {catr} {} GTYP {gtype}", noun(catr));
            }
        }
    }
    let mut gmre_less_bends = BTreeSet::new();
    for &refno in &all {
        let element = set.element(refno);
        if element.element_type().unwrap_or_default() == "SCOM"
            && element.get_string("GTYP").ok().flatten().as_deref() == Some("BEND")
            && refno_attr(element.attribute("GMRE").ok().flatten()).is_none()
        {
            gmre_less_bends.insert(refno);
        }
    }
    println!("BEND SCOMs without GMRE: {}", gmre_less_bends.len());
    let mut shown = 0;
    for &refno in &all {
        let element = set.element(refno);
        if element.element_type().unwrap_or_default() != "SPCO" {
            continue;
        }
        if let Some(catr) = refno_attr(element.attribute("CATR").ok().flatten()) {
            if gmre_less_bends.contains(&catr) && shown < 20 {
                shown += 1;
                let name = element.stored_name().ok().flatten().unwrap_or_default();
                println!("SPCO {refno} {name} -> GMRE-less BEND SCOM {catr}");
            }
        }
    }
    Ok(())
}
