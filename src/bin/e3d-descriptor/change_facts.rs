//! Read the same objects in a baseline and in its immediate successor, including
//! tombstones, original-name lookups and the physical spatial entries.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;

pub(super) fn hash(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", digest.finalize()))
}

fn attribute(key: &str, value: &DescriptorValue) -> Result<Value, String> {
    match value {
        DescriptorValue::Unset => Ok(Value::Null),
        DescriptorValue::RefNo(id) if id.is_valid() => Ok(json!(id.to_string())),
        DescriptorValue::RefNo(id) if *id == RefNo::new(0, 0) => Ok(Value::Null),
        DescriptorValue::RefNo(_) => Err(format!("invalid reference in {key}")),
        DescriptorValue::RealArray(v) if v.iter().any(|n| !n.is_finite()) => {
            Err(format!("non-finite {key}"))
        }
        DescriptorValue::Real(v) if !v.is_finite() => Err(format!("non-finite {key}")),
        _ => Ok(value_json(value)),
    }
}

fn snapshot(
    db: &Path,
    engine: &mut ReadOnlyEngine,
    ids: &BTreeSet<RefNo>,
    attlib: &AttlibData,
    provider: &mut TemplateProvider,
    catalog: Option<&NounCatalog>,
    names: &mut BTreeMap<RefNo, String>,
) -> Result<Value, String> {
    let mut records = BTreeMap::new();
    let SpamapRead::Table { sesno, table } = read_spamap(
        &mut DbView::open_at(db, SessionSelector::Exact(engine.session().sesno))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("read SPAMAP: {e}"))?
    else {
        return Err("missing SPAMAP".into());
    };
    if sesno != engine.session().sesno || engine.name_table().is_none() {
        return Err("missing name index or wrong spatial session".into());
    }
    for &id in ids {
        let entries: Vec<_> = table.for_refno(id).map(entry_words).collect();
        let record = if engine
            .find_element(id)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            let (mut ex, parsed) = engine
                .extract_element_with_parsed(id, attlib, provider)
                .map_err(|e| format!("extract {id}: {e}"))?;
            if parsed.refno != id {
                return Err(format!("record identity mismatch for {id}"));
            }
            if let Some(catalog) = catalog {
                catalog.enrich_extraction(&mut ex);
            }
            let mut attrs = BTreeMap::new();
            for key in [
                "HREF", "TREF", "CREF", "HPOS", "TPOS", "HDIR", "TDIR", "HBOR", "TBOR", "HCON",
                "TCON", "POS", "ORI", "SPRE", "HSTU", "LSTU", "ARRI", "LEAV",
            ] {
                if let Some(a) = ex.find_attribute(key) {
                    let value = a
                        .value
                        .as_ref()
                        .ok_or_else(|| format!("unreadable {id}.{key}"))?;
                    attrs.insert(key, attribute(key, value)?);
                }
            }
            let name = e3d_io::element_name::stored_name(&parsed);
            if let Some(s) = &name {
                names.entry(id).or_insert_with(|| s.clone());
            }
            json!({"type":ex.noun_name,"owner":parsed.owner.to_string(),"name":name,
                "members":parsed.members.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "attrs":attrs})
        } else {
            Value::Null
        };
        let lookup = match names.get(&id) {
            Some(name) => engine
                .find_by_name(name)
                .map_err(|e| e.to_string())?
                .map(|v| v.to_string()),
            None => None,
        };
        records.insert(
            id.to_string(),
            json!({"record":record,"lookup":lookup,"entries":entries}),
        );
    }
    Ok(json!(records))
}

pub(super) fn read(
    options: &HashMap<String, String>,
    attlib: &AttlibData,
    provider: &mut TemplateProvider,
    catalog: Option<&NounCatalog>,
) -> Result<Value, String> {
    let db = Path::new(required(options, "db")?);
    let base: u32 = required(options, "base-session")?
        .parse()
        .map_err(|_| "invalid base session")?;
    let mut ids = BTreeSet::new();
    for s in required(options, "refnos")?.split(',') {
        let id = parse_refno(s)?;
        if !id.is_valid() || !ids.insert(id) {
            return Err(format!("invalid or duplicate reference {s}"));
        }
    }
    let digest = hash(db)?;
    let mut latest = ReadOnlyEngine::open(db).map_err(|e| e.to_string())?;
    let n = latest.descriptor().db_mark;
    let session = latest.session().sesno;
    if base == 0
        || !(session == base || base.checked_add(1) == Some(session))
        || ids.is_empty()
        || ids.iter().any(|id| id.dbno() != n)
        || latest.extent_paths().len() != 1
        || latest.descriptor().db_type_name().as_deref() != Some("DESI")
    {
        return Err("expected one DESI, matching references and baseline or its successor".into());
    }
    let mut prior =
        ReadOnlyEngine::open_at(db, SessionSelector::Exact(base)).map_err(|e| e.to_string())?;
    let mut names = BTreeMap::new();
    let before = snapshot(db, &mut prior, &ids, attlib, provider, catalog, &mut names)?;
    let after = snapshot(db, &mut latest, &ids, attlib, provider, catalog, &mut names)?;
    if hash(db)? != digest {
        return Err("database changed during capture".into());
    }
    Ok(
        json!({"format":"change-facts/1","db":db,"dbno":n,"sha256":digest,
        "base_session":base,"session":session,"before":before,"after":after}),
    )
}
