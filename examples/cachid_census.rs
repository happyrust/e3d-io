//! When E3D changes an element's `CACHID`, read off the sessions of real
//! databases.
//!
//! ```text
//! cargo run --release --example cachid_census -- <db-or-dir>...
//! ```
//!
//! The oldest retained session of each file is read whole into a map of
//! every element's noun, owner and `CACHID` value. Each retained session is
//! then applied as one step (`DbView::diff_steps`), so an element the step
//! did not touch still has its owner and value from the map.
//!
//! A carrier is an element whose noun's template lists `CACHID`, or whose
//! record holds it. In each step, every carrier gets one event when the
//! step touched it or anything under it. The event says what the step did
//! to its `CACHID` (`outcome`) and lists the descendants the step
//! touched, with their depth below the carrier and whether this carrier is
//! the nearest one above them:
//!
//! * `plus_one`: the value went from `n` to `n + 1`;
//! * `jump`: it went to another value;
//! * `set`, `cleared`: it appeared on, or left, an element that was
//!   there before;
//! * `quiet`: it stayed; `absent`: the carrier has none before or after.
//!
//! A carrier the step deleted gets no event. One the step inserted goes to
//! `created`, by the value it was born with and whether anything was inserted
//! under it in the same step. A carrier whose value
//! changed with nothing under it touched is listed in `own_only_events`
//! with the other elements its step touched. `carrier_tally` counts every
//! event by reach: `nearest` when the carrier is the nearest carrier above
//! some touched descendant, `far_only` when a nearer carrier sits between it
//! and every touched descendant, `own_only` when only its own record changed.
//! `set_values` counts the value each `set` gave.
//!
//! A touched descendant is classed as `inserted`, `deleted`, `relocated`
//! (copied, same bytes), or, when it was rewritten, by what changed:
//! `owner` (moved), `members` (member list only), `attrs` (its own
//! attributes), `cachid_only`, or `same_content`.
//!
//! Tallies are keyed by the DABACON version tag of the session that made
//! the step (`2_35_23o` and the like for E3D, `e3dio001` for e3d-io), so a
//! writer that does not maintain `CACHID` shows apart.
//! Each file prints one JSON line, and a last line
//! totals the tallies over every file. Files are only read.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use e3d_attlib::{db1_dehash, db1_hash};
use e3d_io::index::IndexCursor;
use e3d_io::record::read_element_record;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::{ChangeKind, DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use serde_json::{json, Value};

const TEMPLATES: [&str; 2] = [
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/schema/e3d31/binaries/desvir.dat"
    ),
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/schema/e3d31/binaries/catvir.dat"
    ),
];
/// Owner chains in the corpus are a dozen deep at most; this only stops a
/// cycle in a damaged file.
const MAX_DEPTH: usize = 64;
const EVENTS_PER_OUTCOME: usize = 60;
const DESCENDANTS_SHOWN: usize = 8;
const OWN_ONLY_SHOWN: usize = 200;

type Key = (u32, u32);

#[derive(Clone, Copy)]
struct Elem {
    noun: u32,
    owner: Key,
    cachid: Option<u32>,
}

struct Parsed {
    elem: Elem,
    draft: RecordDraft,
}

/// What one step did to one element.
struct Touch {
    key: Key,
    noun: u32,
    class: &'static str,
    parts: Vec<String>,
    /// Owners to walk up from: the new one and, for a move, the old one.
    owners: Vec<Key>,
    cachid: (Option<u32>, Option<u32>),
}

/// The descendants one carrier had touched in one step, as indices into the
/// step's touches with depth and nearest flag, and the carrier's own touch.
#[derive(Default)]
struct Event {
    descendants: Vec<(usize, usize, bool)>,
    own: Option<usize>,
}

/// (session tag, carrier noun, descendant noun, change, depth, nearest) -> outcome counts.
type DescendantTally =
    BTreeMap<(String, String, String, String, usize, bool), BTreeMap<String, u64>>;
/// (session tag, carrier noun, own change or reach) -> outcome counts.
type CarrierTally = BTreeMap<(String, String, String), BTreeMap<String, u64>>;
/// (session tag, noun, value) -> count.
type ValueTally = BTreeMap<(String, String, Option<u32>), u64>;
/// (session tag, noun, inserted with something under it, value it was born with)
/// -> count.
type CreatedTally = BTreeMap<(String, String, bool, Option<u32>), u64>;
/// Elements, elements with a value, template lists it, min, max.
type NounRow = (u64, u64, bool, Option<u32>, Option<u32>);

#[derive(Default)]
struct Tallies {
    descendant: DescendantTally,
    own: CarrierTally,
    created: CreatedTally,
    carrier: CarrierTally,
    set_values: ValueTally,
}

impl Tallies {
    fn merge(&mut self, other: &Tallies) {
        for (key, counts) in &other.descendant {
            let into = self.descendant.entry(key.clone()).or_default();
            for (outcome, n) in counts {
                *into.entry(outcome.clone()).or_default() += n;
            }
        }
        for (key, counts) in &other.own {
            let into = self.own.entry(key.clone()).or_default();
            for (outcome, n) in counts {
                *into.entry(outcome.clone()).or_default() += n;
            }
        }
        for (key, counts) in &other.carrier {
            let into = self.carrier.entry(key.clone()).or_default();
            for (outcome, n) in counts {
                *into.entry(outcome.clone()).or_default() += n;
            }
        }
        for (key, n) in &other.set_values {
            *self.set_values.entry(key.clone()).or_default() += n;
        }
        for (key, n) in &other.created {
            *self.created.entry(key.clone()).or_default() += n;
        }
    }

    fn to_json(&self) -> Value {
        let descendant: Vec<Value> = self
            .descendant
            .iter()
            .map(
                |((writer, carrier, noun, change, depth, nearest), counts)| {
                    json!([writer, carrier, noun, change, depth, nearest, counts])
                },
            )
            .collect();
        let own: Vec<Value> = self
            .own
            .iter()
            .map(|((writer, noun, change), counts)| json!([writer, noun, change, counts]))
            .collect();
        let created: Vec<Value> = self
            .created
            .iter()
            .map(|((writer, noun, under, value), n)| json!([writer, noun, under, value, n]))
            .collect();
        json!({
            "descendant_tally": descendant,
            "own_only_tally": own,
            "created_tally": created,
        "carrier_tally": self.carrier.iter().map(|((tag, noun, reach), counts)| json!([tag, noun, reach, counts])).collect::<Vec<_>>(),
        "set_values": self.set_values.iter().map(|((tag, noun, value), n)| json!([tag, noun, value, n])).collect::<Vec<_>>(),
        })
    }
}

struct Census {
    cachid: u32,
    providers: Vec<TemplateProvider>,
    template_carries: HashMap<u32, bool>,
    type_codes: BTreeSet<u16>,
}

impl Census {
    fn open() -> Self {
        Self {
            cachid: db1_hash("CACHID"),
            providers: TEMPLATES
                .iter()
                .filter_map(|path| TemplateProvider::open(path, None).ok())
                .collect(),
            template_carries: HashMap::new(),
            type_codes: BTreeSet::new(),
        }
    }

    fn template_carries(&mut self, noun: u32) -> bool {
        let cachid = self.cachid;
        let providers = &mut self.providers;
        *self.template_carries.entry(noun).or_insert_with(|| {
            providers
                .iter_mut()
                .find_map(|provider| provider.template_for(noun).ok().flatten())
                .is_some_and(|template| template.attrs.iter().any(|attr| attr.hash == cachid))
        })
    }

    fn carries(&mut self, elem: &Elem) -> bool {
        elem.cachid.is_some() || self.template_carries(elem.noun)
    }

    fn parse(&mut self, bytes: &[u8]) -> Option<Parsed> {
        let draft = RecordDraft::from_record_bytes(bytes).ok()?;
        let mut cachid = None;
        for (hash, code, data) in draft.parse_explicit_fields() {
            if hash == self.cachid {
                self.type_codes.insert(code);
                cachid = data.first().copied();
            }
        }
        let elem = Elem {
            noun: draft.noun_hash,
            owner: (draft.owner.word0, draft.owner.word1),
            cachid,
        };
        Some(Parsed { elem, draft })
    }

    /// What a rewrite changed in a record, `CACHID` apart.
    fn parts(&self, before: &RecordDraft, after: &RecordDraft) -> Vec<String> {
        let mut out = Vec::new();
        if before.owner != after.owner {
            out.push("owner".to_owned());
        }
        if before.members() != after.members() {
            out.push("members".to_owned());
        }
        let fields = |draft: &RecordDraft| {
            let mut map: BTreeMap<u32, Vec<(u16, Vec<u32>)>> = BTreeMap::new();
            for (hash, code, data) in draft.parse_explicit_fields() {
                map.entry(hash).or_default().push((code, data));
            }
            map
        };
        let (old, new) = (fields(before), fields(after));
        let hashes: BTreeSet<u32> = old.keys().chain(new.keys()).copied().collect();
        let mut explicit_differs = false;
        for hash in hashes {
            if old.get(&hash) != new.get(&hash) {
                explicit_differs = true;
                if hash != self.cachid {
                    out.push(format!("explicit:{}", name(hash)));
                }
            }
        }
        let own_differs = !before.own_content_eq(after);
        if own_differs && !explicit_differs && before.owner == after.owner {
            out.push("implicit".to_owned());
        }
        out
    }
}

fn name(hash: u32) -> String {
    db1_dehash(hash).unwrap_or_else(|| format!("#{hash}"))
}

fn text(key: Key) -> String {
    format!("{}/{}", key.0, key.1)
}

fn classify(parts: &[String], cachid_changed: bool) -> &'static str {
    if parts.iter().any(|part| part == "owner") {
        "owner"
    } else if parts.is_empty() && cachid_changed {
        "cachid_only"
    } else if parts.is_empty() {
        "same_content"
    } else if parts == ["members"] {
        "members"
    } else {
        "attrs"
    }
}

fn outcome(before: Option<u32>, after: Option<u32>) -> &'static str {
    match (before, after) {
        (Some(a), Some(b)) if b == a.wrapping_add(1) => "plus_one",
        (Some(a), Some(b)) if a == b => "quiet",
        (Some(_), Some(_)) => "jump",
        (None, Some(_)) => "set",
        (Some(_), None) => "cleared",
        (None, None) => "absent",
    }
}

/// The carriers above `start` (itself included), nearest first, with their
/// depth: 1 for `start`.
fn carriers_above(
    state: &HashMap<Key, Elem>,
    census: &mut Census,
    start: Key,
) -> Vec<(Key, usize)> {
    let mut out = Vec::new();
    let mut at = start;
    for depth in 1..=MAX_DEPTH {
        let Some(elem) = state.get(&at) else { break };
        if census.carries(elem) {
            out.push((at, depth));
        }
        if elem.owner == at || elem.owner == (0, 0) {
            break;
        }
        at = elem.owner;
    }
    out
}

fn read_state(path: &Path, sesno: u32, census: &mut Census) -> Result<HashMap<Key, Elem>, String> {
    let mut view =
        DbView::open_at(path, SessionSelector::Exact(sesno)).map_err(|e| e.to_string())?;
    let records = IndexCursor::new(&mut view)
        .walk()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let ext = view.index_root().ext;
    let pages = view.pages_mut();
    let mut state = HashMap::with_capacity(records.len());
    for record in &records {
        let Ok(read) = read_element_record(pages, ext, &record.entry()) else {
            continue;
        };
        if let Some(parsed) = census.parse(&read.raw_bytes) {
            state.insert((record.refno.word0, record.refno.word1), parsed.elem);
        }
    }
    Ok(state)
}

#[derive(Default)]
struct FileOut {
    tallies: Tallies,
    events: BTreeMap<String, Vec<Value>>,
    outcomes: BTreeMap<(String, &'static str), u64>,
    created: Vec<Value>,
    own_only: Vec<Value>,
    unreadable: u64,
}

impl FileOut {
    fn keep(&mut self, outcome: String, event: Value) {
        let list = self.events.entry(outcome).or_default();
        if list.len() < EVENTS_PER_OUTCOME {
            list.push(event);
        }
    }
}

fn touch_of(
    census: &mut Census,
    kind: ChangeKind,
    key: Key,
    before: Option<Parsed>,
    after: Option<Parsed>,
) -> Option<Touch> {
    let any = after.as_ref().or(before.as_ref())?;
    let noun = any.elem.noun;
    let cachid = (
        before.as_ref().and_then(|p| p.elem.cachid),
        after.as_ref().and_then(|p| p.elem.cachid),
    );
    let mut owners = Vec::new();
    for parsed in [&after, &before].into_iter().flatten() {
        if !owners.contains(&parsed.elem.owner) {
            owners.push(parsed.elem.owner);
        }
    }
    let (class, parts) = match (kind, &before, &after) {
        (ChangeKind::Inserted, ..) => ("inserted", Vec::new()),
        (ChangeKind::Deleted, ..) => ("deleted", Vec::new()),
        (
            ChangeKind::Modified {
                relocated_only: true,
            },
            ..,
        ) => ("relocated", Vec::new()),
        (ChangeKind::Modified { .. }, Some(b), Some(a)) => {
            let parts = census.parts(&b.draft, &a.draft);
            (classify(&parts, cachid.0 != cachid.1), parts)
        }
        (ChangeKind::Modified { .. }, ..) => return None,
    };
    Some(Touch {
        key,
        noun,
        class,
        parts,
        owners,
        cachid,
    })
}

fn census_file(path: &Path, census: &mut Census, total: &mut Tallies) {
    let started = Instant::now();
    let file = path.display().to_string();
    let skip = |why: String| println!("{}", json!({ "path": file, "skipped": why }));
    let Ok(mut view) = DbView::open(path) else {
        return skip("not a database".into());
    };
    let chain = match view.walk_sessions() {
        Ok(chain) => chain,
        Err(why) => return skip(why.to_string()),
    };
    let Some(oldest) = chain.last().map(|session| session.sesno) else {
        return skip("no session".into());
    };
    let mut state = match read_state(path, oldest, census) {
        Ok(state) => state,
        Err(why) => return skip(why),
    };
    let steps = match view.diff_steps(SessionSelector::Exact(oldest), SessionSelector::Latest) {
        Ok(steps) => steps,
        Err(why) => return skip(why.to_string()),
    };

    let mut out = FileOut::default();
    let mut writers: BTreeMap<String, u64> = BTreeMap::new();
    for step in &steps {
        let writer = step.to.dabacon_version_tag.as_deref().unwrap_or("untagged");
        *writers.entry(writer.to_owned()).or_default() += 1;
        let db_max_before = state.values().filter_map(|elem| elem.cachid).max();

        let mut touches = Vec::new();
        for change in view.changed_elements(step) {
            let Ok(change) = change else {
                out.unreadable += 1;
                continue;
            };
            let key = (change.refno.word0, change.refno.word1);
            let before = change
                .before
                .as_ref()
                .and_then(|r| census.parse(&r.raw_bytes));
            let after = change
                .after
                .as_ref()
                .and_then(|r| census.parse(&r.raw_bytes));
            if let Some(parsed) = &after {
                state.insert(key, parsed.elem);
            } else if let Some(parsed) = &before {
                state.entry(key).or_insert(parsed.elem);
            }
            match touch_of(census, change.kind, key, before, after) {
                Some(touch) => touches.push(touch),
                None => out.unreadable += 1,
            }
        }

        let mut events: BTreeMap<Key, Event> = BTreeMap::new();
        for (index, touch) in touches.iter().enumerate() {
            if state
                .get(&touch.key)
                .is_some_and(|elem| census.carries(elem))
                || touch.cachid != (None, None)
            {
                events.entry(touch.key).or_default().own = Some(index);
            }
            let mut seen: BTreeMap<Key, (usize, bool)> = BTreeMap::new();
            for owner in &touch.owners {
                for (rank, (carrier, depth)) in carriers_above(&state, census, *owner)
                    .into_iter()
                    .enumerate()
                {
                    let entry = seen.entry(carrier).or_insert((depth, rank == 0));
                    entry.0 = entry.0.min(depth);
                    entry.1 |= rank == 0;
                }
            }
            for (carrier, (depth, nearest)) in seen {
                events
                    .entry(carrier)
                    .or_default()
                    .descendants
                    .push((index, depth, nearest));
            }
        }

        for (carrier, event) in &events {
            let own = event.own.map(|index| &touches[index]);
            let Some(elem) = state.get(carrier).copied() else {
                continue;
            };
            let noun = name(elem.noun);
            match own.map(|touch| touch.class) {
                Some("deleted") => continue,
                Some("inserted") => {
                    let value = elem.cachid;
                    *out.tallies
                        .created
                        .entry((
                            writer.to_owned(),
                            noun.clone(),
                            !event.descendants.is_empty(),
                            value,
                        ))
                        .or_default() += 1;
                    if out.created.len() < EVENTS_PER_OUTCOME {
                        out.created.push(json!({
                            "session": step.to.sesno,
                            "refno": text(*carrier),
                            "noun": noun,
                            "cachid": elem.cachid,
                            "db_max_before": db_max_before,
                            "descendants_inserted": event.descendants.len(),
                        }));
                    }
                    continue;
                }
                _ => {}
            }
            let (before, after) = own.map_or((elem.cachid, elem.cachid), |touch| touch.cachid);
            let result = outcome(before, after);
            *out.outcomes.entry((writer.to_owned(), result)).or_default() += 1;
            let reach = if event.descendants.iter().any(|d| d.2) {
                "nearest"
            } else if event.descendants.is_empty() {
                "own_only"
            } else {
                "far_only"
            };
            *out.tallies
                .carrier
                .entry((writer.to_owned(), noun.clone(), reach.to_owned()))
                .or_default()
                .entry(result.to_owned())
                .or_default() += 1;
            if result == "set" {
                *out.tallies
                    .set_values
                    .entry((writer.to_owned(), noun.clone(), after))
                    .or_default() += 1;
            }
            for &(index, depth, nearest) in &event.descendants {
                let touch = &touches[index];
                let key = (
                    writer.to_owned(),
                    noun.clone(),
                    name(touch.noun),
                    touch.class.to_owned(),
                    depth,
                    nearest,
                );
                *out.tallies
                    .descendant
                    .entry(key)
                    .or_default()
                    .entry(result.to_owned())
                    .or_default() += 1;
            }
            if event.descendants.is_empty() {
                if let Some(touch) = own {
                    let change = if touch.parts.is_empty() {
                        touch.class.to_owned()
                    } else {
                        touch.parts.join("+")
                    };
                    let key = (writer.to_owned(), noun.clone(), change);
                    *out.tallies
                        .own
                        .entry(key)
                        .or_default()
                        .entry(result.to_owned())
                        .or_default() += 1;
                    if out.own_only.len() < OWN_ONLY_SHOWN && before != after {
                        let others: Vec<Value> = touches
                            .iter()
                            .filter(|other| other.key != *carrier)
                            .take(DESCENDANTS_SHOWN)
                            .map(|other| {
                                json!([text(other.key), name(other.noun), other.class, other.parts])
                            })
                            .collect();
                        out.own_only.push(json!({
                            "from": step.from.sesno,
                            "to": step.to.sesno,
                            "refno": text(*carrier),
                            "noun": noun,
                            "cachid": [before, after],
                            "change": touch.class,
                            "parts": touch.parts,
                            "step_touches": touches.len(),
                            "others": others,
                        }));
                    }
                }
            }
            let shown: Vec<Value> = event
                .descendants
                .iter()
                .take(DESCENDANTS_SHOWN)
                .map(|&(index, depth, nearest)| {
                    let touch = &touches[index];
                    json!({
                        "refno": text(touch.key),
                        "noun": name(touch.noun),
                        "depth": depth,
                        "nearest": nearest,
                        "change": touch.class,
                        "parts": touch.parts,
                    })
                })
                .collect();
            out.keep(
                format!("{result}:{reach}"),
                json!({
                    "from": step.from.sesno,
                    "to": step.to.sesno,
                    "writer": writer,
                    "refno": text(*carrier),
                    "noun": noun,
                    "cachid": [before, after],
                    "db_max_before": db_max_before,
                    "own": own.map(|touch| json!({ "change": touch.class, "parts": touch.parts })),
                    "descendants_total": event.descendants.len(),
                    "nearest_total": event.descendants.iter().filter(|d| d.2).count(),
                    "descendants": shown,
                }),
            );
        }

        for touch in &touches {
            if touch.class == "deleted" {
                state.remove(&touch.key);
            }
        }
    }

    total.merge(&out.tallies);
    let mut line = out.tallies.to_json();
    line["path"] = json!(file);
    line["sessions"] = json!(chain.len());
    line["oldest"] = json!(oldest);
    line["latest"] = json!(chain.first().map(|session| session.sesno));
    line["steps_by_writer"] = json!(writers);
    line["outcomes"] = json!(out
        .outcomes
        .iter()
        .map(|((writer, result), n)| json!([writer, result, n]))
        .collect::<Vec<_>>());
    line["events"] = json!(out.events);
    line["created"] = json!(out.created);
    line["own_only_events"] = json!(out.own_only);
    line["values"] = values(&state, census);
    line["unreadable"] = json!(out.unreadable);
    line["seconds"] = json!(started.elapsed().as_secs_f64());
    println!("{line}");
}

/// The latest state's `CACHID` values: per noun, and how often one value
/// is shared by several elements.
fn values(state: &HashMap<Key, Elem>, census: &mut Census) -> Value {
    let mut by_noun: BTreeMap<String, NounRow> = BTreeMap::new();
    let mut shared: BTreeMap<u32, u64> = BTreeMap::new();
    for elem in state.values() {
        let template = census.template_carries(elem.noun);
        if !template && elem.cachid.is_none() {
            continue;
        }
        let row = by_noun
            .entry(name(elem.noun))
            .or_insert((0, 0, template, None, None));
        row.0 += 1;
        if let Some(value) = elem.cachid {
            row.1 += 1;
            row.3 = Some(row.3.map_or(value, |min| min.min(value)));
            row.4 = Some(row.4.map_or(value, |max| max.max(value)));
            *shared.entry(value).or_default() += 1;
        }
    }
    let mut common: Vec<(u32, u64)> = shared.iter().map(|(v, n)| (*v, *n)).collect();
    common.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    common.truncate(8);
    json!({
        "by_noun": by_noun
            .iter()
            .map(|(noun, (n, valued, template, min, max))| json!({
                "noun": noun, "elements": n, "with_cachid": valued,
                "template_lists_it": template, "min": min, "max": max,
            }))
            .collect::<Vec<_>>(),
        "distinct_values": shared.len(),
        "values_held_by_several": shared.values().filter(|n| **n > 1).count(),
        "most_common": common,
        "type_codes": census.type_codes,
    })
}

/// Directory entries without an extension, recursively; a file that is not
/// a database is reported as skipped.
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
        eprintln!("usage: cachid_census <db-or-dir>...");
        std::process::exit(2);
    }
    let started = Instant::now();
    let mut files = Vec::new();
    collect(&inputs, &mut files);
    let mut census = Census::open();
    let mut total = Tallies::default();
    for path in &files {
        census_file(path, &mut census, &mut total);
    }
    let mut line = total.to_json();
    line["path"] = json!("TOTAL");
    line["files"] = json!(files.len());
    line["cachid_hash"] = json!(census.cachid);
    line["seconds"] = json!(started.elapsed().as_secs_f64());
    println!("{line}");
}
