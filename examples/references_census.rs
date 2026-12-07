//! Which reference tables, reference-array tables and group nouns a database
//! holds at its newest session, as candidates for the references parity cases.
//!
//! ```text
//! cargo run --release --example references_census -- [--nouns GROU,GPWL] <db-or-dir>...
//! ```
//!
//! For one database: one JSON line per named table (entry count, the first
//! entries with the nouns of target and referrer), then one line per listed noun
//! (default `GROU`, `GPWL`, `GPSET`, `GPITEM`) with its elements, owners, member
//! counts and explicit attribute names. For several: one summary line per
//! database that holds a table or one of the nouns. Files are only read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::index::{IndexCursor, ReferenceTable};
use e3d_io::record::read_element_record;
use e3d_io::refno::RefNo;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use serde_json::{json, Value};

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

fn census(path: &PathBuf, nouns: &[String], detail: bool) -> Result<Value, String> {
    let mut view = DbView::open_at(path, SessionSelector::Latest).map_err(|e| e.to_string())?;
    let records = IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let mut drafts: BTreeMap<RefNo, RecordDraft> = BTreeMap::new();
    {
        let pages = view.pages_mut();
        for record in &records {
            let Ok(read) = read_element_record(pages, ext, &record.entry()) else { continue };
            let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else { continue };
            drafts.insert(draft.refno, draft);
        }
    }
    let noun_of = |r: RefNo| drafts.get(&r).map_or_else(|| "?".to_owned(), |d| name(d.noun_hash));

    let mut tables = Vec::new();
    let hashes: Vec<u32> = view.tables().iter().map(|t| t.name_hash).collect();
    for hash in hashes {
        let table_name = name(hash);
        if ["TYPEX", "NAME", "CLAIM", "SPAMAP"].contains(&table_name.as_str()) {
            continue;
        }
        let Ok(mut table) = ReferenceTable::open(&mut view, hash) else {
            tables.push(json!({"table": table_name, "error": "not a reference table"}));
            continue;
        };
        let mut count = 0usize;
        let mut same_db = 0usize;
        let mut first = Vec::new();
        for entry in table.iter() {
            let Ok(entry) = entry else { break };
            count += 1;
            let local = drafts.contains_key(&entry.target);
            if local {
                same_db += 1;
            }
            if first.len() < 6 && (local || first.len() < 3) {
                first.push((entry.target, entry.referrer));
            }
        }
        let first: Vec<_> = first
            .into_iter()
            .map(|(t, r)| format!("{t}({}) <- {r}({})", noun_of(t), noun_of(r)))
            .collect();
        tables.push(json!({"table": table_name, "entries": count, "same_db_targets": same_db, "first": first}));
    }

    let mut groups = Vec::new();
    for noun in nouns {
        let hash = db1_hash(noun);
        let found: Vec<_> = drafts
            .values()
            .filter(|d| d.noun_hash == hash)
            .map(|d| {
                let explicit: Vec<String> = d
                    .parse_explicit_fields()
                    .iter()
                    .map(|f| if detail { format!("{}:{:#x}:{:?}", name(f.0), f.1, f.2) } else { name(f.0) })
                    .collect();
                let members: Vec<String> = d.members().iter().take(6).map(|m| format!("{m}({})", noun_of(*m))).collect();
                json!({
                    "refno": d.refno.to_string(),
                    "owner": format!("{}({})", d.owner, noun_of(d.owner)),
                    "member_count": d.members().len(),
                    "members": members,
                    "explicit": explicit,
                    "implicit": if detail { json!(d.implicit()) } else { Value::Null },
                })
            })
            .collect();
        if !found.is_empty() || detail {
            let shown = if detail { std::env::var("CENSUS_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(12) } else { 3 };
            groups.push(json!({"noun": noun, "count": found.len(), "elements": found.iter().take(shown).collect::<Vec<_>>()}));
        }
    }
    let mut histogram: BTreeMap<String, usize> = BTreeMap::new();
    if detail {
        for draft in drafts.values() {
            *histogram.entry(name(draft.noun_hash)).or_default() += 1;
        }
    }
    Ok(json!({"path": path.display().to_string(), "session": view.selected_session(), "elements": drafts.len(), "tables": tables, "nouns": groups, "histogram": histogram}))
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut nouns = ["GROU", "GPWL", "GPSET", "GPITEM"].map(String::from).to_vec();
    if let Some(at) = args.iter().position(|a| a == "--nouns") {
        if at + 1 < args.len() {
            nouns = args[at + 1].split(',').map(String::from).collect();
            args.drain(at..=at + 1);
        }
    }
    let inputs: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: references_census [--nouns GROU,GPWL] <db-or-dir>...");
        std::process::exit(2);
    }
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let detail = files.len() == 1;
    let mut skipped = 0u64;
    for path in &files {
        match census(path, &nouns, detail) {
            Ok(value) => {
                let interesting = !value["tables"].as_array().is_none_or(Vec::is_empty) || !value["nouns"].as_array().is_none_or(Vec::is_empty);
                if detail || interesting {
                    println!("{value}");
                }
            }
            Err(error) => {
                if detail {
                    eprintln!("{}: {error}", path.display());
                }
                skipped += 1
            }
        }
    }
    println!("{}", json!({"path": "TOTAL", "files": files.len(), "skipped": skipped}));
}
