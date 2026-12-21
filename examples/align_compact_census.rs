//! Read-only census of compact records. Use --check-widen to compare every
//! decodable physical attribute before and after an in-memory conversion.
use e3d_io::{
    engine::ScanTier,
    record::{
        element::ParsedElement,
        template::{NounTemplate, StorageLayout, TemplateProvider},
    },
    write::RecordDraft,
    ReadOnlyEngine,
};
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf};

fn check_explicit_values(before: &[u8], after: &[u8]) -> Result<usize, Box<dyn std::error::Error>> {
    let fields = RecordDraft::from_record_bytes(before)?.parse_explicit_fields();
    let new = RecordDraft::from_record_bytes(after)?.parse_explicit_fields();
    if fields.len() != new.len() {
        return Err("explicit entry count changed".into());
    }
    for ((hash, tag, raw), (hash2, tag2, wide)) in fields.iter().zip(new.iter()) {
        if hash != hash2 || tag != tag2 {
            return Err("explicit name, flags or order changed".into());
        }
        let ty = tag >> 10;
        if !matches!(ty, 2 | 6) {
            if raw != wide {
                return Err(format!("explicit item {hash} changed").into());
            }
            continue;
        }
        let prefix = usize::from(ty == 6);
        if raw.is_empty() || wide.len() != prefix + (raw.len() - prefix) * 2 {
            return Err("wrong real storage size".into());
        }
        if e3d_io::record::descriptor::UNSET_SENTINELS.contains(&raw[0]) {
            if !e3d_io::record::descriptor::UNSET_SENTINELS.contains(&wide[0]) {
                return Err("lost explicit UNSET".into());
            }
            continue;
        }
        if prefix == 1 && raw[0] != wide[0] {
            return Err("explicit count changed".into());
        }
        for (value, pair) in raw[prefix..].iter().zip(wide[prefix..].as_chunks::<2>().0) {
            let stored = (u64::from(pair[1]) << 32) | u64::from(pair[0]);
            if f64::from(f32::from_bits(*value)).to_bits() != stored {
                return Err("explicit real value changed".into());
            }
        }
    }
    Ok(fields.len())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = args
        .next()
        .or_else(|| std::env::var_os("E3DIO_SAMPLES_AMS000"))
        .map(PathBuf::from)
        .ok_or("supply DESI directory")?;
    let check = match args.next() {
        None => false,
        Some(a) if a == "--check-widen" => true,
        _ => return Err("expected --check-widen".into()),
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_string_lossy().ends_with("_0001") {
            paths.push(entry.path())
        }
    }
    paths.sort();
    let mut tpl = if check {
        Some(TemplateProvider::open(
            "schema/e3d31/binaries/desvir.dat",
            None,
        )?)
    } else {
        None
    };
    let mut first = BTreeMap::new();
    let mut explicit_compared = 0usize;
    let mut reasons = BTreeMap::<String, (usize, String)>::new();
    let mut distribution = BTreeMap::<String, usize>::new();
    let (mut databases, mut total, mut compact, mut skipped, mut ok, mut fields) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    for path in paths {
        let mut reader = match ReadOnlyEngine::open(&path) {
            Ok(v) => v,
            Err(e) => {
                skipped += 1;
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        if reader.descriptor().db_type_name().as_deref() != Some("DESI") {
            continue;
        }
        databases += 1;
        let text_format = reader.text_format();
        for id in reader
            .scan_elements(ScanTier::Header)?
            .map(|v| v.map(|v| v.refno))
            .collect::<Result<Vec<_>, _>>()?
        {
            let rec = reader.find_element(id)?.ok_or("missing record")?;
            let format = u32::from_be_bytes(
                rec.raw_bytes
                    .get(40..44)
                    .ok_or("missing format")?
                    .try_into()?,
            );
            total += 1;
            if NounTemplate::layout_from_format_word(format) != StorageLayout::Compact {
                continue;
            }
            compact += 1;
            let noun = rec.header().noun_hash;
            let filename = path.file_name().unwrap().to_string_lossy().to_string();
            *distribution.entry(filename.clone()).or_default() += 1;
            first.entry(noun).or_insert_with(
                || json!({"file":filename,"refno":id.to_string(),"format_word":format}),
            );
            let Some(provider) = tpl.as_mut() else {
                continue;
            };
            let checked = (|| -> Result<usize, Box<dyn std::error::Error>> {
                let t = provider.template_for(noun)?.ok_or("no physical template")?;
                let mut draft = RecordDraft::from_record_bytes(&rec.raw_bytes)?;
                let before = ParsedElement::parse_as(&rec.raw_bytes, text_format)?;
                if !draft.widen_compact(t)? {
                    return Err("not converted".into());
                }
                let placed = draft.encode(8, 0, 1);
                let after = ParsedElement::parse_as(&placed.bytes, text_format)?;
                if before.refno != after.refno
                    || before.owner != after.owner
                    || before.members != after.members
                    || before.noun_hash != after.noun_hash
                {
                    return Err("structural difference".into());
                }
                explicit_compared += check_explicit_values(&rec.raw_bytes, &placed.bytes)?;
                let mut count = 0;
                for desc in &t.attrs {
                    let a = e3d_io::record::descriptor::extract_attribute(
                        &before,
                        desc,
                        None,
                        StorageLayout::Compact,
                        String::new(),
                    );
                    let b = e3d_io::record::descriptor::extract_attribute(
                        &after,
                        desc,
                        None,
                        StorageLayout::Wide,
                        String::new(),
                    );
                    if a.value != b.value || a.status != b.status {
                        return Err(format!(
                            "value or status differs for {} (storage {})",
                            desc.hash, desc.storage_type_code
                        )
                        .into());
                    }
                    count += 1;
                }
                Ok(count)
            })();
            match checked {
                Ok(n) => {
                    ok += 1;
                    fields += n
                }
                Err(e) => {
                    reasons
                        .entry(e.to_string())
                        .or_insert_with(|| (0, format!("{filename}/{id}")))
                        .0 += 1;
                }
            }
        }
    }
    if databases == 0 {
        return Err("no DESI primary file".into());
    }
    println!(
        "{}",
        json!({"databases":databases,"total":total,"compact":compact,"unreadable_inputs":skipped,"first_by_noun":first,
   "per_database":distribution,"checked":check,"equivalent":ok,"attribute_comparisons":fields,"explicit_comparisons":explicit_compared,"unverified":reasons})
    );
    if skipped > 0 || !reasons.is_empty() {
        return Err("incomplete census or unverified widenings".into());
    }
    Ok(())
}
