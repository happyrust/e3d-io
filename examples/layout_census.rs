//! How many elements of each listed noun use the wide and the compact storage
//! layout, as candidates for the project-write prototypes
//! (docs/plans/2026-12-07-ams-project-write-branch-plan.md, stage 1).
//!
//! ```text
//! cargo run --release --example layout_census -- [--nouns PIPE,NOZZ,TEE] <db-or-dir>...
//! ```
//!
//! The layout is read off the format word (implicit word 10), as
//! `Transaction::layout_of` does. One JSON line per database that holds one of
//! the nouns: per noun and layout, the element count and the first elements
//! with their owner and member count. A last line totals every file. Files are
//! only read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::record::template::{NounTemplate, StorageLayout};
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use serde_json::{json, Value};

const SHOWN: usize = 8;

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

fn layout_name(layout: StorageLayout) -> &'static str {
    match layout {
        StorageLayout::Compact => "compact",
        StorageLayout::Wide => "wide",
    }
}

/// `noun -> layout -> (count, first elements)` of one database's newest session.
fn census(path: &PathBuf, nouns: &[u32]) -> Result<(u32, BTreeMap<String, BTreeMap<&'static str, (usize, Vec<Value>)>>), String> {
    let mut view = DbView::open_at(path, SessionSelector::Latest).map_err(|e| e.to_string())?;
    let records = IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let session = view.selected_session();
    let mut found: BTreeMap<String, BTreeMap<&'static str, (usize, Vec<Value>)>> = BTreeMap::new();
    let pages = view.pages_mut();
    for record in &records {
        let Ok(read) = read_element_record(pages, ext, &record.entry()) else { continue };
        let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else { continue };
        if !nouns.contains(&draft.noun_hash) {
            continue;
        }
        let format_word = draft.implicit().get(10).copied().unwrap_or(0);
        let layout = layout_name(NounTemplate::layout_from_format_word(format_word));
        let noun = db1_dehash(draft.noun_hash).unwrap_or_else(|| format!("#{}", draft.noun_hash));
        let slot = found.entry(noun).or_default().entry(layout).or_default();
        slot.0 += 1;
        if slot.1.len() < SHOWN {
            slot.1.push(json!({
                "refno": draft.refno.to_string(),
                "owner": draft.owner.to_string(),
                "members": draft.members().len(),
                "format_word": format!("{format_word:#010x}"),
            }));
        }
    }
    Ok((session, found))
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut nouns = ["PIPE", "NOZZ", "TEE"].map(String::from).to_vec();
    if let Some(at) = args.iter().position(|a| a == "--nouns") {
        if at + 1 < args.len() {
            nouns = args[at + 1].split(',').map(String::from).collect();
            args.drain(at..=at + 1);
        }
    }
    let inputs: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: layout_census [--nouns PIPE,NOZZ,TEE] <db-or-dir>...");
        std::process::exit(2);
    }
    let hashes: Vec<u32> = nouns.iter().map(|n| db1_hash(n)).collect();
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let mut totals: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let mut skipped = 0u64;
    for path in &files {
        match census(path, &hashes) {
            Ok((session, found)) => {
                if found.is_empty() {
                    continue;
                }
                let mut line = serde_json::Map::new();
                for (noun, layouts) in &found {
                    let mut by_layout = serde_json::Map::new();
                    for (layout, (count, first)) in layouts {
                        *totals.entry(noun.clone()).or_default().entry(layout).or_default() += count;
                        by_layout.insert((*layout).to_owned(), json!({"count": count, "first": first}));
                    }
                    line.insert(noun.clone(), Value::Object(by_layout));
                }
                println!("{}", json!({"path": path.display().to_string(), "session": session, "nouns": line}));
            }
            Err(_) => skipped += 1,
        }
    }
    println!("{}", json!({"path": "TOTAL", "files": files.len(), "skipped": skipped, "nouns": totals}));
}
