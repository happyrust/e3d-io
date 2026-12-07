use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::path::{Path, PathBuf};

use e3d_attlib::{db1_dehash, db1_hash, AttlibData};
use e3d_io::attlib_metadata::AttributeMetadataCatalog;
use e3d_io::index::{read_spamap, SpamapRead};
use e3d_io::noun_catalog::{NounCatalog, ReconciledSource};
use e3d_io::record::descriptor::{AttributeExtractionStatus, DescriptorValue, ElementExtraction};
use e3d_io::record::element::ParsedElement;
use e3d_io::record::template::{NounTemplate, StorageLayout, TemplateProvider};
use e3d_io::record::template_file::TemplateFile;
use e3d_io::refno::RefNo;
use e3d_io::schema::SchemaPack;
use e3d_io::session::content_diff::{self, ContentDiff, Side, TableRootWord, Treatment};
use e3d_io::schema_compile::{
    attribute_name, collect_vir_templates, compile_metadata_document, compile_uda_table_document,
    file_name, sha256_bytes, sha256_file, slot_json, source_file_json, write_output,
};
use e3d_io::session::{
    ChangeKind, ChangedElement, DbView, ElementDelta, SessionDiff, SessionSelector,
};
use e3d_io::spatial::census::{
    census_database, collect_database_inputs, display_path, entry_words, CENSUS_KEY0_READING,
};
use e3d_io::tty::{compare_element_attlist, AttlistCompareOptions, AttlistComparisonReport};
use e3d_io::uda_catalog::{UdaCatalog, UdaDefaultResolution};
use e3d_io::ReadOnlyEngine;
use serde_json::{json, Value};
use std::fs;

const DESIGN_TEMPLATE_TYPE: u32 = 0x000B_0692;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let command = args.next().ok_or_else(usage)?;
    if command == "spamap-census" {
        return spamap_census_command(args);
    }
    if command == "spamap-check" {
        return spamap_check_command(args);
    }
    if command == "branch-geometry" {
        return branch_geometry_command(args);
    }
    if command == "branch-members" {
        return branch_members_command(args);
    }
    if command == "session-tail-census" {
        return session_tail_census_command(args);
    }
    if command == "session-diff" {
        return session_diff_command(args);
    }
    if command == "compare-db" {
        return compare_db_command(args);
    }
    let mut options = parse_options(args)?;
    if command == "dump" {
        return dump_command(&options);
    }
    apply_schema_pack(&command, &mut options)?;
    if command == "next-word1" {
        let summary = next_word1_command(&options)?;
        println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if command == "compile-metadata" {
        let summary = compile_metadata(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "emit-attr-info" {
        let summary = emit_attr_info(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "emit-uda-table" {
        let summary = emit_uda_table(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "sessions" {
        let summary = sessions_command(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "page-words" {
        let summary = page_words_command(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "spamap" {
        let summary = spamap_command(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "world-frame" {
        let summary = world_frame_command(&options)?;
        println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if command == "diff" {
        let summary = diff_command(&options)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "project-dab-tags" {
        let project_root = required(&options, "project-root")?;
        let report = e3d_io::project_dabacon_tags(project_root)
            .map_err(|error| format!("aggregate project DAB tags: {error}"))?;
        println!(
            "{}",
            serde_json::to_string_pretty(&project_dabacon_tags_json(report))
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if command == "header" {
        let db = required(&options, "db")?;
        let engine = ReadOnlyEngine::open(db).map_err(|e| format!("open database: {e}"))?;
        let database = Path::new(db);
        let context = database.parent().unwrap_or(database);
        let evidence = e3d_io::project_version_evidence(context)
            .or_else(|_| e3d_io::database_version_evidence(database))
            .map_err(|e| format!("read database project version diagnostics: {e}"))?;
        let descriptor = engine.descriptor();
        let header = engine.header_diagnostics();
        let summary = json!({
            "db": db,
            "e3d_version": Value::Null,
            "automatic_schema_selection": "disabled",
            "version_diagnostic_source": "database-file",
            "version_diagnostic_field": evidence.source.field_name(),
            "version_diagnostic_raw_value": evidence.raw_value,
            "version_diagnostic_raw_text": evidence.raw_text,
            "version_diagnostic_session_page": evidence.session_page,
            "version_diagnostic_database": evidence.database,
            "dbnum": descriptor.db_mark,
            "db_type": descriptor.db_type_name(),
            "db_type_hash": descriptor.db_type_hash,
            "latest_ses_pgno": descriptor.latest_ses_pgno,
            "extent": descriptor.ext_no,
            "page_size": descriptor.page_size,
            "header_creation_info": header.creation_info,
            "header_template_version": header.template_version,
            "header_format": header.header_format,
            "selected_session_number": header.session_number,
            "selected_session_dabacon_version_tag": header.dabacon_version_tag,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let desvir = required(&options, "desvir")?;
    let attlib_path = required(&options, "attlib")?;
    let attlib = AttlibData::parse_file(attlib_path)?;
    let metadata = AttributeMetadataCatalog::parse_file(attlib_path, &attlib)?;
    let mut catalog = load_catalog(&options)?;
    if let Some(catalog) = catalog.as_mut() {
        catalog.apply_attlib_storage_aliases(&attlib, &metadata);
    }
    let template_type = options
        .get("template-type")
        .map(|value| parse_noun(value))
        .transpose()?
        .unwrap_or(DESIGN_TEMPLATE_TYPE);
    let mut provider = TemplateProvider::open(desvir, Some(template_type))
        .map_err(|e| format!("open descriptor template: {e}"))?;

    let output = match command.as_str() {
        "list-uda" => {
            let db = required(&options, "db")?;
            let noun = options
                .get("noun")
                .map(|value| parse_noun(value))
                .transpose()?;
            let uda = UdaCatalog::read(db, desvir, &attlib)?;
            let definitions = uda
                .definitions()
                .iter()
                .filter(|definition| noun.is_none_or(|noun| definition.applies_to(noun)))
                .map(|definition| {
                    let (resolved_default, default_resolution) = match definition.resolve_default()
                    {
                        UdaDefaultResolution::Unset => {
                            (value_json(&DescriptorValue::Unset), "unset")
                        }
                        UdaDefaultResolution::Value(ref value) => (value_json(value), "value"),
                        UdaDefaultResolution::Invalid { .. } => {
                            (value_json(&DescriptorValue::Unset), "invalid_for_type")
                        }
                    };
                    json!({
                        "refno": definition.refno.to_string(),
                        "owner": definition.owner.to_string(),
                        "key": definition.key,
                        "element_name": definition.element_name,
                        "name": definition.name,
                        "dynamic_name": definition.dynamic_name,
                        "is_pseudo": definition.is_pseudo,
                        "value_type_hash": definition.value_type_hash,
                        "value_type": definition.value_type,
                        "length": definition.length,
                        "applicable_nouns": definition.applicable_nouns,
                        "default_is_defined": definition.default_is_defined,
                        "default_type": definition.default_type,
                        "default_mode": definition.default_mode,
                        "default_text": definition.default_text,
                        "default_real": definition.default_real,
                        "default_location": definition.default_location,
                        "default_attribute": definition.default_attribute,
                        "default_expression": definition.default_expression,
                        "resolved_default": resolved_default,
                        "default_resolution": default_resolution,
                    })
                })
                .collect::<Vec<_>>();
            json!({
                "definition_count": uda.definitions().len(),
                "selected_count": definitions.len(),
                "issue_count": uda.issues().len(),
                "issues": uda.issues().iter().map(|issue| json!({
                    "refno": issue.refno.to_string(),
                    "detail": issue.detail,
                })).collect::<Vec<_>>(),
                "definitions": definitions,
            })
        }
        "describe" => {
            let noun = parse_noun(required(&options, "noun")?)?;
            let template = provider
                .template_for(noun)
                .map_err(|e| format!("load noun descriptor: {e}"))?
                .ok_or_else(|| format!("noun descriptor 0x{noun:08X} is missing"))?;
            describe_json(template, &attlib, &metadata, catalog.as_ref())
        }
        "extract" | "extract-complete" => {
            let db = required(&options, "db")?;
            let refno = parse_refno(required(&options, "refno")?)?;
            let uda = uda_enabled(&options)?;
            let mut engine = ReadOnlyEngine::open(db).map_err(|e| format!("open database: {e}"))?;
            let (mut extraction, parsed) = engine
                .extract_element_with_parsed(refno, &attlib, &mut provider)
                .map_err(|e| format!("extract element: {e}"))?;
            let dictionary_dbs = dictionary_databases(&options)?;
            if !uda && !dictionary_dbs.is_empty() {
                return Err(
                    "--dictionary-db/--dictionary-db-list needs --uda on: which dictionaries \
                     hold an element's UDA values is decided by the MDB, so reading them \
                     has to be asked for"
                        .into(),
                );
            }
            let uda_catalog = if uda && !dictionary_dbs.is_empty() {
                let dicvir = required(&options, "dicvir")?;
                let mut uda_catalog = UdaCatalog::default();
                for dictionary_db in dictionary_dbs {
                    uda_catalog.merge_in_order(UdaCatalog::read(dictionary_db, dicvir, &attlib)?);
                }
                Some(uda_catalog)
            } else {
                None
            };
            if command == "extract-complete" {
                let template = provider
                    .template_for(extraction.noun_hash)
                    .map_err(|e| format!("load noun descriptor: {e}"))?;
                let tty_path = required(&options, "tty-log")?;
                let capture = fs::read_to_string(tty_path)
                    .map_err(|e| format!("read TTY capture {tty_path}: {e}"))?;
                let reference_dbs = reference_databases(&options, db);
                let report = compare_element_attlist(
                    Some(&mut engine),
                    extraction,
                    &parsed.explicit_attributes,
                    &capture,
                    &AttlistCompareOptions {
                        uda_enabled: uda,
                        catalog: catalog.as_ref(),
                        metadata: &metadata,
                        uda_catalog: uda_catalog.as_ref(),
                        reference_dbs: &reference_dbs,
                        template,
                    },
                )?;
                complete_extraction_json(&report)
            } else {
                if let Some(catalog) = catalog.as_ref() {
                    catalog.enrich_extraction(&mut extraction);
                }
                if let Some(uda_catalog) = uda_catalog.as_ref() {
                    uda_catalog.materialize_for_element(&mut extraction, &parsed.explicit_attributes);
                }
                extraction_json(&extraction, &metadata)
            }
        }
        _ => return Err(usage()),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// Compile the complete installation schema into one deterministic JSON file.
///
/// Physical locations come only from every `*vir.dat` child payload.  The live
/// noun export and attribute-field export are retained verbatim at the top
/// level so consumers can join logical metadata without reconstructing it.
fn compile_metadata(options: &HashMap<String, String>) -> Result<Value, String> {
    let template_dir = PathBuf::from(required(options, "template-dir")?);
    let attlib_path = PathBuf::from(required(options, "attlib")?);
    let layout_path = PathBuf::from(required(options, "catalog-layout")?);
    let fields_path = PathBuf::from(required(options, "catalog-fields")?);
    let output_path = PathBuf::from(required(options, "output")?);

    let compiled =
        compile_metadata_document(&template_dir, &attlib_path, &layout_path, &fields_path)?;
    // Keep the checked-in artifact compact: the source catalogs already carry
    // 203k field values and pretty-printing more than doubles the byte size.
    let mut bytes = serde_json::to_vec(&compiled).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_output(&output_path, &bytes)?;

    Ok(json!({
        "output": output_path.display().to_string(),
        "sha256": sha256_bytes(&bytes),
        "bytes": bytes.len(),
        "counts": compiled["counts"].clone(),
    }))
}

/// Emit the `all_attr_info` replacement table (schema `e3d-attr-info/v2`).
///
/// Physical layout comes from every `*vir.dat` child payload and is keyed by
/// `(db_type, noun, attribute)` so the 41 nouns whose layout differs between
/// databases stay distinguishable. The flat `noun_attr_info_map` that the
/// legacy consumer reads is *not* written to disk; it is folded at load time
/// from `by_db`, and every slot that folding has to discard is listed in
/// `flat_conflicts` rather than silently dropped.
///
/// `att_type` and `default_val` cannot be recovered from the binary alone.
/// When a legacy `all_attr_info.json` is supplied its values are copied
/// verbatim, which makes the overlap regression-free by construction; the
/// derivation rule below only ever fills ground the legacy file never covered.
fn emit_attr_info(options: &HashMap<String, String>) -> Result<Value, String> {
    let template_dir = PathBuf::from(required(options, "template-dir")?);
    let attlib_path = PathBuf::from(required(options, "attlib")?);
    let output_path = PathBuf::from(required(options, "output")?);
    let flat_winner = options
        .get("flat-winner")
        .map(String::as_str)
        .unwrap_or("DESI")
        .to_ascii_uppercase();

    let attlib = AttlibData::parse_file(&attlib_path)?;
    let report_metadata = AttributeMetadataCatalog::parse_file(&attlib_path, &attlib)?;
    let catalog = load_catalog(options)?
        .ok_or("emit-attr-info requires --catalog-layout and --catalog-fields")?;

    let legacy = match options.get("legacy-attr-info") {
        Some(path) => LegacyAttrInfo::read(path)?,
        None => LegacyAttrInfo::default(),
    };
    let derived_defaults = legacy.learn_default_rule(&catalog);

    let template_paths = collect_vir_templates(&template_dir, false)?;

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

                // What the noun itself states this attribute defaults to, out
                // of `*vir.dat` chunks 1 and 2. Emitted beside `default_val`
                // rather than in place of it: the derived value is what the
                // current consumer already reads, and the two want comparing
                // before either replaces the other.
                let descriptor_default = e3d_io::record::descriptor::extract_default(
                    descriptor,
                    attlib.attr_def(hash),
                    &template.defaults,
                    name.clone(),
                )
                .and_then(|attribute| attribute.value)
                .map(|value| value_json(&value));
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
            "attlib": source_file_json(&attlib_path)?,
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

    let mut bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_output(&output_path, &bytes)?;

    // Optional v1-shaped sibling. `PdmsDatabaseInfo` has no `serde(default)` on
    // `noun_attr_info_map`, so until the loader learns to fold `by_db` itself a
    // drop-in file is the only way to A/B the new data against the old parser.
    let compat = match options.get("compat-output") {
        Some(path) => {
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
            let compat_document = json!({
                "noun_attr_info_map": noun_map,
                "named_attr_info_map": serde_json::Map::new(),
            });
            let mut compat_bytes =
                serde_json::to_vec(&compat_document).map_err(|e| e.to_string())?;
            compat_bytes.push(b'\n');
            let compat_path = PathBuf::from(path);
            write_output(&compat_path, &compat_bytes)?;
            json!({
                "output": compat_path.display().to_string(),
                "sha256": sha256_bytes(&compat_bytes),
                "bytes": compat_bytes.len(),
                "pairs": pairs,
                "legacy_only_pairs": legacy_only_pairs,
            })
        }
        None => Value::Null,
    };

    Ok(json!({
        "output": output_path.display().to_string(),
        "sha256": sha256_bytes(&bytes),
        "bytes": bytes.len(),
        "counts": document["counts"].clone(),
        "compat": compat,
    }))
}

/// Emit the project's UDA definitions as a standalone table.
///
/// `all_attr_info.json` cannot carry these: UDAs live in a Dictionary database
/// rather than in `*vir.dat`, so the descriptor pipeline never sees them. The
/// consumer needs three things this table supplies and nothing else does —
/// which nouns a UDA applies to (`ELEL`), what it is called (`STUDNA`, or
/// `DYUDNA` for dynamically installed ones), and what it defaults to (`DFLT`
/// type-checked against `UTYP`). Most UDAs on a real element are the default:
/// nothing is stored on the element at all, and E3D prints the Dictionary
/// value.
///
/// Defaults are written in the same `AttrVal` tag shape `all_attr_info.json`
/// uses, so a consumer can deserialise both with one type.
fn emit_uda_table(options: &HashMap<String, String>) -> Result<Value, String> {
    let attlib_path = PathBuf::from(required(options, "attlib")?);
    let dicvir_path = PathBuf::from(required(options, "dicvir")?);
    let output_path = PathBuf::from(required(options, "output")?);
    let dictionaries = dictionary_databases(options)?;
    if dictionaries.is_empty() {
        return Err("emit-uda-table requires --dictionary-db or --dictionary-db-list".into());
    }

    let document = compile_uda_table_document(&dictionaries, &dicvir_path, &attlib_path)?;
    let mut bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_output(&output_path, &bytes)?;

    Ok(json!({
        "output": output_path.display().to_string(),
        "sha256": sha256_bytes(&bytes),
        "bytes": bytes.len(),
        "counts": document["counts"].clone(),
    }))
}

/// `DbAttributeType` variant name implied by the logical catalog.
///
/// The legacy file folds array-ness into the type name for integers and
/// element references (`INTVEC`, `RefU64Vec`) but not for doubles, so this
/// mirrors that quirk rather than normalising it — the goal is byte-level
/// agreement with the consumer's existing expectations, not a tidier taxonomy.
fn catalog_att_type(attribute: Option<&e3d_io::noun_catalog::CatalogAttribute>) -> String {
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

/// The previous `all_attr_info.json`, read only so its hand-curated
/// `att_type` and `default_val` survive the migration untouched.
#[derive(Default)]
struct LegacyAttrInfo {
    entries: HashMap<(u32, u32), (String, Value)>,
    full_entries: HashMap<(u32, u32), Value>,
}

impl LegacyAttrInfo {
    fn read(path: &str) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
        let root: Value = serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))?;
        let map = root
            .get("noun_attr_info_map")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{path} has no noun_attr_info_map object"))?;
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

    /// Learn `(att_type, DEFI, DFDP, SIZE) -> default_val` from the legacy
    /// file instead of hard-coding it. Combinations the legacy file disagrees
    /// with itself about are dropped, so a learned rule is only ever applied
    /// where the evidence was unanimous.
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
    fn key(att_type: &str, fields: Option<&e3d_io::noun_catalog::AttributeFieldRecord>) -> String {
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

    fn lookup(
        &self,
        att_type: &str,
        fields: Option<&e3d_io::noun_catalog::AttributeFieldRecord>,
    ) -> Option<&Value> {
        self.table.get(&Self::key(att_type, fields))
    }
}

fn complete_extraction_json(report: &AttlistComparisonReport) -> Value {
    let extraction = &report.extraction;
    let source_counts: HashMap<&'static str, usize> = report
        .source_counts
        .iter()
        .map(|(source, count)| (source.as_str(), *count))
        .collect();
    let comparison_counts: HashMap<&'static str, usize> = report
        .comparison_counts
        .iter()
        .map(|(comparison, count)| (comparison.as_str(), *count))
        .collect();
    let catalog_missing_from_tty = report
        .catalog_comparison
        .catalog_missing_from_tty
        .iter()
        .map(|attr| json!({"hash": attr.hash, "name": attr.name, "report_name": attr.report_name}))
        .collect::<Vec<_>>();
    json!({
        "refno": {
            "word0": extraction.refno.word0,
            "word1": extraction.refno.word1,
            "display": extraction.refno.to_string(),
        },
        "owner": extraction.owner.to_string(),
        "noun_hash": extraction.noun_hash,
        "noun_name": extraction.noun_name,
        "tty_row_count": report.rows.len(),
        "tty_unique_count": report.tty_unique_count,
        "omitted_row_count": 0,
        "uda_enabled": report.uda_enabled,
        "deferred_uda_row_count": report.deferred_uda.len(),
        "deferred_uda_rows": report.deferred_uda.iter().map(|row| json!({
            "name": row.name,
            "rendered_value": row.rendered_value,
        })).collect::<Vec<_>>(),
        "source_counts": source_counts,
        "comparison_counts": comparison_counts,
        "catalog_comparison": {
            "enabled": report.catalog_comparison.enabled,
            "noun_present": report.catalog_comparison.noun_present,
            "logical_attribute_count": report.catalog_comparison.logical_attribute_count,
            "catalog_missing_from_tty": catalog_missing_from_tty,
            "tty_not_in_catalog": report.catalog_comparison.tty_not_in_catalog,
        },
        "attributes": report.rows.iter().map(|row| json!({
            "ordinal": row.ordinal,
            "name": row.name,
            "rendered_value": row.rendered_value,
            "source": row.source.as_str(),
            "binary_name": row.binary_name,
            "binary_status": row.binary_status.as_ref().map(status_json),
            "binary_value": row.binary_value.as_ref().map(value_json),
            "resolved_reference_name": row.resolved_reference_name,
            "comparison": row.comparison.as_str(),
        })).collect::<Vec<_>>(),
    })
}

fn project_dabacon_tags_json(report: e3d_io::ProjectDabaconTagReport) -> Value {
    let e3d_io::ProjectDabaconTagReport {
        root,
        discovered_databases,
        databases,
        issues,
        latest_tag_database_counts,
        historical_tag_session_counts,
        historical_tag_database_counts,
        latest_untagged_databases,
        historical_untagged_databases,
        historical_untagged_sessions,
    } = report;
    let readable_databases = databases.len();
    let issue_count = issues.len();
    let databases = databases
        .into_iter()
        .map(|database| {
            let e3d_io::DatabaseDabaconTagReport {
                database,
                dbnum,
                db_type_hash,
                db_type_name,
                latest_session_number,
                latest_dabacon_version_tag,
                retained_sessions,
                historical_tag_session_counts,
                untagged_retained_sessions,
            } = database;
            let retained_session_count = retained_sessions.len();
            let sessions = retained_sessions
                .into_iter()
                .map(|session| {
                    json!({
                        "session_number": session.session_number,
                        "session_page": session.session_page,
                        "dabacon_version_tag": session.dabacon_version_tag,
                    })
                })
                .collect::<Vec<_>>();
            json!({
                "database": database,
                "dbnum": dbnum,
                "db_type_hash": db_type_hash,
                "db_type": db_type_name,
                "latest_session_number": latest_session_number,
                "latest_dabacon_version_tag": latest_dabacon_version_tag,
                "retained_session_count": retained_session_count,
                "historical_tag_session_counts": historical_tag_session_counts,
                "untagged_retained_sessions": untagged_retained_sessions,
                "sessions": sessions,
            })
        })
        .collect::<Vec<_>>();
    let issues = issues
        .into_iter()
        .map(|issue| {
            json!({
                "database": issue.database,
                "detail": issue.detail,
            })
        })
        .collect::<Vec<_>>();
    let tagged_historical_sessions: usize = historical_tag_session_counts.values().sum();

    json!({
        "project_root": root,
        "release_selection": "diagnostic_only",
        "discovered_databases": discovered_databases,
        "readable_databases": readable_databases,
        "issue_count": issue_count,
        "issues": issues,
        "latest": {
            "tag_database_counts": latest_tag_database_counts,
            "untagged_databases": latest_untagged_databases,
        },
        "history": {
            "tag_session_counts": historical_tag_session_counts,
            "tag_database_counts": historical_tag_database_counts,
            "tagged_sessions": tagged_historical_sessions,
            "untagged_databases": historical_untagged_databases,
            "untagged_sessions": historical_untagged_sessions,
        },
        "databases": databases,
    })
}

/// `sessions --db PATH`: the retained session chain, newest first.
///
/// The chain is what a range can be cut at. `MERGE CHANGES` leaves holes —
/// `ams7000_0001` keeps 1, 237, 238, 262 and 263 of its 263 sessions — and a
/// caller choosing `--from` needs to see them before `diff` refuses a number
/// that is not there.
fn sessions_command(options: &HashMap<String, String>) -> Result<Value, String> {
    let db = required(options, "db")?;
    let mut view = DbView::open(db).map_err(|e| format!("open database {db}: {e}"))?;
    let chain = view
        .walk_sessions()
        .map_err(|e| format!("walk the session chain of {db}: {e}"))?;
    let db_type = db_type_name(&mut view);
    let descriptor = view.descriptor();
    Ok(json!({
        "db": db,
        "db_num": descriptor.db_mark,
        "db_type": db_type,
        "newest": chain.first().map(|s| s.sesno),
        "oldest": chain.last().map(|s| s.sesno),
        "retained": chain.len(),
        "sessions": chain.iter().map(session_json).collect::<Vec<_>>(),
    }))
}

/// Read-only allocation oracle. Until counter semantics is confirmed, the
/// effective expectation remains the index maximum plus one.
fn next_word1_command(options: &HashMap<String, String>) -> Result<Value, String> {
    use e3d_io::index::IndexCursor;
    use e3d_io::meta::bucket::BucketTable;
    let db = required(options, "db")?;
    let extent: u32 = required(options, "extent")?.parse().map_err(|e| format!("invalid --extent: {e}"))?;
    let at = options.get("session").map(|n| n.parse::<u32>().map(SessionSelector::Exact))
        .transpose().map_err(|e| format!("invalid --session: {e}"))?.unwrap_or(SessionSelector::Latest);
    let mut view = DbView::open_at(db, at).map_err(|e| format!("open: {e}"))?;
    let sesno = view.selected_session();
    let before = view.stats().pages_read;
    let mut cursor = IndexCursor::new(&mut view);
    let found = match extent.checked_add(1) {
        Some(next) => cursor.last_before(RefNo::new(next, 0)),
        None => cursor.last(),
    }.map_err(|e| e.to_string())?;
    let seek_max = found.filter(|r| r.refno.word0 == extent).map(|r| r.refno.word1);
    let seek_reads = view.stats().pages_read - before;
    let mut cursor = IndexCursor::new(&mut view);
    let mut scan_max: Option<u32> = None;
    let mut previous = None;
    let mut keys = 0u64;
    for record in cursor.walk() {
        let record = record.map_err(|e| e.to_string())?;
        if previous.is_some_and(|p| p >= record.refno) { return Err(format!("index not strictly ordered at {}", record.refno)); }
        previous = Some(record.refno);
        keys += 1;
        if record.refno.word0 == extent { scan_max = Some(scan_max.map_or(record.refno.word1, |m| m.max(record.refno.word1))); }
    }
    if seek_max != scan_max { return Err(format!("scan {scan_max:?} disagrees with seek {seek_max:?}")); }
    let index_next = scan_max.unwrap_or(0).checked_add(1).ok_or_else(|| "word1 exhausted".to_string())?;
    let bucket = view.pages_mut().get_page(1).map_err(|e| e.to_string()).and_then(BucketTable::parse);
    let (counter_use, counter, floor, bucket_error) = match bucket {
        Ok(table) => {
            let counter = table.next_word1(extent);
            ("next_available", counter, counter, None)
        }
        Err(error) => ("unavailable", None, None, Some(error)),
    };
    let next = index_next.max(floor.unwrap_or(0));
    Ok(json!({"db":db,"sesno":sesno,"extent":extent,"index_keys":keys,
        "scan_max_word1":scan_max,"seek_max_word1":seek_max,"index_next_word1":index_next,
        "seek_page_reads":seek_reads,"bucket_counter":counter,"counter_use":counter_use,
        "bucket_error":bucket_error,"bucket_floor":floor,"next_word1":next}))
}

/// The database type (`DESI`, `CATA`, …): the db1 hash at +0x20 of page 0,
/// which is what says which `*vir.dat` decodes this file's records.
fn db_type_name(view: &mut DbView) -> Option<String> {
    let page0 = view.pages_mut().get_page(0).ok()?;
    let hash = u32::from_be_bytes(page0.get(0x20..0x24)?.try_into().ok()?);
    db1_dehash(hash)
}

fn session_json(session: &e3d_io::session::SessionPage) -> Value {
    json!({
        "sesno": session.sesno,
        "page": session.page.page,
        "previous_page": session.previous.map(|p| p.page),
        "index_root": session.index_root.page,
        "end_page": session.end.page,
        "user": session.user,
        "comment": session.comment,
        "date": session.date.map(|date| date.to_string()),
        "utc_date": session.utc_date.map(|date| date.to_string()),
        "zone_offset_seconds": session.zone_offset_seconds(),
        "stamp_words": session.stamp_words,
        "tail": session.tail.map(|tail| {
            json!({
                "runum": tail.runum,
                "memext": tail.memext,
                "mempps": tail.mempps,
                "base_sesno": tail.base_sesno,
                "reason": tail.reason,
                "linkps": tail.linkps,
            })
        }),
    })
}

/// `page-words --db PATH --page N|latest`: every 4-byte word of one page,
/// decoded big-endian. `latest` resolves to the newest session page.
fn page_words_command(options: &HashMap<String, String>) -> Result<Value, String> {
    let db = required(options, "db")?;
    let mut view = DbView::open(db).map_err(|e| format!("open database {db}: {e}"))?;
    let page_arg = required(options, "page")?;
    let page_no = if page_arg == "latest" {
        view.session().page.page
    } else {
        page_arg
            .parse::<u32>()
            .map_err(|e| format!("--page {page_arg}: {e}"))?
    };
    let words = page_words(&mut view, page_no)?;
    Ok(json!({ "db": db, "page": page_no, "words": words }))
}

/// The words of page `page_no`, big-endian.
fn page_words(view: &mut DbView, page_no: u32) -> Result<Vec<u32>, String> {
    let page = view
        .pages_mut()
        .get_page(page_no)
        .map_err(|e| format!("read page {page_no}: {e}"))?;
    Ok(page
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_be_bytes(*w))
        .collect())
}

/// `session-tail-census --input FILE_OR_DIR … [--session FILE=N]`: the newest
/// (or named) session's words 17–24 and 505–510, plus enough of its comment
/// to tell `SAVEWORK` from `Saving Meta Data` sessions. Input collection and
/// error reporting mirror `spamap-census`.
fn session_tail_census_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut sessions: BTreeMap<PathBuf, u32> = BTreeMap::new();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--input" => inputs.push(PathBuf::from(value)),
            "--session" => {
                let (file, sesno) = value
                    .rsplit_once('=')
                    .ok_or_else(|| format!("--session takes FILE=N, got {value}"))?;
                let sesno = sesno
                    .parse()
                    .map_err(|e| format!("--session {value}: {e}"))?;
                sessions.insert(PathBuf::from(file), sesno);
            }
            other => {
                return Err(format!(
                    "session-tail-census takes --input and --session, got {other}"
                ))
            }
        }
    }
    if inputs.is_empty() {
        return Err("session-tail-census needs at least one --input".into());
    }

    let (databases, not_databases, mut errors) = collect_database_inputs(&inputs, true, false);
    if let Some(stray) = sessions.keys().find(|file| !databases.contains(file)) {
        return Err(format!(
            "--session names {}, which is not a database among the inputs",
            stray.display()
        ));
    }

    let mut reports = Vec::new();
    for path in &databases {
        match session_tail_report(path, sessions.get(path).copied()) {
            Ok(report) => reports.push(report),
            Err(error) => errors.push((display_path(path), error)),
        }
    }
    errors.sort();
    let summary = json!({
        "databases": reports,
        "not_databases": not_databases,
        "errors": errors.iter().map(|(path, error)| json!({ "path": path, "error": error })).collect::<Vec<_>>(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
    );
    if !errors.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// One database's tail census, at `session` or the newest.
fn session_tail_report(path: &Path, session: Option<u32>) -> Result<Value, String> {
    let at = session.map_or(SessionSelector::Latest, SessionSelector::Exact);
    let mut view = DbView::open_at(path, at).map_err(|e| format!("open: {e}"))?;
    let sesno = view.session().sesno;
    let page_no = view.session().page.page;
    let comment_head: String = view.session().comment.chars().take(40).collect();
    let tail = view.session().tail;
    let words = page_words(&mut view, page_no)?;
    Ok(json!({
        "path": display_path(path),
        "sesno": sesno,
        "session_page": page_no,
        "comment_head": comment_head,
        "words_17_24": words.get(17..25).unwrap_or(&[]),
        "tail": tail.map(|tail| {
            json!({
                "runum": tail.runum,
                "memext": tail.memext,
                "mempps": tail.mempps,
                "base_sesno": tail.base_sesno,
                "reason": tail.reason,
                "linkps": tail.linkps,
            })
        }),
    }))
}

/// `session-diff --input-a PATH --input-b PATH [--session-a N] [--session-b M]
/// [--page0] [--content [--base N]] --exempt-file TSV`: word-by-word diff of
/// two session pages (and optionally page 0). With `--content`, also what the
/// two sessions hold, each read as a change to the newest session the two
/// files share or to `--base`: the elements changed, their records, every
/// table and page 1 (`e3d_io::session::content_diff`). The report ends with a
/// `summary` that counts, scope by scope, the differences and the ones the
/// exemption table does not accept. Exit 0 when it accepts all of them.
fn compare_db_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    use e3d_io::session::compare::{
        compare_databases, CompareOptions, DbCompareReport, ElementCompareKind, MemberDiff,
    };
    use e3d_io::session::content_diff::TableDifference;

    let mut path_a: Option<String> = None;
    let mut path_b: Option<String> = None;
    let mut schema: Option<PathBuf> = None;
    let mut session_a: Option<u32> = None;
    let mut session_b: Option<u32> = None;
    let mut include_spatial = false;
    let mut limit = usize::MAX;

    while let Some(arg) = args.next() {
        if arg == "--include-spatial" {
            include_spatial = true;
            continue;
        }
        if let Some(flag) = arg.strip_prefix("--") {
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for --{flag}"))?;
            match flag {
                "a" | "input-a" => path_a = Some(value),
                "b" | "input-b" => path_b = Some(value),
                "schema" => schema = Some(PathBuf::from(value)),
                "session-a" => {
                    session_a = Some(
                        value
                            .parse::<u32>()
                            .map_err(|e| format!("--session-a {value}: {e}"))?,
                    )
                }
                "session-b" => {
                    session_b = Some(
                        value
                            .parse::<u32>()
                            .map_err(|e| format!("--session-b {value}: {e}"))?,
                    )
                }
                "limit" => {
                    limit = value
                        .parse::<usize>()
                        .map_err(|e| format!("--limit {value}: {e}"))?
                }
                other => {
                    return Err(format!(
                        "compare-db takes A B [--a PATH] [--b PATH] [--schema PACK_DIR] [--session-a N] [--session-b N] [--include-spatial] [--limit N], got --{other}"
                    ));
                }
            }
        } else if path_a.is_none() {
            path_a = Some(arg);
        } else if path_b.is_none() {
            path_b = Some(arg);
        } else {
            return Err(format!("unexpected positional argument: {arg}"));
        }
    }

    let path_a = path_a.ok_or("compare-db needs database A")?;
    let path_b = path_b.ok_or("compare-db needs database B")?;
    let schema = schema
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31")));
    let binaries = schema.join("binaries");
    let attlib =
        AttlibData::parse_file(binaries.join("attlib.dat")).map_err(|e| format!("attlib: {e}"))?;
    let mut provider = TemplateProvider::open(binaries.join("desvir.dat"), Some(DESIGN_TEMPLATE_TYPE))
        .map_err(|e| format!("desvir: {e}"))?;

    let report: DbCompareReport = compare_databases(
        &path_a,
        &path_b,
        &attlib,
        &mut provider,
        &CompareOptions {
            session_a,
            session_b,
            include_spatial,
        },
    )
    .map_err(|e| e.to_string())?;

    let member_json = |m: &MemberDiff| {
        json!({
            "kind": m.kind,
            "refno": m.refno.to_string(),
            "index_a": m.index_a,
            "index_b": m.index_b,
        })
    };
    let table_diff_json = |d: &TableDifference| {
        let edge = (d.key.len() == 4).then(|| {
            json!({
                "target": RefNo::new(d.key[0], d.key[1]).to_string(),
                "element": RefNo::new(d.key[2], d.key[3]).to_string(),
            })
        });
        json!({
            "kind": d.kind.name(),
            "key": d.key,
            "edge": edge,
            "a": d.a,
            "b": d.b,
        })
    };
    let spatial_diff_json = |d: &TableDifference| {
        let entry = (d.key.len() == 4).then(|| {
            json!({
                "key0": d.key[0],
                "refno": RefNo::new(d.key[1], d.key[2]).to_string(),
                "k": d.key[3],
            })
        });
        json!({
            "kind": d.kind.name(),
            "key": d.key,
            "entry": entry,
            "a": d.a,
            "b": d.b,
        })
    };

    let element_diffs_json: Vec<Value> = report
        .element_diffs
        .iter()
        .take(limit)
        .map(|diff| match &diff.kind {
            ElementCompareKind::OnlyA { noun_hash, noun } => json!({
                "refno": diff.refno.to_string(),
                "kind": "only_a",
                "noun_hash": noun_hash,
                "noun": noun,
            }),
            ElementCompareKind::OnlyB { noun_hash, noun } => json!({
                "refno": diff.refno.to_string(),
                "kind": "only_b",
                "noun_hash": noun_hash,
                "noun": noun,
            }),
            ElementCompareKind::Changed {
                noun_hash_a,
                noun_a,
                noun_hash_b,
                noun_b,
                owner,
                members,
                name,
                attributes,
            } => json!({
                "refno": diff.refno.to_string(),
                "kind": "changed",
                "noun_a": noun_a,
                "noun_b": noun_b,
                "noun_diff": noun_hash_a != noun_hash_b,
                "owner": owner.map(|(a, b)| json!({"a": a.to_string(), "b": b.to_string()})),
                "members": members.iter().map(member_json).collect::<Vec<_>>(),
                "name": name.as_ref().map(|(a, b)| json!({"a": a, "b": b})),
                "attributes": attributes.iter().map(|attr| json!({
                    "hash": attr.hash,
                    "name": attr.name,
                    "a": attr.a.as_ref().map(value_json),
                    "b": attr.b.as_ref().map(value_json),
                })).collect::<Vec<_>>(),
            }),
        })
        .collect();

    let total_diffs = report.total_diffs();
    let payload = json!({
        "db_a": path_a,
        "db_b": path_b,
        "session_a": report.session_a,
        "session_b": report.session_b,
        "elements_a": report.elements_a,
        "elements_b": report.elements_b,
        "attribute_rows_compared": report.attribute_rows_compared,
        "reverse_tables_compared": report.reverse_tables_compared,
        "reverse_edges_a": report.reverse_edges_a,
        "reverse_edges_b": report.reverse_edges_b,
        "unreachable_a": report.unreachable_a.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "unreachable_b": report.unreachable_b.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "world_members": report.world_members.iter().map(member_json).collect::<Vec<_>>(),
        "element_diffs_total": report.element_diffs.len(),
        "element_diffs": element_diffs_json,
        "reverse_table_diffs": report.reverse_table_diffs.iter().take(limit).map(|t| json!({
            "table_hash": t.table_hash,
            "table_name": t.table_name,
            "entries_a": t.entries_a,
            "entries_b": t.entries_b,
            "differences": t.differences.iter().map(table_diff_json).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "spatial_entries_a": report.spatial_entries_a,
        "spatial_entries_b": report.spatial_entries_b,
        "spatial_table_diffs": report.spatial_table_diffs.iter().take(limit).map(spatial_diff_json).collect::<Vec<_>>(),
        "total_diffs": total_diffs,
        "pass": total_diffs == 0,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
    );
    if total_diffs > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn session_diff_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut input_a = None;
    let mut input_b = None;
    let mut session_a = None;
    let mut session_b = None;
    let mut with_page0 = false;
    let mut with_content = false;
    let mut base = None;
    let mut exempt_file = None;
    while let Some(flag) = args.next() {
        if flag == "--page0" {
            with_page0 = true;
            continue;
        }
        if flag == "--content" {
            with_content = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--input-a" => input_a = Some(value),
            "--input-b" => input_b = Some(value),
            "--session-a" => {
                session_a = Some(
                    value
                        .parse::<u32>()
                        .map_err(|e| format!("--session-a {value}: {e}"))?,
                )
            }
            "--session-b" => {
                session_b = Some(
                    value
                        .parse::<u32>()
                        .map_err(|e| format!("--session-b {value}: {e}"))?,
                )
            }
            "--base" => {
                base = Some(
                    value
                        .parse::<u32>()
                        .map_err(|e| format!("--base {value}: {e}"))?,
                )
            }
            "--exempt-file" => exempt_file = Some(value),
            other => {
                return Err(format!(
                    "session-diff takes --input-a/--input-b/--session-a/--session-b/--page0/--content/--base/--exempt-file, got {other}"
                ))
            }
        }
    }
    let input_a = input_a.ok_or("session-diff needs --input-a")?;
    let input_b = input_b.ok_or("session-diff needs --input-b")?;
    let exempt_file = exempt_file.ok_or("session-diff needs --exempt-file")?;
    let exempt = read_exempt_file(Path::new(&exempt_file))?;
    if base.is_some() && !with_content {
        return Err("--base names the session --content compares against; give --content too".into());
    }

    let (ses_a, page_a, words_a) = session_page_words(Path::new(&input_a), session_a)?;
    let (ses_b, page_b, words_b) = session_page_words(Path::new(&input_b), session_b)?;
    let content = if with_content {
        Some(
            content_diff::compare(&Side::at(&input_a, ses_a), &Side::at(&input_b, ses_b), base)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let mut session_report = diff_report(&words_a, &words_b, exempt.words("session"))?;
    if let Some(diff) = &content {
        set_aside_table_roots(&mut session_report, &diff.table_roots);
    }
    let mut scopes = serde_json::Map::new();
    scopes.insert("session".into(), scope_counts(&session_report));
    let mut unexempted = !session_report["unexempted"].as_array().unwrap().is_empty();
    let mut summary = json!({
        "input_a": input_a,
        "input_b": input_b,
        "session_a": ses_a,
        "session_b": ses_b,
        "session_page_a": page_a,
        "session_page_b": page_b,
        "session": session_report,
    });
    if with_page0 {
        let mut view_a = DbView::open(&input_a).map_err(|e| format!("open {input_a}: {e}"))?;
        let mut view_b = DbView::open(&input_b).map_err(|e| format!("open {input_b}: {e}"))?;
        let words_a = page_words(&mut view_a, 0)?;
        let words_b = page_words(&mut view_b, 0)?;
        let page0_report = diff_report(&words_a, &words_b, exempt.words("page0"))?;
        unexempted |= !page0_report["unexempted"].as_array().unwrap().is_empty();
        scopes.insert("page0".into(), scope_counts(&page0_report));
        summary["page0"] = page0_report;
    }
    if let Some(diff) = &content {
        let report = content_report(diff, &exempt);
        for scope in CONTENT_SCOPES {
            let mut counts = json!({
                "diffs": report[scope]["diff_count"],
                "unexempted": report[scope]["unexempted_count"],
            });
            if let Some(claims) = report[scope].get("base_writer_claim") {
                counts["base_writer_claim"] = claims.clone();
            }
            unexempted |= counts["unexempted"].as_u64() != Some(0);
            scopes.insert(scope.into(), counts);
        }
        summary["content"] = report;
    }
    summary["summary"] = json!({ "scopes": scopes, "pass": !unexempted });
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
    );
    if unexempted {
        std::process::exit(1);
    }
    Ok(())
}

/// A session page's words at `session` or the newest: `(sesno, page, words)`.
fn session_page_words(path: &Path, session: Option<u32>) -> Result<(u32, u32, Vec<u32>), String> {
    let at = session.map_or(SessionSelector::Latest, SessionSelector::Exact);
    let mut view =
        DbView::open_at(path, at).map_err(|e| format!("open {}: {e}", path.display()))?;
    let sesno = view.session().sesno;
    let page_no = view.session().page.page;
    let words = page_words(&mut view, page_no)?;
    Ok((sesno, page_no, words))
}

/// The differences of one word-by-word report ([`diff_report`]), counted.
fn scope_counts(report: &Value) -> Value {
    let mut counts = json!({
        "diffs": report["diffs"].as_array().map_or(0, Vec::len),
        "unexempted": report["unexempted"].as_array().map_or(0, Vec::len),
    });
    if let Some(rooted) = report["table_root_page"].as_array() {
        counts["table_root_page"] = json!(rooted.len());
    }
    counts
}

/// Move the unexempted words of a session-page report that root a table both
/// sessions hold alike ([`TableRootWord`]) out of `unexempted` and into
/// `table_root_page`. A word the exemption table accepts stays where it is.
fn set_aside_table_roots(report: &mut Value, roots: &[TableRootWord]) {
    let root_of = |word: u64| roots.iter().find(|root| root.word as u64 == word);
    let words: Vec<u64> = report["unexempted"]
        .as_array()
        .map_or_else(Vec::new, |words| words.iter().filter_map(Value::as_u64).collect());
    let (rooted, unexempted): (Vec<u64>, Vec<u64>) =
        words.into_iter().partition(|&word| root_of(word).is_some());
    report["table_root_page"] = rooted
        .into_iter()
        .map(|word| json!({ "word": word, "table": root_of(word).map(|root| root.table.as_str()) }))
        .collect();
    report["unexempted"] = json!(unexempted);
}

/// What a parity run accepts as differing ([`read_exempt_file`]).
#[derive(Default)]
struct Exemptions {
    /// `session`, `page0`, `page1`: word indices of that page.
    words: BTreeMap<String, HashSet<u32>>,
    /// `record`, `table`: the keys differences name themselves by.
    keys: BTreeMap<String, HashSet<String>>,
}

impl Exemptions {
    fn words(&self, scope: &str) -> Option<&HashSet<u32>> {
        self.words.get(scope)
    }

    fn keys(&self, scope: &str) -> Option<&HashSet<String>> {
        self.keys.get(scope)
    }
}

/// `scope<TAB>key<TAB>reason` rows; `#` starts a comment. For the scopes
/// `session`, `page0` and `page1` the key is a word index of that page. For
/// `record` it is the key of a record difference (`header:10`, `implicit:14`,
/// `members:order`, `explicit:NAME`, …), alone or behind `NOUN/` to hold for
/// one noun only. For `table` it is `TABLE:value:N`, word `N` of an entry's
/// value, alone or followed by `@NOUN` to hold only for entries of the claim
/// tree whose element is of that noun. Nothing else can be exempted: not an
/// element one session changed and the other did not, not a table entry only
/// one of them holds, not a page of the common base.
fn read_exempt_file(path: &Path) -> Result<Exemptions, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut out = Exemptions::default();
    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = || format!("{}:{}", path.display(), line_no + 1);
        let mut cols = line.split('\t');
        let scope = cols.next().unwrap_or("");
        let (Some(key), Some(_reason)) = (cols.next(), cols.next()) else {
            return Err(format!("{}: expected scope<TAB>key<TAB>reason", at()));
        };
        match scope {
            "session" | "page0" | "page1" => {
                let word: u32 = key
                    .parse()
                    .map_err(|e| format!("{}: word {key}: {e}", at()))?;
                out.words.entry(scope.to_string()).or_default().insert(word);
            }
            "record" => {
                let part = key.split_once('/').map_or(key, |(_, part)| part);
                let known = ["header:", "implicit:", "members:", "explicit:"]
                    .iter()
                    .any(|prefix| part.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty()));
                if !known {
                    return Err(format!(
                        "{}: record key {key}: expected [NOUN/]header:N, implicit:N, members:N or explicit:NAME",
                        at()
                    ));
                }
                out.keys.entry(scope.to_string()).or_default().insert(key.to_string());
            }
            "table" => {
                let mut parts = key.split(':');
                let well_formed = matches!(
                    (parts.next(), parts.next(), parts.next(), parts.next()),
                    (Some(table), Some("value"), Some(word), None)
                        if !table.is_empty() && {
                            let (word, noun) = word.split_once('@').map_or((word, None), |(word, noun)| (word, Some(noun)));
                            word.parse::<u32>().is_ok() && noun.is_none_or(|noun| !noun.is_empty())
                        }
                );
                if !well_formed {
                    return Err(format!("{}: table key {key}: expected TABLE:value:N or TABLE:value:N@NOUN", at()));
                }
                out.keys.entry(scope.to_string()).or_default().insert(key.to_string());
            }
            other => {
                return Err(format!(
                    "{}: scope {other}: expected session, page0, page1, record or table",
                    at()
                ))
            }
        }
    }
    Ok(out)
}

/// The scopes of a `--content` report, in the order the summary lists them.
/// `record`, `table` and `page1` are exemption scopes too; nothing of `base`
/// or `elements` can be exempted. A page of `base` that is E3D claiming the
/// primaries its session changed is counted apart as `base_writer_claim`
/// (`content_diff::WriterClaimPage`), not as unexempted.
const CONTENT_SCOPES: [&str; 5] = ["base", "elements", "record", "table", "page1"];

/// How many differences of one scope a `--content` report lists in full. The
/// counts are of all of them.
const CONTENT_LISTED: usize = 100;

/// The `content` part of a `session-diff` report: one object per scope of
/// [`CONTENT_SCOPES`], each with `diff_count`, `unexempted_count` and the
/// first [`CONTENT_LISTED`] differences.
fn content_report(diff: &ContentDiff, exempt: &Exemptions) -> Value {
    let elements: Vec<Value> = diff
        .elements
        .iter()
        .take(CONTENT_LISTED)
        .map(|element| {
            json!({
                "refno": element.refno.to_string(),
                "a": element.a.map(Treatment::name),
                "b": element.b.map(Treatment::name),
            })
        })
        .collect();

    let accepted = exempt.keys("record");
    let (mut record_count, mut record_unexempted, mut records) = (0usize, 0usize, Vec::new());
    for record in &diff.records {
        let noun = record.noun();
        for difference in &record.differences {
            let exempted = accepted.is_some_and(|keys| {
                keys.contains(&difference.key) || keys.contains(&format!("{noun}/{}", difference.key))
            });
            record_count += 1;
            record_unexempted += usize::from(!exempted);
            if records.len() < CONTENT_LISTED {
                let mut listed = json!({
                    "refno": record.refno.to_string(),
                    "noun": noun,
                    "key": difference.key,
                    "a": difference.a,
                    "b": difference.b,
                    "detail": difference.detail,
                    "exempt": exempted,
                });
                // An order is a list of attribute hashes: say which they are.
                if difference.key == "explicit:order" {
                    let named = |hashes: &Option<Vec<u32>>| -> Vec<String> {
                        hashes
                            .iter()
                            .flatten()
                            .map(|&hash| db1_dehash(hash).unwrap_or_else(|| format!("#{hash}")))
                            .collect()
                    };
                    listed["a_names"] = json!(named(&difference.a));
                    listed["b_names"] = json!(named(&difference.b));
                }
                records.push(listed);
            }
        }
    }

    let accepted = exempt.keys("table");
    let (mut table_count, mut table_unexempted, mut table_diffs) = (0usize, 0usize, Vec::new());
    let (mut compared, mut untouched) = (Vec::new(), 0usize);
    for table in &diff.tables {
        if table.untouched {
            untouched += 1;
            continue;
        }
        let mut unexempted_here = 0usize;
        for difference in &table.differences {
            let keys = difference.value_keys(&table.name);
            let noun = difference.element_noun_name();
            let exempted = !keys.is_empty()
                && accepted.is_some_and(|accepted| {
                    keys.iter().all(|key| {
                        accepted.contains(key)
                            || noun.as_ref().is_some_and(|noun| accepted.contains(&format!("{key}@{noun}")))
                    })
                });
            table_count += 1;
            unexempted_here += usize::from(!exempted);
            if table_diffs.len() < CONTENT_LISTED {
                table_diffs.push(json!({
                    "table": table.name,
                    "kind": difference.kind.name(),
                    "key": difference.key,
                    "key_text": key_text(&difference.key),
                    "element_noun": noun,
                    "a": difference.a,
                    "b": difference.b,
                    "exempt": exempted,
                }));
            }
        }
        table_unexempted += unexempted_here;
        compared.push(json!({
            "table": table.name,
            "entries_a": table.entries_a,
            "entries_b": table.entries_b,
            "diffs": table.differences.len(),
            "unexempted": unexempted_here,
        }));
    }

    let accepted = exempt.words("page1");
    let page1_unexempted: Vec<usize> = diff
        .page1
        .iter()
        .map(|difference| difference.word)
        .filter(|&word| !accepted.is_some_and(|words| words.contains(&(word as u32))))
        .collect();
    let page1: Vec<Value> = diff
        .page1
        .iter()
        .map(|difference| json!({ "word": difference.word, "a": difference.a, "b": difference.b }))
        .collect();
    let writer_claims: Vec<Value> = diff
        .base
        .writer_claims
        .iter()
        .take(CONTENT_LISTED)
        .map(|claim| {
            json!({
                "page": claim.page,
                "kind": claim.kind.name(),
                "words": claim.words.iter().map(|word| json!({ "word": word.word, "a": word.a, "b": word.b })).collect::<Vec<_>>(),
            })
        })
        .collect();

    json!({
        "base_session": diff.base_session,
        "base": {
            "pages_compared": diff.base.pages_compared,
            "diff_count": diff.base.differing,
            "unexempted_count": diff.base.unexplained,
            "first_unexempted_pages": diff.base.first_unexplained,
            "base_writer_claim": diff.base.writer_claims.len(),
            "writer_claims": writer_claims,
        },
        "elements": {
            "changed_a": diff.changed_a,
            "changed_b": diff.changed_b,
            "diff_count": diff.elements.len(),
            "unexempted_count": diff.elements.len(),
            "diffs": elements,
        },
        "record": {
            "compared": diff.records_compared,
            "diff_count": record_count,
            "unexempted_count": record_unexempted,
            "diffs": records,
        },
        "table": {
            "compared": compared,
            "untouched": untouched,
            "diff_count": table_count,
            "unexempted_count": table_unexempted,
            "diffs": table_diffs,
        },
        "page1": {
            "diff_count": diff.page1.len(),
            "unexempted_count": page1_unexempted.len(),
            "diffs": page1,
            "unexempted": page1_unexempted,
        },
    })
}

/// A table key as text when that is what it is: the bytes of its words, the
/// NUL padding dropped, when they are UTF-8 without a control character. A
/// key of RefNo words is not.
fn key_text(key: &[u32]) -> Option<String> {
    let mut bytes: Vec<u8> = key.iter().flat_map(|word| word.to_be_bytes()).collect();
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

/// Word-by-word diff of two same-length pages.
fn diff_report(a: &[u32], b: &[u32], exempt: Option<&HashSet<u32>>) -> Result<Value, String> {
    if a.len() != b.len() {
        return Err(format!(
            "page lengths differ: {} vs {} words",
            a.len(),
            b.len()
        ));
    }
    let diffs: Vec<Value> = a
        .iter()
        .zip(b)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(word, (a, b))| json!({ "word": word, "a": a, "b": b }))
        .collect();
    let unexempted: Vec<u32> = diffs
        .iter()
        .map(|d| d["word"].as_u64().unwrap() as u32)
        .filter(|word| !exempt.is_some_and(|set| set.contains(word)))
        .collect();
    Ok(json!({ "diffs": diffs, "unexempted": unexempted }))
}

/// `spamap --db PATH [--session N] [--refno WORD0/WORD1]`: one session's SPAMAP
/// table — its root, how many pages hang off it, and every entry or one
/// refno's, each as the eleven words stored.
fn spamap_command(options: &HashMap<String, String>) -> Result<Value, String> {
    let db = required(options, "db")?;
    let at = match options.get("session") {
        Some(sesno) => SessionSelector::Exact(sesno.parse().map_err(|e| format!("invalid --session {sesno}: {e}"))?),
        None => SessionSelector::Latest,
    };
    let refno = options.get("refno").map(|refno| parse_refno(refno)).transpose()?;
    let mut view = DbView::open_at(db, at).map_err(|e| format!("open database {db}: {e}"))?;
    match read_spamap(&mut view).map_err(|e| format!("read the SPAMAP of {db}: {e}"))? {
        SpamapRead::NoTable { sesno } => Ok(json!({ "db": db, "sesno": sesno, "spamap": "no_table" })),
        SpamapRead::Table { sesno, table } => {
            let entries: Vec<Value> = match refno {
                Some(refno) => table.for_refno(refno).map(entry_words).collect(),
                None => table.entries().iter().map(entry_words).collect(),
            };
            Ok(json!({
                "db": db,
                "sesno": sesno,
                "root_page": table.root.page,
                "pages": table.pages.len(),
                "entries_in_table": table.entries().len(),
                "refno": refno.map(|refno| refno.to_string()),
                "entries": entries,
            }))
        }
    }
}

fn spamap_census_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut sessions: BTreeMap<PathBuf, u32> = BTreeMap::new();
    let mut branch_flags = false;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--input" => inputs.push(PathBuf::from(value)),
            "--session" => {
                let (file, sesno) =
                    value.rsplit_once('=').ok_or_else(|| format!("--session takes FILE=N, got {value}"))?;
                let sesno = sesno.parse().map_err(|e| format!("--session {value}: {e}"))?;
                sessions.insert(PathBuf::from(file), sesno);
            }
            "--branch-flags" => {
                branch_flags = match value.as_str() {
                    "on" => true,
                    "off" => false,
                    other => return Err(format!("--branch-flags takes on or off, got {other}")),
                };
            }
            other => return Err(format!("spamap-census takes --input, --session and --branch-flags, got {other}")),
        }
    }
    if inputs.is_empty() {
        return Err("spamap-census needs at least one --input".into());
    }

    let (databases, not_databases, mut errors) = collect_database_inputs(&inputs, true, false);
    if let Some(stray) = sessions.keys().find(|file| !databases.contains(file)) {
        return Err(format!("--session names {}, which is not a database among the inputs", stray.display()));
    }

    let mut reports = Vec::new();
    for path in &databases {
        match census_database(path, sessions.get(path).copied(), branch_flags) {
            Ok(report) => reports.push(report),
            Err(error) => errors.push((display_path(path), error)),
        }
    }
    errors.sort();
    let summary = json!({
        "key0_reading": CENSUS_KEY0_READING,
        "databases": reports,
        "not_databases": not_databases,
        "errors": errors.iter().map(|(path, error)| json!({ "path": path, "error": error })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
    if !errors.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

fn spamap_check_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut sessions: BTreeMap<PathBuf, u32> = BTreeMap::new();
    let mut catalogues: Vec<PathBuf> = Vec::new();
    let mut options: HashMap<String, String> = HashMap::new();
    let mut all_authors = false;
    while let Some(flag) = args.next() {
        if flag == "--all-authors" {
            all_authors = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--input" => inputs.push(PathBuf::from(value)),
            "--catalogue" => catalogues.push(PathBuf::from(value)),
            "--session" => {
                let (file, sesno) =
                    value.rsplit_once('=').ok_or_else(|| format!("--session takes FILE=N, got {value}"))?;
                sessions.insert(PathBuf::from(file), sesno.parse().map_err(|e| format!("--session {value}: {e}"))?);
            }
            "--schema" | "--desvir" | "--attlib" | "--rules" | "--exclude" | "--refno" => {
                options.insert(flag.trim_start_matches("--").to_owned(), value);
            }
            other => return Err(format!("spamap-check does not take {other}")),
        }
    }
    if inputs.is_empty() {
        return Err("spamap-check needs at least one --input".into());
    }
    let (desvir, attlib) = match (options.get("schema"), options.get("desvir"), options.get("attlib")) {
        (Some(pack), None, None) => {
            let pack = SchemaPack::open(pack).map_err(|e| format!("open schema pack: {e}"))?;
            let desvir = pack.template("DESI").map_err(|e| format!("schema pack template: {e}"))?;
            let attlib = pack.attlib().map_err(|e| format!("schema pack attlib: {e}"))?;
            (desvir, attlib)
        }
        (None, Some(desvir), Some(attlib)) => (PathBuf::from(desvir), PathBuf::from(attlib)),
        _ => return Err("spamap-check needs --schema PACK_DIR, or --desvir and --attlib".into()),
    };
    let (rules_name, rules) = parse_rules_flag(&options)?;
    let only = options.get("refno").map(|refno| parse_refno(refno)).transpose()?;
    let exclusions = match options.get("exclude") {
        Some(file) => read_exclusions(Path::new(file))?,
        None => Vec::new(),
    };

    // Requirement 4.1 and 4.2: every catalogue is mounted before any check
    // runs, and a path that will not mount ends the run before a report is
    // printed.
    let catalogue = mount_catalogues(&catalogues, options.get("schema"))?;
    let checker = e3d_io::spatial::check::DatabaseChecker::open_files(
        &rules,
        &desvir,
        &attlib,
        catalogue.as_ref(),
    )?;

    let (databases, _, mut errors) = collect_database_inputs(&inputs, false, true);

    let mut reports = Vec::new();
    for path in &databases {
        let database = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let excluded = |_: &Path, refno: RefNo| {
            exclusions
                .iter()
                .any(|(db, excluded, _)| *db == database && *excluded == refno)
        };
        let options = e3d_io::spatial::check::DatabaseCheckOptions {
            session: sessions.get(path).copied(),
            only,
            excluded: Some(&excluded),
            all_authors,
        };
        match checker.check_database(path, &options) {
            Ok(report) => reports.push(render_database_check_report(path, only, report)),
            Err(error) => errors.push((display_path(path), error)),
        }
    }
    errors.sort();
    let summary = json!({
        "rules": rules_name,
        "databases": reports,
        "errors": errors.iter().map(|(path, error)| json!({ "path": path, "error": error })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
    if !errors.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// One `--exclude` line: the database's file name, the element, the
/// session-chain evidence that the entry predates a change that does not
/// recompute it (requirement 4.17).
fn read_exclusions(file: &Path) -> Result<Vec<(String, RefNo, String)>, String> {
    let text = fs::read_to_string(file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let mut exclusions = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let (Some(database), Some(refno), Some(evidence)) = (fields.next(), fields.next(), fields.next()) else {
            return Err(format!("{}:{}: expected DATABASE<TAB>W0/W1<TAB>evidence", file.display(), number + 1));
        };
        exclusions.push((database.to_owned(), parse_refno(refno)?, evidence.to_owned()));
    }
    Ok(exclusions)
}

fn render_database_check_report(
    path: &Path,
    only: Option<RefNo>,
    report: e3d_io::spatial::check::DatabaseCheckReport,
) -> Value {
    use e3d_io::spatial::check::DatabaseCheckReport;
    match report {
        DatabaseCheckReport::NoTable { sesno } => {
            json!({ "path": display_path(path), "sesno": sesno, "spamap": "no_table" })
        }
        DatabaseCheckReport::Checked {
            sesno,
            entries,
            checked,
            coverage,
            unreadable_records,
        } => {
            let item = |item: &e3d_io::spatial::check::Item| {
                json!({
                    "agree": item.agree,
                    "total": item.total,
                    "waiting": item.waiting,
                    "by_noun": item.by_noun.iter().map(|(noun, (agree, total))| (noun.clone(), json!([agree, total]))).collect::<BTreeMap<_, _>>(),
                    "first": item.misses.iter().map(|miss| json!({
                        "stored": miss.stored.iter().map(entry_words).collect::<Vec<_>>(),
                        "codec": miss.codec,
                        "reasons": miss.reasons,
                    })).collect::<Vec<_>>(),
                })
            };
            let branch_item = |item: &e3d_io::spatial::check::Item| {
                json!({
                    "agree": item.agree,
                    "total": item.total,
                    "waiting": item.waiting,
                    "counterexamples": item.counterexamples(),
                    "by_noun": item.by_noun.iter().map(|(noun, (agree, total))| (noun.clone(), json!([agree, total]))).collect::<BTreeMap<_, _>>(),
                    "misses": item.counterexample_misses.iter().map(|miss| json!({
                        "stored": miss.stored.iter().map(entry_words).collect::<Vec<_>>(),
                        "codec": miss.codec,
                        "reasons": miss.reasons,
                    })).collect::<Vec<_>>(),
                })
            };
            let unreachable = json!({
                "count": checked.branch.catalogue_unreachable,
                "first": checked.branch.unreachable_listed.iter().map(|(refno, attrs)| json!({
                    "refno": refno.to_string(),
                    "attrs": attrs,
                })).collect::<Vec<_>>(),
            });
            json!({
                "path": display_path(path),
                "sesno": sesno,
                "refno": only.map(|refno| refno.to_string()),
                "entries": entries,
                "authored_elements": checked.authored_elements,
                "excluded_elements": checked.excluded_elements,
                "unreadable_records": unreadable_records.iter().map(|(refno, why)| json!([refno.to_string(), why])).collect::<Vec<_>>(),
                "key0": item(&checked.key0),
                "entries_k": item(&checked.entries_k),
                "flags": item(&checked.flags),
                "built_in_aabb": item(&checked.built_in_aabb),
                "coverage": item(&coverage),
                "branch": {
                    "entries_k": branch_item(&checked.branch.entries_k),
                    "tube": branch_item(&checked.branch.tube),
                    "head": branch_item(&checked.branch.head),
                    "member_built_in": branch_item(&checked.branch.member_built_in),
                    "member_given": branch_item(&checked.branch.member_given),
                    "catalogue_unreachable": unreachable,
                },
            })
        }
    }
}

/// Mount every `--catalogue PATH`, in the order the command line gave them.
///
/// Requirement 4.2: a path that does not exist, cannot be read, or is not an
/// openable E3D 3.1 database ends the run here, before any check, with the
/// path and the reason and no report.
fn mount_catalogues_in_pack(
    paths: &[PathBuf],
    pack: &SchemaPack,
) -> Result<e3d_io::spatial::branch::catalogue::CatalogueSource, String> {
    use e3d_io::spatial::branch::catalogue::{CatalogueMountError, CatalogueSource};

    let mut source =
        CatalogueSource::new(pack).map_err(|error| format!("catalogue source: {error}"))?;
    // Mount order is the command line's, and the report lists them that way: a
    // caller comparing two runs sees the same order.
    for path in paths {
        source.mount(path).map_err(|error| match &error {
            CatalogueMountError::NotFound { path } => {
                format!("{}: no such file or directory", path.display())
            }
            CatalogueMountError::NotOpenable { path, detail } => {
                format!("{}: not an openable E3D 3.1 database ({detail})", path.display())
            }
            CatalogueMountError::SameAsDesign { path } => {
                format!("{}: the same file as the design database", path.display())
            }
            other => format!("{}: {other}", path.display()),
        })?;
    }
    Ok(source)
}

fn mount_catalogues(
    paths: &[PathBuf],
    schema: Option<&String>,
) -> Result<Option<e3d_io::spatial::branch::catalogue::CatalogueSource>, String> {
    if paths.is_empty() {
        return Ok(None);
    }
    let pack = match schema {
        Some(path) => SchemaPack::open(path),
        None => SchemaPack::open_version(e3d_io::bundled_schema_root(), "e3d31"),
    }
    .map_err(|e| format!("open schema pack: {e}"))?;
    mount_catalogues_in_pack(paths, &pack).map(Some)
}

fn open_branch_read_session(
    db: &str,
    session: Option<u32>,
    catalogues: &[PathBuf],
    options: &HashMap<String, String>,
) -> Result<
    (
        e3d_io::spatial::state::ReadState,
        e3d_io::spatial::branch::catalogue::CatalogueSource,
    ),
    String,
> {
    let pack = match options.get("schema") {
        Some(path) => SchemaPack::open(path),
        None => SchemaPack::open_version(e3d_io::bundled_schema_root(), "e3d31"),
    }
    .map_err(|e| format!("open schema pack: {e}"))?;
    let desvir = match options.get("desvir") {
        Some(path) => PathBuf::from(path),
        None => pack
            .template("DESI")
            .map_err(|e| format!("schema pack template: {e}"))?,
    };
    let attlib_path = match options.get("attlib") {
        Some(path) => PathBuf::from(path),
        None => pack
            .attlib()
            .map_err(|e| format!("schema pack attlib: {e}"))?,
    };
    let source = mount_catalogues_in_pack(catalogues, &pack)?;
    let at = session.map_or(SessionSelector::Latest, SessionSelector::Exact);
    let state =
        e3d_io::spatial::state::ReadState::open_from_paths(db, at, &desvir, &attlib_path)?;
    Ok((state, source))
}

/// `world-frame --db PATH --refno W0/W1 [--session N] (--schema PACK |
/// --desvir PATH --attlib PATH) [--rules confirmed|candidates]` (gate
/// question Q13h, Probe_Element): what the built-in AABB makes of one
/// element under the chosen rules, the confirmed ones unless told — its owner
/// chain with each link's POS and ORI as stored, the world frame composed
/// from them, the World_AABB, and the entries the codec encodes that box to.
fn world_frame_command(options: &HashMap<String, String>) -> Result<Value, String> {
    use e3d_io::spatial::aabb::{AabbOutcome, BuiltInAabb, ChainComposer, FrameOutcome};
    use e3d_io::spatial::codec::{Encoded, SpamapCodec};
    use e3d_io::spatial::SpatialState;

    let db = required(options, "db")?;
    let refno = parse_refno(required(options, "refno")?)?;
    let at = match options.get("session") {
        Some(sesno) => SessionSelector::Exact(sesno.parse().map_err(|e| format!("invalid --session {sesno}: {e}"))?),
        None => SessionSelector::Latest,
    };
    let (Some(desvir), Some(attlib)) = (options.get("desvir"), options.get("attlib")) else {
        return Err("world-frame needs --schema PACK_DIR, or --desvir and --attlib".into());
    };
    let (rules_name, rules) = parse_rules_flag(options)?;
    let state = e3d_io::spatial::state::ReadState::open_from_paths(
        db,
        at,
        Path::new(desvir),
        Path::new(attlib),
    )?;
    let pending = |ids: &[e3d_io::core_rules::RuleId]| {
        json!({ "needs_unconfirmed": ids.iter().map(|id| id.name()).collect::<Vec<_>>() })
    };

    let mut chain = Vec::new();
    let mut link = Some(refno);
    while let Some(at) = link.filter(|_| chain.len() < 64) {
        let attr = |name: &str| match state.attr(at, db1_hash(name)) {
            Ok(Some(value)) => value_json(&value),
            Ok(None) => Value::Null,
            Err(undecodable) => json!({ "undecodable": undecodable.to_string() }),
        };
        let noun = state.noun(at).map(|noun| db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")));
        chain.push(json!({ "refno": at.to_string(), "noun": noun, "pos": attr("POS"), "ori": attr("ORI") }));
        link = state.owner(at);
    }

    let composer = ChainComposer::new(&rules);
    let frame = match composer.world_frame(&state, refno).map_err(|e| e.to_string())? {
        FrameOutcome::Frame(frame) => json!({ "origin_mm": frame.origin_mm, "rotation": frame.rotation }),
        FrameOutcome::NeedsUnconfirmed(ids) => pending(&ids),
        FrameOutcome::NoWorld => json!("no_world"),
    };
    let (aabb, encoded) = match BuiltInAabb::new(&rules, &composer).compute(&state, refno).map_err(|e| e.to_string())? {
        AabbOutcome::Aabb(aabb) => {
            let encoded = match SpamapCodec::new(&rules).encode(refno, &state, &aabb) {
                Ok(Encoded::Entries { entries, .. }) => json!(entries.iter().map(entry_words).collect::<Vec<_>>()),
                Ok(Encoded::NeedsUnconfirmed(ids)) => pending(&ids),
                Ok(Encoded::MissingInput(input)) => json!({ "missing_input": input }),
                Err(error) => json!({ "error": error.to_string() }),
            };
            (json!({ "min_mm": aabb.min_mm(), "max_mm": aabb.max_mm() }), encoded)
        }
        AabbOutcome::NeedsUnconfirmed(ids) => (pending(&ids), Value::Null),
        AabbOutcome::MissingInput(input) => (json!({ "missing_input": input }), Value::Null),
        AabbOutcome::NotBuiltIn => (json!("not_built_in"), Value::Null),
        AabbOutcome::NoWorld => (json!("no_world"), Value::Null),
    };
    Ok(json!({
        "db": db,
        "sesno": state.sesno(),
        "refno": refno.to_string(),
        "rules": rules_name,
        "chain": chain,
        "frame": frame,
        "aabb": aabb,
        "entries": encoded,
    }))
}

/// `branch-geometry --db PATH [--session N] --refno WORD0/WORD1
/// --catalogue PATH [--catalogue ...] (--schema PACK | --desvir PATH
/// --attlib PATH) [--rules confirmed|candidates]`: one Branch_Element's read
/// side, as requirement 2.8 and 2.9 need it.
///
/// A Branch_Member answers every P point of its point set in the world frame;
/// a Branch_Owner answers the tree's walk order and, once the rules that
/// govern them are confirmed, its Tube_Segment sequence. Everything the read
/// side refuses is refused here too and nothing partial is printed: the
/// `branch-geometry` exit code is how `design.md`'s error table says a
/// `NotBranchMember` reaches a caller.
///
/// `--catalogue` is required rather than defaulted. A catalogue reference
/// cannot resolve without the database it points into, and answering "every
/// member unreachable" to a call that simply named no catalogue would look
/// like a fact about the model.
fn branch_geometry_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    use e3d_io::spatial::branch::geometry::BranchGeometry;
    use e3d_io::spatial::branch::BranchGeometryError;
    use e3d_io::spatial::rules::records_its_members;
    use e3d_io::spatial::SpatialState;

    let mut db: Option<String> = None;
    let mut session: Option<u32> = None;
    let mut refno: Option<String> = None;
    let mut catalogues: Vec<PathBuf> = Vec::new();
    let mut options: HashMap<String, String> = HashMap::new();
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            println!("{}", usage());
            return Ok(());
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}\n{}", usage()))?;
        match flag.as_str() {
            "--db" => db = Some(value),
            "--session" => {
                session = Some(
                    value
                        .parse()
                        .map_err(|e| format!("--session {value}: {e}\n{}", usage()))?,
                )
            }
            "--refno" => refno = Some(value),
            "--catalogue" => catalogues.push(PathBuf::from(value)),
            "--schema" | "--desvir" | "--attlib" | "--rules" => {
                options.insert(flag.trim_start_matches("--").to_owned(), value);
            }
            other => {
                return Err(format!(
                    "branch-geometry does not take {other}\n{}",
                    usage()
                ))
            }
        }
    }
    let db = db.ok_or_else(usage)?;
    let refno = parse_refno(&refno.ok_or_else(usage)?)?;
    if catalogues.is_empty() {
        return Err(format!(
            "branch-geometry needs at least one --catalogue\n{}",
            usage()
        ));
    }

    let (rules_name, rules) = parse_rules_flag(&options)?;
    let (state, source) = open_branch_read_session(&db, session, &catalogues, &options)?;
    let sesno = state.sesno();
    let composer = e3d_io::spatial::aabb::ChainComposer::new(&rules);
    let reader = BranchGeometry::new(&rules, &source, &composer).with_templates(state.templates());
    let mounts = source
        .mounts()
        .iter()
        .map(|mount| {
            json!({
                "path": display_path(&mount.path),
                "dbno": mount.dbno,
                "sesno": mount.sesno,
            })
        })
        .collect::<Vec<_>>();
    let noun = state
        .noun(refno)
        .ok_or_else(|| format!("{refno}: no such element in {db} at session {sesno}"))?;

    let report = if records_its_members(noun) {
        // A Branch_Owner: the order is structure, the segments are rules.
        let order = reader
            .walk_order(&state, refno)
            .map_err(|e| e.to_string())?;
        let elements = order
            .iter()
            .map(|(element, kind)| {
                json!({
                    "refno": element.to_string(),
                    "entry": entry_kind_name(*kind),
                    "k": kind.k(),
                })
            })
            .collect::<Vec<_>>();
        let (segments, needs_unconfirmed) = match reader.segments(&state, refno) {
            Ok(segments) => (
                json!(segments.iter().map(tube_segment_json).collect::<Vec<_>>()),
                Value::Null,
            ),
            Err(BranchGeometryError::NeedsUnconfirmed(ids)) => (
                Value::Null,
                json!(ids.iter().map(|id| id.name()).collect::<Vec<_>>()),
            ),
            Err(error) => return Err(error.to_string()),
        };
        json!({
            "db": db,
            "sesno": sesno,
            "refno": refno.to_string(),
            "noun": db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
            "role": "owner",
            "rules": rules_name,
            "catalogues": mounts,
            "elements": elements,
            "segments": segments,
            "needs_unconfirmed": needs_unconfirmed,
        })
    } else {
        // A Branch_Member, or the refusal that says which noun it was instead.
        let points = reader
            .p_points(&state, refno)
            .map_err(|error| error.to_string())?;
        json!({
            "db": db,
            "sesno": sesno,
            "refno": refno.to_string(),
            "noun": db1_dehash(noun).unwrap_or_else(|| format!("#{noun}")),
            "role": "member",
            "rules": rules_name,
            "catalogues": mounts,
            "p_points": points.iter().map(p_point_json).collect::<Vec<_>>(),
        })
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// `branch-members --db PATH [--session N] --catalogue PATH [--catalogue ...]
/// [--per-noun N] [--schema PACK | --desvir PATH --attlib PATH]`: sample
/// `E3D_Authored_Element` `Branch_Member`s grouped by noun, with resolved world
/// `p_points` (task 4.10 helper).
fn branch_members_command(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    use e3d_io::spatial::aabb::ChainComposer;
    use e3d_io::spatial::branch::geometry::BranchGeometry;
    use e3d_io::spatial::check::Authors;
    use e3d_io::spatial::rules::records_its_members;
    use e3d_io::spatial::SpatialState;

    let mut db: Option<String> = None;
    let mut session: Option<u32> = None;
    let mut per_noun: usize = 3;
    let mut catalogues: Vec<PathBuf> = Vec::new();
    let mut options: HashMap<String, String> = HashMap::new();
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            println!("{}", usage());
            return Ok(());
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}\n{}", usage()))?;
        match flag.as_str() {
            "--db" => db = Some(value),
            "--session" => {
                session = Some(
                    value
                        .parse()
                        .map_err(|e| format!("--session {value}: {e}\n{}", usage()))?,
                )
            }
            "--per-noun" => {
                per_noun = value
                    .parse()
                    .map_err(|e| format!("--per-noun {value}: {e}\n{}", usage()))?;
            }
            "--catalogue" => catalogues.push(PathBuf::from(value)),
            "--schema" | "--desvir" | "--attlib" => {
                options.insert(flag.trim_start_matches("--").to_owned(), value);
            }
            other => {
                return Err(format!(
                    "branch-members does not take {other}\n{}",
                    usage()
                ))
            }
        }
    }
    let db = db.ok_or_else(usage)?;
    if catalogues.is_empty() {
        return Err(format!(
            "branch-members needs at least one --catalogue\n{}",
            usage()
        ));
    }
    let (state, source) = open_branch_read_session(&db, session, &catalogues, &options)?;
    let sesno = state.sesno();
    let mut view = DbView::open_at(&db, SessionSelector::Exact(sesno))
        .map_err(|e| format!("open db view {db}: {e}"))?;
    let authors = Authors::from_sessions(
        &view
            .walk_sessions()
            .map_err(|e| format!("walk sessions {db}: {e}"))?,
    );
    let rules = e3d_io::core_rules::RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let reader = BranchGeometry::new(rules, &source, &composer).with_templates(state.templates());

    #[derive(Default)]
    struct Bucket {
        total_e3d: usize,
        with_points: usize,
        zero_points: usize,
        unreachable: usize,
        first_error: Option<String>,
        samples: Vec<Value>,
    }

    let mut by_noun: BTreeMap<String, Bucket> = BTreeMap::new();
    let all_refs = state
        .indexed_elements()
        .map_err(|e| format!("scan {db}: {e}"))?;

    for r in all_refs {
        let Some(owner) = state.owner(r) else {
            continue;
        };
        let Some(owner_noun) = state.noun(owner) else {
            continue;
        };
        if !records_its_members(owner_noun) || !authors.e3d_wrote(&state, r) {
            continue;
        }
        let Some(noun_hash) = state.noun(r) else {
            continue;
        };
        let noun = db1_dehash(noun_hash).unwrap_or_else(|| format!("#{noun_hash}"));
        let bucket = by_noun.entry(noun.clone()).or_default();
        bucket.total_e3d += 1;
        match reader.p_points(&state, r) {
            Ok(points) if !points.is_empty() => {
                bucket.with_points += 1;
                if bucket.samples.len() < per_noun {
                    bucket.samples.push(json!({
                        "refno": r.to_string(),
                        "noun": noun,
                        "p_points": points.iter().map(p_point_json).collect::<Vec<_>>(),
                    }));
                }
            }
            Ok(_) => {
                bucket.zero_points += 1;
            }
            Err(err) => {
                bucket.unreachable += 1;
                if bucket.first_error.is_none() {
                    bucket.first_error = Some(format!("{r}: {err}"));
                }
            }
        }
    }

    let nouns_json: BTreeMap<String, Value> = by_noun
        .into_iter()
        .map(|(noun, b)| {
            (
                noun,
                json!({
                    "total_e3d": b.total_e3d,
                    "with_points": b.with_points,
                    "zero_points": b.zero_points,
                    "unreachable": b.unreachable,
                    "first_error": b.first_error,
                    "samples": b.samples,
                }),
            )
        })
        .collect();

    let out = json!({
        "db": db,
        "sesno": sesno,
        "nouns": nouns_json,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// `PPoint` as the report spells it: millimetres, and a direction whose length
/// is 1 within 1e-6.
fn p_point_json(point: &e3d_io::spatial::branch::PPoint) -> Value {
    json!({
        "number": point.number,
        "catalogue": point.catalogue.to_string(),
        "position_mm": point.position_mm,
        "direction": point.direction,
        "bore_mm": point.bore_mm,
    })
}

/// One entry of a tree's walk, as `MPBXBR` names it.
fn entry_kind_name(kind: e3d_io::spatial::branch::EntryKind) -> &'static str {
    use e3d_io::spatial::branch::EntryKind;
    match kind {
        EntryKind::Member => "member",
        EntryKind::Tube => "tube",
        EntryKind::Head => "head",
        // `EntryKind` is `#[non_exhaustive]`, so a kind this report does not
        // know yet is named rather than dropped from the walk.
        _ => "unknown",
    }
}

/// `TubeSegment` as the report spells it: both ends when both could be read,
/// the spec when one was, and the hold condition with its reason.
fn tube_segment_json(segment: &e3d_io::spatial::branch::TubeSegment) -> Value {
    let spec = segment.spec.map(|spec| {
        json!({
            "spec": spec.spec.to_string(),
            "type_word": spec.type_word,
            "diameter_mm": spec.diameter_mm,
            "flags": spec.flags,
        })
    });
    let (holds, failure) = match segment.holds {
        Ok(()) => (true, Value::Null),
        Err(failure) => (false, json!(failure.to_string())),
    };
    json!({
        "refno": segment.element.to_string(),
        "entry": entry_kind_name(segment.kind),
        "k": segment.kind.k(),
        "ends_mm": segment.ends_mm,
        "spec": spec,
        "holds": holds,
        "failure": failure,
    })
}

/// `diff --db PATH --from N [--to N] [--at-or-before on] [--steps on]
/// [--content on] [--limit N] [--desvir PATH --attlib PATH [--template-type T]]`.
///
/// Without `--content` the output is the key set with record addresses,
/// which is what the index says and costs only index pages. `--content on`
/// reads every changed record on the side(s) it exists on and adds the
/// template-free delta; with `--desvir` and `--attlib` the delta also carries
/// the descriptor-decoded attribute rows. `--limit` caps how many changes get
/// content, because one range of `ams7000_0001` is 69 076 of them.
fn diff_command(options: &HashMap<String, String>) -> Result<Value, String> {
    let db = required(options, "db")?;
    let snap = on_off(options, "at-or-before")?;
    let selector = |name: &str| -> Result<Option<SessionSelector>, String> {
        options
            .get(name)
            .map(|value| {
                let sesno = value
                    .parse::<u32>()
                    .map_err(|e| format!("--{name} takes a session number: {e}"))?;
                Ok(if snap {
                    SessionSelector::AtOrBefore(sesno)
                } else {
                    SessionSelector::Exact(sesno)
                })
            })
            .transpose()
    };
    let from = selector("from")?.ok_or("missing --from")?;
    let to = selector("to")?.unwrap_or(SessionSelector::Latest);
    let steps = on_off(options, "steps")?;
    let content = on_off(options, "content")?;
    let limit = options
        .get("limit")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|e| format!("--limit takes a count: {e}"))
        })
        .transpose()?
        .unwrap_or(usize::MAX);

    let mut view = DbView::open_at_with_cache(db, SessionSelector::Latest, 16_384)
        .map_err(|e| format!("open database {db}: {e}"))?;

    let mut provider = match (options.get("desvir"), options.get("attlib")) {
        (Some(desvir), Some(attlib_path)) => {
            let template_type = options
                .get("template-type")
                .map(|value| parse_noun(value))
                .transpose()?
                .unwrap_or(DESIGN_TEMPLATE_TYPE);
            let attlib = AttlibData::parse_file(attlib_path)?;
            let provider = TemplateProvider::open(desvir, Some(template_type))
                .map_err(|e| format!("open descriptor template: {e}"))?;
            Some((attlib, provider))
        }
        (None, None) => None,
        _ => return Err("--desvir and --attlib go together".into()),
    };

    if steps {
        let steps = view
            .diff_steps(from, to)
            .map_err(|e| format!("diff {db}: {e}"))?;
        let mut out = Vec::with_capacity(steps.len());
        for step in &steps {
            out.push(diff_json(
                &mut view,
                step,
                content,
                limit,
                provider.as_mut(),
            )?);
        }
        return Ok(json!({
            "db": db,
            "steps": out,
        }));
    }

    let diff = view
        .diff_sessions(from, to)
        .map_err(|e| format!("diff {db}: {e}"))?;
    let mut out = diff_json(&mut view, &diff, content, limit, provider.as_mut())?;
    out["db"] = json!(db);
    Ok(out)
}

fn diff_json(
    view: &mut DbView,
    diff: &SessionDiff,
    content: bool,
    limit: usize,
    mut templates: Option<&mut (AttlibData, TemplateProvider)>,
) -> Result<Value, String> {
    let tally = diff.tally();
    let mut changes = Vec::with_capacity(diff.changes().len().min(limit));
    if content {
        let elements = view
            .changed_elements(diff)
            .take(limit)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("read a changed record: {e}"))?;
        for element in elements {
            let mut delta =
                ElementDelta::of_with_view(&element, view).map_err(|e| e.to_string())?;
            if let Some((attlib, provider)) = templates.as_deref_mut() {
                delta.with_attribute_rows(attlib, provider);
            }
            changes.push(changed_element_json(&element, &delta));
        }
    } else {
        for change in diff.changes().iter().take(limit) {
            changes.push(candidate_json(*change));
        }
    }
    Ok(json!({
        "from": session_json(&diff.from),
        "to": session_json(&diff.to),
        "tally": {
            "deleted": tally.deleted,
            "inserted": tally.inserted,
            "modified": tally.modified,
            "unchanged_compared": tally.unchanged_compared,
            "shared_subtrees_pruned": tally.shared_subtrees_pruned,
        },
        "flag_only_drifts": diff.index.diagnostics.flag_only_drifts,
        "changes_total": diff.changes().len(),
        "changes_listed": changes.len(),
        "changes": changes,
    }))
}

fn position_json(position: e3d_io::index::RecordPosition) -> Value {
    json!({
        "ext": position.page.ext,
        "page": position.page.page,
        "offset_words": position.offset_words,
    })
}

fn candidate_json(change: e3d_io::index::IndexCandidate) -> Value {
    use e3d_io::index::IndexCandidate;
    match change {
        IndexCandidate::Inserted { refno, target } => json!({
            "refno": refno.to_string(),
            "kind": "inserted",
            "after": position_json(target),
        }),
        IndexCandidate::Deleted { refno, base } => json!({
            "refno": refno.to_string(),
            "kind": "deleted",
            "before": position_json(base),
        }),
        IndexCandidate::Modified {
            refno,
            base,
            target,
        } => json!({
            "refno": refno.to_string(),
            "kind": "modified",
            "before": position_json(base),
            "after": position_json(target),
        }),
    }
}

fn record_side_json(
    view: &e3d_io::record::ElementRecordView,
    parsed: Option<&ParsedElement>,
) -> Value {
    let mut out = json!({
        "page": view.page_no,
        "byte_offset": view.byte_offset,
        "bytes": view.raw_bytes.len(),
    });
    if let Some(parsed) = parsed {
        out["noun"] = json!(db1_dehash(parsed.noun_hash));
        out["noun_hash"] = json!(parsed.noun_hash);
        out["owner"] = json!(parsed.owner.to_string());
        out["members"] = json!(parsed.members.len());
        out["explicit_attributes"] = json!(parsed.explicit_attributes.len());
    }
    out
}

fn changed_element_json(element: &ChangedElement, delta: &ElementDelta) -> Value {
    let relocated_only = matches!(
        element.kind,
        ChangeKind::Modified {
            relocated_only: true
        }
    );
    let refnos = |list: &[RefNo]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    let mut delta_json = json!({
        "owner": delta.owner.map(|o| json!({"before": o.before.to_string(), "after": o.after.to_string()})),
        "members_added": refnos(&delta.members_added),
        "members_removed": refnos(&delta.members_removed),
        "members_reordered": delta.members_reordered,
        "explicit_changed": delta.explicit_changed.iter().map(|c| json!({
            "hash": c.hash,
            "name": c.name,
            "before": c.before.as_ref().map(explicit_value_json),
            "after": c.after.as_ref().map(explicit_value_json),
        })).collect::<Vec<_>>(),
        "implicit_words_changed": delta.implicit_words_changed.iter().map(|c| json!({
            "word": c.word,
            "before": c.before,
            "after": c.after,
        })).collect::<Vec<_>>(),
    });
    if let Some(rows) = &delta.attribute_rows {
        delta_json["attribute_rows"] = rows
            .iter()
            .map(|row| {
                json!({
                    "name": row.name,
                    "before": row.before.as_ref().map(value_json),
                    "after": row.after.as_ref().map(value_json),
                    "before_status": row.before_status.as_ref().map(status_json),
                    "after_status": row.after_status.as_ref().map(status_json),
                })
            })
            .collect();
    }
    if let Some(reason) = &delta.attribute_rows_unavailable {
        delta_json["attribute_rows_unavailable"] = json!(reason);
    }
    json!({
        "refno": element.refno.to_string(),
        "kind": element.kind.name(),
        "relocated_only": relocated_only,
        "noun": delta.noun_name,
        "before": element.before.as_ref().map(|v| record_side_json(v, delta.before.as_ref())),
        "after": element.after.as_ref().map(|v| record_side_json(v, delta.after.as_ref())),
        "delta": delta_json,
    })
}

fn explicit_value_json(value: &e3d_io::record::explicit::ExplicitValue) -> Value {
    use e3d_io::record::explicit::ExplicitValue;
    match value {
        ExplicitValue::Integer(v) => json!(v),
        ExplicitValue::Real(v) => json!(v),
        ExplicitValue::Bool(v) => json!(v),
        ExplicitValue::Text(v) => json!(v),
        ExplicitValue::RefNo(v) => json!(v.to_string()),
        ExplicitValue::IntArray(v) => json!(v),
        ExplicitValue::RealArray(v) => json!(v),
        ExplicitValue::RefNoArray(v) => {
            json!(v.iter().map(ToString::to_string).collect::<Vec<_>>())
        }
        ExplicitValue::TextList(v) => json!(v),
        ExplicitValue::RawWords(v) => json!({"words": v}),
    }
}

/// An `on`/`off` option, absent meaning off.
fn on_off(options: &HashMap<String, String>, name: &str) -> Result<bool, String> {
    match options.get(name).map(String::as_str) {
        None | Some("off") => Ok(false),
        Some("on") => Ok(true),
        Some(other) => Err(format!("--{name} takes on or off, got {other}")),
    }
}

/// `dump --db PATH [--session N] [--schema PACK_DIR] [--out FILE]`: one
/// session as an element stream (`docs/dump-format.md`). The stream goes to
/// `--out` or stdout; a one-line summary goes to stderr.
fn dump_command(options: &HashMap<String, String>) -> Result<(), String> {
    use std::io::Write as _;
    let db = required(options, "db")?;
    let schema = options
        .get("schema")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31")));
    let selector = match options.get("session") {
        Some(text) => SessionSelector::Exact(text.parse().map_err(|_| format!("--session {text}: not a session number"))?),
        None => SessionSelector::Latest,
    };
    let mut engine = ReadOnlyEngine::open_at(db, selector).map_err(|e| format!("open database {db}: {e}"))?;
    let db_type = engine.descriptor().db_type_name();
    if db_type.as_deref() != Some("DESI") {
        return Err(format!("{db}: a {} database; only DESI databases are dumped", db_type.as_deref().unwrap_or("?")));
    }
    let binaries = schema.join("binaries");
    let attlib = AttlibData::parse_file(binaries.join("attlib.dat")).map_err(|e| format!("attlib: {e}"))?;
    let mut provider = TemplateProvider::open(binaries.join("desvir.dat"), Some(DESIGN_TEMPLATE_TYPE)).map_err(|e| format!("desvir: {e}"))?;
    let source = Path::new(db).file_name().map(|name| name.to_string_lossy().into_owned());
    let mut out: Box<dyn std::io::Write> = match options.get("out") {
        Some(path) => Box::new(std::io::BufWriter::new(fs::File::create(path).map_err(|e| format!("{path}: {e}"))?)),
        None => Box::new(std::io::BufWriter::new(std::io::stdout().lock())),
    };
    let summary = e3d_io::session::dump::dump_session(&mut engine, &attlib, &mut provider, source.as_deref(), &mut out)
        .map_err(|e| format!("{db}: {e}"))?;
    out.flush().map_err(|e| e.to_string())?;
    eprintln!(
        "dumped session {} of {db}: {} element(s), {} attribute value(s), {} indexed element(s) not reached from the WORL",
        engine.session().sesno,
        summary.elements,
        summary.attributes,
        summary.unreachable
    );
    Ok(())
}
fn parse_options(args: impl Iterator<Item = String>) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        let key = flag
            .strip_prefix("--")
            .ok_or_else(|| format!("expected --option, got {flag}"))?;
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        out.insert(key.to_owned(), value);
    }
    Ok(out)
}

fn required<'a>(options: &'a HashMap<String, String>, name: &str) -> Result<&'a str, String> {
    options
        .get(name)
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{name}"))
}

/// Fill release-bound paths from one schema pack.
///
/// `--schema PATH` opens that pack directly; `--schema-root PATH
/// --e3d-version ID` opens `PATH/ID`. A database-reading descriptor command
/// must name a pack or version: automatic selection is disabled until a
/// durable database release field is proven. `header` can still report
/// `COMM.VERS` and `UPGDNO` as diagnostics.
///
/// An explicit flag always wins, so a one-off file needs no pack edit. Only
/// the files the pack actually has are filled in: a pack that carries no
/// `dicvir.dat` leaves `--dicvir` alone rather than failing a command that was
/// never going to read UDAs.
///
/// Which `*vir.dat` `--desvir` gets follows `--template-type`, because that
/// flag already says which database type is being read — `--template-type
/// DICT` is how `list-uda` asks for `dicvir.dat`.
#[allow(deprecated)]
fn apply_schema_pack(command: &str, options: &mut HashMap<String, String>) -> Result<(), String> {
    let pack = match (options.get("schema"), options.get("schema-root")) {
        (Some(_), Some(_)) => return Err("use either --schema or --schema-root, not both".into()),
        (Some(path), None) => SchemaPack::open(path),
        (None, Some(root)) => match options.get("e3d-version") {
            Some(version) => SchemaPack::open_version(root, version),
            None if auto_schema_command(command) => {
                let db = required(options, "db")
                    .map_err(|_| "--schema-root needs --e3d-version or --db".to_string())?;
                SchemaPack::detect_for_database(root, db)
            }
            None => {
                return Err("--schema-root needs --e3d-version for this command".to_string());
            }
        },
        (None, None) => {
            if options.contains_key("e3d-version") {
                return Err("--e3d-version needs --schema-root".into());
            }
            if !auto_schema_command(command)
                || (options.contains_key("desvir") && options.contains_key("attlib"))
            {
                return Ok(());
            }
            let db = required(options, "db")?;
            SchemaPack::detect_for_database(e3d_io::bundled_schema_root(), db)
        }
    }
    .map_err(|e| format!("open schema pack: {e}"))?;

    let db_type = options
        .get("template-type")
        .cloned()
        .unwrap_or_else(|| "DESI".into());
    if !options.contains_key("desvir") {
        let path = pack
            .template(&db_type)
            .map_err(|e| format!("resolve --desvir from schema pack: {e}"))?;
        options.insert("desvir".into(), display_path(&path));
    }
    if !options.contains_key("attlib") {
        let path = pack
            .attlib()
            .map_err(|e| format!("resolve --attlib from schema pack: {e}"))?;
        options.insert("attlib".into(), display_path(&path));
    }
    if !options.contains_key("dicvir") {
        if let Ok(path) = pack.template("DICT") {
            options.insert("dicvir".into(), display_path(&path));
        }
    }
    for (flag, path) in [
        ("catalog-layout", pack.noun_layout()),
        ("catalog-fields", pack.noun_attr_fields()),
    ] {
        if options.contains_key(flag) {
            continue;
        }
        if let Some(path) = path.filter(|path| path.is_file()) {
            options.insert(flag.into(), display_path(&path));
        }
    }
    Ok(())
}

fn auto_schema_command(command: &str) -> bool {
    matches!(command, "extract" | "extract-complete" | "list-uda")
}

/// Whether to read UDA values at all.
///
/// Off by default: a UDA's value is stored in a dictionary database, and which
/// dictionaries apply to an element is a property of the MDB the element was
/// opened under. Until that is wired up, reading them produces answers that
/// look like decoder output but are really a guess about project setup.
fn uda_enabled(options: &HashMap<String, String>) -> Result<bool, String> {
    match options.get("uda").map(String::as_str) {
        None | Some("off") => Ok(false),
        Some("on") => Ok(true),
        Some(other) => Err(format!("--uda takes on or off, got {other}")),
    }
}

fn dictionary_databases(options: &HashMap<String, String>) -> Result<Vec<&str>, String> {
    if options.contains_key("dictionary-db") && options.contains_key("dictionary-db-list") {
        return Err("use either --dictionary-db or --dictionary-db-list, not both".into());
    }
    if let Some(path) = options.get("dictionary-db") {
        return Ok(vec![path]);
    }
    Ok(options
        .get("dictionary-db-list")
        .map(|paths| {
            paths
                .split(';')
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .collect()
        })
        .unwrap_or_default())
}

fn reference_databases<'a>(
    options: &'a HashMap<String, String>,
    design_db: &'a str,
) -> Vec<&'a str> {
    std::iter::once(design_db)
        .chain(
            options
                .get("reference-db-list")
                .into_iter()
                .flat_map(|paths| paths.split(';'))
                .map(str::trim)
                .filter(|path| !path.is_empty()),
        )
        .collect()
}

fn load_catalog(options: &HashMap<String, String>) -> Result<Option<NounCatalog>, String> {
    match (options.get("catalog-layout"), options.get("catalog-fields")) {
        (None, None) => Ok(None),
        (Some(layout), Some(fields)) => NounCatalog::read(layout, fields)
            .map(Some)
            .map_err(|error| format!("load noun catalog: {error}")),
        _ => Err("--catalog-layout and --catalog-fields must be supplied together".into()),
    }
}

fn parse_noun(input: &str) -> Result<u32, String> {
    if let Some(hex) = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).map_err(|e| format!("invalid noun hash {input}: {e}"))
    } else if input.bytes().all(|byte| byte.is_ascii_digit()) {
        input
            .parse::<u32>()
            .map_err(|e| format!("invalid noun hash {input}: {e}"))
    } else {
        Ok(db1_hash(input))
    }
}

fn parse_refno(input: &str) -> Result<RefNo, String> {
    let (word0, word1) = input
        .split_once('/')
        .ok_or_else(|| format!("invalid RefNo {input}; expected WORD0/WORD1"))?;
    let word0 = word0
        .parse::<u32>()
        .map_err(|e| format!("invalid RefNo word0: {e}"))?;
    let signed = word1
        .parse::<i32>()
        .map_err(|e| format!("invalid RefNo word1: {e}"))?;
    Ok(RefNo::new(word0, signed as u32))
}

fn describe_json(
    template: &NounTemplate,
    attlib: &AttlibData,
    metadata: &AttributeMetadataCatalog,
    catalog: Option<&NounCatalog>,
) -> Value {
    if let Some(catalog) = catalog {
        let reconciled = catalog.reconcile(template);
        let catalog_only_count = reconciled
            .attributes
            .iter()
            .filter(|row| row.source == ReconciledSource::CatalogOnly)
            .count();
        let descriptor_only_count = reconciled
            .attributes
            .iter()
            .filter(|row| row.source == ReconciledSource::DescriptorOnly)
            .count();
        return json!({
            "noun_hash": template.noun_hash,
            "noun_name": reconciled.noun.map(|noun| noun.noun.clone()).or_else(|| db1_dehash(template.noun_hash)),
            "authoritative": template.is_authoritative(),
            "physical_attribute_count": template.attrs.len(),
            "logical_attribute_count": reconciled.noun.map(|noun| noun.attrs.len()),
            "catalog_only_count": catalog_only_count,
            "descriptor_only_count": descriptor_only_count,
            "catalog": {
                "noun_count": catalog.noun_count(),
                "attribute_field_count": catalog.field_count(),
                "noun_present": reconciled.noun.is_some(),
                "short_name": reconciled.noun.map(|noun| noun.short_name.as_str()),
                "base": reconciled.noun.map(|noun| noun.base.as_str()),
                "hard": reconciled.noun.map(|noun| noun.hard.as_str()),
                "db_types": reconciled.noun.map(|noun| noun.db_types.as_slice()),
            },
            "attributes": reconciled.attributes.iter().map(|row| {
                let hash = row.catalog.map(|attr| attr.hash)
                    .or_else(|| row.descriptor.map(|attr| attr.hash))
                    .expect("reconciled row has catalog or descriptor");
                let descriptor = row.descriptor.map(|descriptor| {
                    let def = attlib.attr_def(descriptor.hash);
                    json!({
                        "ordinal": row.descriptor_ordinal,
                        "stride": descriptor.stride,
                        "storage_type_code": descriptor.storage_type_code,
                        "logical_count": descriptor.logical_count,
                        "semantic_type_code": def.map(|def| def.data_type),
                        "semantic_size": def.map(|def| def.size),
                        "compact": slot_json(descriptor.compact),
                        "wide": slot_json(descriptor.wide),
                        "tail": descriptor.tail,
                    })
                });
                let logical = row.catalog.map(|attr| json!({
                    "ordinal": row.catalog_ordinal,
                    "type_code": attr.type_code,
                    "type_name": attr.type_name,
                    "is_array": attr.is_array,
                    "max_size": attr.max_size,
                    "true_size": attr.true_size,
                    "is_uda": attr.is_uda,
                    "is_pseudo": attr.is_pseudo,
                    "hidden": attr.hidden,
                    "no_claim": attr.no_claim,
                    "default_probe": attr.default_probe,
                }));
                json!({
                    "hash": hash,
                    "name": row.catalog.map(|attr| attr.name.clone()).unwrap_or_else(|| attribute_name(hash)),
                    "report_name": metadata.report_name(hash),
                    "source": reconciled_source_name(row.source),
                    "logical": logical,
                    "physical": descriptor,
                    "attribute_fields": row.fields.map(|fields| &fields.fields),
                })
            }).collect::<Vec<_>>()
        });
    }

    json!({
        "noun_hash": template.noun_hash,
        "noun_name": db1_dehash(template.noun_hash),
        "authoritative": template.is_authoritative(),
        "attribute_count": template.attrs.len(),
        "attributes": template.attrs.iter().map(|descriptor| {
            let def = attlib.attr_def(descriptor.hash);
            json!({
                "hash": descriptor.hash,
                "name": attribute_name(descriptor.hash),
                "report_name": metadata.report_name(descriptor.hash),
                "stride": descriptor.stride,
                "storage_type_code": descriptor.storage_type_code,
                "logical_count": descriptor.logical_count,
                "semantic_type_code": def.map(|d| d.data_type),
                "semantic_size": def.map(|d| d.size),
                "compact": storage_json(descriptor.compact),
                "wide": storage_json(descriptor.wide),
                "tail": descriptor.tail,
            })
        }).collect::<Vec<_>>()
    })
}

fn reconciled_source_name(source: ReconciledSource) -> &'static str {
    match source {
        ReconciledSource::CatalogAndDescriptor => "catalog_and_descriptor",
        ReconciledSource::CatalogOnly => "catalog_only",
        ReconciledSource::DescriptorOnly => "descriptor_only",
    }
}

fn storage_json(storage: e3d_io::record::template::StorageDescriptor) -> Value {
    json!({
        "storage_words": storage.storage_words,
        "encoded_location": storage.location.raw,
        "word_offset": storage.location.word_offset(),
        "upper_bits": storage.location.upper_bits(),
        "bool_bit_index": storage.location.bool_bit_index(),
        "flags": storage.flags,
    })
}

fn extraction_json(extraction: &ElementExtraction, metadata: &AttributeMetadataCatalog) -> Value {
    json!({
        "refno": {
            "word0": extraction.refno.word0,
            "word1": extraction.refno.word1,
            "display": extraction.refno.to_string(),
        },
        "noun_hash": extraction.noun_hash,
        "noun_name": extraction.noun_name,
        "implicit_word_count": extraction.implicit_word_count,
        "format_word_10": extraction.format_word_10,
        "layout": layout_name(extraction.layout),
        "attributes": extraction.attributes.iter().map(|attribute| json!({
            "hash": attribute.hash,
            "name": attribute.name,
            "report_name": metadata.report_name(attribute.hash),
            "storage_type_code": attribute.storage_type_code,
            "semantic_type_code": attribute.semantic_type_code,
            "semantic_size": attribute.semantic_size,
            "layout": layout_name(attribute.layout),
            "storage": storage_json(attribute.storage),
            "status": status_json(&attribute.status),
            "value": attribute.value.as_ref().map(value_json),
        })).collect::<Vec<_>>()
    })
}

fn status_json(status: &AttributeExtractionStatus) -> Value {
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

fn value_json(value: &DescriptorValue) -> Value {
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
                .map(|raw| json!({"raw": raw, "text": e3d_io::record::descriptor::word_name(*raw)}))
                .collect(),
        ),
        DescriptorValue::TextList(value) => json!(value),
        DescriptorValue::RawWords(value) => match e3d_io::record::catalogue_expr::render(value) {
            Some(expression) => json!({"words": value, "expression": expression}),
            None => json!(value),
        },
    }
}

fn layout_name(layout: StorageLayout) -> &'static str {
    match layout {
        StorageLayout::Compact => "compact",
        StorageLayout::Wide => "wide",
    }
}

fn parse_rules_flag(
    options: &HashMap<String, String>,
) -> Result<(&'static str, e3d_io::core_rules::RuleSet), String> {
    match options
        .get("rules")
        .map(String::as_str)
        .unwrap_or("confirmed")
    {
        "confirmed" => Ok(("confirmed", *e3d_io::core_rules::RuleSet::confirmed())),
        "candidates" => Ok((
            "candidates",
            e3d_io::core_rules::RuleSet::override_with(&e3d_io::spatial::candidates::pick()),
        )),
        other => Err(format!(
            "--rules takes confirmed or candidates, got {other}"
        )),
    }
}

fn usage() -> String {
    "usage:\n  any command below takes [--schema PACK_DIR | --schema-root DIR --e3d-version ID]\n  in place of --desvir/--attlib/--dicvir/--catalog-layout/--catalog-fields; automatic\n  schema selection is disabled until a durable database release field is proven.\n  An explicit file flag still wins. See schema/README.md.\n\n  e3d-descriptor sessions --db PATH\n  e3d-descriptor dump --db PATH [--session N] [--schema PACK_DIR] [--out FILE]\n  e3d-descriptor compare-db A B [--schema PACK_DIR] [--session-a N] [--session-b N] [--include-spatial] [--limit N]\n  e3d-descriptor page-words --db PATH --page N|latest\n  e3d-descriptor session-tail-census --input FILE_OR_DIR [--input ...] [--session FILE=N ...]\n  e3d-descriptor session-diff --input-a PATH --input-b PATH [--session-a N] [--session-b M] [--page0] [--content [--base N]] --exempt-file TSV\n  e3d-descriptor next-word1 --db PATH --extent WORD0 [--session N]\n  e3d-descriptor spamap --db PATH [--session N] [--refno WORD0/WORD1]\n  e3d-descriptor spamap-census --input FILE_OR_DIR [--input ...] [--session FILE=N ...] [--branch-flags on|off]\n  e3d-descriptor spamap-check --input FILE_OR_DIR [--input ...] [--session FILE=N ...] [--catalogue PATH ...] (--schema PACK_DIR | --desvir PATH --attlib PATH) [--rules confirmed|candidates] [--all-authors] [--exclude FILE] [--refno WORD0/WORD1]\n  e3d-descriptor world-frame --db PATH --refno WORD0/WORD1 [--session N] (--schema PACK_DIR | --desvir PATH --attlib PATH) [--rules confirmed|candidates]
  e3d-descriptor branch-geometry --db PATH [--session N] --refno WORD0/WORD1 --catalogue PATH [--catalogue ...] [--schema PACK_DIR | --desvir PATH --attlib PATH] [--rules confirmed|candidates]\n  e3d-descriptor project-dab-tags --project-root PATH\n  e3d-descriptor diff --db PATH --from N [--to N] [--at-or-before on] [--steps on] [--content on] [--limit N] [--desvir PATH --attlib PATH [--template-type TYPE]]\n  e3d-descriptor describe --desvir PATH --attlib PATH --noun NOUN [--template-type TYPE] [--catalog-layout PATH --catalog-fields PATH]\n  e3d-descriptor extract --db PATH [--desvir PATH --attlib PATH] --refno WORD0/WORD1 [--uda on] [--dictionary-db PATH | --dictionary-db-list PATH1;PATH2] [--dicvir PATH] [--template-type TYPE]\n  e3d-descriptor extract-complete --db PATH [--desvir PATH --attlib PATH] --refno WORD0/WORD1 --tty-log PATH [--uda on] [--dictionary-db PATH | --dictionary-db-list PATH1;PATH2] [--reference-db-list PATH1;PATH2] [--dicvir PATH] [--template-type TYPE]\n  e3d-descriptor list-uda --db PATH [--desvir DICVIR --attlib PATH] --template-type DICT [--noun NOUN]\n  e3d-descriptor compile-metadata --template-dir PATH --attlib PATH --catalog-layout PATH --catalog-fields PATH --output PATH\n  e3d-descriptor emit-attr-info --template-dir PATH --attlib PATH --catalog-layout PATH --catalog-fields PATH --output PATH [--legacy-attr-info PATH] [--flat-winner DESI] [--compat-output PATH]\n  e3d-descriptor emit-uda-table --attlib PATH --dicvir PATH --output PATH (--dictionary-db PATH | --dictionary-db-list PATH1;PATH2)"
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_identifiers_parse_without_fixture_files() {
        assert_eq!(parse_noun("BRAN").unwrap(), db1_hash("BRAN"));
        assert_eq!(parse_noun("0x000C551C").unwrap(), 0x000C551C);
        let refno = parse_refno("24384/23257").unwrap();
        assert_eq!((refno.word0, refno.word1), (24384, 23257));
    }

    #[test]
    fn options_require_flag_value_pairs() {
        let options = parse_options(
            ["--noun", "BRAN", "--desvir", "schema.dat"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(required(&options, "noun").unwrap(), "BRAN");
        assert!(parse_options(["--noun"].into_iter().map(String::from)).is_err());
    }

    #[test]
    fn dictionary_database_list_preserves_mdb_order() {
        let options = parse_options(
            ["--dictionary-db-list", "first; second ;third"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(
            dictionary_databases(&options).unwrap(),
            vec!["first", "second", "third"]
        );
    }

    #[test]
    fn project_dab_tags_json_keeps_latest_and_history_explicit() {
        let database = PathBuf::from("project").join("ams8000_0001");
        let report = e3d_io::ProjectDabaconTagReport {
            root: PathBuf::from("project"),
            discovered_databases: 1,
            databases: vec![e3d_io::DatabaseDabaconTagReport {
                database: database.clone(),
                dbnum: 8000,
                db_type_hash: db1_hash("DESI"),
                db_type_name: Some("DESI".to_owned()),
                latest_session_number: 2,
                latest_dabacon_version_tag: Some("2_35_23o".to_owned()),
                retained_sessions: vec![
                    e3d_io::SessionDabaconTag {
                        session_number: 2,
                        session_page: 20,
                        dabacon_version_tag: Some("2_35_23o".to_owned()),
                    },
                    e3d_io::SessionDabaconTag {
                        session_number: 1,
                        session_page: 4,
                        dabacon_version_tag: Some("2_28_19_".to_owned()),
                    },
                ],
                historical_tag_session_counts: BTreeMap::from([
                    ("2_28_19_".to_owned(), 1),
                    ("2_35_23o".to_owned(), 1),
                ]),
                untagged_retained_sessions: 0,
            }],
            issues: Vec::new(),
            latest_tag_database_counts: BTreeMap::from([("2_35_23o".to_owned(), 1)]),
            historical_tag_session_counts: BTreeMap::from([
                ("2_28_19_".to_owned(), 1),
                ("2_35_23o".to_owned(), 1),
            ]),
            historical_tag_database_counts: BTreeMap::from([
                ("2_28_19_".to_owned(), 1),
                ("2_35_23o".to_owned(), 1),
            ]),
            latest_untagged_databases: 0,
            historical_untagged_databases: 0,
            historical_untagged_sessions: 0,
        };

        let output = project_dabacon_tags_json(report);
        assert_eq!(output["release_selection"], "diagnostic_only");
        assert_eq!(output["latest"]["tag_database_counts"]["2_35_23o"], 1);
        assert_eq!(output["history"]["tag_session_counts"]["2_28_19_"], 1);
        assert_eq!(output["databases"][0]["database"], json!(database));
        assert_eq!(output["databases"][0]["sessions"][1]["session_number"], 1);
        assert!(
            usage().contains("e3d-descriptor project-dab-tags --project-root PATH"),
            "usage must advertise the project aggregation command"
        );
    }
}
