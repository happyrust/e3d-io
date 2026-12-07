//! How long E3D stores a type-17 reference array's explicit field, read off
//! the newest session of real databases.
//!
//! ```text
//! cargo run --release --example ref_array_census -- <db-or-dir>...
//! ```
//!
//! For every explicit field of type code `17 << 10`, tallies by attribute
//! name its data length in words and the count its first word holds. Prints
//! one TOTAL line. Files are only read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use e3d_attlib::db1_dehash;
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use serde_json::json;

const REFERENCE_ARRAY_TYPE_CODE: u16 = 17 << 10;

fn collect(inputs: &[PathBuf], out: &mut Vec<PathBuf>) {
    for input in inputs {
        if input.is_dir() {
            let mut children: Vec<PathBuf> = std::fs::read_dir(input)
                .map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())).collect())
                .unwrap_or_default();
            children.retain(|child| child.is_dir() || child.extension().is_none());
            children.sort();
            collect(&children, out);
        } else {
            out.push(input.clone());
        }
    }
}

fn census(path: &PathBuf, tally: &mut BTreeMap<String, BTreeMap<(usize, u32), u64>>) -> Result<(), String> {
    let mut view = DbView::open_at(path, SessionSelector::Latest).map_err(|e| e.to_string())?;
    let records = IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let pages = view.pages_mut();
    for record in &records {
        let Ok(read) = read_element_record(pages, ext, &record.entry()) else { continue };
        let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else { continue };
        for (hash, type_code, data) in draft.parse_explicit_fields() {
            if type_code != REFERENCE_ARRAY_TYPE_CODE {
                continue;
            }
            let name = db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"));
            let count = data.first().copied().unwrap_or(0);
            *tally.entry(name).or_default().entry((data.len(), count)).or_default() += 1;
        }
    }
    Ok(())
}

fn main() {
    let inputs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: ref_array_census <db-or-dir>...");
        std::process::exit(2);
    }
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let mut tally = BTreeMap::new();
    let (mut databases, mut skipped) = (0u64, 0u64);
    for path in &files {
        match census(path, &mut tally) {
            Ok(()) => databases += 1,
            Err(_) => skipped += 1,
        }
    }
    let shapes: BTreeMap<String, Vec<_>> = tally
        .into_iter()
        .map(|(name, by)| (name, by.into_iter().map(|((len, count), n)| json!({"words": len, "count": count, "fields": n})).collect()))
        .collect();
    println!("{}", json!({ "path": "TOTAL", "databases": databases, "skipped": skipped, "shapes": shapes }));
}
