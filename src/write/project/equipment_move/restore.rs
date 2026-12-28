//! Export the complete set of verified participant preimages into a fresh
//! directory. The damaged project is never used as a destination.
use super::*;
use std::collections::BTreeSet;

/// Verify the supplied project journal and restore the participant databases
/// to a new directory. This never replays an operation or alters the source.
/// A returned directory is a set of original databases, not a complete MDB.
pub fn restore_project_backups(
    root: &Path,
    journal: &Path,
    schema: &Path,
    output: &Path,
) -> Result<Value> {
    restore(root, journal, schema, output, false)
}

/// Reconstruct the complete pre-operation project in a fresh directory.
/// Only verified backups supply participants. The other inputs must still
/// match the original dependency manifest. Never modify the incident tree.
pub fn restore_project_copy(
    root: &Path,
    journal: &Path,
    schema: &Path,
    output: &Path,
) -> Result<Value> {
    restore(root, journal, schema, output, true)
}

fn restore(root: &Path, journal: &Path, schema: &Path, output: &Path, full: bool) -> Result<Value> {
    ensure(
        cfg!(windows),
        "no-replace directory publication requires Windows",
    )?;
    let root = checked(root)?;
    let journal = checked(journal)?;
    let schema = checked(schema)?;
    let dir = journal
        .parent()
        .ok_or_else(|| bad("missing operation directory"))?;
    let out = storage::destination(output).map_err(bad)?;
    let _guard = storage::reader(&journal).map_err(bad)?;
    let rows = storage::read_log(&journal).map_err(bad)?;
    ensure(rows.len() >= 2, "no confirmed backup set")?;
    let begin = &rows[0]["data"];
    let kind = string(begin, "format")?;
    let prefix = match kind {
        "project/4" => "change",
        connection::FORMAT => "connection",
        "move-equipment/1" => "move",
        _ => return Err(bad("unsupported backup journal")),
    };
    let sha = string(begin, "plan_sha256")?;
    ensure(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid plan digest",
    )?;
    let plan_path = checked(&dir.join(format!("{prefix}-{sha}.json")))?;
    let _plan_lock = storage::reader(&plan_path).map_err(bad)?;
    let plan = match kind {
        "project/4" => change::load(&plan_path)?,
        connection::FORMAT => connection::load(&plan_path)?,
        _ => load_plan(&plan_path)?,
    };
    let original = Path::new(string(&plan, "root")?);
    let check_out = |p: &Path| !overlaps(&out, p);
    ensure(
        [
            dir,
            &root,
            &schema,
            original,
            Path::new(string(begin, "root")?),
        ]
        .iter()
        .all(|p| check_out(p))
            && begin["destination"]
                .as_str()
                .is_none_or(|p| check_out(Path::new(p))),
        "restore output overlaps source or evidence",
    )?;
    let entries = begin["databases"]
        .as_array()
        .ok_or_else(|| bad("missing participants"))?;
    let mut seen = BTreeSet::new();
    let mut backups = Vec::new();
    let mut guards = Vec::new();
    let mut needed = 0u64;
    for entry in entries {
        let n = number(entry, "dbno")?;
        ensure(seen.insert(n), "duplicate backup")?;
        let db = recovery::entry_path(&root, entry)?;
        guards.push(storage::reader(&db).map_err(bad)?);
        let source = &entry["source"];
        let backup = checked(&dir.join(format!("backup-{n}.db")))?;
        let lock = storage::reader(&backup).map_err(bad)?;
        let actual = storage::fingerprint(&backup, &lock).map_err(bad)?;
        storage::matches_copy(source, &actual).map_err(bad)?;
        ensure(
            number(&actual, "dbno")? == n,
            "backup belongs to a different participant",
        )?;
        needed = needed
            .checked_add(lock.metadata()?.len())
            .ok_or_else(|| bad("total size overflow"))?;
        backups.push((n, backup, lock, actual));
    }
    let verify = || match kind {
        "project/4" => verify_project_change(&root, &journal, &schema),
        connection::FORMAT => verify_project_connection(&root, &journal, &schema),
        _ => verify_equipment_move(&root, &journal, Some(&schema)),
    };
    let state = verify()?;
    ensure(
        matches!(
            string(&state, "status")?,
            "partial" | "not_committed" | "verified"
        ) && state["replay_allowed"] == false
            && !backups.is_empty(),
        "unconfirmed project state",
    )?;
    storage::space(&out, needed.saturating_add(1024 * 1024)).map_err(bad)?;
    let scratch = out.with_file_name(format!(".{}.recovery", storage::operation_id()));
    if full {
        let mut replacements = BTreeMap::new();
        let mut markers = BTreeSet::new();
        let mut restored = Vec::new();
        let op = string(begin, "operation_id")?;
        for (entry, (n, backup, _, prior)) in entries.iter().zip(&backups) {
            let db = recovery::entry_path(&root, entry)?;
            let rel = db.strip_prefix(&root).map_err(bad)?.to_owned();
            if let Some(marker) = storage::pending_marker(&db, &journal, op).map_err(bad)? {
                markers.insert(storage::pending(&db).map_err(bad)?);
                guards.push(marker);
            }
            restored.push(json!({"dbno":n, "file":rel, "sha256":prior["sha256"],
                "session":prior["session"], "page":prior["page"], "bytes":prior["bytes"]}));
            ensure(
                replacements.insert(rel, backup.clone()).is_none(),
                "duplicate recovery path",
            )?;
        }
        let deps = &plan["dependencies"];
        let created =
            snapshot::copy_preimages(&root, &scratch, deps, &replacements, &markers, &mut guards)?;
        let inspect = |path: &Path| -> Result<()> {
            let cfg = ProjectOpenConfig::new(
                vec![path.to_owned()],
                string(&plan, "project")?,
                string(&plan, "mdb")?,
                &schema,
            );
            let snap = Snapshot::open(&cfg, None)?;
            ensure(
                &snap.manifest == deps,
                "restored project differs from preview",
            )?;
            for (n, backup, _, prior) in &backups {
                let after = snap.design(*n)?.fingerprint()?;
                storage::matches_copy(prior, &after).map_err(bad)?;
                ensure(
                    replacements.get(snap.relative(*n)?) == Some(backup),
                    "restored participant path changed",
                )?;
            }
            snap.verify_copy_ids(&created)
        };
        inspect(&scratch)?;
        ensure(verify()? == state, "project changed while restoring")?;
        let receipt = json!({"format":"project-restore/1", "status":"restored_project",
            "source_status":state["status"], "operation_id":op, "journal_sha256":hash(&journal)?,
            "plan_sha256":sha, "files":deps["files"].as_object().map(|f| f.len()),
            "databases":restored, "replay_allowed":false});
        publish_restored(&scratch, &out, &journal, inspect)?;
        return Ok(receipt);
    }
    fs::create_dir(&scratch)?;
    let prepare = || -> Result<_> {
        let mut restored = Vec::new();
        let mut copies = Vec::new();
        for (n, backup, lock, expected) in &backups {
            let name = format!("db-{n}.db");
            let dst = scratch.join(&name);
            let copy = storage::publish_copy(backup, lock, &dst, expected, false).map_err(bad)?;
            storage::matches_copy(expected, &copy).map_err(bad)?;
            restored.push(json!({"dbno":n,"file":name,"sha256":copy["sha256"],
                "session":copy["session"],"page":copy["page"],"bytes":copy["bytes"]}));
            copies.push((*n, copy));
        }
        let receipt = json!({"format":"project-backup-copy/1","status":"restored_copy",
            "source_status":state["status"],"operation_id":begin["operation_id"],
            "journal_sha256":hash(&journal)?,"databases":restored,"replay_allowed":false});
        let bytes = serde_json::to_vec_pretty(&receipt).map_err(bad)?;
        storage::write_new(&scratch.join("restore.json"), &bytes).map_err(bad)?;
        ensure(verify()? == state, "project changed while copying backups")?;
        let record_id = verify_set(&scratch, &copies, &bytes)?;
        Ok((receipt, copies, bytes, record_id))
    };
    let (receipt, copies, bytes, record_id) = prepare().map_err(|e: ProjectWriteError| {
        bad(format!(
            "restore failed: {e}; inspect {} and {}",
            scratch.display(),
            out.display()
        ))
    })?;
    publish_restored(&scratch, &out, &journal, |dir| {
        ensure(
            verify_set(dir, &copies, &bytes)? == record_id,
            "restore receipt identity changed",
        )
    })?;
    Ok(receipt)
}

// Once the name is visible, no failed check can be reported as an ordinary
// refusal. Preserve both the incident and the published output for inspection.
fn publish_restored(
    scratch: &Path,
    out: &Path,
    journal: &Path,
    verify: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    persistence::publish_directory(scratch, out)?;
    #[cfg(all(test, windows))]
    storage::synced_for_test("restore-published", None);
    verify(out).map_err(|e| ProjectWriteError::MoveUncertain {
        journal: journal.to_owned(),
        reason: format!(
            "restore published but unconfirmed at {}: {e}",
            out.display()
        ),
    })
}

// Existing parents have been canonicalized. Journal paths may still use
// a different drive-letter case or a verbatim prefix from the original host.
fn comparable(p: &Path) -> PathBuf {
    let name = p.to_string_lossy();
    let name = name.strip_prefix(r"\\?\").unwrap_or(&name);
    PathBuf::from(name.to_uppercase())
}

pub(super) fn within(path: &Path, parent: &Path) -> bool {
    comparable(path).starts_with(comparable(parent))
}

pub(super) fn overlaps(a: &Path, b: &Path) -> bool {
    let a = comparable(a);
    let b = comparable(b);
    a.starts_with(&b) || b.starts_with(&a)
}

#[cfg(windows)]
#[test]
fn restore_overlap_is_component_based_and_case_insensitive() {
    let root = Path::new(r"\\?\D:\Fixture\AMS");
    assert!(overlaps(root, Path::new(r"d:\fixture\ams\output")));
    assert!(overlaps(root, Path::new(r"D:\FIXTURE")));
    assert!(!overlaps(root, Path::new(r"D:\fixture\ams-copy")));
}

fn verify_set(dir: &Path, copies: &[(u32, Value)], receipt: &[u8]) -> Result<String> {
    ensure(
        checked(dir)? == dir && fs::read_dir(dir)?.count() == copies.len() + 1,
        "unexpected restore directory content",
    )?;
    let record = checked(&dir.join("restore.json"))?;
    let mut guards = vec![storage::reader(&record).map_err(bad)?];
    ensure(fs::read(record)? == receipt, "restore receipt changed")?;
    for (n, expected) in copies {
        let db = checked(&dir.join(format!("db-{n}.db")))?;
        let lock = storage::reader(&db).map_err(bad)?;
        let actual = storage::fingerprint(&db, &lock).map_err(bad)?;
        storage::matches_copy(expected, &actual).map_err(bad)?;
        recovery::confirm_identity(*n, expected, &actual)?;
        guards.push(lock);
    }
    storage::file_id(&guards[0]).map_err(bad)
}
