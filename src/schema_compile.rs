//! 只读的 schema 与 UDA 表编译逻辑。
//!
//! 本模块承接与具体 CLI 历史兼容格式无关的通用编译入口（[`compile_metadata_document`]
//! 与 [`compile_uda_table_document`]），供库调用方与 `e3d-descriptor` 共用。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use e3d_attlib::{db1_dehash, lookup_system_name, AttlibData};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::attlib_metadata::AttributeMetadataCatalog;
use crate::noun_catalog::NounCatalog;
use crate::record::descriptor::DescriptorValue;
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
                        let def = attlib.attr_def(descriptor.hash);
                        json!({
                            "ordinal": ordinal,
                            "hash": descriptor.hash,
                            "name": attribute_name(descriptor.hash),
                            "report_name": report_metadata.report_name(descriptor.hash),
                            "stride": descriptor.stride,
                            "storage_type_code": descriptor.storage_type_code,
                            "logical_count": descriptor.logical_count,
                            "semantic_type_code": def.map(|value| value.data_type),
                            "semantic_kind": def.map(|value| value.kind),
                            "semantic_size": def.map(|value| value.size),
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
