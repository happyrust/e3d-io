use super::{id, list, string, RefNo, SessionPage, Value};
use std::collections::BTreeSet;

use e3d_io::index::SpamapEntry as Entry;
type Changes = BTreeSet<(bool, Entry)>;

fn entry(row: &Value, owner: RefNo) -> Result<Entry, String> {
    let key: [u32; 4] =
        serde_json::from_value(row["key"].clone()).map_err(|_| "invalid SPAMAP key")?;
    let value: [u32; 7] =
        serde_json::from_value(row["value"].clone()).map_err(|_| "invalid SPAMAP value")?;
    let parsed = Entry { key, value };
    if parsed.refno() != owner {
        return Err(format!("wrong SPAMAP owner for {owner}"));
    }
    Ok(parsed)
}

fn branch_changes(report: &Value, objects: &BTreeSet<RefNo>) -> Result<Changes, String> {
    let mut changes = Changes::new();
    let mut owners = BTreeSet::new();
    for group in list(report, "branch_entries")? {
        let owner = id(group, "refno")?;
        let rows = list(group, "entries")?;
        if !objects.contains(&owner) || !owners.insert(owner) || rows.is_empty() {
            return Err(format!("invalid SPAMAP group for {owner}"));
        }
        for row in rows {
            let adding = match string(row, "action")? {
                "register" => true,
                "remove" => false,
                _ => return Err("invalid SPAMAP action".into()),
            };
            let item = entry(row, owner)?;
            if row["k"].as_u64() != Some(u64::from(item.k())) || !changes.insert((adding, item)) {
                return Err(format!("wrong or repeated SPAMAP change for {owner}"));
            }
        }
    }
    Ok(changes)
}

fn spatial_changes(spatial: &Value, objects: &BTreeSet<RefNo>) -> Result<Changes, String> {
    let mut changes = Changes::new();
    let elements = spatial["elements"]
        .as_object()
        .ok_or("missing SPAMAP elements")?;
    for (name, fields) in elements {
        let owner = super::parse_refno(name)?;
        for (field, adding) in [("registered", true), ("removed", false)] {
            for row in list(fields, field)? {
                if !objects.contains(&owner) || !changes.insert((adding, entry(row, owner)?)) {
                    return Err(format!("unexpected or repeated SPAMAP entry for {name}"));
                }
            }
        }
    }
    Ok(changes)
}

pub(super) fn verify(
    report: &Value,
    path: &str,
    previous: &SessionPage,
    current: &SessionPage,
    branch: RefNo,
    members: &[RefNo],
) -> Result<usize, String> {
    let spatial = &report["spatial"];
    if report["spatial_policy"] != "require"
        || spatial["policy"] != "require"
        || !list(spatial, "skipped")?.is_empty()
    {
        return Err("reconnection requires complete spatial validation".into());
    }
    let catalogues = list(report, "catalogues_mounted")?;
    if catalogues
        .iter()
        .any(|v| v.as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return Err("invalid catalogue inventory".into());
    }
    let objects = std::iter::once(branch)
        .chain(members.iter().copied())
        .collect();
    let reported = branch_changes(report, &objects)?;
    if spatial_changes(spatial, &objects)? != reported {
        return Err("branch_entries disagrees with spatial.elements".into());
    }
    verify_disk(path, previous, current, &objects, &reported)
}

pub(super) fn verify_journal(
    rows: &Value,
    path: &str,
    previous: &SessionPage,
    current: &SessionPage,
    branch: RefNo,
    members: &[RefNo],
) -> Result<usize, String> {
    let objects: BTreeSet<_> = std::iter::once(branch)
        .chain(members.iter().copied())
        .collect();
    let mut reported = Changes::new();
    for row in rows.as_array().ok_or("missing reconnect spatial changes")? {
        let owner = id(row, "refno")?;
        let adding = match string(row, "action")? {
            "register" => true,
            "remove" => false,
            _ => return Err("invalid spatial action".into()),
        };
        if !objects.contains(&owner) || !reported.insert((adding, entry(row, owner)?)) {
            return Err("duplicate or unrelated journal spatial entry".into());
        }
    }
    verify_disk(path, previous, current, &objects, &reported)
}

fn verify_disk(
    path: &str,
    previous: &SessionPage,
    current: &SessionPage,
    objects: &BTreeSet<RefNo>,
    reported: &Changes,
) -> Result<usize, String> {
    e3d_io::index::spamap::verify_spamap_changes(
        path.as_ref(),
        (previous.sesno, Some(previous.page)),
        (current.sesno, Some(current.page)),
        objects,
        reported,
    )?;
    Ok(reported.len())
}
