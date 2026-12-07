//! Read-only probe: the implicit region of elements, word by word, with the
//! design template's attribute at each word.
//!
//! `cargo run --example implicit_words -- <db> <session|latest> <w0/w1>...`

use std::collections::BTreeMap;
use std::path::Path;

use e3d_attlib::db1_dehash;
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use e3d_io::RefNo;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, db, at, refnos @ ..] = args.as_slice() else {
        return Err("usage: implicit_words <db> <session|latest> <w0/w1>...".into());
    };
    let at = if at == "latest" { SessionSelector::Latest } else { SessionSelector::Exact(at.parse().map_err(|e| format!("{e}"))?) };
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries");
    let mut templates = TemplateProvider::open(pack.join("desvir.dat"), Some(0x000B_0692)).map_err(|e| e.to_string())?;
    let mut view = DbView::open_at(db, at).map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    for text in refnos {
        let (w0, w1) = text.split_once('/').ok_or("refno is w0/w1")?;
        let refno = RefNo::new(w0.parse().map_err(|e| format!("{e}"))?, w1.parse().map_err(|e| format!("{e}"))?);
        let Some(record) = IndexCursor::new(&mut view).seek(refno).map_err(|e| e.to_string())?.found else {
            println!("{text}: not found");
            continue;
        };
        let read = read_element_record(view.pages_mut(), ext, &record.entry()).map_err(|e| e.to_string())?;
        let draft = RecordDraft::from_record_bytes(&read.raw_bytes).map_err(|e| e.to_string())?;
        let mut names: BTreeMap<usize, String> = BTreeMap::new();
        if let Some(template) = templates.template_for(draft.noun_hash).map_err(|e| e.to_string())? {
            for attr in &template.attrs {
                let offset = attr.wide.location.word_offset() as usize;
                if offset != 0 {
                    let name = db1_dehash(attr.hash).unwrap_or_else(|| format!("#{}", attr.hash));
                    let label = match attr.wide.location.bool_bit_index() {
                        Some(bit) => format!("{name}@{bit}"),
                        None => name,
                    };
                    names.entry(offset).and_modify(|all| { all.push('|'); all.push_str(&label) }).or_insert(label);
                }
            }
        }
        let words: Vec<String> = draft
            .implicit()
            .iter()
            .enumerate()
            .map(|(index, word)| match names.get(&index) {
                Some(name) => format!("{index}:{name}={word}"),
                None => format!("{index}={word}"),
            })
            .collect();
        println!("{text}: {}", words.join(" "));
    }
    Ok(())
}
