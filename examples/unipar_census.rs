//! Where E3D puts `UNIPAR`, the units of an element's design parameters
//! (`DESP`), read off the newest session of real databases.
//!
//! ```text
//! cargo run --release --example unipar_census -- <db-or-dir>...
//! ```
//!
//! For every record that carries `DESP` or `UNIPAR` in its explicit stream,
//! tallies by noun: whether both are there, whether `UNIPAR` has as many
//! entries as `DESP` (each field's first data word is its count), whether
//! `UNIPAR` stands right before `DESP`, and which unit words `UNIPAR` holds.
//! Prints one TOTAL line. Files are only read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use serde_json::json;

#[derive(Default)]
struct Tally {
    by_shape: BTreeMap<(String, String), u64>,
    units: BTreeMap<String, u64>,
    examples: Vec<String>,
}

fn name(hash: u32) -> String {
    db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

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

fn census(path: &PathBuf, desp: u32, unipar: u32, tally: &mut Tally) -> Result<(), String> {
    let mut view = DbView::open_at(path, SessionSelector::Latest).map_err(|e| e.to_string())?;
    let records = IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let pages = view.pages_mut();
    for record in &records {
        let Ok(read) = read_element_record(pages, ext, &record.entry()) else { continue };
        let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else { continue };
        let fields = draft.parse_explicit_fields();
        let d = fields.iter().position(|f| f.0 == desp);
        let u = fields.iter().position(|f| f.0 == unipar);
        let shape = match (d, u) {
            (None, None) => continue,
            (Some(_), None) => "desp_only".to_owned(),
            (None, Some(_)) => "unipar_only".to_owned(),
            (Some(d), Some(u)) => {
                let dn = fields[d].2.first().copied().unwrap_or(0);
                let un = fields[u].2.first().copied().unwrap_or(0);
                let count = if dn == un { "same_count" } else { "other_count" };
                let place = if u + 1 == d { "unipar_right_before" } else if d + 1 == u { "unipar_right_after" } else { "apart" };
                format!("{count}/{place}")
            }
        };
        if let Some(u) = u {
            for word in fields[u].2.iter().skip(1) {
                *tally.units.entry(name(*word)).or_default() += 1;
            }
        }
        let noun = name(draft.noun_hash);
        if shape != "same_count/unipar_right_before" && tally.examples.len() < 12 {
            let order: Vec<String> = fields.iter().map(|f| name(f.0)).collect();
            tally.examples.push(format!("{} {}/{} {noun} {shape} [{}]", path.display(), draft.refno.word0, draft.refno.word1, order.join(" ")));
        }
        *tally.by_shape.entry((noun, shape)).or_default() += 1;
    }
    Ok(())
}

fn main() {
    let inputs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: unipar_census <db-or-dir>...");
        std::process::exit(2);
    }
    let (desp, unipar) = (db1_hash("DESP"), db1_hash("UNIPAR"));
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let mut tally = Tally::default();
    let (mut databases, mut skipped) = (0u64, 0u64);
    for path in &files {
        match census(path, desp, unipar, &mut tally) {
            Ok(()) => databases += 1,
            Err(_) => skipped += 1,
        }
    }
    let shapes: Vec<_> = tally.by_shape.iter().map(|((noun, shape), n)| json!([noun, shape, n])).collect();
    println!("{}", json!({ "path": "TOTAL", "databases": databases, "skipped": skipped, "shapes": shapes, "units": tally.units, "examples": tally.examples }));
}
