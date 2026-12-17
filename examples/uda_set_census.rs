//! UDA-set census: how many elements across a tree of E3D databases carry a
//! storage-type-18 (`UDASTB`) explicit field with entries, and what those
//! entries look like.
//!
//! Evidence for `.kiro/specs/write-path-uda-set-merge`: the write path's
//! per-entry set merge needs to know whether real databases ever set the
//! field at all, and if so what the stored words are (count prefix? entry
//! order? value shape?). The explicit field line is self-describing
//! (`[hash][type_code<<16|words][data]`), so no templates are needed.
//!
//! ```text
//! cargo run --release --example uda_set_census -- <db-or-dir>...
//! ```
//!
//! Each database prints one JSON line: `{"path","elements","set_fields",
//! "entry_words","samples"}`. Non-database files are skipped; output order is
//! the sorted input order, so two runs are byte-identical.

use std::path::{Path, PathBuf};

use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::session::DbView;
use e3d_io::write::record::SET_TYPE_CODE;
use e3d_io::write::RecordDraft;

/// A database file is named `<stem>_<4 digits>` (e.g. `ams8000_0001`); the
/// same convention `session-tail-census` collects on.
fn is_db_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some((_, tail)) = name.rsplit_once('_') else {
        return false;
    };
    tail.len() == 4 && tail.bytes().all(|b| b.is_ascii_digit())
}

fn collect(inputs: &[PathBuf], out: &mut Vec<PathBuf>) {
    for input in inputs {
        if input.is_dir() {
            let mut children: Vec<PathBuf> = match std::fs::read_dir(input) {
                Ok(entries) => entries.filter_map(|entry| entry.ok().map(|e| e.path())).collect(),
                Err(_) => continue,
            };
            children.sort();
            collect(&children, out);
        } else if is_db_file(input) {
            out.push(input.clone());
        }
    }
}

fn populated_sets(draft: &RecordDraft) -> impl Iterator<Item = (u32, Vec<u32>)> {
    draft.parse_explicit_fields().into_iter().filter_map(|(hash, type_code, data)| {
        if type_code != SET_TYPE_CODE || data.is_empty() {
            return None;
        }
        Some((hash, data))
    })
}

fn census(path: &Path) {
    let Ok(mut view) = DbView::open(path) else {
        println!("{{\"path\":{:?},\"skipped\":\"not a database\"}}", path);
        return;
    };
    let entries: Vec<_> = match IndexCursor::new(&mut view)
        .walk()
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(entries) => entries,
        Err(error) => {
            println!("{{\"path\":{:?},\"skipped\":\"{error}\"}}", path);
            return;
        }
    };
    let ext = view.index_root().ext;
    let pages = view.pages_mut();

    let mut elements = 0u64;
    let mut set_fields = 0u64;
    let mut entry_words = 0u64;
    let mut samples: Vec<String> = Vec::new();
    for record in &entries {
        let Ok(view) = read_element_record(pages, ext, &record.entry()) else {
            continue;
        };
        let Ok(draft) = RecordDraft::from_record_bytes(&view.raw_bytes) else {
            continue;
        };
        elements += 1;
        for (hash, data) in populated_sets(&draft) {
            set_fields += 1;
            entry_words += data.len() as u64;
            if samples.len() < 4 {
                let shown: Vec<String> = data
                    .iter()
                    .take(12)
                    .map(|word| format!("0x{word:08X}"))
                    .collect();
                samples.push(format!(
                    "{} hash=0x{hash:08X} words=[{}]",
                    view.refno,
                    shown.join(",")
                ));
            }
        }
    }
    println!(
        "{{\"path\":{:?},\"elements\":{elements},\"set_fields\":{set_fields},\"entry_words\":{entry_words},\"samples\":{:?}}}",
        path, samples
    );
}

fn main() {
    let inputs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: uda_set_census <db-or-dir>...");
        std::process::exit(2);
    }
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    files.sort();
    files.dedup();
    for path in &files {
        census(path);
    }
}

#[test]
fn census_recognizes_a_stored_set_and_ignores_empty_and_unrelated_fields() {
    use e3d_io::RefNo;

    let mut draft = RecordDraft::new(
        RefNo::new(24_384, 47), e3d_attlib::db1_hash("ZONE"), RefNo::new(24_384, 1),
        vec![0; 13], Vec::new(), Vec::new(),
    ).unwrap();
    let hash = e3d_attlib::db1_hash("UDASTB");
    let records = vec![2, 3, 41, 7, 4, 42, 8, 9];
    draft.set_explicit_words(hash, SET_TYPE_CODE, records.clone());
    draft.set_explicit_words(2, SET_TYPE_CODE, vec![]);
    draft.set_explicit_words(3, 18, vec![3, 41, 7]);
    let stored = RecordDraft::from_record_bytes(&draft.encode(1, 0, 0).bytes).unwrap();
    assert_eq!(populated_sets(&stored).collect::<Vec<_>>(), vec![(hash, records)]);
}
