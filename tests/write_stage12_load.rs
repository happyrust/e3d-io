//! The element stream (`docs/dump-format.md`): `e3d-write load` and
//! `e3d-descriptor dump` against new databases `write::create` makes.
//!
//! - Random trees (up to 2 000 elements; names, references to elements before
//!   and after, reference lists, member order; some refnos given, some
//!   minted) load and dump back as the stream said, 256 cases.
//! - A stream that breaks a rule is refused whole and the file keeps its
//!   bytes.
//! - A real database (`TES023`) dumped, loaded into a new database of the
//!   same number and dumped again gives the same stream.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Command;

use common::write_fixture::TES023;
use common::DESVIR;
use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::dump::dump_session;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{
    create_database, load_stream, CreateRequest, ElementStream, LoadErrorKind, LoadOptions, SessionClock, SessionRequest,
    Transaction,
};
use e3d_io::{ReadOnlyEngine, RefNo};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

const WRITE_EXE: &str = env!("CARGO_BIN_EXE_e3d-write");
const DESCRIPTOR_EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");
const ATTLIB: &str = common::ATTLIB;

fn clock() -> SessionClock {
    let at = SessionDate { year: 2026, month: 12, day: 7, hour: 10, minute: 0, second: 0, millisecond: 0 };
    SessionClock::fixed(at, at)
}

/// A new, empty DESI database of `dbno` at `path`.
fn new_database(path: &Path, dbno: u32) -> RefNo {
    let request = CreateRequest {
        db_type: "DESI",
        dbno,
        page_size: PageSize::from_header_words(512).unwrap(),
        format: 1,
        sub_type: 0,
        user: "e3dio",
        creation_info: "e3dio at 10:00:00 on Mon, 7  Dec 2026 using tests with e3d-io",
        created: clock(),
        initial_elements: clock(),
    };
    create_database(path, &request).unwrap().world
}

fn word0(dbno: u32, extent: u32) -> u32 {
    (dbno & 0x1FFF) | (((dbno & 0x3E000) | extent) << 13)
}

fn sha256(path: &Path) -> String {
    Sha256::digest(std::fs::read(path).unwrap()).iter().map(|b| format!("{b:02X}")).collect()
}

fn provider() -> TemplateProvider {
    TemplateProvider::open(DESVIR, None).unwrap()
}

/// Load `text` into `path` through the library, under `policy`, and commit.
fn load_text(path: &Path, text: &str, policy: SpatialPolicy) -> Vec<RefNo> {
    let stream = ElementStream::parse(text).unwrap();
    let mut templates = provider();
    let mut tx = Transaction::open(path, &mut templates).unwrap().with_spatial(policy);
    let loaded = load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap();
    tx.commit(&SessionRequest { user: "e3dio", comment: "load", clock: Some(clock()) }).unwrap();
    loaded.refnos
}

fn dump_text(path: &Path) -> String {
    let mut engine = ReadOnlyEngine::open(path).unwrap();
    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let mut templates = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let mut out = Vec::new();
    let summary = dump_session(&mut engine, &attlib, &mut templates, None, &mut out).unwrap();
    assert_eq!(summary.unreachable, 0, "every element hangs off the WORL");
    String::from_utf8(out).unwrap()
}

// ---- random trees -----------------------------------------------------------

#[derive(Debug, Clone)]
struct Node {
    noun: &'static str,
    /// Index of the owner, `None` for the WORL.
    owner: Option<usize>,
    refno: Option<RefNo>,
    name: Option<String>,
    attrs: Vec<(&'static str, Value)>,
    references: Vec<usize>,
}

/// An attribute value as the generator means it: a plain text, or a
/// reference to another node.
#[derive(Debug, Clone)]
enum Value {
    Text(String),
    Ref(usize),
}

/// Which noun may sit under which: `(noun, owner nouns)`.
const SHAPE: [(&str, &[&str]); 7] = [
    ("SITE", &[]),
    ("ZONE", &["SITE"]),
    ("EQUI", &["ZONE"]),
    ("BOX", &["EQUI"]),
    ("PIPE", &["ZONE"]),
    ("BRAN", &["PIPE"]),
    ("GROU", &["SITE"]),
];

const DBNO: u32 = 4321;

fn tree(rolls: &[(u8, u32, u32, u8)]) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    for (i, &(kind, pick, value, flags)) in rolls.iter().enumerate() {
        let (mut noun, owners) = SHAPE[kind as usize % SHAPE.len()];
        let candidates: Vec<usize> = (0..nodes.len()).filter(|&n| owners.contains(&nodes[n].noun)).collect();
        let owner = if owners.is_empty() || candidates.is_empty() {
            noun = "SITE";
            None
        } else {
            Some(candidates[pick as usize % candidates.len()])
        };
        let refno = (flags % 3 == 0).then(|| RefNo::new(word0(DBNO, 2), 100 + 3 * i as u32));
        let name = (flags & 4 != 0).then(|| format!("/N{i}"));
        let mut attrs = Vec::new();
        if flags & 8 != 0 && !matches!(noun, "BOX") {
            attrs.push(("DESC", Value::Text(format!("d{i} {value}"))));
        }
        match noun {
            "EQUI" => attrs.push(("POS", Value::Text(format!("{} {} {}", value % 9000 + 1, value % 7000 + 2, value % 5000 + 3)))),
            "BOX" => {
                attrs.push(("XLEN", Value::Text(format!("{}", value % 4000 + 1))));
                attrs.push(("YLEN", Value::Text(format!("{}.5", value % 300 + 1))));
            }
            "BRAN" => {
                attrs.push(("HREF", Value::Ref(value as usize % rolls.len())));
                if flags & 16 != 0 {
                    attrs.push(("TREF", Value::Ref((value as usize / 7) % rolls.len())));
                }
            }
            _ => {}
        }
        let references = if noun == "GROU" {
            let mut refs: Vec<usize> = (0..(flags % 4) as usize).map(|k| (value as usize + k * 13) % rolls.len()).collect();
            refs.dedup();
            refs.sort_unstable();
            refs.dedup();
            refs
        } else {
            Vec::new()
        };
        nodes.push(Node { noun, owner, refno, name, attrs, references });
    }
    // A reference to a GROU's own node or to nothing in particular is fine;
    // the reference may point anywhere in the stream, before or after.
    nodes
}

/// How the stream names node `n`: by refno, name or id, picked by `how`.
fn naming(nodes: &[Node], n: usize, how: u32) -> String {
    match how % 3 {
        0 if nodes[n].refno.is_some() => format!("={}", nodes[n].refno.unwrap()),
        1 if nodes[n].name.is_some() => nodes[n].name.clone().unwrap(),
        _ => format!("@e{n}"),
    }
}

fn stream_text(nodes: &[Node]) -> String {
    let mut out = String::from("{\"e3dio_dump\": 1}\n");
    for (i, node) in nodes.iter().enumerate() {
        let mut line = serde_json::Map::new();
        line.insert("id".into(), format!("e{i}").into());
        if let Some(refno) = node.refno {
            line.insert("refno".into(), refno.to_string().into());
        }
        line.insert("noun".into(), node.noun.into());
        let owner = match node.owner {
            None => "/*".to_string(),
            Some(o) => naming(nodes, o, i as u32),
        };
        line.insert("owner".into(), owner.into());
        if let Some(name) = &node.name {
            line.insert("name".into(), name.clone().into());
        }
        if !node.attrs.is_empty() {
            let mut attrs = serde_json::Map::new();
            for (k, (attr, value)) in node.attrs.iter().enumerate() {
                let text = match value {
                    Value::Text(text) => text.clone(),
                    Value::Ref(target) => naming(nodes, *target, (i + k) as u32),
                };
                attrs.insert((*attr).into(), text.into());
            }
            line.insert("attrs".into(), attrs.into());
        }
        if !node.references.is_empty() {
            let refs: Vec<serde_json::Value> = node.references.iter().map(|&r| naming(nodes, r, (i + r) as u32).into()).collect();
            line.insert("references".into(), refs.into());
        }
        out.push_str(&serde_json::Value::Object(line).to_string());
        out.push('\n');
    }
    out
}

/// What a dumped stream says, by refno: noun, owner, name, attributes and
/// references, plus each owner's members in order.
/// `(noun, owner, name, attributes, references)`.
type Said = (String, RefNo, Option<String>, BTreeMap<String, String>, Vec<RefNo>);

#[derive(Debug, PartialEq)]
struct Shape {
    elements: BTreeMap<RefNo, Said>,
    members: BTreeMap<RefNo, Vec<RefNo>>,
}

fn refno_of(text: &str, world: RefNo) -> RefNo {
    if text == "/*" {
        return world;
    }
    let (a, b) = text.trim_start_matches('=').split_once('/').unwrap();
    RefNo::new(a.parse().unwrap(), b.parse::<i32>().unwrap() as u32)
}

fn dumped_shape(dump: &str, world: RefNo) -> Shape {
    let mut shape = Shape { elements: BTreeMap::new(), members: BTreeMap::new() };
    for line in dump.lines().skip(1) {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        let refno = refno_of(value["refno"].as_str().unwrap(), world);
        let owner = refno_of(value["owner"].as_str().unwrap(), world);
        let attrs = value
            .get("attrs")
            .and_then(|a| a.as_object())
            .map(|a| a.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect())
            .unwrap_or_default();
        let references = value
            .get("references")
            .and_then(|r| r.as_array())
            .map(|r| r.iter().map(|t| refno_of(t.as_str().unwrap(), world)).collect())
            .unwrap_or_default();
        let name = value.get("name").and_then(|n| n.as_str()).map(str::to_string);
        shape.members.entry(owner).or_default().push(refno);
        shape.elements.insert(refno, (value["noun"].as_str().unwrap().to_string(), owner, name, attrs, references));
    }
    shape
}

fn expected_shape(nodes: &[Node], refnos: &[RefNo], world: RefNo) -> Shape {
    let mut shape = Shape { elements: BTreeMap::new(), members: BTreeMap::new() };
    for (i, node) in nodes.iter().enumerate() {
        let owner = node.owner.map_or(world, |o| refnos[o]);
        let attrs = node
            .attrs
            .iter()
            .map(|(attr, value)| {
                let text = match value {
                    Value::Text(text) => text.clone(),
                    Value::Ref(target) => format!("={}", refnos[*target]),
                };
                (attr.to_string(), text)
            })
            .collect();
        let references = node.references.iter().map(|&r| refnos[r]).collect();
        shape.members.entry(owner).or_default().push(refnos[i]);
        shape.elements.insert(refnos[i], (node.noun.to_string(), owner, node.name.clone(), attrs, references));
    }
    // The GROUs' members are references, not children: they are no owner's.
    shape
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_random_tree_loads_and_dumps_back_as_the_stream_said(
        rolls in proptest::collection::vec((any::<u8>(), any::<u32>(), 0u32..1_000_000, any::<u8>()), 1..=2000)
    ) {
        let nodes = tree(&rolls);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree_0001");
        let world = new_database(&path, DBNO);
        let refnos = load_text(&path, &stream_text(&nodes), SpatialPolicy::Off);
        for (node, refno) in nodes.iter().zip(&refnos) {
            if let Some(given) = node.refno {
                prop_assert_eq!(*refno, given, "a given refno is used as it is");
            }
        }
        let dump = dump_text(&path);
        prop_assert_eq!(dumped_shape(&dump, world), expected_shape(&nodes, &refnos, world));
        prop_assert_eq!(ReadOnlyEngine::open(&path).unwrap().session().sesno, 3, "one load is one session");
    }
}

/// Minted refnos step over every given one, wherever in the stream it comes.
/// Which extent a minted refno lands in on a new database is not asserted:
/// E3D opens a new extent there, and that rule is still being measured.
#[test]
fn minted_refnos_never_take_a_given_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mint_0001");
    let world = new_database(&path, 77);
    let primary = world.word0;
    let text = format!(
        "{{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\"}}\n\
         {{\"id\": \"b\", \"noun\": \"SITE\", \"owner\": \"/*\"}}\n\
         {{\"refno\": \"{primary}/2\", \"noun\": \"SITE\", \"owner\": \"/*\"}}\n\
         {{\"refno\": \"{primary}/3\", \"noun\": \"SITE\", \"owner\": \"/*\"}}\n"
    );
    let refnos = load_text(&path, &text, SpatialPolicy::Require);
    assert_eq!(refnos[2], RefNo::new(primary, 2));
    assert_eq!(refnos[3], RefNo::new(primary, 3));
    assert!(refnos[0] != refnos[2] && refnos[0] != refnos[3] && refnos[1] != refnos[2] && refnos[1] != refnos[3], "{refnos:?}");
}

// ---- refusals ---------------------------------------------------------------

fn run_load(path: &Path, stream: &str, extra: &[&str]) -> std::process::Output {
    let file = path.with_extension("jsonl");
    std::fs::write(&file, stream).unwrap();
    Command::new(WRITE_EXE).args(["load", "--db"]).arg(path).arg("--dump").arg(&file).args(extra).output().unwrap()
}

/// Good lines and then one that breaks a rule: nothing is written.
#[test]
fn a_stream_that_breaks_a_rule_is_refused_whole_and_the_file_keeps_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refuse_0001");
    let world = new_database(&path, 88);
    let good: String = (0..100).map(|i| format!("{{\"id\": \"s{i}\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/S{i}\"}}\n")).collect();
    let before = sha256(&path);
    let cases: Vec<(String, &str)> = vec![
        ("{\"id\": \"z\", \"noun\": \"ZONE\", \"owner\": \"@late\"}\n{\"id\": \"late\", \"noun\": \"SITE\", \"owner\": \"/*\"}".into(), "come before"),
        ("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/S3\"}".into(), "/S3"),
        ("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/**\"}".into(), "database's already"),
        ("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"NOSUCH\": \"1\"}}".into(), "NOSUCH"),
        ("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"DESC\": \"\"}}".into(), "DESC"),
        (format!("{{\"refno\": \"{}\", \"noun\": \"SITE\", \"owner\": \"/*\"}}", world), "already an element"),
        ("{\"refno\": \"16192/5\", \"noun\": \"SITE\", \"owner\": \"/*\"}".into(), "belongs to database 8000"),
        ("{\"id\": \"x\", \"noun\": \"NOSUCHNOUN\", \"owner\": \"/*\"}".into(), "template"),
        ("{\"id\": \"x\", \"noun\": \"ZONE\", \"owner\": \"=9999/9\"}".into(), "neither in the stream nor in the database"),
        ("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"DESC\": 3}}".into(), "attrs.DESC"),
    ];
    for (bad, says) in cases {
        let output = run_load(&path, &format!("{good}{bad}\n"), &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{bad}: loaded?\n{}", String::from_utf8_lossy(&output.stdout));
        assert!(stderr.contains(says), "{bad}: the refusal should say {says:?}: {stderr}");
        assert!(stderr.contains("line "), "{bad}: the refusal names the line: {stderr}");
        assert_eq!(sha256(&path), before, "{bad}: the file changed");
    }
    // The good lines alone load, through the CLI, as one session.
    let output = run_load(&path, &good, &["--spatial", "off"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(ReadOnlyEngine::open(&path).unwrap().session().sesno, 3);
}

#[test]
fn refusal_kinds_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kinds_0001");
    let world = new_database(&path, 89);
    let kind = |text: &str| {
        let stream = ElementStream::parse(text).unwrap();
        let mut templates = provider();
        let mut tx = Transaction::open(&path, &mut templates).unwrap();
        load_stream(&mut tx, &stream, &LoadOptions::default()).unwrap_err().kind
    };
    assert_eq!(kind(&format!("{{\"refno\": \"{world}\", \"noun\": \"SITE\", \"owner\": \"/*\"}}")), LoadErrorKind::Refno);
    assert_eq!(kind("{\"refno\": \"16192/5\", \"noun\": \"SITE\", \"owner\": \"/*\"}"), LoadErrorKind::Refno);
    assert_eq!(kind("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/*\"}"), LoadErrorKind::Duplicate);
    assert_eq!(kind("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/NOBODY\"}"), LoadErrorKind::Unresolved);
    assert_eq!(kind("{\"id\": \"x\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"NOSUCH\": \"1\"}}"), LoadErrorKind::Refused);
}

// ---- a real database --------------------------------------------------------

/// `TES023` (DBNO 1035, `FORMAT 0`): dump, create a database of the same
/// number, load the stream with its refnos, dump again. The streams agree
/// line for line after the header.
#[test]
fn a_real_database_dumps_loads_and_dumps_the_same_stream() {
    if common::missing(&[TES023]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("tes023.jsonl");
    let output = Command::new(DESCRIPTOR_EXE).args(["dump", "--db", TES023, "--out"]).arg(&first).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    eprintln!("{}", String::from_utf8_lossy(&output.stderr).trim());
    let dumped = std::fs::read_to_string(&first).unwrap();
    let lines = dumped.lines().count() - 1;
    assert!(lines > 200, "TES023 holds a few hundred elements, dumped {lines}");

    let copy = dir.path().join("tes1035_0001");
    let made = Command::new(WRITE_EXE).args(["create", "--db"]).arg(&copy).args(["--dbno", "1035"]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let loaded = Command::new(WRITE_EXE).args(["load", "--db"]).arg(&copy).arg("--dump").arg(&first).args(["--spatial", "require"]).output().unwrap();
    assert!(loaded.status.success(), "{}", String::from_utf8_lossy(&loaded.stderr));
    eprintln!("{}", String::from_utf8_lossy(&loaded.stdout).trim());

    // Every extent the given refnos fill has its page-1 entry past its highest
    // word1, and NXTBKT is past every bucket in use: E3D's next session
    // claims a listed bucket instead of opening one over these elements (AF-60).
    let bytes = std::fs::read(&copy).unwrap();
    let page1 = e3d_io::meta::bucket::BucketTable::parse(&bytes[2048..4096]).unwrap();
    let primary = ReadOnlyEngine::open(&copy).unwrap().descriptor().primary_extent_ref;
    let mut maxima: BTreeMap<u32, u32> = BTreeMap::new();
    for (r, _, _) in ReadOnlyEngine::open(&copy).unwrap().indexed_refnos().unwrap() {
        if r.word0 != primary {
            let max = maxima.entry(r.word0).or_default();
            *max = (*max).max(r.word1);
        }
    }
    assert!(!maxima.is_empty());
    for (word0, max) in &maxima {
        let counter = page1.next_word1(*word0).unwrap_or_else(|| panic!("extent {word0} has no page-1 entry"));
        assert!(counter > *max, "extent {word0}: counter {counter} is not past {max}");
    }
    let nxtbkt = u32::from_be_bytes(bytes[48..52].try_into().unwrap());
    assert!(maxima.keys().all(|w| (w >> 13) & 0x1FFF < nxtbkt), "NXTBKT {nxtbkt} is past every bucket in use");
    let second = dir.path().join("again.jsonl");
    let again = Command::new(DESCRIPTOR_EXE).args(["dump", "--db"]).arg(&copy).arg("--out").arg(&second).output().unwrap();
    assert!(again.status.success(), "{}", String::from_utf8_lossy(&again.stderr));
    let redumped = std::fs::read_to_string(&second).unwrap();
    let body = |text: &str| text.lines().skip(1).map(str::to_string).collect::<Vec<_>>();
    let (a, b) = (body(&dumped), body(&redumped));
    let differ: Vec<(usize, &String, &String)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x, y)).take(5).collect();
    assert!(differ.is_empty() && a.len() == b.len(), "{} vs {} lines; first differences: {differ:#?}", a.len(), b.len());
    let names: HashMap<_, _> = a.iter().filter(|l| l.contains("\"name\"")).map(|l| (l.clone(), ())).collect();
    eprintln!("TES023: {} elements, {} named, round trip identical", a.len(), names.len());
}
