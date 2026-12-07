//! Where `TYPEX` sits in a record's explicit attribute stream, by the engine
//! that created the element.
//!
//! Tests one hypothesis: `TYPEX` lands where it was set in time. An engine
//! that knows `TYPEX` sets it at creation, so it follows the chunk-2 seeded
//! prefix directly and comes before anything set later (`NAME` ...). An
//! element an older engine created had no `TYPEX`; one added on upgrade is
//! appended behind whatever the record already held.
//!
//! ```text
//! cargo run --release --example typex_position_census -- <db-or-dir>...
//! ```
//!
//! The creator of an element is the retained session that last inserted it
//! (`DbView::diff_steps` from the oldest retained session to the newest),
//! named by that session's `DBVRSN` tag (`none` for a session page without
//! one). The tag is the DABACON version, not the product's: E3D 3.1 itself
//! writes `2_35_23o`. An element already present
//! in the oldest retained session is credited to `pre:<tag>`: it may be older
//! than the chain, so its creator is not known.
//!
//! Positions, with `k` the number of leading fields that belong to the noun's
//! seeded prefix (the rule of `RecordDraft::seed_explicit_defaults`) and `t`
//! the index of `TYPEX` among `n` fields:
//!
//! * `after_prefix`: `t == k`, and something follows it;
//! * `last`: `t == n - 1`, and something unseeded precedes it;
//! * `only`: `t == k == n - 1`, which supports both readings;
//! * `middle`: neither; `in_prefix`: `t < k`.
//!
//! Each database prints one JSON line; a last line totals every file. Files
//! are only read.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::{typex_table_hash, RecordDraft};
use serde_json::{json, Value};

const TEMPLATES: [&str; 2] = [
    concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/desvir.dat"),
    concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/catvir.dat"),
];
const EXAMPLES_PER_CELL: usize = 3;

/// The hashes of a noun's seeded prefix, from the first template file that
/// knows the noun. `None` for a noun no template file knows.
struct Prefixes {
    providers: Vec<TemplateProvider>,
    cache: HashMap<u32, Option<Vec<u32>>>,
}

impl Prefixes {
    fn open() -> Self {
        let providers = TEMPLATES
            .iter()
            .filter_map(|path| TemplateProvider::open(path, None).ok())
            .collect();
        Self {
            providers,
            cache: HashMap::new(),
        }
    }

    fn of(&mut self, noun: u32) -> Option<&[u32]> {
        if !self.cache.contains_key(&noun) {
            let found = self.providers.iter_mut().find_map(|provider| {
                let template = provider.template_for(noun).ok().flatten()?;
                Some(
                    template
                        .defaults
                        .explicit
                        .iter()
                        .filter(|entry| {
                            template.attrs.iter().any(|attr| {
                                attr.hash == entry.hash
                                    && attr.wide.location.word_offset() == 0
                                    && attr.compact.flags & 2 == 0
                            })
                        })
                        .map(|entry| entry.hash)
                        .collect(),
                )
            });
            self.cache.insert(noun, found);
        }
        self.cache[&noun].as_deref()
    }
}

fn position(order: &[u32], typex: usize, prefix: &[u32]) -> &'static str {
    let k = order.iter().take_while(|hash| prefix.contains(hash)).count();
    let last = order.len() - 1;
    match typex {
        t if t < k => "in_prefix",
        t if t == k && t == last => "only",
        t if t == k => "after_prefix",
        t if t == last => "last",
        _ => "middle",
    }
}

fn name(hash: u32) -> String {
    e3d_attlib::db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

fn tag_of(tag: &Option<String>) -> String {
    tag.clone().unwrap_or_else(|| "none".to_owned())
}

#[derive(Default)]
struct Cells {
    /// (creator tag, position) -> count.
    counts: BTreeMap<(String, &'static str), u64>,
    /// The first few records of each cell.
    examples: BTreeMap<(String, &'static str), Vec<String>>,
}

impl Cells {
    fn add(&mut self, creator: &str, cell: &'static str, example: impl FnOnce() -> String) {
        let key = (creator.to_owned(), cell);
        *self.counts.entry(key.clone()).or_default() += 1;
        let shown = self.examples.entry(key).or_default();
        if shown.len() < EXAMPLES_PER_CELL {
            shown.push(example());
        }
    }

    fn merge(&mut self, other: &Cells, file: &str) {
        for (key, count) in &other.counts {
            *self.counts.entry(key.clone()).or_default() += count;
        }
        for (key, list) in &other.examples {
            let shown = self.examples.entry(key.clone()).or_default();
            for example in list {
                if shown.len() < EXAMPLES_PER_CELL {
                    shown.push(format!("{file} {example}"));
                }
            }
        }
    }

    fn to_json(&self) -> Value {
        let counts: Vec<Value> = self
            .counts
            .iter()
            .map(|((tag, cell), count)| json!([tag, cell, count]))
            .collect();
        let examples: BTreeMap<String, &Vec<String>> = self
            .examples
            .iter()
            .map(|((tag, cell), list)| (format!("{tag}/{cell}"), list))
            .collect();
        json!({ "counts": counts, "examples": examples })
    }
}

/// Creator tag by RefNo words.
type Creators = HashMap<(u32, u32), String>;

/// The engine tag of the session that last inserted each element, or
/// `pre:<tag>` of the oldest retained session for every other.
fn creators(view: &mut DbView) -> Result<(Creators, String), String> {
    let chain = view.walk_sessions().map_err(|e| e.to_string())?;
    let oldest = chain.last().ok_or("no session")?;
    let pre = format!("pre:{}", tag_of(&oldest.dabacon_version_tag));
    let steps = view
        .diff_steps(SessionSelector::Exact(oldest.sesno), SessionSelector::Latest)
        .map_err(|e| e.to_string())?;
    let mut out = HashMap::new();
    for step in &steps {
        let tag = tag_of(&step.to.dabacon_version_tag);
        for change in view.changed_elements(step) {
            let change = change.map_err(|e| e.to_string())?;
            if change.kind.is_inserted() {
                out.insert((change.refno.word0, change.refno.word1), tag.clone());
            }
        }
    }
    Ok((out, pre))
}

fn census(path: &Path, prefixes: &mut Prefixes, total: &mut Cells) {
    let started = Instant::now();
    let file = path.display().to_string();
    let skip = |why: String| println!("{}", json!({ "path": file, "skipped": why }));
    let Ok(mut view) = DbView::open(path) else {
        return skip("not a database".into());
    };
    let (created, pre) = match creators(&mut view) {
        Ok(found) => found,
        Err(why) => return skip(why),
    };
    let records = match IndexCursor::new(&mut view).walk().collect::<Result<Vec<_>, _>>() {
        Ok(records) => records,
        Err(why) => return skip(why.to_string()),
    };
    let sessions: BTreeMap<String, usize> = view
        .walk_sessions()
        .unwrap_or_default()
        .iter()
        .fold(BTreeMap::new(), |mut tags, session| {
            *tags.entry(tag_of(&session.dabacon_version_tag)).or_default() += 1;
            tags
        });
    let ext = view.index_root().ext;
    let pages = view.pages_mut();
    let typex = typex_table_hash();

    let mut cells = Cells::default();
    let (mut elements, mut with_typex, mut no_template) = (0u64, 0u64, 0u64);
    for record in &records {
        let Ok(read) = read_element_record(pages, ext, &record.entry()) else {
            continue;
        };
        let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else {
            continue;
        };
        elements += 1;
        let order: Vec<u32> = draft
            .parse_explicit_fields()
            .iter()
            .map(|(hash, _, _)| *hash)
            .collect();
        let Some(at) = order.iter().position(|hash| *hash == typex) else {
            continue;
        };
        with_typex += 1;
        let prefix = prefixes.of(draft.noun_hash).unwrap_or_else(|| {
            no_template += 1;
            &[]
        });
        let cell = position(&order, at, prefix);
        let key = (record.refno.word0, record.refno.word1);
        let creator = created.get(&key).unwrap_or(&pre);
        cells.add(creator, cell, || {
            let names: Vec<String> = order.iter().map(|hash| name(*hash)).collect();
            format!(
                "{} {} {creator} [{}]",
                record.refno,
                name(draft.noun_hash),
                names.join(" ")
            )
        });
    }
    total.merge(&cells, &file);
    let mut line = cells.to_json();
    line["path"] = json!(file);
    line["elements"] = json!(elements);
    line["typex_records"] = json!(with_typex);
    line["no_template"] = json!(no_template);
    line["session_tags"] = json!(sessions);
    line["seconds"] = json!(started.elapsed().as_secs_f64());
    println!("{line}");
}

/// Directory entries without an extension; a file that is not a database is
/// reported as skipped rather than guessed at by name.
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

fn main() {
    let inputs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if inputs.is_empty() {
        eprintln!("usage: typex_position_census <db-or-dir>...");
        std::process::exit(2);
    }
    let started = Instant::now();
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let mut prefixes = Prefixes::open();
    let mut total = Cells::default();
    for path in &files {
        census(path, &mut prefixes, &mut total);
    }
    let mut line = total.to_json();
    line["path"] = json!("TOTAL");
    line["files"] = json!(files.len());
    line["seconds"] = json!(started.elapsed().as_secs_f64());
    println!("{line}");
}

