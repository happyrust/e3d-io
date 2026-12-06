//! Writing one session of a database as an element stream
//! (`docs/dump-format.md`), the input of `write::load`.
//!
//! The walk starts at the `WORL` and goes depth first through member lists in
//! their order, so every owner comes before its members and siblings keep
//! their order. A reference-list noun (`GROU`) gives its members as
//! `references` and is not walked into. An attribute is written when its
//! stored words differ from those of a new element of the same noun
//! (`RecordDraft::from_template`), as text that `write::value` reads back
//! (`DescriptorValue`'s `Display`). `NAME` is the `name` field; the rest of
//! `write::load::RESERVED_ATTRIBUTES` the write path keeps itself.

use std::collections::HashSet;
use std::io::Write;

use e3d_attlib::{db1_dehash, AttlibData};
use serde_json::Value;

use crate::engine::ReadOnlyEngine;
use crate::record::descriptor::{stored_expression_words, AttributeExtractionStatus, DescriptorValue, StorageShape};
use crate::record::element::ParsedElement;
use crate::record::hunk::is_hunk_type;
use crate::record::template::{MemberListKind, TemplateProvider};
use crate::refno::RefNo;
use crate::write::load::{RESERVED_ATTRIBUTES, STREAM_VERSION};
use crate::write::RecordDraft;

/// Why a session could not be written as a stream.
#[derive(Debug, thiserror::Error)]
pub enum DumpError {
    #[error("reading {refno}: {detail}")]
    Read { refno: RefNo, detail: String },
    #[error("{refno} {attribute}: {reason}")]
    Unwritable { refno: RefNo, attribute: String, reason: &'static str },
    #[error("writing the stream: {0}")]
    Io(#[from] std::io::Error),
}

/// What [`dump_session`] wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DumpSummary {
    /// Element lines written.
    pub elements: usize,
    /// Attribute values written.
    pub attributes: usize,
    /// Indexed elements the walk from the `WORL` does not reach, the `WORL`
    /// and the `MNUM` not counted.
    pub unreachable: usize,
}

/// Write the session `engine` was opened at to `out`. `source` goes into the
/// header as is.
pub fn dump_session(
    engine: &mut ReadOnlyEngine,
    attlib: &AttlibData,
    provider: &mut TemplateProvider,
    source: Option<&str>,
    out: &mut dyn Write,
) -> Result<DumpSummary, DumpError> {
    let read = |refno: RefNo| move |detail: String| DumpError::Read { refno, detail };
    let world = engine
        .world()
        .map_err(|e| read(RefNo::new(0, 0))(e.to_string()))?
        .ok_or_else(|| read(RefNo::new(0, 0))("the database indexes no WORL".to_string()))?
        .header()
        .refno;
    let descriptor = engine.descriptor().clone();
    let header = serde_json::json!({
        "e3dio_dump": STREAM_VERSION,
        "db_type": descriptor.db_type_name(),
        "dbno": descriptor.db_mark,
        "session": engine.session().sesno,
        "source": source,
    });
    writeln!(out, "{}", ordered(&header, &["e3dio_dump", "db_type", "dbno", "session", "source"]))?;

    let format = engine.text_format();
    let members_of = |engine: &mut ReadOnlyEngine, refno: RefNo| -> Result<Vec<RefNo>, DumpError> {
        let view = engine.find_element(refno).map_err(|e| read(refno)(e.to_string()))?.ok_or_else(|| read(refno)("not indexed".into()))?;
        Ok(ParsedElement::parse_as(&view.raw_bytes, format).map_err(read(refno))?.members)
    };
    let mut summary = DumpSummary::default();
    let mut visited: HashSet<RefNo> = HashSet::from([world]);
    let mut stack: Vec<(RefNo, RefNo)> = members_of(engine, world)?.into_iter().rev().map(|m| (m, world)).collect();
    let name_hash = e3d_attlib::db1_hash("NAME");
    // What a new element of each noun reads as, attribute by attribute.
    let mut default_texts: std::collections::HashMap<u32, std::collections::HashMap<u32, String>> = std::collections::HashMap::new();
    while let Some((refno, owner)) = stack.pop() {
        if !visited.insert(refno) {
            continue;
        }
        let view = engine.find_element(refno).map_err(|e| read(refno)(e.to_string()))?.ok_or_else(|| read(refno)("a member that is not indexed".into()))?;
        let stored = ParsedElement::parse_as(&view.raw_bytes, format).map_err(read(refno))?;
        let actual = RecordDraft::from_record_bytes(&view.raw_bytes).map_err(|e| read(refno)(e.to_string()))?;
        let (extraction, parsed) = engine.extract_element_with_parsed(refno, attlib, provider).map_err(|e| read(refno)(e.to_string()))?;
        let template = provider
            .template_for(parsed.noun_hash)
            .map_err(|e| read(refno)(e.to_string()))?
            .ok_or_else(|| read(refno)(format!("noun {:#x} has no template", parsed.noun_hash)))?
            .clone();
        let fresh = RecordDraft::from_template(refno, owner, &template).map_err(|e| read(refno)(e.to_string()))?;
        let defaults = default_texts.entry(parsed.noun_hash).or_insert_with(|| {
            let placed = fresh.encode(1, 1, 1);
            ParsedElement::parse_as(&placed.bytes, format)
                .ok()
                .and_then(|record| crate::engine::extract_parsed_element_with_descriptors(refno, &record, attlib, &template).ok())
                .map(|extraction| {
                    extraction
                        .attributes
                        .into_iter()
                        .filter_map(|row| Some((row.hash, row.value?.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        });
        let noun = db1_dehash(parsed.noun_hash).unwrap_or_else(|| format!("{:#x}", parsed.noun_hash));

        let mut name = None;
        let mut attrs: Vec<(String, Value)> = Vec::new();
        for row in &extraction.attributes {
            if !matches!(row.status, AttributeExtractionStatus::Decoded | AttributeExtractionStatus::DecodedExplicit) {
                continue;
            }
            let Some(value) = &row.value else { continue };
            if row.hash == name_hash {
                if let DescriptorValue::Text(text) = value {
                    name = Some(text.clone());
                }
                continue;
            }
            if RESERVED_ATTRIBUTES.iter().any(|reserved| row.name.eq_ignore_ascii_case(reserved)) {
                continue;
            }
            let Some(attr) = template.attrs.iter().find(|attr| attr.hash == row.hash) else { continue };
            let offset = attr.wide.location.word_offset() as usize;
            let same_words = if offset != 0 {
                let width = attr.wide.storage_words as usize;
                actual.implicit_words_at(offset, width) == fresh.implicit_words_at(offset, width)
            } else {
                actual.explicit_words(row.hash) == fresh.explicit_words(row.hash)
            };
            // The same value stored another way (an older record shape) is a
            // default all the same: a new element reads it back as the same text.
            if same_words || defaults.get(&row.hash) == Some(&value.to_string()) {
                continue;
            }
            let unwritable = |reason| DumpError::Unwritable { refno, attribute: row.name.clone(), reason };
            if stored_expression_words(&stored, row.hash).is_some() {
                return Err(unwritable("the value is a stored formula, which has no text"));
            }
            if matches!(value, DescriptorValue::RawWords(_)) && StorageShape::of(attr.storage_type_code) == Some(StorageShape::Reference) {
                return Err(unwritable("a reference array held as stored words has no text"));
            }
            let hunk = stored.explicit_attributes.iter().any(|e| e.hash == row.hash && is_hunk_type(e.type_code >> 10));
            let text = Value::String(value.to_string());
            attrs.push((row.name.clone(), if hunk { serde_json::json!({ "value": text, "hunk": true }) } else { text }));
        }
        summary.attributes += attrs.len();

        let mut line = format!("{{\"refno\":{},\"noun\":{}", json_str(&refno.to_string()), json_str(&noun));
        let owner_text = if owner == world { "/*".to_string() } else { format!("={owner}") };
        line.push_str(&format!(",\"owner\":{}", json_str(&owner_text)));
        if let Some(name) = &name {
            line.push_str(&format!(",\"name\":{}", json_str(name)));
        }
        if !attrs.is_empty() {
            let body: Vec<String> = attrs.iter().map(|(k, v)| format!("{}:{}", json_str(k), v)).collect();
            line.push_str(&format!(",\"attrs\":{{{}}}", body.join(",")));
        }
        if template.member_list_kind == MemberListKind::Referenced {
            if !parsed.members.is_empty() {
                let items: Vec<String> = parsed.members.iter().map(|m| json_str(&format!("={m}"))).collect();
                line.push_str(&format!(",\"references\":[{}]", items.join(",")));
            }
        } else {
            stack.extend(parsed.members.iter().rev().map(|m| (*m, refno)));
        }
        line.push('}');
        writeln!(out, "{line}")?;
        summary.elements += 1;
    }
    let indexed = engine.indexed_refnos().map_err(|e| read(world)(e.to_string()))?.len();
    // The WORL and the MNUM are not in the stream.
    summary.unreachable = indexed.saturating_sub(summary.elements + 2);
    Ok(summary)
}

fn json_str(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

/// `value`'s fields in `keys` order, nulls left out.
fn ordered(value: &Value, keys: &[&str]) -> String {
    let body: Vec<String> = keys
        .iter()
        .filter_map(|key| value.get(*key).filter(|v| !v.is_null()).map(|v| format!("{}:{v}", json_str(key))))
        .collect();
    format!("{{{}}}", body.join(","))
}
