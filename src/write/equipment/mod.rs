//! Guarded, single-database equipment editing. A plan is bound to one file
//! identity and one schema. Recovery never replays the recorded instructions.
pub(in crate::write) mod metrics;
mod policy;
pub(crate) mod storage;

use super::{
    batch::apply_batch_checked, AppliedBatch, BatchSpec, Dictionary, PageFile, SessionRequest,
    StagedSession, Transaction,
};
use crate::record::template::TemplateProvider;
use crate::spatial::SpatialPolicy;
use crate::ReadOnlyEngine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use storage::{checked, fingerprint, hash, hex, path_of, require, Journal};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Write(#[from] super::WriteError),
    #[error(transparent)]
    Transaction(#[from] super::TransactionError),
    #[error("{0}")]
    Batch(#[from] super::BatchApplyError),
    #[error("operation stopped: {reason}. Check {journal} before further writes; do not replay")]
    Recovery { journal: PathBuf, reason: String },
}

type Result<T> = std::result::Result<T, Error>;
fn refused(e: impl std::fmt::Display) -> Error {
    Error::Refused(e.to_string())
}

fn schema_files(dir: &Path) -> Result<Value> {
    let template = dir.join("binaries/desvir.dat");
    let dict = dir.join("catalog/noun_attr_fields.json");
    Ok(
        json!({"directory":dir,"desvir_sha256":hash(&checked(&template)?)?,
        "dictionary_sha256":hash(&checked(&dict)?)?}),
    )
}

fn stage(db: &Path, schema: &Path, text: &str, file: PageFile) -> Result<(StagedSession, Value)> {
    let construct = metrics::time("construct");
    let spec = BatchSpec::from_json_str(text.trim_start_matches('\u{feff}')).map_err(refused)?;
    let mut templates =
        TemplateProvider::open(schema.join("binaries/desvir.dat"), None).map_err(refused)?;
    let dictionary =
        Dictionary::read(schema.join("catalog/noun_attr_fields.json")).map_err(refused)?;
    let mut tx = Transaction::open(db, &mut templates)?
        .with_dictionary(&dictionary)
        .with_spatial(SpatialPolicy::Require);
    let mut applied = AppliedBatch::default();
    let mut scope = policy::Scope::new(&spec)?;
    apply_batch_checked::<Error>(&mut tx, &spec.ops, &mut applied, |tx, target| {
        scope.check(tx, target)
    })?;
    let request = SessionRequest {
        user: spec.user.as_deref().unwrap_or("e3dio"),
        comment: spec.comment.as_deref().unwrap_or("equipment edit"),
        clock: None,
    };
    drop(construct);
    let staging = metrics::time("stage");
    let (staged, reminted) = tx.stage_guarded(&request, file, None)?;
    drop(staging);
    let spatial = staged.spatial();
    if !reminted.is_empty() || !spatial.skipped.is_empty() || !spatial.unreachable.is_empty() {
        staged.rollback()?;
        return Err(refused(
            "unexpected renumbering or incomplete spatial result",
        ));
    }
    let inserted: Vec<_> = applied
        .inserts
        .iter()
        .map(|(op, r)| json!({"op":op,"refno":r.to_string()}))
        .collect();
    scope
        .affected
        .extend(applied.inserts.iter().map(|(_, id)| id.to_string()));
    let changes = json!({"ops":spec.ops.iter().map(|o|o.kind()).collect::<Vec<_>>(),
        "inserted":inserted,"affected":scope.affected,"previous":staged.previous().sesno,
        "written":staged.staged().sesno,"spatial_policy":"require",
        "spatial_elements":spatial.elements.keys().map(ToString::to_string).collect::<Vec<_>>(),
        "spatial_pages":spatial.pages.len(),"append_pages":staged.appended_pages().len()});
    Ok((staged, changes))
}

/// Copy a complete version while writers are excluded. Consumers use the
/// returned independent file, never the changing page 1 in the live database.
pub fn open_snapshot(db: &Path, output: &Path) -> Result<Value> {
    let db = checked(db)?;
    let lock = storage::reader(&db)?;
    super::pages::ensure_no_pending(&db)?;
    let output = storage::destination(output)?;
    let (source, _) = storage::verified_copy(&db, &lock, &output, true, |_| Ok(()))?;
    Ok(json!({"status":"snapshot","path":output,"source":source}))
}

/// Validate and run an ordered batch on a new private copy. Only an intact
/// preview can be committed. Its directory also holds the journal and backup.
pub fn preview(db: &Path, ops: &Path, schema: &Path, state_dir: &Path) -> Result<Value> {
    let measurement = metrics::Measurement::start();
    let db = checked(db)?;
    let schema = checked(schema)?;
    let schema_id = schema_files(&schema)?;
    let text = fs::read_to_string(checked(ops)?)?;
    let state = storage::state_dir(state_dir)?;
    let lock = storage::reader(&db)?;
    super::pages::ensure_no_pending(&db)?;
    let size = lock.metadata()?.len();
    storage::space(&state, size.saturating_add(1024 * 1024))?;
    let id = storage::operation_id();
    let dir = state.join(&id);
    fs::create_dir(&dir)?;
    let scratch = dir.join("preview.db");
    let copying = metrics::time("copy_and_verify");
    let (source, _) = storage::verified_copy(&db, &lock, &scratch, false, |_| Ok(()))?;
    drop(copying);
    drop(lock);
    let simulated = (|| -> Result<Value> {
        let (staged, changes) = stage(&scratch, &schema, &text, PageFile::guarded(&scratch)?)?;
        let publish = metrics::time("publish");
        let commit = staged.commit()?;
        drop(publish);
        let check = ReadOnlyEngine::open(&scratch).map_err(refused)?;
        require(
            check.session().sesno == commit.written.sesno,
            "preview read-back failed",
        )?;
        Ok(changes)
    })();
    // Only the fresh disposable copy is removed. Neither backup nor live DB
    // is ever a cleanup target.
    fs::remove_file(&scratch)?;
    let changes = simulated?;
    require(
        schema_files(&schema)? == schema_id,
        "schema changed during preview",
    )?;
    let plan = json!({"format":"equipment/1","operation_id":id,"source":source,"schema":schema_id,
        "ops_sha256":hex(text.as_bytes()),"instructions":text,"backup_bytes":size,"changes":changes});
    let bytes = serde_json::to_vec_pretty(&plan)?;
    let path = dir.join(format!("plan-{}.json", hex(&bytes)));
    storage::write_new(&path, &bytes)?;
    Ok(measurement.finish(
        json!({"status":"previewed","operation_id":id,"plan":path,"source":source,
        "changes":changes,"backup_bytes":size,"ops_sha256":plan["ops_sha256"]}),
    ))
}

fn read_plan(path: &Path) -> Result<Value> {
    let bytes = fs::read(path)?;
    let name = format!("plan-{}.json", hex(&bytes));
    require(
        path.file_name() == Some(name.as_ref()),
        "plan was modified or renamed",
    )?;
    let plan: Value = crate::write::parse_recovery_json(&bytes)?;
    require(
        plan["format"] == "equipment/1"
            && plan["operation_id"].as_str()
                == path
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|x| x.to_str()),
        "invalid equipment plan or operation directory",
    )?;
    Ok(plan)
}

/// Commit exactly the previewed input once. A failed publication must be
/// inspected with verify, even if the OS returned an error from sync.
pub fn commit(db: &Path, plan_file: &Path) -> Result<Value> {
    let measurement = metrics::Measurement::start();
    let plan_file = checked(plan_file)?;
    let plan = read_plan(&plan_file)?;
    let dir = plan_file
        .parent()
        .ok_or_else(|| refused("missing operation directory"))?;
    let db = checked(db)?;
    let schema = checked(&path_of(&plan["schema"]["directory"])?)?;
    let text = plan["instructions"]
        .as_str()
        .ok_or_else(|| refused("missing batch"))?;
    require(
        plan["ops_sha256"] == hex(text.as_bytes()) && schema_files(&schema)? == plan["schema"],
        "schema or instructions changed",
    )?;
    let guard = PageFile::guarded(&db)?;
    let locked = metrics::time("locked");
    let base_len = guard.handle().metadata()?.len();
    let grow = plan["changes"]["append_pages"]
        .as_u64()
        .ok_or_else(|| refused("missing page count"))?
        .checked_mul(guard.page_size().bytes() as u64)
        .ok_or_else(|| refused("size overflow"))?;
    storage::space(
        dir,
        base_len.saturating_add(grow).saturating_add(1024 * 1024),
    )?;
    storage::space(&db, grow.saturating_add(1024 * 1024))?;
    let backup = dir.join("backup.db");
    let journal = dir.join("journal.jsonl");
    let marker = storage::pending(&db)?;
    require(
        !marker.try_exists()?,
        "unresolved equipment operation, inspect pending marker",
    )?;
    let copying = metrics::time("copy_and_verify");
    let mut prepared = None;
    let (source, _) = storage::verified_copy(&db, guard.handle(), &backup, false, |source| {
        require(
            source == &plan["source"],
            "database or session changed since preview",
        )?;
        let mut log = Journal::create(&journal)?;
        log.record(
            "prepared",
            json!({"operation_id":plan["operation_id"],"plan_sha256":hash(&plan_file)?,
            "source":source,"ops_sha256":plan["ops_sha256"],"changes":plan["changes"]}),
        )?;
        prepared = Some(log);
        Ok(())
    })?;
    let mut log = prepared.ok_or_else(|| refused("missing backup journal"))?;
    drop(copying);
    log.record("backed_up", json!({"sha256":source["sha256"]}))?;
    let marker = storage::PendingMarker::create(
        &db,
        &serde_json::to_vec(&json!({"operation_id":plan["operation_id"],"journal":journal}))?,
    )?;
    let result = (|| -> Result<Value> {
        let _backup_guard = storage::reader(&backup)?;
        let (staged, changes) = stage(&db, &schema, text, guard)?;
        let prepare = (|| -> Result<Value> {
            require(
                changes == plan["changes"] && schema_files(&schema)? == plan["schema"],
                "preview output changed",
            )?;
            let expected = std::thread::scope(|scope| -> Result<_> {
                let worker = std::thread::Builder::new().spawn_scoped(scope, || {
                    let start = std::time::Instant::now();
                    let result = hash(&backup);
                    (result, start.elapsed())
                })?;
                let projection = metrics::time("project");
                let expected = storage::projected(&staged);
                drop(projection);
                let (digest, elapsed) = worker
                    .join()
                    .map_err(|_| refused("backup check worker failed"))?;
                metrics::record("backup_recheck", elapsed);
                metrics::scanned(base_len);
                require(digest? == source["sha256"], "backup changed during staging")?;
                expected
            })?;
            log.record("staged", expected.clone())?;
            log.record("publishing", Value::Null)?;
            Ok(expected)
        })();
        let expected = match prepare {
            Ok(v) => v,
            Err(reason) => {
                staged
                    .rollback()
                    .map_err(|e| refused(format!("{reason}; rollback: {e}")))?;
                return Err(reason);
            }
        };
        let publish = metrics::time("publish");
        let (report, guard) = staged.publish_locked(Some(&marker))?;
        drop(publish);
        log.record("published", json!({"session":report.written.sesno}))?;
        let verify = metrics::time("readback");
        let current = fingerprint(&db, guard.handle())?;
        storage::matches_published(&source, &expected, &current)?;
        drop(verify);
        log.record("verified", json!({"sha256":current["sha256"]}))?;
        marker.finish()?;
        drop(guard);
        drop(locked);
        Ok(
            json!({"status":"verified","operation_id":plan["operation_id"],"journal":journal,
            "backup":backup,"sha256":current["sha256"],"appended_sha256":report.appended_sha256,
            "changes":changes,"session":report.written.sesno}),
        )
    })();
    result
        .map(|v| measurement.finish(v))
        .map_err(|e| Error::Recovery {
            journal,
            reason: e.to_string(),
        })
}

// Restoration and verification must accept exactly the same journal history.
fn equipment_log(journal: &Path) -> Result<Vec<Value>> {
    let rows = storage::read_log(journal)?;
    let phases = [
        "prepared",
        "backed_up",
        "staged",
        "publishing",
        "published",
        "verified",
    ];
    require(
        !rows.is_empty()
            && rows.len() <= phases.len()
            && rows.iter().zip(phases).all(|(r, p)| r["phase"] == p),
        "invalid journal sequence",
    )?;
    let begin = &rows[0]["data"];
    let source = &begin["source"];
    require(
        begin["operation_id"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            && source["sha256"]
                .as_str()
                .is_some_and(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            && source["bytes"].as_u64().is_some_and(|n| n > 0)
            && source["session"]
                .as_u64()
                .and_then(|n| n.checked_add(1))
                .is_some_and(|n| begin["changes"]["written"] == n)
            && begin["changes"]["previous"] == source["session"]
            && (rows.len() < 2 || rows[1]["data"]["sha256"] == source["sha256"])
            && (rows.len() < 3 || rows[2]["data"]["session"] == begin["changes"]["written"])
            && (rows.len() < 5 || rows[4]["data"]["session"] == rows[2]["data"]["session"])
            && (rows.len() < 6 || rows[5]["data"]["sha256"] == rows[2]["data"]["sha256"]),
        "contradictory journal stages",
    )?;
    Ok(rows)
}

/// Read only. Evidence is interpreted only against the explicitly supplied DB.
pub fn verify(db: &Path, journal: &Path) -> Result<Value> {
    let db = checked(db)?;
    let journal = checked(journal)?;
    let _log_guard = storage::reader(&journal)?;
    let rows = equipment_log(&journal)?;
    let begin = &rows[0]["data"];
    let source = &begin["source"];
    let reader = storage::reader(&db)?;
    let op = begin["operation_id"].as_str().ok_or_else(|| refused("missing operation"))?;
    let marker = storage::pending_marker(&db, &journal, op)?;
    let current = fingerprint(&db, &reader)?;
    let backup = journal.with_file_name("backup.db");
    let same = current == *source;
    let prior_visible = [
        "file_id", "path", "page", "page0", "session", "dbno", "extent", "end",
    ]
    .iter()
    .all(|&k| current[k] == source[k]);
    let status = if same {
        "not_committed"
    } else if rows.len() >= 4
        && storage::matches_published(source, &rows[2]["data"], &current).is_ok()
    {
        "verified"
    } else {
        "indeterminate"
    };
    let backup_valid = if backup.is_file() {
        let backup = checked(&backup)?;
        let guard = storage::reader(&backup)?;
        fingerprint(&backup, &guard)
            .and_then(|actual| storage::matches_copy(source, &actual))
            .is_ok()
    } else {
        false
    };
    let status = if (rows.len() >= 2 && !backup_valid) || (rows.len() >= 5 && status != "verified")
    {
        "indeterminate"
    } else {
        status
    };
    Ok(
        json!({"status":status,"operation_id":begin["operation_id"],"phase":rows.last().unwrap()["phase"],
         "backup_valid":backup_valid,"pending":marker.is_some(),"previous_session_visible":prior_visible,
        "page1_changed":source["page1"]!=current["page1"],"current":current,"expected":begin["changes"],"replay_allowed":false}),
    )
}

/// A recovery drill always targets a new file. It never overwrites the source.
pub fn restore_copy(journal: &Path, output: &Path) -> Result<Value> {
    let journal = checked(journal)?;
    let _log_guard = storage::reader(&journal)?;
    let rows = equipment_log(&journal)?;
    require(rows.len() >= 2, "no confirmed backup")?;
    let backup = checked(&journal.with_file_name("backup.db"))?;
    let lock = storage::reader(&backup)?;
    let source = &rows[0]["data"]["source"];
    // Only publish the verified temporary copy after checking the original
    // backup against the persisted fingerprint.
    let output = storage::destination(output)?;
    let (_, restored) = storage::verified_copy(&backup, &lock, &output, false, |validated| {
        storage::matches_copy(source, validated)
    })?;
    drop(lock);
    Ok(json!({"status":"restored_copy","path":output,"restored":restored}))
}
