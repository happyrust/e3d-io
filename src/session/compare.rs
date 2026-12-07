//! Semantic comparison of two databases' latest (or selected) sessions for B5
//! whole-database rewrite verification (`e3d-descriptor compare-db`).
//!
//! Compares what the database model holds rather than physical page layout:
//! 1. reachable elements from `WORL` (excluding `WORL`, `MNUM`, and `WORL`
//!    timestamps/upgrade headers; `WORL` members and any unreachable indexed
//!    elements such as E3D exit-session `DBMETA`/`DBMDAT` are reported);
//! 2. each reachable element's noun, owner, ordered member/reference list, and
//!    decoded `NAME`;
//! 3. every descriptor attribute row value (`CACHID` excluded as a write-path
//!    session cache counter);
//! 4. every reverse-reference table as an unordered edge multiset (filtered for
//!    any edges from/to unreachable metadata elements).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use e3d_attlib::{db1_dehash, db1_hash, AttlibData};

use crate::engine::ReadOnlyEngine;
use crate::record::descriptor::{AttributeExtractionStatus, DescriptorValue, ElementExtraction};
use crate::record::element::ParsedElement;
use crate::record::explicit::ExplicitValue;
use crate::record::template::{MemberListKind, NounTemplate, TemplateProvider};
use crate::refno::RefNo;
use crate::session::content_diff::{
    compare_entries, compare_members, name_of, walk_table, Table, TableDifference,
};
use crate::session::dump::decode_type17_ref_array_words;
use crate::session::SessionSelector;
use crate::write::reverse::REFERENCE_ARRAY_STORAGE_TYPE;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompareOptions {
    pub session_a: Option<u32>,
    pub session_b: Option<u32>,
    pub include_spatial: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum CompareError {
    #[error("open database {path}: {detail}")]
    Open { path: PathBuf, detail: String },
    #[error("read {side} {refno}: {detail}")]
    Read {
        side: &'static str,
        refno: RefNo,
        detail: String,
    },
    #[error("walk {side} table {table}: {detail}")]
    Table {
        side: &'static str,
        table: String,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberDiff {
    pub kind: &'static str,
    pub refno: RefNo,
    pub index_a: Option<usize>,
    pub index_b: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeCompareDiff {
    pub hash: u32,
    pub name: String,
    pub a: Option<DescriptorValue>,
    pub b: Option<DescriptorValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElementCompareDiff {
    pub refno: RefNo,
    pub kind: ElementCompareKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ElementCompareKind {
    OnlyA {
        noun_hash: u32,
        noun: String,
    },
    OnlyB {
        noun_hash: u32,
        noun: String,
    },
    Changed {
        noun_hash_a: u32,
        noun_a: String,
        noun_hash_b: u32,
        noun_b: String,
        owner: Option<(RefNo, RefNo)>,
        members: Vec<MemberDiff>,
        name: Option<(Option<String>, Option<String>)>,
        attributes: Vec<AttributeCompareDiff>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReverseTableDiff {
    pub table_hash: u32,
    pub table_name: String,
    pub entries_a: usize,
    pub entries_b: usize,
    pub differences: Vec<TableDifference>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DbCompareReport {
    pub db_a: PathBuf,
    pub db_b: PathBuf,
    pub session_a: u32,
    pub session_b: u32,
    pub elements_a: usize,
    pub elements_b: usize,
    pub attribute_rows_compared: usize,
    pub reverse_tables_compared: usize,
    pub reverse_edges_a: usize,
    pub reverse_edges_b: usize,
    pub unreachable_a: Vec<RefNo>,
    pub unreachable_b: Vec<RefNo>,
    pub world_members: Vec<MemberDiff>,
    pub element_diffs: Vec<ElementCompareDiff>,
    pub reverse_table_diffs: Vec<ReverseTableDiff>,
    pub spatial_entries_a: usize,
    pub spatial_entries_b: usize,
    pub spatial_table_diffs: Vec<TableDifference>,
}

impl DbCompareReport {
    pub fn total_diffs(&self) -> usize {
        let element_count: usize = self
            .element_diffs
            .iter()
            .map(|diff| match &diff.kind {
                ElementCompareKind::OnlyA { .. } | ElementCompareKind::OnlyB { .. } => 1,
                ElementCompareKind::Changed {
                    noun_hash_a,
                    noun_hash_b,
                    owner,
                    members,
                    name,
                    attributes,
                    ..
                } => {
                    usize::from(noun_hash_a != noun_hash_b)
                        + usize::from(owner.is_some())
                        + members.len()
                        + usize::from(name.is_some())
                        + attributes.len()
                }
            })
            .sum();
        let table_count: usize = self
            .reverse_table_diffs
            .iter()
            .map(|table| table.differences.len())
            .sum();
        self.world_members.len() + element_count + table_count + self.spatial_table_diffs.len()
    }

    pub fn is_same(&self) -> bool {
        self.total_diffs() == 0
    }
}

fn open_engine(
    path: &Path,
    selector: SessionSelector,
) -> Result<ReadOnlyEngine, CompareError> {
    let view = crate::session::DbView::open_at_with_cache(path, selector, 16_384).map_err(|e| {
        CompareError::Open {
            path: path.to_path_buf(),
            detail: e.to_string(),
        }
    })?;
    ReadOnlyEngine::from_view(view).map_err(|e| CompareError::Open {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })
}

/// Compare two databases at their selected (default latest) sessions.
pub fn compare_databases(
    path_a: impl AsRef<Path>,
    path_b: impl AsRef<Path>,
    attlib: &AttlibData,
    provider: &mut TemplateProvider,
    options: &CompareOptions,
) -> Result<DbCompareReport, CompareError> {
    let path_a = path_a.as_ref();
    let path_b = path_b.as_ref();
    let sel_a = options
        .session_a
        .map_or(SessionSelector::Latest, SessionSelector::Exact);
    let sel_b = options
        .session_b
        .map_or(SessionSelector::Latest, SessionSelector::Exact);
    let mut engine_a = open_engine(path_a, sel_a)?;
    let mut engine_b = open_engine(path_b, sel_b)?;

    let session_a = engine_a.session().sesno;
    let session_b = engine_b.session().sesno;

    let tree_a = collect_reachable(&mut engine_a, "side A", provider)?;
    let tree_b = collect_reachable(&mut engine_b, "side B", provider)?;

    let world_members = diff_member_lists(&tree_a.world_members, &tree_b.world_members);
    let set_a: HashSet<RefNo> = tree_a.elements.iter().map(|(r, _)| *r).collect();
    let set_b: HashSet<RefNo> = tree_b.elements.iter().map(|(r, _)| *r).collect();
    let unreachable_set_a: HashSet<RefNo> = tree_a.unreachable.iter().copied().collect();
    let unreachable_set_b: HashSet<RefNo> = tree_b.unreachable.iter().copied().collect();

    let cachid_hash = db1_hash("CACHID");
    let name_hash = db1_hash("NAME");
    let spamap_hash = (!options.include_spatial).then(|| db1_hash("SPAMAP"));
    let mut seeded_by_noun: BTreeMap<u32, HashSet<u32>> = BTreeMap::new();
    let mut element_diffs = Vec::new();
    let mut attribute_rows_compared = 0usize;

    for &(refno, owner_a) in &tree_a.elements {
        if !set_b.contains(&refno) {
            let parsed = read_parsed(&mut engine_a, "side A", refno)?;
            element_diffs.push(ElementCompareDiff {
                refno,
                kind: ElementCompareKind::OnlyA {
                    noun_hash: parsed.noun_hash,
                    noun: noun_label(parsed.noun_hash),
                },
            });
            continue;
        }
        let owner_b = tree_b.owners[&refno];
        let (ext_a, parsed_a) = engine_a
            .extract_element_with_parsed(refno, attlib, provider)
            .map_err(|e| CompareError::Read {
                side: "side A",
                refno,
                detail: e.to_string(),
            })?;
        let (ext_b, parsed_b) = engine_b
            .extract_element_with_parsed(refno, attlib, provider)
            .map_err(|e| CompareError::Read {
                side: "side B",
                refno,
                detail: e.to_string(),
            })?;

        let noun_diff = parsed_a.noun_hash != parsed_b.noun_hash;
        let owner_diff = (owner_a != owner_b).then_some((owner_a, owner_b));
        let members_diff = diff_member_lists(&parsed_a.members, &parsed_b.members);

        let name_a = extracted_name(&ext_a, name_hash);
        let name_b = extracted_name(&ext_b, name_hash);
        let name_diff = (name_a != name_b).then_some((name_a, name_b));

        let empty_seeded = HashSet::new();
        let seeded_a = seeded_explicit_set(
            &mut seeded_by_noun,
            parsed_a.noun_hash,
            provider,
            refno,
            "side A",
        )?
        .cloned()
        .unwrap_or_else(|| empty_seeded.clone());
        let seeded_b = if parsed_b.noun_hash == parsed_a.noun_hash {
            seeded_a.clone()
        } else {
            seeded_explicit_set(
                &mut seeded_by_noun,
                parsed_b.noun_hash,
                provider,
                refno,
                "side B",
            )?
            .cloned()
            .unwrap_or(empty_seeded)
        };
        let (compared, mut attr_diffs) = compare_element_attributes(
            &ext_a,
            &ext_b,
            name_hash,
            cachid_hash,
            spamap_hash,
            &seeded_a,
            &seeded_b,
        );
        let (uda_compared, uda_diffs) = compare_element_udas(&parsed_a, &parsed_b);
        attr_diffs.extend(uda_diffs);
        attribute_rows_compared += compared + uda_compared;

        if noun_diff || owner_diff.is_some() || !members_diff.is_empty() || name_diff.is_some() || !attr_diffs.is_empty() {
            element_diffs.push(ElementCompareDiff {
                refno,
                kind: ElementCompareKind::Changed {
                    noun_hash_a: parsed_a.noun_hash,
                    noun_a: noun_label(parsed_a.noun_hash),
                    noun_hash_b: parsed_b.noun_hash,
                    noun_b: noun_label(parsed_b.noun_hash),
                    owner: owner_diff,
                    members: members_diff,
                    name: name_diff,
                    attributes: attr_diffs,
                },
            });
        }
    }

    for &(refno, _) in &tree_b.elements {
        if !set_a.contains(&refno) {
            let parsed = read_parsed(&mut engine_b, "side B", refno)?;
            element_diffs.push(ElementCompareDiff {
                refno,
                kind: ElementCompareKind::OnlyB {
                    noun_hash: parsed.noun_hash,
                    noun: noun_label(parsed.noun_hash),
                },
            });
        }
    }

    let (reverse_tables_compared, reverse_edges_a, reverse_edges_b, reverse_table_diffs) =
        compare_reverse_tables(
            &mut engine_a,
            &mut engine_b,
            &unreachable_set_a,
            &unreachable_set_b,
        )?;
    let (spatial_entries_a, spatial_entries_b, spatial_table_diffs) = if options.include_spatial {
        compare_spamap_table(
            &mut engine_a,
            &mut engine_b,
            &unreachable_set_a,
            &unreachable_set_b,
        )?
    } else {
        (0, 0, Vec::new())
    };

    Ok(DbCompareReport {
        db_a: path_a.to_path_buf(),
        db_b: path_b.to_path_buf(),
        session_a,
        session_b,
        elements_a: tree_a.elements.len(),
        elements_b: tree_b.elements.len(),
        attribute_rows_compared,
        reverse_tables_compared,
        reverse_edges_a,
        reverse_edges_b,
        unreachable_a: tree_a.unreachable,
        unreachable_b: tree_b.unreachable,
        world_members,
        element_diffs,
        reverse_table_diffs,
        spatial_entries_a,
        spatial_entries_b,
        spatial_table_diffs,
    })
}

struct ReachableTree {
    world_members: Vec<RefNo>,
    elements: Vec<(RefNo, RefNo)>,
    owners: BTreeMap<RefNo, RefNo>,
    unreachable: Vec<RefNo>,
}

fn collect_reachable(
    engine: &mut ReadOnlyEngine,
    side: &'static str,
    provider: &mut TemplateProvider,
) -> Result<ReachableTree, CompareError> {
    let zero = RefNo::new(0, 0);
    let world = engine
        .world()
        .map_err(|e| CompareError::Read {
            side,
            refno: zero,
            detail: e.to_string(),
        })?
        .ok_or_else(|| CompareError::Read {
            side,
            refno: zero,
            detail: "database indexes no WORL".into(),
        })?
        .header()
        .refno;

    let world_parsed = read_parsed(engine, side, world)?;
    let world_members = world_parsed.members;
    let mnum_hash = db1_hash("MNUM");

    let mut visited = HashSet::from([world]);
    let mut elements = Vec::new();
    let mut owners = BTreeMap::new();
    let mut stack: Vec<(RefNo, RefNo)> = world_members.iter().rev().map(|m| (*m, world)).collect();

    while let Some((refno, owner)) = stack.pop() {
        if !visited.insert(refno) {
            continue;
        }
        let parsed = read_parsed(engine, side, refno)?;
        let template = provider
            .template_for(parsed.noun_hash)
            .map_err(|e| CompareError::Read {
                side,
                refno,
                detail: e.to_string(),
            })?
            .ok_or_else(|| CompareError::Read {
                side,
                refno,
                detail: format!("noun {:#x} has no template", parsed.noun_hash),
            })?;
        if template.member_list_kind != MemberListKind::Referenced {
            stack.extend(parsed.members.iter().rev().map(|m| (*m, refno)));
        }
        elements.push((refno, owner));
        owners.insert(refno, owner);
    }

    let indexed = engine
        .indexed_refnos()
        .map_err(|e| CompareError::Read {
            side,
            refno: world,
            detail: e.to_string(),
        })?;
    let mut unreachable = Vec::new();
    for (refno, _, _) in indexed {
        if visited.contains(&refno) {
            continue;
        }
        let parsed = read_parsed(engine, side, refno)?;
        if parsed.noun_hash == mnum_hash {
            continue;
        }
        unreachable.push(refno);
    }

    Ok(ReachableTree {
        world_members,
        elements,
        owners,
        unreachable,
    })
}

fn read_parsed(
    engine: &mut ReadOnlyEngine,
    side: &'static str,
    refno: RefNo,
) -> Result<ParsedElement, CompareError> {
    let format = engine.text_format();
    let view = engine
        .find_element(refno)
        .map_err(|e| CompareError::Read {
            side,
            refno,
            detail: e.to_string(),
        })?
        .ok_or_else(|| CompareError::Read {
            side,
            refno,
            detail: "not indexed".into(),
        })?;
    ParsedElement::parse_as(&view.raw_bytes, format).map_err(|detail| CompareError::Read {
        side,
        refno,
        detail,
    })
}

fn noun_label(noun_hash: u32) -> String {
    db1_dehash(noun_hash).unwrap_or_else(|| format!("0x{noun_hash:08X}"))
}

fn extracted_name(extraction: &ElementExtraction, name_hash: u32) -> Option<String> {
    extraction
        .attributes
        .iter()
        .find(|row| row.hash == name_hash)
        .and_then(|row| match (&row.status, &row.value) {
            (
                AttributeExtractionStatus::Decoded | AttributeExtractionStatus::DecodedExplicit,
                Some(DescriptorValue::Text(text)),
            ) => Some(text.clone()),
            _ => None,
        })
}

fn normalized_row_value(
    value: Option<&DescriptorValue>,
    status: &AttributeExtractionStatus,
    storage_type_code: u32,
    seeded_explicit: bool,
) -> Option<DescriptorValue> {
    if seeded_explicit && matches!(status, AttributeExtractionStatus::TemplateDefault) {
        return None;
    }
    let is_present = matches!(
        status,
        AttributeExtractionStatus::Decoded
            | AttributeExtractionStatus::DecodedExplicit
            | AttributeExtractionStatus::TemplateDefault
    );
    if !is_present {
        return None;
    }
    let val = value?;
    match val {
        DescriptorValue::Unset => None,
        DescriptorValue::RawWords(words) if storage_type_code == REFERENCE_ARRAY_STORAGE_TYPE => {
            match decode_type17_ref_array_words(words) {
                Some(refs) if refs.is_empty() => None,
                Some(refs) => Some(DescriptorValue::RefNoArray(refs)),
                None => Some(val.clone()),
            }
        }
        DescriptorValue::RefNoArray(refs) if refs.is_empty() => None,
        _ => Some(val.clone()),
    }
}

fn values_equal(a: Option<&DescriptorValue>, b: Option<&DescriptorValue>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(va), Some(vb)) => descriptor_values_equal(va, vb),
        _ => false,
    }
}

fn floats_equal(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

fn descriptor_values_equal(a: &DescriptorValue, b: &DescriptorValue) -> bool {
    match (a, b) {
        (DescriptorValue::Unset, DescriptorValue::Unset) => true,
        (DescriptorValue::Bool(x), DescriptorValue::Bool(y)) => x == y,
        (DescriptorValue::Int(x), DescriptorValue::Int(y)) => x == y,
        (DescriptorValue::Real(x), DescriptorValue::Real(y)) => floats_equal(*x, *y),
        (DescriptorValue::Text(x), DescriptorValue::Text(y)) => x == y,
        (DescriptorValue::RefNo(x), DescriptorValue::RefNo(y)) => x == y,
        (
            DescriptorValue::Word { raw: rx, text: tx },
            DescriptorValue::Word { raw: ry, text: ty },
        ) => rx == ry && tx == ty,
        (DescriptorValue::Int(x), DescriptorValue::Word { raw, .. })
        | (DescriptorValue::Word { raw, .. }, DescriptorValue::Int(x)) => (*x as u32) == *raw,
        (DescriptorValue::Word { raw, text }, DescriptorValue::Bool(flag))
        | (DescriptorValue::Bool(flag), DescriptorValue::Word { raw, text }) => {
            *raw == u32::from(*flag) && text.is_none()
        }
        (DescriptorValue::IntArray(x), DescriptorValue::IntArray(y)) => x == y,
        (DescriptorValue::RealArray(x), DescriptorValue::RealArray(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(l, r)| floats_equal(*l, *r))
        }
        (DescriptorValue::RefNoArray(x), DescriptorValue::RefNoArray(y)) => x == y,
        (DescriptorValue::WordArray(x), DescriptorValue::WordArray(y)) => x == y,
        (DescriptorValue::IntArray(ints), DescriptorValue::WordArray(words))
        | (DescriptorValue::WordArray(words), DescriptorValue::IntArray(ints)) => {
            ints.len() == words.len()
                && ints.iter().zip(words).all(|(i, w)| (*i as u32) == *w)
        }
        (DescriptorValue::BoolArray(x), DescriptorValue::BoolArray(y)) => x == y,
        (DescriptorValue::TextList(x), DescriptorValue::TextList(y)) => x == y,
        (DescriptorValue::RawWords(x), DescriptorValue::RawWords(y)) => x == y,
        _ => a == b,
    }
}

fn seeded_explicit_hashes(template: &NounTemplate) -> HashSet<u32> {
    let chunk2: HashSet<u32> = template.defaults.explicit.iter().map(|d| d.hash).collect();
    template
        .attrs
        .iter()
        .filter(|attr| {
            attr.wide.location.word_offset() == 0
                && (attr.compact.flags & 2) == 0
                && chunk2.contains(&attr.hash)
        })
        .map(|attr| attr.hash)
        .collect()
}

fn seeded_explicit_set<'a>(
    cache: &'a mut BTreeMap<u32, HashSet<u32>>,
    noun_hash: u32,
    provider: &mut TemplateProvider,
    refno: RefNo,
    side: &'static str,
) -> Result<Option<&'a HashSet<u32>>, CompareError> {
    if let std::collections::btree_map::Entry::Vacant(entry) = cache.entry(noun_hash) {
        let Some(template) = provider.template_for(noun_hash).map_err(|e| CompareError::Read {
            side,
            refno,
            detail: e.to_string(),
        })?
        else {
            return Ok(None);
        };
        entry.insert(seeded_explicit_hashes(template));
    }
    Ok(cache.get(&noun_hash))
}

fn explicit_to_descriptor(value: &ExplicitValue) -> DescriptorValue {
    match value {
        ExplicitValue::Integer(v) => DescriptorValue::Int(*v),
        ExplicitValue::Real(v) => DescriptorValue::Real(*v),
        ExplicitValue::Bool(v) => DescriptorValue::Bool(*v),
        ExplicitValue::Text(v) => DescriptorValue::Text(v.clone()),
        ExplicitValue::RefNo(v) => DescriptorValue::RefNo(*v),
        ExplicitValue::IntArray(v) => DescriptorValue::IntArray(v.clone()),
        ExplicitValue::RealArray(v) => DescriptorValue::RealArray(v.clone()),
        ExplicitValue::RefNoArray(v) => DescriptorValue::RefNoArray(v.clone()),
        ExplicitValue::TextList(v) => DescriptorValue::TextList(v.clone()),
        ExplicitValue::RawWords(v) => DescriptorValue::RawWords(v.clone()),
    }
}

fn compare_element_udas(
    parsed_a: &ParsedElement,
    parsed_b: &ParsedElement,
) -> (usize, Vec<AttributeCompareDiff>) {
    let collect = |parsed: &ParsedElement| -> BTreeMap<u32, (u16, DescriptorValue)> {
        let mut map = BTreeMap::new();
        for attr in &parsed.explicit_attributes {
            if attr.is_uda {
                map.insert(attr.hash, (attr.type_code, explicit_to_descriptor(&attr.value)));
            }
        }
        map
    };
    let udas_a = collect(parsed_a);
    let udas_b = collect(parsed_b);
    let hashes: BTreeSet<u32> = udas_a.keys().chain(udas_b.keys()).copied().collect();
    let mut diffs = Vec::new();
    for hash in &hashes {
        let a = udas_a.get(hash);
        let b = udas_b.get(hash);
        let equal = match (a, b) {
            (Some((ta, va)), Some((tb, vb))) => ta == tb && descriptor_values_equal(va, vb),
            _ => false,
        };
        if !equal {
            diffs.push(AttributeCompareDiff {
                hash: *hash,
                name: format!("uda:0x{hash:08X}"),
                a: a.map(|(_, v)| v.clone()),
                b: b.map(|(_, v)| v.clone()),
            });
        }
    }
    (hashes.len(), diffs)
}

fn compare_element_attributes(
    ext_a: &ElementExtraction,
    ext_b: &ElementExtraction,
    name_hash: u32,
    cachid_hash: u32,
    spamap_hash: Option<u32>,
    seeded_a: &HashSet<u32>,
    seeded_b: &HashSet<u32>,
) -> (usize, Vec<AttributeCompareDiff>) {
    let is_excluded = |hash: u32| {
        hash == name_hash || hash == cachid_hash || spamap_hash == Some(hash)
    };
    let mut compared = 0usize;
    let mut diffs = Vec::new();
    let by_b: BTreeMap<u32, _> = ext_b.attributes.iter().map(|row| (row.hash, row)).collect();
    let mut seen_a = HashSet::new();

    for row_a in &ext_a.attributes {
        if is_excluded(row_a.hash) {
            continue;
        }
        seen_a.insert(row_a.hash);
        let row_b = by_b.get(&row_a.hash).copied();
        let val_a = normalized_row_value(
            row_a.value.as_ref(),
            &row_a.status,
            row_a.storage_type_code,
            seeded_a.contains(&row_a.hash),
        );
        let val_b = row_b.and_then(|r| {
            normalized_row_value(
                r.value.as_ref(),
                &r.status,
                r.storage_type_code,
                seeded_b.contains(&r.hash),
            )
        });
        if val_a.is_some() || val_b.is_some() {
            compared += 1;
        }
        if !values_equal(val_a.as_ref(), val_b.as_ref()) {
            diffs.push(AttributeCompareDiff {
                hash: row_a.hash,
                name: row_a.name.clone(),
                a: val_a,
                b: val_b,
            });
        }
    }

    for row_b in &ext_b.attributes {
        if is_excluded(row_b.hash) || seen_a.contains(&row_b.hash) {
            continue;
        }
        let val_b = normalized_row_value(
            row_b.value.as_ref(),
            &row_b.status,
            row_b.storage_type_code,
            seeded_b.contains(&row_b.hash),
        );
        if val_b.is_some() {
            compared += 1;
            diffs.push(AttributeCompareDiff {
                hash: row_b.hash,
                name: row_b.name.clone(),
                a: None,
                b: val_b,
            });
        }
    }

    (compared, diffs)
}

fn diff_member_lists(a: &[RefNo], b: &[RefNo]) -> Vec<MemberDiff> {
    if a == b {
        return Vec::new();
    }
    let words_a: Vec<u32> = a.iter().flat_map(|r| [r.word0, r.word1]).collect();
    let words_b: Vec<u32> = b.iter().flat_map(|r| [r.word0, r.word1]).collect();
    compare_members(&words_a, &words_b)
        .into_iter()
        .map(|(kind, wa, wb)| {
            let unpack = |w: Option<Vec<u32>>| {
                w.map(|v| (RefNo::new(v[0], v[1]), v[2] as usize))
            };
            let ua = unpack(wa);
            let ub = unpack(wb);
            let refno = ua.or(ub).expect("member diff carries refno").0;
            MemberDiff {
                kind,
                refno,
                index_a: ua.map(|(_, idx)| idx),
                index_b: ub.map(|(_, idx)| idx),
            }
        })
        .collect()
}

fn is_non_reverse_system_table(name_hash: u32) -> bool {
    name_hash == db1_hash("NAME")
        || name_hash == db1_hash("TYPEX")
        || name_hash == db1_hash("SPAMAP")
        || name_hash == db1_hash("CLAIM")
}

fn filter_reverse_table(table: &mut Table, unreachable: &HashSet<RefNo>) {
    if table.key_dwords == 4 && table.value_dwords == 0 && !unreachable.is_empty() {
        table.entries.retain(|(key, _)| {
            let target = RefNo::new(key[0], key[1]);
            let owner = RefNo::new(key[2], key[3]);
            !unreachable.contains(&target) && !unreachable.contains(&owner)
        });
    }
}

fn collect_tables(
    engine: &mut ReadOnlyEngine,
    side: &'static str,
    unreachable: &HashSet<RefNo>,
) -> Result<BTreeMap<u32, Table>, CompareError> {
    let roots = engine.session().tables.clone();
    let mut tables = BTreeMap::new();
    for root in roots {
        if is_non_reverse_system_table(root.name_hash) {
            continue;
        }
        let table_name = name_of(root.name_hash);
        let (mut table, _) =
            walk_table(engine.pages_mut(), root.root).map_err(|detail| CompareError::Table {
                side,
                table: table_name,
                detail,
            })?;
        // Only reverse-reference tables (key [target.w0, target.w1, elem.w0, elem.w1],
        // 0 value words) are compared here. Skip non-reverse system tables (e.g. UDAs)
        // unless one side specifically holds a 4-word reverse shape.
        if (table.key_dwords, table.value_dwords) != (4, 0) {
            continue;
        }
        filter_reverse_table(&mut table, unreachable);
        tables.insert(root.name_hash, table);
    }
    Ok(tables)
}

fn compare_reverse_tables(
    engine_a: &mut ReadOnlyEngine,
    engine_b: &mut ReadOnlyEngine,
    unreachable_a: &HashSet<RefNo>,
    unreachable_b: &HashSet<RefNo>,
) -> Result<(usize, usize, usize, Vec<ReverseTableDiff>), CompareError> {
    let tables_a = collect_tables(engine_a, "side A", unreachable_a)?;
    let tables_b = collect_tables(engine_b, "side B", unreachable_b)?;
    let hashes: BTreeSet<u32> = tables_a.keys().chain(tables_b.keys()).copied().collect();
    let mut diffs = Vec::new();
    let mut edges_a = 0usize;
    let mut edges_b = 0usize;
    let empty = Table {
        key_dwords: 4,
        value_dwords: 0,
        entries: Vec::new(),
    };

    for hash in &hashes {
        let ta = tables_a.get(hash).unwrap_or(&empty);
        let tb = tables_b.get(hash).unwrap_or(&empty);
        edges_a += ta.entries.len();
        edges_b += tb.entries.len();
        let entry_diffs = compare_entries(ta, tb);
        if !entry_diffs.is_empty() {
            diffs.push(ReverseTableDiff {
                table_hash: *hash,
                table_name: name_of(*hash),
                entries_a: ta.entries.len(),
                entries_b: tb.entries.len(),
                differences: entry_diffs,
            });
        }
    }

    Ok((hashes.len(), edges_a, edges_b, diffs))
}

fn collect_spamap_table(
    engine: &mut ReadOnlyEngine,
    side: &'static str,
    unreachable: &HashSet<RefNo>,
) -> Result<Table, CompareError> {
    let root = engine
        .session()
        .tables
        .iter()
        .find(|t| t.name_hash == crate::index::SPAMAP_NAME_HASH)
        .map(|t| t.root);
    let Some(root) = root else {
        return Ok(Table {
            key_dwords: 4,
            value_dwords: 7,
            entries: Vec::new(),
        });
    };
    let (mut table, _) = walk_table(engine.pages_mut(), root).map_err(|detail| {
        CompareError::Table {
            side,
            table: "SPAMAP".to_string(),
            detail,
        }
    })?;
    if (table.key_dwords, table.value_dwords) != (4, 7) {
        return Err(CompareError::Table {
            side,
            table: "SPAMAP".to_string(),
            detail: format!(
                "expected 4-dword key and 7-dword value, got ({}, {})",
                table.key_dwords, table.value_dwords
            ),
        });
    }
    if !unreachable.is_empty() {
        table.entries.retain(|(key, _)| {
            !unreachable.contains(&RefNo::new(key[1], key[2]))
        });
    }
    Ok(table)
}

fn compare_spamap_table(
    engine_a: &mut ReadOnlyEngine,
    engine_b: &mut ReadOnlyEngine,
    unreachable_a: &HashSet<RefNo>,
    unreachable_b: &HashSet<RefNo>,
) -> Result<(usize, usize, Vec<TableDifference>), CompareError> {
    let ta = collect_spamap_table(engine_a, "side A", unreachable_a)?;
    let tb = collect_spamap_table(engine_b, "side B", unreachable_b)?;
    let diffs = compare_entries(&ta, &tb);
    Ok((ta.entries.len(), tb.entries.len(), diffs))
}
