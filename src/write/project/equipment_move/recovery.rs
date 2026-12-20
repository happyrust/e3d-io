use super::*;
use persistence::decode_order;
use snapshot::schema_hashes;
use std::{collections::BTreeSet, io};

fn entry_path(root: &Path, entry: &Value) -> Result<PathBuf> {
    use std::path::Component;
    let rel = Path::new(string(entry, "relative")?);
    ensure(
        rel.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "unsafe move journal path",
    )?;
    let file = checked(&root.join(rel))?;
    ensure(file.starts_with(root), "database escaped recovery root")?;
    Ok(file)
}

fn check_digest(data: &Value, name: &str) -> Result<()> {
    let value = string(data, name)?;
    ensure(
        value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        format!("invalid {name}"),
    )
}

fn valid_staged(original: &Value, expected: &Value) -> Result<()> {
    let previous = number(original, "session")?;
    let next = number(expected, "session")?;
    ensure(
        previous.checked_add(1) == Some(next)
            && number(expected, "end")? == number(expected, "page")?
            && number(expected, "end")? > number(original, "end")?,
        "invalid staged boundaries",
    )?;
    for key in ["sha256", "appended_sha256", "page0", "page1"] {
        check_digest(expected, key)?;
    }
    let size = number(original, "page_size")? as u64;
    ensure((1024..=1048576).contains(&size), "invalid page size")?;
    let length = (number(expected, "end")? as u64 + 1) * size;
    ensure(
        expected["bytes"]
            == length.max(
                original["bytes"]
                    .as_u64()
                    .ok_or_else(|| bad("invalid original length"))?,
            ),
        "unexpected published length",
    )
}

fn check_append(path: &Path, prior: &Value, expected: &Value) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    let last = ReadOnlyEngine::open_at(path, SessionSelector::Exact(number(prior, "session")?))?;
    ensure(
        last.session().page.page == number(prior, "page")?
            && last.session().end.page == number(prior, "end")?,
        "previous session mismatch",
    )?;
    let size = last.descriptor().page_size as u64;
    let start = (last.session().end.page as u64 + 1) * size;
    let length = ((number(expected, "end")? as u64 + 1) * size)
        .checked_sub(start)
        .ok_or_else(|| bad("invalid append range"))?;
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut digest = Sha256::new();
    let read = io::copy(&mut file.take(length), &mut digest)?;
    ensure(
        length == read && expected["appended_sha256"] == format!("{:x}", digest.finalize()),
        "wrong appended bytes",
    )
}

pub(super) fn verify(root: &Path, journal: &Path, schema: Option<&Path>) -> Result<Value> {
    let root = checked(root)?;
    let journal = checked(journal)?;
    let dir = journal
        .parent()
        .ok_or_else(|| bad("invalid journal directory"))?;
    let _journal_lock = storage::reader(&journal).map_err(bad)?;
    let records = storage::read_log(&journal).map_err(bad)?;
    let first = records.first().ok_or_else(|| bad("empty move journal"))?;
    let begin = &first["data"];
    ensure(
        first["phase"] == "move_prepared" && begin["format"] == "move-equipment/1",
        "invalid move journal",
    )?;
    let op = string(begin, "operation_id")?;
    check_digest(begin, "plan_sha256")?;
    let receipt = checked(&dir.join(format!("move-{}.json", string(begin, "plan_sha256")?)))?;
    let _receipt_lock = storage::reader(&receipt).map_err(bad)?;
    let receipt = load_plan(&receipt)?;
    ensure(
        receipt["operation_id"] == op
            && receipt["in_place"] == (begin["databases"].as_array().map(Vec::len) == Some(1))
            && receipt["databases"] == begin["changes"]
            && ["equipment", "project", "mdb", "delta_mm", "session"]
                .iter()
                .all(|&key| receipt[key] == begin[key])
            && receipt["dependencies"]["schema"] == begin["schema"]
            && storage::hex(&serde_json::to_vec(&receipt["dependencies"]).map_err(bad)?)
                == begin["dependencies_sha256"],
        "journal intent differs from preview receipt",
    )?;
    let entries = begin["databases"]
        .as_array()
        .ok_or_else(|| bad("missing participants"))?;
    let mut plan = begin.clone();
    plan["databases"] = begin["changes"].clone();
    plan["in_place"] = json!(entries.len() == 1);
    validate_shift(vector(begin, "delta_mm")?)?;
    let order = decode_order(&plan)?;
    let copy = begin["copy"]
        .as_bool()
        .ok_or_else(|| bad("missing copy policy"))?;
    ensure(
        order.len() == entries.len() && (copy || entries.len() == 1),
        "wrong participant count",
    )?;
    let total = 3 + 2 * order.len();
    verify_intent(begin, &plan, &order)?;
    ensure(
        records.len() <= total + 1 + usize::from(copy),
        "extra journal phases",
    )?;
    let finalised = records.len() == total + 1 + usize::from(copy);
    let intended_root = string(begin, "root")?;
    ensure(
        if copy {
            receipt["root"] != begin["root"] && receipt["root"] != begin["destination"]
        } else {
            receipt["root"] == begin["root"]
        },
        "incorrect source root",
    )?;
    let delivered = copy && finalised;
    let expected_root = if delivered {
        string(begin, "destination")?
    } else {
        intended_root
    };
    ensure(
        root == Path::new(expected_root)
            || (copy && !finalised && root == Path::new(string(begin, "destination")?)),
        "journal belongs to another project root",
    )?;
    ensure(
        copy == begin["destination"].is_string(),
        "invalid destination intent",
    )?;
    ensure(
        number(&plan["databases"][0], "dbno")? == refno(&plan, "equipment")?.dbno(),
        "invalid equipment database",
    )?;
    let metadata = &begin["session"];
    ensure(
        session(string(metadata, "user")?, string(metadata, "comment")?)? == *metadata,
        "invalid session metadata",
    )?;
    check_digest(begin, "dependencies_sha256")?;
    if records.len() >= 2 {
        ensure(
            records[1]["phase"] == "move_backed_up" && records[1]["data"]["count"] == order.len(),
            "expected backup step",
        )?;
    }
    if records.len() >= 3 {
        ensure(
            records[2]["phase"] == "move_staged"
                && records[2]["data"]["expected"]
                    .as_array()
                    .is_some_and(|v| v.len() == order.len()),
            "invalid stage records",
        )?;
    }
    for (i, row) in records.iter().enumerate().skip(3) {
        if i == total + 1 {
            ensure(
                copy && row["phase"] == "copy_published"
                    && row["data"]["output"] == begin["destination"],
                "invalid copy publication record",
            )?;
        } else if i == total {
            ensure(
                row["phase"] == "move_verified" && row["data"]["count"] == order.len(),
                "invalid final phase",
            )?;
        } else {
            let expected = if (i - 3) % 2 == 0 {
                "publishing"
            } else {
                "published"
            };
            ensure(
                row["phase"] == expected && row["data"]["dbno"] == order[(i - 3) / 2],
                "publication order mismatch",
            )?;
        }
    }
    let mut paths = BTreeSet::new();
    let mut statuses = Vec::new();
    let mut guards = Vec::new();
    let mut published = 0;
    let mut unknown = false;
    for (i, &dbno) in order.iter().enumerate() {
        let entry = &entries[i];
        let prior = &entry["source"];
        let change = &plan["databases"][i];
        ensure(
            entry["dbno"] == dbno
                && prior["dbno"] == dbno
                && change["previous"] == prior["session"]
                && number(change, "previous")?.checked_add(1) == Some(number(change, "written")?),
            "move intent mismatch",
        )?;
        for k in ["sha256", "page0", "page1"] {
            check_digest(prior, k)?;
        }
        let expected_file = &receipt["dependencies"]["files"][string(entry, "relative")?];
        ensure(
            expected_file["sha256"] == prior["sha256"]
                && expected_file["bytes"] == prior["bytes"]
                && (copy || receipt["identities"][dbno.to_string()] == prior["file_id"]),
            "wrong preview preimage",
        )?;
        let f = entry_path(&root, entry)?;
        ensure(paths.insert(f.clone()), "duplicate database file")?;
        let guard = storage::reader(&f).map_err(bad)?;
        let actual = storage::fingerprint(&f, &guard).map_err(bad)?;
        guards.push(guard);
        ensure(
            actual["dbno"] == dbno
                && actual["file_id"] == prior["file_id"]
                && Path::new(intended_root).join(string(entry, "relative")?)
                    == Path::new(string(prior, "path")?),
            "database identity or path mismatch",
        )?;
        if records.len() >= 2 {
            let backup = checked(&dir.join(format!("backup-{dbno}.db")))?;
            let handle = storage::reader(&backup).map_err(bad)?;
            let checked_backup = storage::fingerprint(&backup, &handle).map_err(bad)?;
            storage::matches_copy(prior, &checked_backup).map_err(bad)?;
            guards.push(handle);
        }
        let attempted = records.len() > 3 + 2 * i;
        let confirmed = records.len() > 4 + 2 * i;
        let mut state = "indeterminate";
        if !confirmed && storage::matches_copy(prior, &actual).is_ok() {
            state = "not_published";
        }
        if records.len() >= 3 {
            let expected = &records[2]["data"]["expected"][i];
            valid_staged(prior, expected)?;
            ensure(
                expected["session"] == change["written"],
                "wrong publication session",
            )?;
            if attempted
                && published == i
                && [
                    "session", "end", "page", "bytes", "page0", "page1", "sha256",
                ]
                .iter()
                .all(|&key| actual[key] == expected[key])
            {
                check_append(&f, prior, expected)?;
                let db = ReadOnlyEngine::open(&f)?;
                ensure(
                    db.session().user == string(metadata, "user")?
                        && db.session().comment == string(metadata, "comment")?,
                    "published session metadata mismatch",
                )?;
                published += 1;
                state = "published";
            }
        }
        unknown |= state == "indeterminate";
        statuses.push(json!({"dbno":dbno,"state":state,"session":actual["session"],"sha256":actual["sha256"]}));
    }
    let status = if unknown {
        "indeterminate"
    } else if published == 0 {
        "not_committed"
    } else if published != order.len() {
        "partial"
    } else if !finalised {
        "indeterminate"
    } else {
        let schema = schema
            .map(Path::to_owned)
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31")));
        let cfg = ProjectOpenConfig::new(
            vec![root.clone()],
            string(begin, "project")?,
            string(begin, "mdb")?,
            checked(&schema)?,
        );
        let snap = Snapshot::open(&cfg, None)?;
        let mut manifest = snap.manifest.clone();
        for entry in entries {
            let rel = string(entry, "relative")?;
            let original = &entry["source"];
            manifest["files"][rel] = json!({"bytes":original["bytes"],"sha256":original["sha256"]});
        }
        ensure(
            storage::hex(&serde_json::to_vec(&manifest).map_err(bad)?)
                == begin["dependencies_sha256"],
            "recovery dependencies or project tree differ from preview",
        )?;
        let ctx = ProjectContext::open(&cfg)?;
        ensure(
            schema_hashes(&ctx)? == begin["schema"],
            "recovery schema differs from preview",
        )?;
        for entry in entries {
            let n = number(entry, "dbno")?;
            let bound = ctx
                .binding
                .bound_db(n)
                .and_then(|b| b.path.as_deref())
                .ok_or_else(|| bad("unbound participant"))?;
            ensure(
                checked(bound)? == entry_path(&root, entry)?,
                "recovery routing mismatch",
            )?;
        }
        geometry::validate_published(&ctx, &plan)?;
        "verified"
    };
    Ok(
        json!({"status":status,"operation_id":op,"format":"move-equipment/1","copy":copy,
        "equipment":begin["equipment"],"databases":statuses,"finalised":finalised,"replay_allowed":false}),
    )
}

pub(super) fn verify_intent(begin: &Value, plan: &Value, order: &[u32]) -> Result<()> {
    use crate::spatial::aabb::{vec_add_scaled, vec_len, vec_sub};
    let delta = vector(begin, "delta_mm")?;
    let target = refno(plan, "equipment")?;
    let change = &plan["databases"][0]["equipment"];
    ensure(
        refno(change, "refno")? == target && refno(change, "owner")?.dbno() == target.dbno(),
        "equipment identity mismatch",
    )?;
    let translated = |item: &Value| -> Result<()> {
        let expected = vec_add_scaled(vector(item, "world_before_mm")?, delta, 1.);
        ensure(
            reconnect::close(expected, vector(item, "world_after_mm")?, 1e-6),
            "contradictory world displacement",
        )
    };
    translated(change)?;
    let list = |key: &str| {
        change[key]
            .as_array()
            .ok_or_else(|| bad(format!("missing equipment {key}")))
    };
    let mut nozzles = BTreeMap::new();
    let mut members = BTreeSet::new();
    for name in list("members")? {
        let id = refno(&json!({"refno":name}), "refno")?;
        ensure(
            id.dbno() == target.dbno() && members.insert(id),
            "duplicate or foreign equipment member",
        )?;
    }
    ensure(members.contains(&target), "missing moved equipment")?;
    for nozzle in list("nozzles")? {
        let id = refno(nozzle, "refno")?;
        ensure(
            members.contains(&id) && nozzle.get("cref").is_some(),
            "unbound nozzle",
        )?;
        let back = if nozzle["cref"].is_null() {
            None
        } else {
            Some(refno(nozzle, "cref")?)
        };
        ensure(nozzles.insert(id, back).is_none(), "duplicate nozzle")?;
    }
    let mut branches = BTreeSet::new();
    for (i, &dbno) in order.iter().enumerate() {
        let row = &plan["databases"][i];
        let links = row["branches"]
            .as_array()
            .ok_or_else(|| bad("missing branches"))?;
        ensure(
            i == 0 || (row["equipment"].is_null() && !links.is_empty()),
            "unbound peer or duplicate equipment",
        )?;
        for link in links {
            let id = refno(link, "branch")?;
            let nozzle = refno(link, "nozzle")?;
            ensure(
                nozzles.get(&nozzle) == Some(&Some(id))
                    && branches.insert(id)
                    && id.dbno() == dbno
                    && refno(link, "pipe")?.dbno() == dbno
                    && matches!(link["end"].as_str(), Some("head" | "tail")),
                "wrong reciprocal connection",
            )?;
            translated(link)?;
            ensure(
                (vec_len(vec_sub(
                    vector(link, "after_mm")?,
                    vector(link, "before_mm")?,
                )) - vec_len(delta))
                .abs()
                    < 1e-6,
                "wrong local displacement",
            )?;
            let elbows = link["elbows"]
                .as_array()
                .ok_or_else(|| bad("missing elbow evidence"))?;
            let fittings = link["members"]
                .as_array()
                .ok_or_else(|| bad("missing fitting evidence"))?;
            ensure(elbows.len() <= 2, "unexpected elbow count")?;
            let mut seen = BTreeSet::new();
            for elbow in elbows {
                let key = refno(elbow, "refno")?;
                ensure(
                    key.dbno() == dbno && seen.insert(key) && fittings.contains(&elbow["refno"]),
                    "wrong elbow identity",
                )?;
                vector(elbow, "from_mm")?;
                vector(elbow, "to_mm")?;
            }
        }
    }
    ensure(
        nozzles.values().flatten().count() == branches.len(),
        "missing linked branch",
    )
}
