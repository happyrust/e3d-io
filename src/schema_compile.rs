//! 只读的 schema、属性目录与 UDA 表编译逻辑。
//!
//! 本模块承接与具体 CLI 历史兼容格式无关的通用编译入口（[`compile_metadata_document`]、
//! [`compile_attr_info_document`] 与 [`compile_uda_table_document`]），供库调用方与 `e3d-descriptor` 共用。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use e3d_attlib::{db1_dehash, lookup_system_name, AttlibData};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::attlib_metadata::AttributeMetadataCatalog;
use crate::noun_catalog::{AttributeFieldRecord, CatalogAttribute, NounCatalog};
use crate::record::catalogue_expr;
use crate::record::descriptor::{word_name, DescriptorValue};
use crate::record::template::{NounTemplate, StorageDescriptor};
use crate::record::template_file::TemplateFile;
use crate::uda_catalog::{UdaCatalog, UdaDefaultResolution};

/// 收集目录下所有 `*vir.dat` 模板文件路径。
pub fn collect_vir_templates(
    template_dir: &Path,
    sort_by_lowercase_name: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut paths = fs::read_dir(template_dir)
        .map_err(|e| format!("read template directory {}: {e}", template_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.to_ascii_lowercase().ends_with("vir.dat"))
        })
        .collect::<Vec<_>>();
    if sort_by_lowercase_name {
        paths.sort_by_key(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        });
    } else {
        paths.sort();
    }
    if paths.is_empty() {
        return Err(format!(
            "no *vir.dat files found in {}",
            template_dir.display()
        ));
    }
    Ok(paths)
}

/// 将模板、attlib 与名词字段导出编译成标准 `e3d-parser-metadata` JSON 文档。
pub fn compile_metadata_document(
    template_dir: &Path,
    attlib_path: &Path,
    layout_path: &Path,
    fields_path: &Path,
) -> Result<Value, String> {
    let layout_text = fs::read_to_string(layout_path)
        .map_err(|e| format!("read {}: {e}", layout_path.display()))?;
    let fields_text = fs::read_to_string(fields_path)
        .map_err(|e| format!("read {}: {e}", fields_path.display()))?;
    let catalog = NounCatalog::parse(&layout_text, &fields_text)
        .map_err(|e| format!("validate noun catalog: {e}"))?;
    let noun_layout: Value = serde_json::from_str(&layout_text).map_err(|e| e.to_string())?;
    let attribute_fields: Value = serde_json::from_str(&fields_text).map_err(|e| e.to_string())?;

    let attlib = AttlibData::parse_file(attlib_path)?;
    let report_metadata = AttributeMetadataCatalog::parse_file(attlib_path, &attlib)?;

    let template_paths = collect_vir_templates(template_dir, true)?;

    let mut databases = Vec::with_capacity(template_paths.len());
    let mut source_templates = Vec::with_capacity(template_paths.len());
    let mut noun_payloads: HashMap<u32, Vec<String>> = HashMap::new();
    let mut variant_count = 0usize;
    let mut descriptor_count = 0usize;
    let mut empty_template_count = 0usize;

    for path in &template_paths {
        let name = file_name(path)?;
        let file_sha256 = sha256_file(path)?;
        let file_bytes = fs::metadata(path)
            .map_err(|e| format!("stat {}: {e}", path.display()))?
            .len();
        let mut file = TemplateFile::open(path).map_err(|e| e.to_string())?;
        let header = file.read_header().map_err(|e| e.to_string())?;
        let children = file.read_children(&header).map_err(|e| e.to_string())?;
        let mut nouns = Vec::with_capacity(children.len());

        for child in &children {
            let payload = file.read_payload(child).map_err(|e| {
                format!("read template {} noun 0x{:08X}: {e}", name, child.hash)
            })?;
            let payload_sha256 = sha256_words(&payload);
            noun_payloads
                .entry(child.hash)
                .or_default()
                .push(payload_sha256.clone());
            variant_count += 1;

            let (physical_status, attributes) = if payload.len() < 14 {
                empty_template_count += 1;
                ("empty", Vec::new())
            } else {
                let template =
                    NounTemplate::parse_template_payload(&payload, child.hash).map_err(|e| {
                        format!(
                            "parse template {} noun 0x{:08X}: {e}",
                            name, child.hash
                        )
                    })?;
                descriptor_count += template.attrs.len();
                let attributes = template
                    .attrs
                    .iter()
                    .enumerate()
                    .map(|(ordinal, descriptor)| {
                        let sem = attlib.attr_semantics(descriptor.hash);
                        let def = attlib
                            .all_attr_semantics()
                            .is_empty()
                            .then(|| attlib.attr_def(descriptor.hash))
                            .flatten();
                        json!({
                            "ordinal": ordinal,
                            "hash": descriptor.hash,
                            "name": attribute_name(descriptor.hash),
                            "report_name": report_metadata.report_name(descriptor.hash),
                            "stride": descriptor.stride,
                            "storage_type_code": descriptor.storage_type_code,
                            "logical_count": descriptor.logical_count,
                            "semantic_type_code": sem.map(|s| s.logical_type).or_else(|| def.map(|value| value.data_type)),
                            "semantic_kind": def.map(|value| value.kind),
                            "semantic_size": sem.map(|s| s.size).or_else(|| def.map(|value| value.size)),
                            "compact": slot_json(descriptor.compact),
                            "wide": slot_json(descriptor.wide),
                            "tail": descriptor.tail,
                        })
                    })
                    .collect::<Vec<_>>();
                ("descriptor", attributes)
            };

            nouns.push(json!({
                "noun_hash": child.hash,
                "noun_name": db1_dehash(child.hash),
                "physical_status": physical_status,
                "payload_words": payload.len(),
                "payload_sha256": payload_sha256,
                "attributes": attributes,
            }));
        }

        source_templates.push(json!({
            "file": name,
            "sha256": file_sha256,
            "bytes": file_bytes,
            "db_type_hash": header.template_type,
            "db_type": db1_dehash(header.template_type),
            "noun_count": children.len(),
        }));
        databases.push(json!({
            "db_type_hash": header.template_type,
            "db_type": db1_dehash(header.template_type),
            "template_file": name,
            "nouns": nouns,
        }));
    }

    let reused_nouns = noun_payloads
        .values()
        .filter(|payloads| payloads.len() > 1)
        .count();
    let differing_layout_nouns = noun_payloads
        .values()
        .filter(|payloads| payloads.len() > 1)
        .filter(|payloads| payloads.iter().collect::<HashSet<_>>().len() > 1)
        .count();

    Ok(json!({
        "schema_version": 1,
        "format": "e3d-parser-metadata",
        "generator": format!("e3d-io/{}", env!("CARGO_PKG_VERSION")),
        "sources": {
            "templates": source_templates,
            "attlib": source_file_json(attlib_path)?,
            "noun_layout": source_file_json(layout_path)?,
            "noun_attr_fields": source_file_json(fields_path)?,
        },
        "counts": {
            "database_types": databases.len(),
            "noun_variants": variant_count,
            "unique_nouns": noun_payloads.len(),
            "reused_nouns": reused_nouns,
            "differing_layout_nouns": differing_layout_nouns,
            "physical_descriptors": descriptor_count,
            "empty_templates": empty_template_count,
            "logical_nouns": catalog.noun_count(),
            "logical_declarations": catalog.declaration_count(),
            "attribute_fields": catalog.field_count(),
            "attribute_field_values": catalog.attribute_field_value_count(),
        },
        "databases": databases,
        "noun_layout": noun_layout,
        "attribute_fields": attribute_fields,
    }))
}

/// 从给定字典库与 `dicvir.dat` 编译标准 `e3d-uda-table/v1` JSON 文档。
pub fn compile_uda_table_document(
    dictionaries: &[&str],
    dicvir_path: &Path,
    attlib_path: &Path,
) -> Result<Value, String> {
    let attlib = AttlibData::parse_file(attlib_path)?;

    let mut catalog = UdaCatalog::default();
    let mut sources = Vec::with_capacity(dictionaries.len());
    for path in dictionaries {
        let path = Path::new(path);
        let one = UdaCatalog::read(path, dicvir_path, &attlib)?;
        sources.push(json!({
            "file": file_name(path)?,
            "sha256": sha256_file(path)?,
            "definitions": one.definitions().len(),
            "issues": one.issues().len(),
        }));
        catalog.merge_in_order(one);
    }

    let mut definitions = Vec::with_capacity(catalog.definitions().len());
    let mut by_noun: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut named = 0usize;
    let mut with_default = 0usize;
    let mut invalid_defaults = 0usize;
    for definition in catalog.definitions() {
        if definition.name.is_empty() {
            continue;
        }
        named += 1;
        let value_type = definition.value_type.as_deref().unwrap_or("");
        let att_type = uda_att_type(value_type);
        let resolution = definition.resolve_default();
        let (default_val, default_source) = match &resolution {
            UdaDefaultResolution::Value(value) => {
                with_default += 1;
                (attr_val_json(value, att_type), "dictionary")
            }
            UdaDefaultResolution::Invalid { .. } => {
                invalid_defaults += 1;
                (Value::Null, "invalid")
            }
            UdaDefaultResolution::Unset => (Value::Null, "unset"),
        };
        for noun in &definition.applicable_nouns {
            by_noun.entry(*noun).or_default().push(definition.key);
        }
        definitions.push(json!({
            "ukey": definition.key,
            "old_key": definition.old_key,
            "name": definition.name,
            "attr_name": format!(":{}", definition.name),
            "element_name": definition.element_name,
            "dynamic_name": definition.dynamic_name,
            "is_pseudo": definition.is_pseudo,
            "value_type": definition.value_type,
            "att_type": att_type,
            "is_array": value_type.ends_with("AR"),
            "length": definition.length,
            "nouns": definition.applicable_nouns,
            "default_val": default_val,
            "default_source": default_source,
            "type_zero": att_type_zero(att_type),
            "default_text": definition.default_text,
        }));
    }
    definitions.sort_by_key(|entry| entry["ukey"].as_u64().unwrap_or_default());
    for keys in by_noun.values_mut() {
        keys.sort_unstable();
        keys.dedup();
    }

    let issues = catalog
        .issues()
        .iter()
        .map(|issue| json!({"refno": issue.refno.to_string(), "detail": issue.detail}))
        .collect::<Vec<_>>();

    Ok(json!({
        "schema": "e3d-uda-table/v1",
        "generator": format!("e3d-io/{}", env!("CARGO_PKG_VERSION")),
        "sources": {
            "dictionaries": sources,
            "dicvir": source_file_json(dicvir_path)?,
            "attlib": source_file_json(attlib_path)?,
        },
        "counts": {
            "definitions": catalog.definitions().len(),
            "named": named,
            "with_dictionary_default": with_default,
            "invalid_defaults": invalid_defaults,
            "nouns": by_noun.len(),
            "issues": issues.len(),
        },
        "issues": issues,
        "by_noun": by_noun
            .iter()
            .map(|(noun, keys)| (noun.to_string(), json!(keys)))
            .collect::<serde_json::Map<_, _>>(),
        "definitions": definitions,
    }))
}

pub fn attribute_name(hash: u32) -> String {
    lookup_system_name(hash)
        .map(String::from)
        .or_else(|| db1_dehash(hash))
        .unwrap_or_else(|| format!("0x{hash:08X}"))
}

pub fn slot_json(slot: StorageDescriptor) -> Value {
    json!({
        "storage_words": slot.storage_words,
        "encoded_location": slot.location.raw,
        "word_offset": slot.location.word_offset(),
        "bool_bit": slot.location.bool_bit_index(),
        "flags": slot.flags,
    })
}

pub fn source_file_json(path: &Path) -> Result<Value, String> {
    Ok(json!({
        "file": file_name(path)?,
        "sha256": sha256_file(path)?,
        "bytes": fs::metadata(path)
            .map_err(|e| format!("stat {}: {e}", path.display()))?
            .len(),
    }))
}

pub fn write_output(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create output directory {}: {e}", parent.display()))?;
        }
    }
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(String::from)
        .ok_or_else(|| format!("path has no UTF-8 file name: {}", path.display()))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {} for hash: {e}", path.display()))?;
    Ok(sha256_bytes(&bytes))
}

fn sha256_words(words: &[u32]) -> String {
    let mut hasher = Sha256::new();
    for word in words {
        hasher.update(word.to_be_bytes());
    }
    format!("{:x}", hasher.finalize())
}

fn uda_att_type(value_type: &str) -> &'static str {
    match value_type.trim_end_matches("AR") {
        "TEXT" => "STRING",
        "WORD" => "WORD",
        "LOG" => "BOOL",
        "INT" => "INTEGER",
        "REAL" => "DOUBLE",
        "REF" => "ELEMENT",
        _ => "Unknown",
    }
}

fn att_type_zero(att_type: &str) -> Value {
    match att_type {
        "WORD" => json!({"WordType": "unset"}),
        "BOOL" => json!({"BoolType": false}),
        "INTEGER" => json!({"IntegerType": 0}),
        "DOUBLE" => json!({"DoubleType": 0.0}),
        "ELEMENT" => json!({"ElementType": ""}),
        _ => json!({"StringType": ""}),
    }
}

fn attr_val_json(value: &DescriptorValue, att_type: &str) -> Value {
    match value {
        DescriptorValue::Text(text) => json!({"StringType": text}),
        DescriptorValue::Word { raw, text } => json!({
            "WordType": text.clone().unwrap_or_else(|| db1_dehash(*raw).unwrap_or_default())
        }),
        DescriptorValue::Bool(flag) => json!({"BoolType": flag}),
        DescriptorValue::Int(number) => json!({"IntegerType": number}),
        DescriptorValue::Real(number) => json!({"DoubleType": number}),
        DescriptorValue::RefNo(refno) => json!({
            "ElementType": if refno.word0 == 0 && refno.word1 == 0 {
                String::new()
            } else {
                refno.to_string()
            }
        }),
        _ => att_type_zero(att_type),
    }
}

/// `all_attr_info` 文档编译参数。
pub struct AttrInfoCompileSpec<'a> {
    pub template_dir: &'a Path,
    pub attlib_path: &'a Path,
    pub catalog_layout_path: &'a Path,
    pub catalog_fields_path: &'a Path,
    pub flat_winner: &'a str,
    pub legacy_attr_info_path: Option<&'a Path>,
    pub include_compat: bool,
}

/// `all_attr_info` 编译结果，含 `e3d-attr-info/v2` 主文档与可选 v1 兼容文档。
pub struct AttrInfoCompileOutput {
    pub document: Value,
    pub compat_document: Option<Value>,
    pub compat_pairs: usize,
    pub compat_legacy_only_pairs: usize,
}

/// 将 `*vir.dat`、`attlib.dat` 与名词目录编译为 `e3d-attr-info/v2` 及可选 v1 兼容文档。
pub fn compile_attr_info_document(
    spec: &AttrInfoCompileSpec<'_>,
) -> Result<AttrInfoCompileOutput, String> {
    let flat_winner = spec.flat_winner.to_ascii_uppercase();
    let attlib = AttlibData::parse_file(spec.attlib_path)?;
    let report_metadata = AttributeMetadataCatalog::parse_file(spec.attlib_path, &attlib)?;
    let catalog = NounCatalog::read(spec.catalog_layout_path, spec.catalog_fields_path)
        .map_err(|error| format!("load noun catalog: {error}"))?;

    let legacy = match spec.legacy_attr_info_path {
        Some(path) => LegacyAttrInfo::read(path)?,
        None => LegacyAttrInfo::default(),
    };
    let derived_defaults = legacy.learn_default_rule(&catalog);

    let template_paths = collect_vir_templates(spec.template_dir, false)?;

    let mut by_db = serde_json::Map::new();
    let mut sources = Vec::with_capacity(template_paths.len());
    let mut flat: HashMap<(u32, u32), (String, u32, Value)> = HashMap::new();
    let mut flat_conflicts = Vec::new();
    let mut triples = 0usize;
    let mut nouns_seen: HashSet<u32> = HashSet::new();
    let mut verbatim = 0usize;
    let mut derived = 0usize;
    let mut with_descriptor_default = 0usize;

    for path in &template_paths {
        let mut file = TemplateFile::open(path).map_err(|e| e.to_string())?;
        let header = file.read_header().map_err(|e| e.to_string())?;
        let children = file.read_children(&header).map_err(|e| e.to_string())?;
        let db_type = header.template_type;
        let db_name = db1_dehash(db_type).unwrap_or_else(|| format!("0x{db_type:08X}"));
        sources.push(json!({
            "file": file_name(path)?,
            "sha256": sha256_file(path)?,
            "db_type_hash": db_type,
            "db_type": db_name,
            "noun_count": children.len(),
        }));

        let mut nouns = serde_json::Map::new();
        for child in &children {
            if file.read_payload(child).map_err(|e| e.to_string())?.len() < 14 {
                continue;
            }
            let template = NounTemplate::load_child(&mut file, child, child.hash)
                .map_err(|e| format!("parse {} noun 0x{:08X}: {e}", db_name, child.hash))?;
            if template.attrs.is_empty() {
                continue;
            }
            nouns_seen.insert(child.hash);

            let mut attrs = serde_json::Map::new();
            for (ordinal, descriptor) in template.attrs.iter().enumerate() {
                triples += 1;
                let hash = descriptor.hash;
                let name = attribute_name(hash);
                let catalog_attr = catalog
                    .noun(child.hash)
                    .and_then(|noun| noun.attrs.iter().find(|attribute| attribute.hash == hash));
                let fields = catalog.attribute_fields(hash);

                let (att_type, from_legacy_type) = match legacy.att_type(child.hash, hash) {
                    Some(value) => (value.to_string(), true),
                    None => (catalog_att_type(catalog_attr), false),
                };
                let is_array = catalog_attr.map(|a| a.is_array).unwrap_or(false);

                let (default_val, source) = match legacy.default_val(child.hash, hash) {
                    Some(value) => {
                        verbatim += 1;
                        (value.clone(), "verbatim")
                    }
                    None => {
                        derived += 1;
                        (
                            derived_defaults
                                .lookup(&att_type, fields)
                                .cloned()
                                .unwrap_or_else(|| fallback_default(&att_type, is_array)),
                            "derived",
                        )
                    }
                };

                let descriptor_default = crate::record::descriptor::extract_default_with_semantics(
                    descriptor,
                    attlib.attr_semantics(hash),
                    attlib
                        .all_attr_semantics()
                        .is_empty()
                        .then(|| attlib.attr_def(hash))
                        .flatten(),
                    &template.defaults,
                    name.clone(),
                )
                .and_then(|attribute| attribute.value)
                .map(|value| descriptor_value_json(&value));
                if descriptor_default.is_some() {
                    with_descriptor_default += 1;
                }

                let wide_raw = descriptor.wide.location.raw;
                let entry = json!({
                    "name": name,
                    "hash": hash,
                    "offset": wide_raw,
                    "default_val": default_val,
                    "att_type": att_type,
                    "ityp": Value::Null,
                    "ordinal": ordinal,
                    "storage_type_code": descriptor.storage_type_code,
                    "logical_count": descriptor.logical_count,
                    "stride": descriptor.stride,
                    "is_array": is_array,
                    "report_name": report_metadata.report_name(hash),
                    "compact": slot_json(descriptor.compact),
                    "wide": slot_json(descriptor.wide),
                    "implicit": descriptor.wide.location.word_offset() != 0,
                    "default_source": source,
                    "descriptor_default": descriptor_default,
                    "att_type_source": (if from_legacy_type { "legacy" } else { "catalog" }),
                    "db_type": db_type,
                });
                attrs.insert(hash.to_string(), entry.clone());

                let key = (child.hash, hash);
                let this_wins = db_name == flat_winner;
                match flat.get(&key) {
                    None => {
                        flat.insert(key, (db_name.clone(), wide_raw, entry));
                    }
                    Some((held_db, held_raw, _)) => {
                        let held_wins = held_db == &flat_winner;
                        if *held_raw != wide_raw {
                            let keep_held = held_wins || !this_wins;
                            flat_conflicts.push(json!({
                                "noun": db1_dehash(child.hash),
                                "noun_hash": child.hash,
                                "attr": attribute_name(hash),
                                "attr_hash": hash,
                                "kept_db": if keep_held { held_db.clone() } else { db_name.clone() },
                                "dropped_db": if keep_held { db_name.clone() } else { held_db.clone() },
                                "kept_offset": if keep_held { *held_raw } else { wide_raw },
                                "dropped_offset": if keep_held { wide_raw } else { *held_raw },
                            }));
                        }
                        if this_wins && !held_wins {
                            flat.insert(key, (db_name.clone(), wide_raw, entry));
                        }
                    }
                }
            }
            nouns.insert(child.hash.to_string(), Value::Object(attrs));
        }
        by_db.insert(db_type.to_string(), Value::Object(nouns));
    }

    let mut flat_entries: Vec<(u32, u32, Value)> = flat
        .into_iter()
        .map(|((noun, attr), (_, _, entry))| (noun, attr, entry))
        .collect();
    flat_entries.sort_by_key(|(noun, attr, _)| (*noun, *attr));

    let document = json!({
        "schema": "e3d-attr-info/v2",
        "generator": format!("e3d-io/{}", env!("CARGO_PKG_VERSION")),
        "flat_winner": flat_winner,
        "sources": {
            "templates": sources,
            "attlib": source_file_json(spec.attlib_path)?,
        },
        "counts": {
            "database_types": by_db.len(),
            "nouns": nouns_seen.len(),
            "triples": triples,
            "default_verbatim": verbatim,
            "default_derived": derived,
            "with_descriptor_default": with_descriptor_default,
            "flat_conflicts": flat_conflicts.len(),
        },
        "flat_conflicts": flat_conflicts,
        "by_db": by_db,
    });

    let (compat_document, compat_pairs, compat_legacy_only_pairs) = if spec.include_compat {
        let mut noun_map: serde_json::Map<String, Value> = serde_json::Map::new();
        for (&(noun, attr), entry) in &legacy.full_entries {
            let slot = noun_map
                .entry(noun.to_string())
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let Some(object) = slot.as_object_mut() {
                object.insert(attr.to_string(), entry.clone());
            }
        }
        let legacy_only_pairs = legacy
            .full_entries
            .keys()
            .filter(|key| {
                !flat_entries
                    .iter()
                    .any(|(noun, attr, _)| key == &&(*noun, *attr))
            })
            .count();
        for (noun, attr, entry) in &flat_entries {
            let slot = noun_map
                .entry(noun.to_string())
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let Some(object) = slot.as_object_mut() {
                object.insert(
                    attr.to_string(),
                    json!({
                        "name": entry["name"].clone(),
                        "hash": entry["hash"].clone(),
                        "offset": entry["offset"].clone(),
                        "default_val": entry["default_val"].clone(),
                        "att_type": entry["att_type"].clone(),
                        "ityp": Value::Null,
                    }),
                );
            }
        }
        let pairs = noun_map
            .values()
            .filter_map(Value::as_object)
            .map(|attrs| attrs.len())
            .sum::<usize>();
        let compat = json!({
            "noun_attr_info_map": noun_map,
            "named_attr_info_map": serde_json::Map::new(),
        });
        (Some(compat), pairs, legacy_only_pairs)
    } else {
        (None, 0, 0)
    };

    Ok(AttrInfoCompileOutput {
        document,
        compat_document,
        compat_pairs,
        compat_legacy_only_pairs,
    })
}

/// Stable status representation shared by descriptor and work-session queries.
pub fn attribute_status_json(status: &crate::record::descriptor::AttributeExtractionStatus) -> Value {
    use crate::record::descriptor::AttributeExtractionStatus;
    match status {
        AttributeExtractionStatus::Decoded => json!({"kind": "decoded"}),
        AttributeExtractionStatus::DecodedExplicit => json!({"kind": "decoded_explicit"}),
        AttributeExtractionStatus::TemplateDefault => json!({"kind": "template_default"}),
        AttributeExtractionStatus::CatalogDefault => json!({"kind": "catalog_default"}),
        AttributeExtractionStatus::RuntimeDerived { evaluator } => {
            json!({"kind": "runtime_derived", "evaluator": evaluator})
        }
        AttributeExtractionStatus::NonImplicit => json!({"kind": "non_implicit"}),
        AttributeExtractionStatus::DefaultRequired => json!({"kind": "default_required"}),
        #[allow(deprecated)]
        AttributeExtractionStatus::MetadataMissing => json!({"kind": "metadata_missing"}),
        AttributeExtractionStatus::Unsupported { detail } => {
            json!({"kind": "unsupported", "detail": detail})
        }
        AttributeExtractionStatus::OutOfBounds { detail } => {
            json!({"kind": "out_of_bounds", "detail": detail})
        }
    }
}

/// 将单个解析后的 [`DescriptorValue`] 序列化为诊断与描述符 JSON 视图。
pub fn descriptor_value_json(value: &DescriptorValue) -> Value {
    match value {
        DescriptorValue::Unset => json!({"kind": "unset"}),
        DescriptorValue::Bool(value) => json!(value),
        DescriptorValue::Int(value) => json!(value),
        DescriptorValue::Real(value) => json!(value),
        DescriptorValue::Text(value) => json!(value),
        DescriptorValue::RefNo(value) => json!({
            "word0": value.word0,
            "word1": value.word1,
            "display": value.to_string(),
        }),
        DescriptorValue::Word { raw, text } => json!({"raw": raw, "text": text}),
        DescriptorValue::IntArray(value) => json!(value),
        DescriptorValue::RealArray(value) => json!(value),
        DescriptorValue::BoolArray(value) => json!(value),
        DescriptorValue::RefNoArray(value) => Value::Array(
            value
                .iter()
                .map(|item| {
                    json!({
                        "word0": item.word0,
                        "word1": item.word1,
                        "display": item.to_string(),
                    })
                })
                .collect(),
        ),
        DescriptorValue::WordArray(value) => Value::Array(
            value
                .iter()
                .map(|raw| json!({"raw": raw, "text": word_name(*raw)}))
                .collect(),
        ),
        DescriptorValue::TextList(value) => json!(value),
        DescriptorValue::RawWords(value) => match catalogue_expr::render(value) {
            Some(expression) => json!({"words": value, "expression": expression}),
            None => json!(value),
        },
    }
}

fn catalog_att_type(attribute: Option<&CatalogAttribute>) -> String {
    let Some(attribute) = attribute else {
        return "Unknown".to_string();
    };
    match (attribute.type_name.as_str(), attribute.is_array) {
        ("INTEGER", true) => "INTVEC".to_string(),
        ("ELEMENT", true) => "RefU64Vec".to_string(),
        ("BOOLEAN", _) => "BOOL".to_string(),
        ("STRINGARRAY", _) => "STRING".to_string(),
        ("BLOB", _) => "Unknown".to_string(),
        (name, _) => name.to_string(),
    }
}

fn fallback_default(att_type: &str, is_array: bool) -> Value {
    if is_array {
        return match att_type {
            "INTEGER" | "INTVEC" => json!({ "IntArrayType": [] }),
            "DOUBLE" => json!({ "DoubleArrayType": [] }),
            "ELEMENT" | "RefU64Vec" => json!({ "RefU64Array": [] }),
            "STRING" => json!({ "StringArrayType": [] }),
            _ => json!({ "StringArrayType": [] }),
        };
    }
    match att_type {
        "BOOL" => json!({ "BoolType": false }),
        "INTEGER" => json!({ "IntegerType": 0 }),
        "DOUBLE" => json!({ "DoubleType": 0.0 }),
        "ELEMENT" => json!({ "ElementType": "" }),
        "WORD" => json!({ "WordType": "unset" }),
        "STRING" => json!({ "StringType": "" }),
        "POSITION" | "DIRECTION" | "ORIENTATION" => json!({ "Vec3Type": [0.0, 0.0, 0.0] }),
        "INTVEC" => json!({ "IntArrayType": [] }),
        "RefU64Vec" => json!({ "RefU64Array": [] }),
        _ => json!({ "StringType": "" }),
    }
}

#[derive(Default)]
struct LegacyAttrInfo {
    entries: HashMap<(u32, u32), (String, Value)>,
    full_entries: HashMap<(u32, u32), Value>,
}

impl LegacyAttrInfo {
    fn read(path: &Path) -> Result<Self, String> {
        let text =
            fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let root: Value =
            serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let map = root
            .get("noun_attr_info_map")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{} has no noun_attr_info_map object", path.display()))?;
        let mut entries = HashMap::new();
        let mut full_entries = HashMap::new();
        for (noun_key, attrs) in map {
            let Ok(noun) = noun_key.parse::<i64>() else {
                continue;
            };
            let Some(attrs) = attrs.as_object() else {
                continue;
            };
            for (attr_key, info) in attrs {
                let Ok(attr) = attr_key.parse::<i64>() else {
                    continue;
                };
                let att_type = info
                    .get("att_type")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string();
                let default_val = info.get("default_val").cloned().unwrap_or(Value::Null);
                entries.insert((noun as u32, attr as u32), (att_type, default_val));
                full_entries.insert((noun as u32, attr as u32), info.clone());
            }
        }
        Ok(Self {
            entries,
            full_entries,
        })
    }

    fn att_type(&self, noun: u32, attr: u32) -> Option<&str> {
        self.entries
            .get(&(noun, attr))
            .map(|(att_type, _)| att_type.as_str())
    }

    fn default_val(&self, noun: u32, attr: u32) -> Option<&Value> {
        self.entries
            .get(&(noun, attr))
            .map(|(_, default_val)| default_val)
    }

    fn learn_default_rule(&self, catalog: &NounCatalog) -> DefaultRule {
        let mut votes: HashMap<String, HashSet<String>> = HashMap::new();
        let mut sample: HashMap<String, Value> = HashMap::new();
        for (&(_, attr), (att_type, value)) in &self.entries {
            let key = DefaultRule::key(att_type, catalog.attribute_fields(attr));
            votes
                .entry(key.clone())
                .or_default()
                .insert(value.to_string());
            sample.entry(key).or_insert_with(|| value.clone());
        }
        let table = votes
            .into_iter()
            .filter(|(_, values)| values.len() == 1)
            .filter_map(|(key, _)| sample.remove(&key).map(|value| (key, value)))
            .collect();
        DefaultRule { table }
    }
}

struct DefaultRule {
    table: HashMap<String, Value>,
}

impl DefaultRule {
    fn key(att_type: &str, fields: Option<&AttributeFieldRecord>) -> String {
        let field = |name: &str| -> String {
            fields
                .and_then(|record| record.fields.get(name))
                .and_then(|value| value.get("i"))
                .and_then(Value::as_i64)
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string())
        };
        format!(
            "{att_type}|{}|{}|{}",
            field("DEFI"),
            field("DFDP"),
            field("SIZE")
        )
    }

    fn lookup(&self, att_type: &str, fields: Option<&AttributeFieldRecord>) -> Option<&Value> {
        self.table.get(&Self::key(att_type, fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_attr(type_name: &str, is_array: bool) -> CatalogAttribute {
        CatalogAttribute {
            name: "TEST".into(),
            hash: 1,
            type_code: 1,
            type_name: type_name.into(),
            is_array,
            max_size: 1,
            true_size: 1,
            is_uda: false,
            is_pseudo: false,
            hidden: false,
            no_claim: false,
            default_probe: String::new(),
        }
    }

    #[test]
    fn catalog_att_type_maps_array_and_legacy_names() {
        assert_eq!(catalog_att_type(None), "Unknown");
        assert_eq!(catalog_att_type(Some(&make_attr("INTEGER", true))), "INTVEC");
        assert_eq!(
            catalog_att_type(Some(&make_attr("ELEMENT", true))),
            "RefU64Vec"
        );
        assert_eq!(catalog_att_type(Some(&make_attr("BOOLEAN", false))), "BOOL");
        assert_eq!(
            catalog_att_type(Some(&make_attr("STRINGARRAY", true))),
            "STRING"
        );
        assert_eq!(catalog_att_type(Some(&make_attr("BLOB", false))), "Unknown");
        assert_eq!(catalog_att_type(Some(&make_attr("DOUBLE", true))), "DOUBLE");
        assert_eq!(
            catalog_att_type(Some(&make_attr("INTEGER", false))),
            "INTEGER"
        );
    }

    #[test]
    fn fallback_default_handles_scalar_and_array_types() {
        assert_eq!(
            fallback_default("INTEGER", true),
            json!({ "IntArrayType": [] })
        );
        assert_eq!(
            fallback_default("DOUBLE", true),
            json!({ "DoubleArrayType": [] })
        );
        assert_eq!(
            fallback_default("RefU64Vec", true),
            json!({ "RefU64Array": [] })
        );
        assert_eq!(
            fallback_default("STRING", true),
            json!({ "StringArrayType": [] })
        );
        assert_eq!(fallback_default("BOOL", false), json!({ "BoolType": false }));
        assert_eq!(
            fallback_default("DOUBLE", false),
            json!({ "DoubleType": 0.0 })
        );
        assert_eq!(
            fallback_default("POSITION", false),
            json!({ "Vec3Type": [0.0, 0.0, 0.0] })
        );
        assert_eq!(
            fallback_default("WORD", false),
            json!({ "WordType": "unset" })
        );
    }

    #[test]
    fn default_rule_votes_keep_only_unanimous_combinations() {
        let attr_agree_a = 1001u32;
        let attr_agree_b = 1002u32;
        let attr_conflict_a = 2001u32;
        let attr_conflict_b = 2002u32;
        let attr_query_match = 3001u32;
        let attr_query_conflict = 3002u32;

        let fields = format!(
            r#"{{
                "{attr_agree_a}": {{"name":"AGRA","f":{{"DEFI":{{"i":1}},"DFDP":{{"i":0}},"SIZE":{{"i":1}}}}}},
                "{attr_agree_b}": {{"name":"AGRB","f":{{"DEFI":{{"i":1}},"DFDP":{{"i":0}},"SIZE":{{"i":1}}}}}},
                "{attr_conflict_a}": {{"name":"CONA","f":{{"DEFI":{{"i":2}},"DFDP":{{"i":1}},"SIZE":{{"i":1}}}}}},
                "{attr_conflict_b}": {{"name":"CONB","f":{{"DEFI":{{"i":2}},"DFDP":{{"i":1}},"SIZE":{{"i":1}}}}}},
                "{attr_query_match}": {{"name":"QMAT","f":{{"DEFI":{{"i":1}},"DFDP":{{"i":0}},"SIZE":{{"i":1}}}}}},
                "{attr_query_conflict}": {{"name":"QCON","f":{{"DEFI":{{"i":2}},"DFDP":{{"i":1}},"SIZE":{{"i":1}}}}}}
            }}"#
        );
        let catalog = NounCatalog::parse("[]", &fields).unwrap();

        let mut legacy = LegacyAttrInfo::default();
        legacy.entries.insert(
            (10, attr_agree_a),
            ("INTEGER".into(), json!({ "IntegerType": 42 })),
        );
        legacy.entries.insert(
            (20, attr_agree_b),
            ("INTEGER".into(), json!({ "IntegerType": 42 })),
        );
        legacy.entries.insert(
            (10, attr_conflict_a),
            ("DOUBLE".into(), json!({ "DoubleType": 0.0 })),
        );
        legacy.entries.insert(
            (20, attr_conflict_b),
            ("DOUBLE".into(), json!({ "DoubleType": 1.0 })),
        );

        let rule = legacy.learn_default_rule(&catalog);
        assert_eq!(
            rule.lookup("INTEGER", catalog.attribute_fields(attr_query_match)),
            Some(&json!({ "IntegerType": 42 }))
        );
        assert_eq!(
            rule.lookup("DOUBLE", catalog.attribute_fields(attr_query_conflict)),
            None
        );
    }
}
