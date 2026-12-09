//! Prototype E census: traverse every `SPEC -> SELE -> SPCO` tree across an MDB's CATA
//! databases and classify all `QUES`, `TANS`, `ANSW`, `MAXA`, `TDEF`, `DEFA`, `DANS`, depth,
//! and unsupported-node patterns against `e3d_io::write::spec_select`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use e3d_attlib::{db1_dehash, db1_hash, AttlibData};
use e3d_io::index::IndexCursor;
use e3d_io::mdb::{
    find_sys_file, locate_code, locate_project_folder, scan_roots, MdbBinding, MdbDeclaration,
    DEFAULT_ROOT_SCAN_TIMEOUT,
};
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::record::read_element_record;
use e3d_io::session::{DbView, SessionSelector};
use e3d_io::write::RecordDraft;
use e3d_io::{DbElement, DbFilePin, DbSet, ReadOnlyEngine, RefNo, SchemaPack};
use serde_json::json;

const PIPING_NOUNS: &[&str] = &[
    "TUBE", "ELBO", "TEE", "FLAN", "VALV", "REDU", "GASK", "CAP", "COUP", "OLET", "INST",
    "PCOM", "FBLI", "SHU", "BEND", "UNIO", "CLOS", "FTUB",
];

fn word_or_text(el: &DbElement, name: &str) -> Result<Option<String>, String> {
    if !el.has_attribute(name).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    match el.attribute(name).map_err(|e| e.to_string())? {
        Some(DescriptorValue::Text(s)) => Ok(Some(s)),
        Some(DescriptorValue::Word { text: Some(s), .. }) => Ok(Some(s)),
        Some(DescriptorValue::Word { raw, text: None }) if raw != 0 => {
            Ok(db1_dehash(raw).or_else(|| Some(format!("#{raw}"))))
        }
        _ => Ok(None),
    }
}

fn has_meaningful_tdef(tdef: Option<&str>) -> bool {
    let Some(t) = tdef else {
        return false;
    };
    let trimmed = t.trim();
    !trimmed.is_empty()
        && !trimmed.eq_ignore_ascii_case("NONE")
        && !trimmed.eq_ignore_ascii_case("UNSET")
        && !trimmed.eq_ignore_ascii_case("EQUA")
        && trimmed != "="
}

#[derive(Default)]
struct Census {
    total_specs: usize,
    piping_specs: usize,
    total_nodes_visited: usize,
    sele_nodes: usize,
    spco_nodes: usize,
    max_depth: usize,
    specs_over_depth_12: Vec<String>,
    ques_all: BTreeMap<String, usize>,
    ques_piping: BTreeMap<String, usize>,
    other_nouns: BTreeMap<String, usize>,
    tans_count: usize,
    tans_any_count: usize,
    answ_count: usize,
    maxa_count: usize,
    maxa_range_count: usize,
    tdef_meaningful_count: usize,
    defa_nonzero_count: usize,
    dans_present_count: usize,
    dans_samples: Vec<String>,
    missing_ques_multi_child: Vec<String>,
    text_children_skipped: usize,
    unanswered_non_type_pbor_piping: BTreeMap<String, Vec<String>>,
}

fn collect_types_and_walk(
    el: &DbElement,
    depth: usize,
    visited: &mut BTreeSet<RefNo>,
    is_piping: &mut bool,
    pending_nodes: &mut Vec<(DbElement, usize)>,
    census: &mut Census,
) -> Result<(), String> {
    if !visited.insert(el.refno()) {
        return Ok(());
    }
    census.total_nodes_visited += 1;
    census.max_depth = census.max_depth.max(depth);
    let noun = el.element_type().map_err(|e| e.to_string())?;
    pending_nodes.push((el.clone(), depth));

    if el.has_attribute("TANS").map_err(|e| e.to_string())? {
        if let Some(tans) = word_or_text(el, "TANS")? {
            let up = tans.trim().to_ascii_uppercase();
            if PIPING_NOUNS.contains(&up.as_str()) {
                *is_piping = true;
            }
        }
    }

    if noun != "SPEC" && noun != "SELE" && noun != "SPCO" {
        *census.other_nouns.entry(noun.clone()).or_default() += 1;
        return Ok(());
    }
    if noun == "SPCO" {
        census.spco_nodes += 1;
        return Ok(());
    }
    if noun == "SELE" {
        census.sele_nodes += 1;
    }

    for child_ref in el.member_refnos().map_err(|e| e.to_string())? {
        let child = el.db_set().element(child_ref);
        let cnoun = child.element_type().map_err(|e| e.to_string())?;
        if cnoun == "TEXT" {
            census.text_children_skipped += 1;
            continue;
        }
        collect_types_and_walk(&child, depth + 1, visited, is_piping, pending_nodes, census)?;
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let mut root = PathBuf::from(r"D:\work\plant-code\e3d-io-samples");
    let mut project = "AMS".to_string();
    let mut mdb = "/ALL".to_string();
    let mut schema_dir = PathBuf::from("schema/e3d31");

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--root" => root = PathBuf::from(args.next().ok_or("--root requires path")?),
            "--project" => project = args.next().ok_or("--project requires code")?,
            "--mdb" => mdb = args.next().ok_or("--mdb requires name")?,
            "--schema" => schema_dir = PathBuf::from(args.next().ok_or("--schema requires path")?),
            other => return Err(format!("unknown arg: {other}")),
        }
    }

    let schema = SchemaPack::open(&schema_dir).map_err(|e| format!("open schema: {e}"))?;
    let scans = scan_roots(std::slice::from_ref(&root), DEFAULT_ROOT_SCAN_TIMEOUT);
    let location = locate_code(&scans, &project)
        .or_else(|_| locate_project_folder(&scans, &project))
        .map_err(|e| format!("locate: {e}"))?;
    let sys = find_sys_file(&location.db_dirs, &location.code)
        .ok_or_else(|| format!("missing sys for {}", location.code))?;
    let decl = MdbDeclaration::read(&schema, &sys, &mdb)
        .map_err(|e| format!("read mdb: {e}"))?
        .ok_or_else(|| format!("mdb {mdb} not found"))?;
    let binding = MdbBinding::bind(&decl, &location.code, &location.db_dirs, &scans)
        .map_err(|e| format!("bind: {e}"))?;

    let attlib_path = schema.attlib().map_err(|e| format!("attlib: {e}"))?;
    let attlib = Arc::new(AttlibData::parse_file(&attlib_path).map_err(|e| format!("attlib: {e}"))?);
    let db_set = Arc::new(DbSet::new(attlib).with_element_cache_limit(65_536));

    let spec_hash = db1_hash("SPEC");
    let mut spec_refs: Vec<(u32, RefNo)> = Vec::new();

    for (dbno, path) in binding.catalogue_databases() {
        let ro = ReadOnlyEngine::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let db_type = ro
            .descriptor()
            .db_type_name()
            .unwrap_or_else(|| "CATA".to_string());
        drop(ro);
        let template = schema.template(&db_type).map_err(|e| format!("template: {e}"))?;
        db_set
            .add_db(DbFilePin {
                file: path.to_path_buf(),
                template,
                db_type: Some(db_type),
                sesno: None,
            })
            .map_err(|e| format!("add_db {}: {e}", path.display()))?;

        let mut view =
            DbView::open_at(path, SessionSelector::Latest).map_err(|e| format!("DbView: {e}"))?;
        let entries: Vec<_> = IndexCursor::new(&mut view)
            .walk()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("index walk: {e}"))?;
        let ext = view.index_root().ext;
        let pages = view.pages_mut();
        for entry in entries {
            let Ok(read) = read_element_record(pages, ext, &entry.entry()) else {
                continue;
            };
            let Ok(draft) = RecordDraft::from_record_bytes(&read.raw_bytes) else {
                continue;
            };
            if draft.noun_hash == spec_hash {
                spec_refs.push((dbno, entry.refno));
            }
        }
    }

    let mut census = Census::default();
    let mut piping_spec_names: Vec<String> = Vec::new();

    for (_dbno, spec_ref) in spec_refs {
        census.total_specs += 1;
        let root_el = db_set.element(spec_ref);
        let name = root_el
            .stored_name()
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| spec_ref.to_string());
        let label = format!("{name} ({spec_ref})");

        let mut visited = BTreeSet::new();
        let mut is_piping = false;
        let mut nodes = Vec::new();
        let prev_max_depth = census.max_depth;
        let mut local_max_depth = 0usize;

        collect_types_and_walk(
            &root_el,
            0,
            &mut visited,
            &mut is_piping,
            &mut nodes,
            &mut census,
        )?;
        for (_, d) in &nodes {
            local_max_depth = local_max_depth.max(*d);
        }
        let _ = prev_max_depth;
        if local_max_depth >= 12 {
            census
                .specs_over_depth_12
                .push(format!("{label} depth={local_max_depth}"));
        }
        if is_piping {
            census.piping_specs += 1;
            if piping_spec_names.len() < 30 {
                piping_spec_names.push(label.clone());
            }
        }

        for (node, _depth) in nodes {
            let noun = node.element_type().map_err(|e| e.to_string())?;
            if let Some(tans) = word_or_text(&node, "TANS")? {
                census.tans_count += 1;
                if tans.trim().eq_ignore_ascii_case("ANY") {
                    census.tans_any_count += 1;
                }
            }
            let answ = if node.has_attribute("ANSW").map_err(|e| e.to_string())? {
                node.get_double("ANSW").map_err(|e| e.to_string())?
            } else {
                None
            };
            if answ.is_some() {
                census.answ_count += 1;
            }
            let maxa = if node.has_attribute("MAXA").map_err(|e| e.to_string())? {
                node.get_double("MAXA").map_err(|e| e.to_string())?
            } else {
                None
            };
            if let Some(m) = maxa {
                census.maxa_count += 1;
                if let Some(a) = answ {
                    if m.is_finite() && (m - a).abs() > 1e-3 && m > a {
                        census.maxa_range_count += 1;
                    }
                }
            }
            let tdef = word_or_text(&node, "TDEF")?;
            let has_tdef = has_meaningful_tdef(tdef.as_deref());
            if has_tdef {
                census.tdef_meaningful_count += 1;
            }
            let defa = if node.has_attribute("DEFA").map_err(|e| e.to_string())? {
                node.get_double("DEFA").map_err(|e| e.to_string())?
            } else {
                None
            };
            let has_defa = defa.is_some_and(|v| v.is_finite() && v != 0.0);
            if has_defa {
                census.defa_nonzero_count += 1;
            }
            if let Some(dans) = word_or_text(&node, "DANS")? {
                if !dans.trim().is_empty() && !dans.trim().eq_ignore_ascii_case("NONE") {
                    census.dans_present_count += 1;
                    if census.dans_samples.len() < 10 {
                        census
                            .dans_samples
                            .push(format!("{label} -> {} DANS={dans}", node.refno()));
                    }
                }
            }

            if noun == "SPEC" || noun == "SELE" {
                let mut non_text = 0usize;
                for c in node.member_refnos().map_err(|e| e.to_string())? {
                    let cn = node.db_set().element(c).element_type().map_err(|e| e.to_string())?;
                    if cn != "TEXT" {
                        non_text += 1;
                    }
                }
                match word_or_text(&node, "QUES")? {
                    Some(q) if !q.trim().is_empty() && q.trim() != "UNSET" => {
                        let qk = q.trim().to_ascii_uppercase();
                        *census.ques_all.entry(qk.clone()).or_default() += 1;
                        if is_piping {
                            *census.ques_piping.entry(qk.clone()).or_default() += 1;
                        }
                        if is_piping
                            && qk != "TYPE"
                            && qk != "PBOR"
                            && !has_tdef
                            && !has_defa
                            && non_text > 1
                        {
                            let slot = census
                                .unanswered_non_type_pbor_piping
                                .entry(qk)
                                .or_default();
                            if slot.len() < 5 {
                                slot.push(format!("{label} at {}", node.refno()));
                            }
                        }
                    }
                    _ => {
                        if non_text > 1 && census.missing_ques_multi_child.len() < 15 {
                            census.missing_ques_multi_child.push(format!(
                                "{label} at {} (noun={noun}, children={non_text})",
                                node.refno()
                            ));
                        }
                    }
                }
            }
        }
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "total_specs": census.total_specs,
            "piping_specs": census.piping_specs,
            "total_nodes_visited": census.total_nodes_visited,
            "sele_nodes": census.sele_nodes,
            "spco_nodes": census.spco_nodes,
            "max_depth": census.max_depth,
            "specs_over_depth_12": census.specs_over_depth_12,
            "ques_all": census.ques_all,
            "ques_piping": census.ques_piping,
            "other_nouns": census.other_nouns,
            "tans_count": census.tans_count,
            "tans_any_count": census.tans_any_count,
            "answ_count": census.answ_count,
            "maxa_count": census.maxa_count,
            "maxa_range_count": census.maxa_range_count,
            "tdef_meaningful_count": census.tdef_meaningful_count,
            "defa_nonzero_count": census.defa_nonzero_count,
            "dans_present_count": census.dans_present_count,
            "dans_samples": census.dans_samples,
            "missing_ques_multi_child": census.missing_ques_multi_child,
            "text_children_skipped": census.text_children_skipped,
            "unanswered_non_type_pbor_piping": census.unanswered_non_type_pbor_piping,
            "piping_spec_samples": piping_spec_names,
        }))
        .map_err(|e| e.to_string())?
    );
    Ok(())
}
