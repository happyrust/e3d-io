//! The explicit attribute stream of elements, by name and in record order,
//! at one or two sessions of a database.
//!
//! ```text
//! cargo run --release --example explicit_stream -- <db> changes <from> <to>
//! cargo run --release --example explicit_stream -- <db> show <session|latest> <w0/w1>...
//! cargo run --release --example explicit_stream -- <db> unnamed <session|latest> <NOUN> [limit]
//! ```
//!
//! * changes: every element whose record differs between the two sessions
//!   (DbView::diff_sessions), one JSON line each, with its stream before and
//!   after and the record words that differ (word index: before, after) when
//!   both records have the same length. A relocated record (same bytes) is
//!   skipped.
//! * show: the named elements at one session.
//! * unnamed: elements of one noun whose stream holds no NAME.
//!
//! A field prints as [name, type code, data words]. Files are only read.

use std::path::Path;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::session::{ChangeKind, DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use e3d_io::RefNo;
use serde_json::{json, Value};

fn name(hash: u32) -> String {
    db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

fn selector(text: &str) -> Result<SessionSelector, String> {
    if text == "latest" {
        return Ok(SessionSelector::Latest);
    }
    text.parse::<u32>()
        .map(SessionSelector::Exact)
        .map_err(|_| format!("not a session: {text}"))
}

fn refno(text: &str) -> Result<RefNo, String> {
    let (a, b) = text
        .trim_start_matches('=')
        .split_once('/')
        .ok_or_else(|| format!("not a refno: {text}"))?;
    let parse = |s: &str| s.parse::<u32>().map_err(|_| format!("not a refno: {text}"));
    Ok(RefNo::new(parse(a)?, parse(b)?))
}

fn stream(bytes: &[u8]) -> Value {
    match RecordDraft::from_record_bytes(bytes) {
        Ok(draft) => {
            let fields: Vec<Value> = draft
                .parse_explicit_fields()
                .into_iter()
                .map(|(hash, code, words)| json!([name(hash), code, words]))
                .collect();
            json!({ "noun": name(draft.noun_hash), "order": fields.iter().map(|f| f[0].clone()).collect::<Vec<_>>(), "fields": fields })
        }
        Err(why) => json!({ "unreadable": why.to_string() }),
    }
}

fn changes(path: &Path, from: SessionSelector, to: SessionSelector) -> Result<(), String> {
    let mut view = DbView::open(path).map_err(|e| e.to_string())?;
    let diff = view.diff_sessions(from, to).map_err(|e| e.to_string())?;
    for change in view.changed_elements(&diff) {
        let change = change.map_err(|e| e.to_string())?;
        if matches!(change.kind, ChangeKind::Modified { relocated_only: true }) {
            continue;
        }
        let side = |record: &Option<e3d_io::record::ElementRecordView>| {
            record.as_ref().map(|r| stream(&r.raw_bytes)).unwrap_or(Value::Null)
        };
        let words = match (&change.before, &change.after) {
            (Some(a), Some(b)) if a.raw_bytes.len() == b.raw_bytes.len() => {
                let word = |bytes: &[u8], i: usize| u32::from_be_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
                let differing: Vec<Value> = (0..a.raw_bytes.len() / 4)
                    .filter(|i| word(&a.raw_bytes, *i) != word(&b.raw_bytes, *i))
                    .map(|i| json!([i, word(&a.raw_bytes, i), word(&b.raw_bytes, i)]))
                    .collect();
                json!(differing)
            }
            (Some(a), Some(b)) => json!({ "lengths": [a.raw_bytes.len(), b.raw_bytes.len()] }),
            _ => Value::Null,
        };
        println!(
            "{}",
            json!({
                "refno": format!("{}/{}", change.refno.word0, change.refno.word1),
                "kind": change.kind.name(),
                "before": side(&change.before),
                "after": side(&change.after),
                "differing_words": words,
            })
        );
    }
    Ok(())
}

fn show(path: &Path, at: SessionSelector, targets: &[RefNo]) -> Result<(), String> {
    let mut view = DbView::open_at(path, at).map_err(|e| e.to_string())?;
    let session = view.selected_session();
    let ext = view.index_root().ext;
    for target in targets {
        let found = IndexCursor::new(&mut view).seek(*target).map_err(|e| e.to_string())?.found;
        let line = match found {
            None => json!({ "missing": true }),
            Some(record) => {
                let read = read_element_record(view.pages_mut(), ext, &record.entry()).map_err(|e| e.to_string())?;
                stream(&read.raw_bytes)
            }
        };
        let mut line = line;
        line["refno"] = json!(format!("{}/{}", target.word0, target.word1));
        line["session"] = json!(session);
        println!("{line}");
    }
    Ok(())
}

fn unnamed(path: &Path, at: SessionSelector, noun: &str, limit: usize) -> Result<(), String> {
    let mut view = DbView::open_at(path, at).map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let records = IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let (noun_hash, name_hash) = (db1_hash(noun), db1_hash("NAME"));
    let (mut of_noun, mut shown) = (0u64, 0usize);
    for record in &records {
        let Ok(read) = read_element_record(view.pages_mut(), ext, &record.entry()) else { continue };
        let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else { continue };
        if draft.noun_hash != noun_hash {
            continue;
        }
        of_noun += 1;
        if draft.parse_explicit_fields().iter().any(|(hash, _, _)| *hash == name_hash) {
            continue;
        }
        if shown < limit {
            let mut line = stream(&read.raw_bytes);
            line["refno"] = json!(format!("{}/{}", record.refno.word0, record.refno.word1));
            println!("{line}");
        }
        shown += 1;
    }
    println!("{}", json!({ "noun": noun, "elements": of_noun, "unnamed": shown }));
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let usage = "usage: explicit_stream <db> (changes <from> <to> | show <session> <w0/w1>... | unnamed <session> <NOUN> [limit])";
    let [db, mode, rest @ ..] = args else { return Err(usage.into()) };
    let path = Path::new(db);
    match (mode.as_str(), rest) {
        ("changes", [from, to]) => changes(path, selector(from)?, selector(to)?),
        ("show", [at, targets @ ..]) if !targets.is_empty() => {
            show(path, selector(at)?, &targets.iter().map(|t| refno(t)).collect::<Result<Vec<_>, _>>()?)
        }
        ("unnamed", [at, noun]) => unnamed(path, selector(at)?, noun, 20),
        ("unnamed", [at, noun, limit]) => unnamed(path, selector(at)?, noun, limit.parse().map_err(|_| usage.to_string())?),
        _ => Err(usage.into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(why) = run(&args) {
        eprintln!("{why}");
        std::process::exit(2);
    }
}
