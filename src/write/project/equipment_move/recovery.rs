use super::*;
use persistence::decode_order;
use snapshot::schema_hashes;
use std::{collections::BTreeSet, io};

pub(super) fn entry_path(root: &Path, entry: &Value) -> Result<PathBuf> {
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

pub(super) fn valid_staged(original: &Value, expected: &Value) -> Result<()> {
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

pub(super) fn check_append(path: &Path, prior: &Value, expected: &Value) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    let mut last =
        ReadOnlyEngine::open_at(path, SessionSelector::Exact(number(prior, "session")?))?;
    ensure(
        last.session().page.page == number(prior, "page")?
            && last.session().end.page == number(prior, "end")?,
        "previous session mismatch",
    )?;
    // Staging leaves page zero on the old session. Decode the physical
    // session page as well, so an internally inconsistent append is never
    // accepted just because its bytes agree with the journal digest.
    let page = crate::page::PageId::primary(number(expected, "page")?);
    let format = last.text_format();
    let next = crate::session::SessionPage::parse_as(page, last.read_page(page.page)?, format)
        .map_err(bad)?;
    ensure(
        next.previous == Some(last.session().page)
            && next.end == page
            && next.sesno == number(expected, "session")?,
        "appended session does not extend the original session",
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

/// Check a database identity independently of the directory in which a
/// verified copy is published. The source and copy deliberately have different IDs.
pub(super) fn confirm_identity(dbno: u32, prior: &Value, actual: &Value) -> Result<()> {
    ensure(
        prior["dbno"] == dbno
            && actual["dbno"] == dbno
            && prior["file_id"].as_str().is_some_and(|id| !id.is_empty())
            && prior["file_id"] == actual["file_id"],
        format!("database identity or path mismatch for {dbno}"),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PerDatabase {
    NotAttempted,
    Publishing,
    Published,
}

pub(super) struct Progress<'a> {
    begin: &'a Value,
    pub(super) backed_up: bool,
    expected: Option<&'a [Value]>,
    steps: Vec<PerDatabase>,
    pub(super) finalised: bool,
}

/// Validate only complete records, allowing the log to end at any phase.
/// A durable publishing record precedes either page 1 or page 0 changing.
pub(super) fn phases<'a>(records: &'a [Value], order: &[u32], copy: bool) -> Result<Progress<'a>> {
    let mut records = records.iter();
    let first = records.next().ok_or_else(|| bad("empty project journal"))?;
    let begin = &first["data"];
    let names = match string(begin, "format")? {
        "project/4" | connection::FORMAT => [
            "project_prepared",
            "project_backed_up",
            "project_staged",
            "project_verified",
        ],
        "move-equipment/1" => [
            "move_prepared",
            "move_backed_up",
            "move_staged",
            "move_verified",
        ],
        _ => return Err(bad("unrecognized project journal")),
    };
    ensure(
        !order.is_empty() && first["phase"] == names[0],
        "invalid preparation",
    )?;
    let mut progress = Progress {
        begin,
        backed_up: false,
        expected: None,
        steps: vec![PerDatabase::NotAttempted; order.len()],
        finalised: false,
    };
    let Some(backup) = records.next() else {
        return Ok(progress);
    };
    ensure(
        backup["phase"] == names[1] && backup["data"]["count"] == order.len(),
        "invalid backup confirmation",
    )?;
    progress.backed_up = true;
    let Some(stage) = records.next() else {
        return Ok(progress);
    };
    let expected = stage["data"]["expected"]
        .as_array()
        .ok_or_else(|| bad("missing staged databases"))?;
    ensure(
        stage["phase"] == names[2] && expected.len() == order.len(),
        "invalid stage records",
    )?;
    progress.expected = Some(expected);
    for (index, &dbno) in order.iter().enumerate() {
        for (name, step) in [
            ("publishing", PerDatabase::Publishing),
            ("published", PerDatabase::Published),
        ] {
            let Some(row) = records.next() else {
                return Ok(progress);
            };
            ensure(
                row["phase"] == name && row["data"]["dbno"] == dbno,
                "publication order mismatch",
            )?;
            progress.steps[index] = step;
        }
    }
    let Some(checked) = records.next() else {
        return Ok(progress);
    };
    ensure(
        checked["phase"] == names[3] && checked["data"]["count"] == order.len(),
        "invalid final publication confirmation",
    )?;
    if copy {
        let Some(row) = records.next() else {
            return Ok(progress);
        };
        ensure(
            row["phase"] == "copy_published" && row["data"]["output"] == begin["destination"],
            "invalid copy publication record",
        )?;
    }
    ensure(records.next().is_none(), "extra journal phases")?;
    progress.finalised = true;
    Ok(progress)
}

/// The preview fixes each original, its path and the size of its planned
/// append. A backup is authoritative only after the backed-up record.
pub(super) fn participants<'a>(
    root: &Path,
    journal: &'a Path,
    progress: &Progress<'a>,
    receipt: &Value,
    order: &[u32],
    guards: &mut Vec<File>,
) -> Result<Publication<'a>> {
    let begin = progress.begin;
    let source_root = Path::new(string(begin, "root")?);
    let copy = begin["copy"] == true;
    let mut paths = BTreeSet::new();
    let mut publication = Publication::new(journal, begin, progress.backed_up);
    for (i, &dbno) in order.iter().enumerate() {
        let entry = &begin["databases"][i];
        let prior = &entry["source"];
        let change = &receipt["databases"][i];
        ensure(
            entry["dbno"] == dbno
                && prior["dbno"] == dbno
                && change["dbno"] == dbno
                && change["previous"] == prior["session"]
                && number(change, "previous")?.checked_add(1) == Some(number(change, "written")?),
            "participant differs from original intent",
        )?;
        for key in ["sha256", "page0", "page1"] {
            check_digest(prior, key)?;
        }
        let relative = string(entry, "relative")?;
        let original = &receipt["dependencies"]["files"][relative];
        ensure(
            original["sha256"] == prior["sha256"]
                && original["bytes"] == prior["bytes"]
                && (copy || receipt["identities"][dbno.to_string()] == prior["file_id"])
                && source_root.join(relative) == Path::new(string(prior, "path")?),
            "wrong preview preimage, file identity or path",
        )?;
        let path = entry_path(root, entry)?;
        ensure(paths.insert(path.clone()), "duplicate database file")?;
        let guard = storage::reader(&path).map_err(bad)?;
        let actual = storage::fingerprint(&path, &guard).map_err(bad)?;
        guards.push(guard);
        confirm_identity(dbno, prior, &actual)?;
        if progress.backed_up {
            let backup = checked(&journal.with_file_name(format!("backup-{dbno}.db")))?;
            let handle = storage::reader(&backup).map_err(bad)?;
            let checked_backup = storage::fingerprint(&backup, &handle).map_err(bad)?;
            storage::matches_copy(prior, &checked_backup).map_err(bad)?;
            guards.push(handle);
        }
        let projected = progress.expected.map(|expected| &expected[i]);
        if let Some(expected) = projected {
            valid_staged(prior, expected)?;
            ensure(
                expected["session"] == change["written"]
                    && number(prior, "end")?.checked_add(number(change, "append_pages")?)
                        == Some(number(expected, "end")?),
                "wrong publication session or size",
            )?;
        }
        publication.inspect(&path, prior, &actual, projected, progress.steps[i], guards)?;
    }
    Ok(publication)
}

/// Both journal formats publish in the same order. Keep the verified marker
/// handles alive with the participant locks until the last check completes.
pub(super) struct Publication<'a> {
    journal: &'a Path,
    begin: &'a Value,
    backed_up: bool,
    published: usize,
    uncertain: bool,
    pending: bool,
    pub(super) databases: Vec<Value>,
}

impl<'a> Publication<'a> {
    pub(super) fn new(journal: &'a Path, begin: &'a Value, backed_up: bool) -> Self {
        Self {
            journal,
            begin,
            backed_up,
            published: 0,
            uncertain: false,
            pending: false,
            databases: Vec::new(),
        }
    }

    pub(super) fn inspect(
        &mut self,
        path: &Path,
        prior: &Value,
        actual: &Value,
        expected: Option<&Value>,
        step: PerDatabase,
        guards: &mut Vec<File>,
    ) -> Result<()> {
        let i = self.databases.len();
        let attempted = step != PerDatabase::NotAttempted;
        let confirmed = step == PerDatabase::Published;
        let marker =
            storage::pending_marker(path, self.journal, string(self.begin, "operation_id")?)
                .map_err(bad)?;
        let pending = marker.is_some();
        guards.extend(marker);
        self.pending |= pending;
        let old_head = ["page0", "session", "page", "end"]
            .iter()
            .all(|&k| prior[k] == actual[k]);
        let bucket_changed = prior["page1"] != actual["page1"];
        let mut append_verified = false;
        let state = if storage::matches_copy(prior, actual).is_ok() {
            ensure(!confirmed, "published database reverted")?;
            if matches!(
                self.begin["format"].as_str(),
                Some("project/4" | connection::FORMAT)
            ) {
                "original"
            } else {
                "not_published"
            }
        } else if let Some(projected) = expected {
            if !confirmed && old_head {
                ensure(pending, "staged file has no pending operation")?;
                verify_staged(path, self.journal, prior, projected, actual, attempted)?;
                append_verified = true;
                if bucket_changed {
                    "bucket_synced"
                } else {
                    "staged"
                }
            } else {
                ensure(
                    attempted && i == self.published,
                    "changed unattempted database",
                )?;
                ensure(
                    [
                        "session", "end", "page", "bytes", "page0", "page1", "sha256",
                    ]
                    .iter()
                    .all(|&key| actual[key] == projected[key]),
                    "published database differs from projection",
                )?;
                check_append(path, prior, projected)?;
                let db = ReadOnlyEngine::open(path)?;
                let meta = &self.begin["session"];
                ensure(
                    db.session().user == string(meta, "user")?
                        && db.session().comment == string(meta, "comment")?,
                    "published session metadata mismatch",
                )?;
                self.published += 1;
                append_verified = true;
                "published"
            }
        } else {
            // Before the staged record is durable there is no trustworthy
            // append digest. Preserve the visible head without attesting data.
            ensure(
                self.backed_up && old_head && !bucket_changed && pending,
                "changed unattempted database",
            )?;
            self.uncertain = true;
            "indeterminate"
        };
        self.databases.push(json!({
            "dbno":actual["dbno"], "state":state, "session":actual["session"], "bytes":actual["bytes"],
            "sha256":actual["sha256"], "old_head_visible":old_head,
            "page1_changed":bucket_changed, "append_verified":append_verified,
            "pending_marker":pending, "publication_attempted":attempted,
            "publication_confirmed":confirmed,
        }));
        Ok(())
    }

    /// Only a complete, marker-free publication may proceed to geometry checks.
    pub(super) fn incomplete(&self, finalised: bool) -> Option<(&'static str, &'static str)> {
        if self.uncertain {
            Some(("indeterminate", "unconfirmed append before staged record"))
        } else if self.published == 0 {
            Some(("not_committed", "no new session published"))
        } else if self.published != self.databases.len() {
            Some(("partial", "only some participants published"))
        } else if !finalised {
            Some(("indeterminate", "missing final publication confirmation"))
        } else if self.pending {
            Some(("indeterminate", "pending marker cleanup incomplete"))
        } else {
            None
        }
    }
}

/// A process can exit after appending to every participant and before
/// publishing any of them. The uncommitted bytes may replace a preallocated
/// tail. Check everything outside the append against the verified backup,
/// and the entire append against the journal, while both handles are held.
fn verify_staged(
    path: &Path,
    journal: &Path,
    original: &Value,
    projected: &Value,
    actual: &Value,
    attempted: bool,
) -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    valid_staged(original, projected)?;
    ensure(
        [
            "page0",
            "dbno",
            "extent",
            "page_size",
            "session",
            "page",
            "end",
            "file_id",
        ]
        .iter()
        .all(|&k| original[k] == actual[k])
            && actual["bytes"] == projected["bytes"],
        "staged file has a changed header, identity, session or length",
    )?;
    // ADR-0003 permits a skipped allocation only between the two barriers.
    let bucket_changed = original["page1"] != actual["page1"];
    ensure(
        !bucket_changed || (attempted && actual["page1"] == projected["page1"]),
        "unexplained bucket page change before descriptor publication",
    )?;
    let dbno = number(original, "dbno")?;
    let backup = journal.with_file_name(format!("backup-{dbno}.db"));
    let mut before = File::open(&backup)?;
    let mut now = File::open(path)?;
    let size = u64::from(number(original, "page_size")?);
    let start = (u64::from(number(original, "end")?) + 1) * size;
    let end = (u64::from(number(projected, "end")?) + 1) * size;
    let len = before.metadata()?.len();
    ensure(
        start >= 2 * size && start <= len && start < end && len.max(end) == now.metadata()?.len(),
        "invalid staged file bounds",
    )?;
    let mut a = vec![0; 128 * 1024];
    let mut b = vec![0; a.len()];
    let header = if bucket_changed { size } else { 2 * size };
    for (offset, count) in [
        (0, header),
        (2 * size, start - 2 * size),
        (end, len.saturating_sub(end)),
    ] {
        if count == 0 {
            continue;
        }
        before.seek(SeekFrom::Start(offset))?;
        now.seek(SeekFrom::Start(offset))?;
        let mut remaining = count;
        while remaining > 0 {
            let step = remaining.min(a.len() as u64) as usize;
            before.read_exact(&mut a[..step])?;
            now.read_exact(&mut b[..step])?;
            ensure(
                a[..step] == b[..step],
                "bytes outside the staged append differ from backup",
            )?;
            remaining -= step as u64;
        }
    }
    check_append(path, original, projected)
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
    let explicit_multi = begin.get("cross_database_in_place");
    ensure(
        order.len() == entries.len()
            && if !copy && entries.len() > 1 {
                explicit_multi == Some(&Value::Bool(true))
            } else {
                explicit_multi.is_none()
            },
        "wrong participant count",
    )?;
    verify_intent(begin, &plan, &order)?;
    let progress = phases(&records, &order, copy)?;
    let finalised = progress.finalised;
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
    let mut guards = Vec::new();
    let publication = participants(&root, &journal, &progress, &receipt, &order, &mut guards)?;
    let incomplete = publication.incomplete(finalised);
    let status = if let Some((state, _)) = incomplete {
        state
    } else {
        let schema = schema
            .map(Path::to_owned)
            .unwrap_or_else(|| PathBuf::from(crate::schema::default_schema_31()));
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
        geometry::validate_published(&ctx, &plan, &Published::new())?;
        "verified"
    };
    Ok(
        json!({"status":status,"operation_id":op,"format":"move-equipment/1","copy":copy,
        "equipment":begin["equipment"],"databases":publication.databases,"finalised":finalised,
        "reason":incomplete.map(|(_, reason)|reason),"replay_allowed":false}),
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

#[cfg(test)]
mod phase_tests {
    use super::*;

    #[test]
    fn two_participant_prefixes_keep_attempts_and_confirmation_distinct() {
        use PerDatabase::{NotAttempted as N, Published as D, Publishing as P};
        let mut rows = vec![
            json!({"phase":"move_prepared","data":{"format":"move-equipment/1","destination":"final"}}),
            json!({"phase":"move_backed_up","data":{"count":2}}),
            json!({"phase":"move_staged","data":{"expected":[{},{}]}}),
            json!({"phase":"publishing","data":{"dbno":8000}}),
            json!({"phase":"published","data":{"dbno":8000}}),
            json!({"phase":"publishing","data":{"dbno":7997}}),
            json!({"phase":"published","data":{"dbno":7997}}),
            json!({"phase":"move_verified","data":{"count":2}}),
            json!({"phase":"copy_published","data":{"output":"final"}}),
        ];
        let order = [8000, 7997];
        let expected = [
            [N, N],
            [N, N],
            [N, N],
            [P, N],
            [D, N],
            [D, P],
            [D, D],
            [D, D],
            [D, D],
        ];
        for (i, states) in expected.into_iter().enumerate() {
            let stage = phases(&rows[..=i], &order, true).unwrap();
            assert_eq!(stage.steps, states);
            assert_eq!(stage.finalised, i == 8);
            assert_eq!(stage.backed_up, i > 0);
            assert_eq!(stage.expected.is_some(), i >= 2);
        }
        assert!(phases(&[], &order, true).is_err());
        assert!(phases(&rows[..8], &order, false).unwrap().finalised);
        assert!(phases(&rows, &order, false).is_err());
        assert!(phases(&rows, &[7997, 8000], true).is_err());
        rows[8]["data"]["output"] = json!("other");
        assert!(phases(&rows, &order, true).is_err());
        rows.swap(3, 4);
        assert!(phases(&rows[..5], &order, true).is_err());
    }
}
