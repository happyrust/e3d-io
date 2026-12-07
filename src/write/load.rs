//! The element stream (`docs/dump-format.md`): reading it, checking it, and
//! loading it into a database as one session through [`Transaction`].
//!
//! A stream is JSON Lines: an optional header line `{"e3dio_dump": 1, …}`,
//! then one element per line. [`ElementStream::parse`] reads it and holds it
//! to what can be checked without the database (fields, duplicates, an owner
//! named before it appears). [`load_stream`] writes it in two passes: every
//! element is inserted in stream order first (noun, owner, name, refno), then
//! every element's attributes, box and references are set, so that a
//! reference may name an element later in the stream. Any refusal leaves the
//! transaction uncommitted, so the database is not touched.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::batch::{set_attr, take_aabb, take_attrs, AttrInput, ElementRef};
use super::transaction::{MemberPosition, Transaction, TransactionError};
use crate::record::descriptor::StorageShape;
use crate::refno::RefNo;

/// The format version a header states and this reader reads.
pub const STREAM_VERSION: u64 = 1;

/// Attributes a stream may not set: `NAME` is the `name` field, and the write
/// path keeps `TYPEX`, `CACHID` and `SPAMAP` itself. `UNIPAR` is derived from
/// `DESP` by default, or written explicitly after `DESP` when a source element
/// carries non-`NONE` dimension units.
pub const RESERVED_ATTRIBUTES: [&str; 4] = ["NAME", "TYPEX", "CACHID", "SPAMAP"];

/// The optional first line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamHeader {
    pub db_type: Option<String>,
    pub dbno: Option<u32>,
    pub session: Option<u32>,
    pub source: Option<String>,
    pub user: Option<String>,
    pub comment: Option<String>,
}

/// One inline explicit UDA carried by an element line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamUda {
    pub hash: u32,
    pub type_code: u16,
    pub value: StreamUdaValue,
}

/// Payload of a [`StreamUda`]: decoded text for text UDAs (`0x3C00` / `0x2800`)
/// or raw stored data words otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamUdaValue {
    Text(String),
    RawWords(Vec<u32>),
}

/// One fallback SPAMAP entry carried by a dumped element line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamSpamapEntry {
    pub k: u32,
    pub aabb: [f64; 6],
    pub flags: u32,
}

/// One element line.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamElement {
    /// 1-based line of the file.
    pub line: usize,
    pub id: Option<String>,
    pub refno: Option<RefNo>,
    /// Upper case.
    pub noun: String,
    pub owner: ElementRef,
    pub name: Option<String>,
    pub attrs: Vec<AttrInput>,
    pub udas: Vec<StreamUda>,
    pub aabb: Option<[f64; 6]>,
    pub spamap: Option<Vec<StreamSpamapEntry>>,
    pub references: Vec<ElementRef>,
}

/// A whole stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ElementStream {
    pub header: Option<StreamHeader>,
    pub elements: Vec<StreamElement>,
}

/// What kind of refusal a [`LoadError`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadErrorKind {
    /// Not JSON, not an object, a header out of place or of another version.
    Syntax,
    /// A field missing, of the wrong shape, or not a field of the format.
    Field,
    /// An `id`, `refno` or `name` given twice, or a name the database has.
    Duplicate,
    /// An owner that is an element of the stream named before it appears.
    OwnerOrder,
    /// An element the stream names that is neither in it nor in the database.
    Unresolved,
    /// A given refno the database has or that is not the database's.
    Refno,
    /// The transaction refused the element or one of its attributes.
    Refused,
}

/// Why a stream was not loaded, at which line.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct LoadError {
    pub line: usize,
    pub kind: LoadErrorKind,
    pub message: String,
}

impl LoadError {
    fn new(line: usize, kind: LoadErrorKind, message: impl Into<String>) -> Self {
        Self { line, kind, message: message.into() }
    }
}

/// How [`load_stream`] treats the stream's refnos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadOptions {
    /// Mint every element a new refno, treating a stream `refno` only as a
    /// name the stream's own `=w0/w1` references use: a migration into a
    /// database of another `dbno`.
    pub renumber: bool,
}

/// What [`load_stream`] did: the refno each element of the stream got, in
/// stream order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loaded {
    pub refnos: Vec<RefNo>,
}

impl ElementStream {
    /// Read a stream and check what needs no database: every field, unique
    /// `id`s, `refno`s and `name`s, and an owner from the stream appearing
    /// before its members.
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        let text = text.trim_start_matches('\u{feff}');
        let mut stream = ElementStream::default();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut refnos: HashMap<RefNo, usize> = HashMap::new();
        let mut names: HashMap<String, usize> = HashMap::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            if raw.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(raw)
                .map_err(|e| LoadError::new(line, LoadErrorKind::Syntax, format!("not JSON: {e}")))?;
            let Value::Object(mut object) = value else {
                return Err(LoadError::new(line, LoadErrorKind::Syntax, "a line is one JSON object"));
            };
            if object.contains_key("e3dio_dump") {
                if stream.header.is_some() || !stream.elements.is_empty() {
                    return Err(LoadError::new(line, LoadErrorKind::Syntax, "the header is the first line only"));
                }
                stream.header = Some(parse_header(&mut object).map_err(|m| LoadError::new(line, LoadErrorKind::Syntax, m))?);
                continue;
            }
            let element = parse_element(line, &mut object).map_err(|m| LoadError::new(line, LoadErrorKind::Field, m))?;
            let duplicate = |what: &str, earlier: usize| {
                LoadError::new(line, LoadErrorKind::Duplicate, format!("{what} is line {earlier}'s already"))
            };
            if let Some(id) = &element.id {
                if let Some(earlier) = ids.insert(id.clone(), line) {
                    return Err(duplicate(&format!("id {id:?}"), earlier));
                }
            }
            if let Some(refno) = element.refno {
                if let Some(earlier) = refnos.insert(refno, line) {
                    return Err(duplicate(&format!("refno {refno}"), earlier));
                }
            }
            if let Some(name) = &element.name {
                if let Some(earlier) = names.insert(name.clone(), line) {
                    return Err(duplicate(&format!("name {name}"), earlier));
                }
            }
            stream.elements.push(element);
        }
        // An owner from the stream must come first. Checked once every line is
        // known, so that an owner named before it appears is told apart from
        // one the stream does not have (which the database may).
        for element in &stream.elements {
            let owner_line = match &element.owner {
                ElementRef::Id(id) => Some(*ids.get(id).ok_or_else(|| {
                    LoadError::new(element.line, LoadErrorKind::Unresolved, format!("owner @{id}: no line has id {id:?}"))
                })?),
                ElementRef::RefNo(refno) => refnos.get(refno).copied(),
                ElementRef::Name(name) if name == "/*" => None,
                ElementRef::Name(name) => names.get(name).copied(),
            };
            if let Some(owner_line) = owner_line {
                if owner_line >= element.line {
                    return Err(LoadError::new(
                        element.line,
                        LoadErrorKind::OwnerOrder,
                        format!("owner {} is line {owner_line}, which must come before its members", element.owner),
                    ));
                }
            }
        }
        Ok(stream)
    }
}

fn parse_header(object: &mut Map<String, Value>) -> Result<StreamHeader, String> {
    match object.remove("e3dio_dump") {
        Some(Value::Number(version)) if version.as_u64() == Some(STREAM_VERSION) => {}
        Some(other) => return Err(format!("e3dio_dump {other}: this reader reads version {STREAM_VERSION}")),
        None => unreachable!("checked by the caller"),
    }
    let text = |object: &mut Map<String, Value>, key: &str| match object.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(other) => Err(format!("header {key:?} must be a string, not {other}")),
    };
    let number = |object: &mut Map<String, Value>, key: &str| match object.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()).map(Some).ok_or_else(|| format!("header {key:?} {n} is not a u32")),
        Some(other) => Err(format!("header {key:?} must be a number, not {other}")),
    };
    let header = StreamHeader {
        db_type: text(object, "db_type")?,
        dbno: number(object, "dbno")?,
        session: number(object, "session")?,
        source: text(object, "source")?,
        user: text(object, "user")?,
        comment: text(object, "comment")?,
    };
    if let Some(stray) = object.keys().next() {
        return Err(format!("unknown header field {stray:?}"));
    }
    Ok(header)
}

fn string(object: &mut Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match object.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(other) => Err(format!("{key:?} must be a string, not {other}")),
    }
}

fn element_ref(text: &str, what: &str) -> Result<ElementRef, String> {
    ElementRef::parse(text).map_err(|reason| format!("{what}: {reason}"))
}

fn parse_element(line: usize, object: &mut Map<String, Value>) -> Result<StreamElement, String> {
    let id = string(object, "id")?;
    if id.as_deref() == Some("") {
        return Err("\"id\" is empty".to_string());
    }
    let refno = match string(object, "refno")? {
        None => None,
        Some(text) => match element_ref(&text, "\"refno\"")? {
            ElementRef::RefNo(refno) => Some(refno),
            _ => return Err(format!("\"refno\": {text:?} is not w0/w1")),
        },
    };
    if id.is_none() && refno.is_none() {
        return Err("an element needs an \"id\" or a \"refno\"".to_string());
    }
    let noun = string(object, "noun")?.ok_or("\"noun\" is required")?.trim().to_ascii_uppercase();
    if noun == "WORL" || noun == "MNUM" {
        return Err(format!("{noun} is in every database already; a stream does not carry it"));
    }
    let owner = element_ref(&string(object, "owner")?.ok_or("\"owner\" is required")?, "\"owner\"")?;
    let name = string(object, "name")?;
    if let Some(name) = &name {
        if !name.starts_with('/') || name.len() < 2 {
            return Err(format!("\"name\" {name:?} is not /NAME"));
        }
    }
    let attrs = take_attrs(object)?;
    for attr in &attrs {
        if RESERVED_ATTRIBUTES.iter().any(|reserved| attr.name.eq_ignore_ascii_case(reserved)) {
            return Err(format!("attrs.{}: not set by a stream ({})", attr.name, match attr.name.to_ascii_uppercase().as_str() {
                "NAME" => "use \"name\"",
                _ => "the write path keeps it",
            }));
        }
    }
    let aabb = take_aabb(object)?;
    let spamap = take_spamap(object)?;
    let udas = take_udas(object)?;
    let references = match object.remove("references") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .into_iter()
            .enumerate()
            .map(|(i, item)| match item {
                Value::String(text) => element_ref(&text, &format!("references[{i}]")),
                other => Err(format!("references[{i}] must be a string, not {other}")),
            })
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(format!("\"references\" must be an array, not {other}")),
    };
    if let Some(stray) = object.keys().next() {
        return Err(format!("unknown field {stray:?}"));
    }
    Ok(StreamElement { line, id, refno, noun, owner, name, attrs, udas, aabb, spamap, references })
}

fn take_spamap(object: &mut Map<String, Value>) -> Result<Option<Vec<StreamSpamapEntry>>, String> {
    let items = match object.remove("spamap") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(items)) => items,
        Some(other) => return Err(format!("\"spamap\" must be an array, not {other}")),
    };
    let mut out = Vec::with_capacity(items.len());
    let mut seen_k = HashSet::with_capacity(items.len());
    for (i, item) in items.into_iter().enumerate() {
        let Value::Object(mut obj) = item else {
            return Err(format!("spamap[{i}] must be an object"));
        };
        let k = obj
            .remove("k")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("spamap[{i}].k must be a u32"))?;
        if !seen_k.insert(k) {
            return Err(format!("spamap[{i}]: duplicate k={k}"));
        }
        let Some(aabb) = take_aabb(&mut obj).map_err(|e| format!("spamap[{i}].{e}"))? else {
            return Err(format!("spamap[{i}].aabb is required"));
        };
        let flags = obj
            .remove("flags")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("spamap[{i}].flags must be a u32"))?;
        if let Some(stray) = obj.keys().next() {
            return Err(format!("spamap[{i}]: unknown field {stray:?}"));
        }
        out.push(StreamSpamapEntry { k, aabb, flags });
    }
    Ok(Some(out))
}

fn take_udas(object: &mut Map<String, Value>) -> Result<Vec<StreamUda>, String> {
    let items = match object.remove("udas") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(other) => return Err(format!("\"udas\" must be an array, not {other}")),
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.into_iter().enumerate() {
        let Value::Object(mut obj) = item else {
            return Err(format!("udas[{i}] must be an object"));
        };
        let hash = obj
            .remove("hash")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("udas[{i}].hash must be a u32"))?;
        if hash <= crate::record::explicit::UDA_HASH_THRESHOLD {
            return Err(format!("udas[{i}].hash {hash:#x} is not a UDA hash"));
        }
        let type_code = obj
            .remove("type")
            .and_then(|v| v.as_u64())
            .and_then(|v| u16::try_from(v).ok())
            .ok_or_else(|| format!("udas[{i}].type must be a u16"))?;
        if crate::record::hunk::is_hunk_type(type_code >> 10) {
            return Err(format!("udas[{i}].type {type_code:#x} is a hunk type, not inline"));
        }
        let value = match (obj.remove("text"), obj.remove("words")) {
            (Some(Value::String(text)), None) => {
                if !matches!(type_code, 0x3C00 | 0x2800) {
                    return Err(format!(
                        "udas[{i}]: \"text\" requires type 0x3C00 or 0x2800, got {type_code:#x}"
                    ));
                }
                StreamUdaValue::Text(text)
            }
            (None, Some(Value::Array(raw))) => {
                let mut words = Vec::with_capacity(raw.len());
                for (j, w) in raw.into_iter().enumerate() {
                    let word = w
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or_else(|| format!("udas[{i}].words[{j}] must be a u32"))?;
                    words.push(word);
                }
                StreamUdaValue::RawWords(words)
            }
            _ => return Err(format!("udas[{i}] needs either \"text\" or \"words\"")),
        };
        if let Some(stray) = obj.keys().next() {
            return Err(format!("udas[{i}]: unknown field {stray:?}"));
        }
        out.push(StreamUda { hash, type_code, value });
    }
    Ok(out)
}

/// Load `stream` into `tx`: the two passes of the module docs. On `Ok` the
/// batch is ready to commit; on `Err` it must be dropped, which writes nothing.
pub fn load_stream(tx: &mut Transaction<'_>, stream: &ElementStream, options: &LoadOptions) -> Result<Loaded, LoadError> {
    let refused = |line: usize, what: String, e: TransactionError| {
        let kind = match e {
            TransactionError::RefnoTaken { .. } | TransactionError::ForeignRefno { .. } => LoadErrorKind::Refno,
            _ => LoadErrorKind::Refused,
        };
        LoadError::new(line, kind, format!("{what}: {e}"))
    };
    let world = tx
        .world()
        .map_err(|e| refused(0, "reading the WORL".into(), e))?
        .ok_or_else(|| LoadError::new(0, LoadErrorKind::Unresolved, "the database indexes no WORL"))?;

    // Names a stream gives must be free in the database too.
    for element in &stream.elements {
        if let Some(name) = &element.name {
            if tx.find_by_name(name).map_err(|e| refused(element.line, format!("looking up {name}"), e))?.is_some() {
                return Err(LoadError::new(element.line, LoadErrorKind::Duplicate, format!("name {name} is the database's already")));
            }
        }
    }
    // Given refnos are taken out of minting before anything is minted.
    if !options.renumber {
        for element in &stream.elements {
            if let Some(refno) = element.refno {
                tx.reserve_refno(refno).map_err(|e| refused(element.line, format!("refno {refno}"), e))?;
            }
        }
    }

    let mut by_id: HashMap<&str, RefNo> = HashMap::new();
    let mut by_refno: HashMap<RefNo, RefNo> = HashMap::new();
    let mut by_name: HashMap<&str, RefNo> = HashMap::new();
    let in_stream: HashSet<RefNo> = stream.elements.iter().filter_map(|e| e.refno).collect();
    let mut loaded = Loaded { refnos: Vec::with_capacity(stream.elements.len()) };

    // Pass 1: every element, in stream order.
    for element in &stream.elements {
        let later = || LoadError::new(element.line, LoadErrorKind::OwnerOrder, format!("owner {} does not come before its members", element.owner));
        let owner = match &element.owner {
            ElementRef::Id(id) => *by_id.get(id.as_str()).ok_or_else(later)?,
            ElementRef::RefNo(refno) if in_stream.contains(refno) => *by_refno.get(refno).ok_or_else(later)?,
            ElementRef::RefNo(refno) => {
                if !tx.contains(*refno).map_err(|e| refused(element.line, format!("owner ={refno}"), e))? {
                    return Err(LoadError::new(element.line, LoadErrorKind::Unresolved, format!("owner ={refno} is neither in the stream nor in the database")));
                }
                *refno
            }
            ElementRef::Name(name) if name == "/*" => world,
            ElementRef::Name(name) => match by_name.get(name.as_str()) {
                Some(refno) => *refno,
                None => tx
                    .find_by_name(name)
                    .map_err(|e| refused(element.line, format!("owner {name}"), e))?
                    .ok_or_else(|| LoadError::new(element.line, LoadErrorKind::Unresolved, format!("owner {name} is neither in the stream nor in the database")))?,
            },
        };
        let noun = e3d_attlib::db1_hash(&element.noun);
        let what = format!("{} under {owner}", element.noun);
        let refno = match element.refno {
            Some(given) if !options.renumber => tx.insert_with_refno(owner, noun, element.name.as_deref(), given, |_, _| Ok(())),
            _ => tx.insert(owner, noun, element.name.as_deref(), |_, _| Ok(())),
        }
        .map_err(|e| refused(element.line, what, e))?;
        if let Some(id) = &element.id {
            by_id.insert(id, refno);
        }
        if let Some(given) = element.refno {
            by_refno.insert(given, refno);
        }
        if let Some(name) = &element.name {
            by_name.insert(name, refno);
        }
        loaded.refnos.push(refno);
    }

    // Pass 2: values, boxes and references, now that every element has its number.
    let resolve = |element: &StreamElement, target: &ElementRef, tx: &mut Transaction<'_>| -> Result<RefNo, LoadError> {
        let unresolved = || LoadError::new(element.line, LoadErrorKind::Unresolved, format!("{target} is neither in the stream nor in the database"));
        match target {
            ElementRef::Id(id) => by_id.get(id.as_str()).copied().ok_or_else(unresolved),
            ElementRef::RefNo(refno) => match by_refno.get(refno) {
                Some(refno) => Ok(*refno),
                None if tx.contains(*refno).map_err(|e| refused(element.line, format!("={refno}"), e))? => Ok(*refno),
                None => Err(unresolved()),
            },
            ElementRef::Name(name) if name == "/*" => Ok(world),
            ElementRef::Name(name) => tx.find_by_name(name).map_err(|e| refused(element.line, name.clone(), e))?.ok_or_else(unresolved),
        }
    };
    for (element, &refno) in stream.elements.iter().zip(&loaded.refnos) {
        let mut deferred_unipar: Vec<&AttrInput> = Vec::new();
        for attr in &element.attrs {
            if attr.name.eq_ignore_ascii_case("UNIPAR") {
                if attr.hunk {
                    return Err(LoadError::new(
                        element.line,
                        LoadErrorKind::Refused,
                        "attrs.UNIPAR: UNIPAR cannot be written as a hunk".to_string(),
                    ));
                }
                deferred_unipar.push(attr);
                continue;
            }
            let shape = tx.attribute_shape(refno, &attr.name).map_err(|e| refused(element.line, format!("attrs.{}", attr.name), e))?;
            let attr = if shape == Some(StorageShape::Reference) {
                let mut words = Vec::new();
                for token in attr.text.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
                    let translated = match ElementRef::parse(token) {
                        Ok(ElementRef::Id(_)) => format!("={}", resolve(element, &ElementRef::parse(token).unwrap(), tx)?),
                        Ok(ElementRef::RefNo(given)) if by_refno.contains_key(&given) => format!("={}", by_refno[&given]),
                        _ => token.to_string(),
                    };
                    words.push(translated);
                }
                AttrInput { name: attr.name.clone(), text: words.join(" "), hunk: attr.hunk }
            } else {
                attr.clone()
            };
            set_attr(tx, refno, &attr).map_err(|reason| LoadError::new(element.line, LoadErrorKind::Refused, format!("attrs.{}: {reason}", attr.name)))?;
        }
        for unipar in deferred_unipar {
            tx.set_unipar(refno, &unipar.text)
                .map_err(|e| refused(element.line, "attrs.UNIPAR".to_string(), e))?;
        }
        for uda in &element.udas {
            match &uda.value {
                StreamUdaValue::Text(text) => tx
                    .set_text_uda(refno, uda.hash, uda.type_code, text)
                    .map_err(|e| refused(element.line, format!("udas.{:#x}", uda.hash), e))?,
                StreamUdaValue::RawWords(words) => {
                    let mut words = words.clone();
                    if options.renumber {
                        if matches!(uda.type_code, 0x1000 | 0x4000) && words.len() == 2 {
                            let target = RefNo::new(words[0], words[1]);
                            if let Some(&mapped) = by_refno.get(&target) {
                                words[0] = mapped.word0;
                                words[1] = mapped.word1;
                            }
                        } else if matches!(uda.type_code, 0x2000 | 0x4400) && !words.is_empty() {
                            let count = words[0] as usize;
                            if let Some(end) = count.checked_mul(2).and_then(|n| n.checked_add(1)) {
                                if words.len() >= end {
                                    for pair in words[1..end].as_chunks_mut::<2>().0 {
                                        let target = RefNo::new(pair[0], pair[1]);
                                        if let Some(&mapped) = by_refno.get(&target) {
                                            pair[0] = mapped.word0;
                                            pair[1] = mapped.word1;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    tx.set_raw_uda(refno, uda.hash, uda.type_code, words)
                        .map_err(|e| refused(element.line, format!("udas.{:#x}", uda.hash), e))?;
                }
            }
        }
        if let Some(aabb) = element.aabb {
            tx.set_aabb(refno, aabb).map_err(|e| refused(element.line, "aabb".into(), e))?;
        }
        if let Some(spamap) = &element.spamap {
            let entries = spamap.iter().map(|entry| (entry.k, entry.aabb, entry.flags)).collect();
            tx.set_spamap_fallback(refno, entries)
                .map_err(|e| refused(element.line, "spamap".into(), e))?;
        }
        for target in &element.references {
            let member = resolve(element, target, tx)?;
            tx.add_reference_member(refno, member, MemberPosition::Last)
                .map_err(|e| refused(element.line, format!("references {target}"), e))?;
        }
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> LoadErrorKind {
        ElementStream::parse(text).unwrap_err().kind
    }

    #[test]
    fn a_stream_reads_header_and_elements() {
        let stream = ElementStream::parse(concat!(
            "\u{feff}{\"e3dio_dump\": 1, \"dbno\": 8000, \"user\": \"u\"}\n",
            "{\"refno\": \"24384/1\", \"noun\": \"site\", \"owner\": \"/*\", \"name\": \"/S\"}\n",
            "\n",
            "{\"id\": \"z\", \"noun\": \"ZONE\", \"owner\": \"=24384/1\", \"attrs\": {\"DESC\": \"x\"}}\n",
            "{\"id\": \"g\", \"noun\": \"GROU\", \"owner\": \"@z\", \"references\": [\"@z\", \"/S\"]}\n",
        ))
        .unwrap();
        assert_eq!(stream.header.as_ref().unwrap().dbno, Some(8000));
        assert_eq!(stream.elements.len(), 3);
        assert_eq!(stream.elements[0].noun, "SITE");
        assert_eq!(stream.elements[1].line, 4);
        assert_eq!(stream.elements[2].references, vec![ElementRef::Id("z".into()), ElementRef::Name("/S".into())]);
    }

    #[test]
    fn what_a_stream_cannot_say_is_refused_with_its_line() {
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\"}"), LoadErrorKind::Field, "owner is required");
        assert_eq!(kind("{\"noun\": \"SITE\", \"owner\": \"/*\"}"), LoadErrorKind::Field, "an id or a refno");
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"WORL\", \"owner\": \"/*\"}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\", \"colour\": 1}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"NAME\": \"/X\"}}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\", \"attrs\": {\"cachid\": \"1\"}}"), LoadErrorKind::Field);
        assert_eq!(kind("not json"), LoadErrorKind::Syntax);
        assert_eq!(kind("{\"e3dio_dump\": 2}"), LoadErrorKind::Syntax);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\"}\n{\"e3dio_dump\": 1}"), LoadErrorKind::Syntax);
        let err = ElementStream::parse("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\"}\n{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\"}").unwrap_err();
        assert_eq!((err.line, err.kind), (2, LoadErrorKind::Duplicate));
        assert_eq!(kind("{\"refno\": \"1/2\", \"noun\": \"SITE\", \"owner\": \"/*\"}\n{\"refno\": \"=1/2\", \"noun\": \"SITE\", \"owner\": \"/*\"}"), LoadErrorKind::Duplicate);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/S\"}\n{\"id\": \"b\", \"noun\": \"SITE\", \"owner\": \"/*\", \"name\": \"/S\"}"), LoadErrorKind::Duplicate);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"BOX\", \"owner\": \"/*\", \"spamap\": 1}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"BOX\", \"owner\": \"/*\", \"spamap\": [{\"k\": 0, \"aabb\": [0,0,0,1,1,1], \"flags\": 2}, {\"k\": 0, \"aabb\": [0,0,0,2,2,2], \"flags\": 2}]}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"BOX\", \"owner\": \"/*\", \"spamap\": [{\"k\": 0, \"aabb\": [10,0,0,1,1,1], \"flags\": 2}]}"), LoadErrorKind::Field);
        assert_eq!(kind("{\"id\": \"a\", \"noun\": \"BOX\", \"owner\": \"/*\", \"spamap\": [{\"k\": 0, \"aabb\": [0,0,0,1,1,1], \"flags\": 2, \"extra\": 1}]}"), LoadErrorKind::Field);
        let empty = ElementStream::parse("{\"id\": \"a\", \"noun\": \"BOX\", \"owner\": \"/*\", \"spamap\": []}").unwrap();
        assert_eq!(empty.elements[0].spamap.as_deref(), Some(&[][..]));
    }

    #[test]
    fn a_member_before_its_owner_is_refused() {
        for owner in ["@z", "=5/6", "/Z"] {
            let text = format!(
                "{{\"id\": \"b\", \"noun\": \"EQUI\", \"owner\": \"{owner}\"}}\n{{\"id\": \"z\", \"refno\": \"5/6\", \"noun\": \"ZONE\", \"owner\": \"/*\", \"name\": \"/Z\"}}"
            );
            let err = ElementStream::parse(&text).unwrap_err();
            assert_eq!((err.line, err.kind), (1, LoadErrorKind::OwnerOrder), "{owner}: {err}");
        }
        assert_eq!(kind("{\"id\": \"b\", \"noun\": \"EQUI\", \"owner\": \"@nobody\"}"), LoadErrorKind::Unresolved);
        assert_eq!(kind("{\"id\": \"b\", \"noun\": \"EQUI\", \"owner\": \"@b\"}"), LoadErrorKind::OwnerOrder, "its own owner");
    }
}
