//! Read-only probe: for every SCTN with a SPRE in a design database, the
//! nouns of the profile primitives its catalogue geometry set (SPRE -> CATR
//! -> GSTR) holds, with JUSL and BANG, counted.
//!
//! `cargo run --example sctn_profiles -- <design db> <catalogue db>...`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_io::index::IndexCursor;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::session::DbView;
use e3d_io::{DbElement, DbFilePin, DbSet, RefNo};

fn refno_attr(element: &DbElement, name: &str) -> Option<RefNo> {
    match element.attribute(name).ok().flatten() {
        Some(DescriptorValue::RefNo(at)) if at.word0 != 0 || at.word1 != 0 => Some(at),
        _ => None,
    }
}

fn main() -> Result<(), String> {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let [design, catalogues @ ..] = args.as_slice() else { return Err("usage: sctn_profiles <design db> <catalogue db>...".into()) };
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries");
    let set = DbSet::with_attlib_file(pack.join("attlib.dat")).map_err(|e| e.to_string())?;
    set.add_db(DbFilePin { file: design.clone(), template: pack.join("desvir.dat"), db_type: Some("DESI".into()), sesno: None }).map_err(|e| e.to_string())?;
    for file in catalogues {
        set.add_db(DbFilePin { file: file.clone(), template: pack.join("catvir.dat"), db_type: Some("CATA".into()), sesno: None }).map_err(|e| e.to_string())?;
    }
    let set = Arc::new(set);
    let mut view = DbView::open(design).map_err(|e| e.to_string())?;
    let refnos: Vec<RefNo> = IndexCursor::new(&mut view).walk().filter_map(Result::ok).map(|r| r.refno).collect();
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    let mut juslines: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples: BTreeMap<String, RefNo> = BTreeMap::new();
    for refno in refnos {
        let sctn = set.element(refno);
        if sctn.element_type().unwrap_or_default() != "SCTN" {
            continue;
        }
        let Some(spre) = refno_attr(&sctn, "SPRE") else { continue };
        let jusl = sctn.attribute("JUSL").ok().flatten().map(|v| format!("{v:?}")).unwrap_or_default();
        *juslines.entry(jusl).or_default() += 1;
        let spco = set.element(spre);
        let key = match refno_attr(&spco, "CATR").map(|catr| set.element(catr)) {
            None => "no CATR".to_string(),
            Some(sprf) => match refno_attr(&sprf, "GSTR") {
                None => format!("{} without GSTR", sprf.element_type().unwrap_or_default()),
                Some(gstr) => {
                    let nouns: Vec<String> = set
                        .element(gstr)
                        .member_refnos()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|member| set.element(member).element_type().unwrap_or_default())
                        .collect();
                    format!("{} GSTR [{}]", sprf.element_type().unwrap_or_default(), nouns.join(" "))
                }
            },
        };
        examples.entry(key.clone()).or_insert(refno);
        *tally.entry(key).or_default() += 1;
    }
    for (key, count) in &tally {
        println!("{count:6}  {key}  e.g. {}", examples[key]);
    }
    println!("JUSL: {juslines:?}");
    Ok(())
}
