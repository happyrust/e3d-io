//! Translate an EQUI and its connected BRAN ends. A plan is never a list
//! of trusted writes: rebuild and compare the complete impact under guard.
use super::*;
use crate::write::{equipment::storage, PageFile};
use serde_json::{json, Value};
use std::fs::{self, File};

mod change;
mod connection;
pub use connection::{verify_project_connection, ProjectConnection};
mod geometry;
#[cfg(all(test, windows))]
mod interruption;
pub use change::{verify_project_change, ProjectChange};
mod persistence;
mod recovery;
mod restore;
pub use restore::{restore_project_backups, restore_project_copy};
mod snapshot;
use geometry::{discover, Impact};
use snapshot::Snapshot;

type Result<T> = std::result::Result<T, ProjectWriteError>;

/// The complete MDB is already guarded. The primary transaction may instead
/// open a verified temporary copy during preview; all checks use the source.
#[derive(Clone, Copy)]
pub(super) struct ConnectionScope<'a> {
    pub(super) primary: &'a Path,
    snapshot: &'a Snapshot,
}

impl ConnectionScope<'_> {
    pub(super) fn handle(&self, number: u32) -> Result<&File> {
        Ok(self.snapshot.design(number)?.handle())
    }
    pub(super) fn file(&self, number: u32, path: &Path) -> Result<&File> {
        let input = self.snapshot.design(number)?;
        ensure(input.path == checked(path)?, "connection binding changed")?;
        Ok(input.handle())
    }
}

// Only the publisher has the live database handles and their own pending markers.
type Published<'a> = BTreeMap<u32, (&'a File, &'a storage::PendingMarker)>;

impl ProjectContext {
    /// Complete project edits already own their snapshot guards. Open one DESI at a time.
    fn visit_design_databases(
        &self,
        published: &Published<'_>,
        mut visit: impl FnMut(&BoundDb, &mut ReadOnlyEngine, &mut TemplateProvider) -> Result<()>,
    ) -> Result<()> {
        let gaps = crate::write::integrity::design_gaps(&self.binding);
        if !gaps.is_empty() {
            return Err(bad(format!("incomplete MDB for connection scan: {gaps:?}")));
        }
        let mut templates = TemplateProvider::open(self.schema.template("DESI")?, None)?;
        for db in &self.binding.databases {
            if db.declared.styp != Some(DESI_STYP) {
                continue;
            }
            let n = db.declared.dbno;
            let input = self
                .connection_inputs
                .get(&n)
                .filter(|f| db.path.as_deref().is_some_and(|p| f.matches_path(p)))
                .ok_or_else(|| bad(format!("changed DESI binding {n}")))?;
            let mut reader = input.open_for_scan(n, published.get(&n).copied())?;
            if self
                .db_set
                .pinned_sesno(n)
                .is_some_and(|previous| previous != reader.session().sesno)
            {
                return Err(bad(format!("DESI {n} changed during connection scan")));
            }
            visit(db, &mut reader, &mut templates)?;
        }
        Ok(())
    }
}

fn bad(reason: impl std::fmt::Display) -> ProjectWriteError {
    ProjectWriteError::InvalidMove(reason.to_string())
}
fn ensure(value: bool, reason: impl std::fmt::Display) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err(bad(reason))
    }
}
fn checked(path: &Path) -> Result<PathBuf> {
    storage::checked(path).map_err(bad)
}
fn hash(path: &Path) -> Result<String> {
    storage::hash(path).map_err(bad)
}
fn string<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(format!("missing {key}")))
}
fn number(data: &Value, key: &str) -> Result<u32> {
    data[key]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| bad(format!("invalid {key}")))
}
fn refno(data: &Value, key: &str) -> Result<RefNo> {
    match DesignTarget::parse(string(data, key)?).map_err(bad)? {
        DesignTarget::RefNo(r) if r.is_valid() => Ok(r),
        _ => Err(bad(format!("invalid {key}"))),
    }
}
fn vector(data: &Value, key: &str) -> Result<[f64; 3]> {
    serde_json::from_value(data[key].clone()).map_err(bad)
}
fn validate_shift(delta: [f64; 3]) -> Result<()> {
    ensure(
        delta.iter().all(|x| x.is_finite())
            && crate::spatial::aabb::vec_len(delta).is_finite()
            && crate::spatial::aabb::vec_len(delta) > 1e-6,
        "expected a finite, nonzero world displacement in mm",
    )
}
fn new_config(root: &Path, data: &Value) -> Result<ProjectOpenConfig> {
    let project = string(data, "project")?;
    let mdb = string(data, "mdb")?;
    let schema = checked(Path::new(string(data, "schema")?))?;
    Ok(ProjectOpenConfig::new(
        vec![checked(root)?],
        project,
        mdb,
        schema,
    ))
}

/// Immutable preview receipt. Pass the plan file to commit or copy once.
#[derive(Debug, Clone)]
pub struct EquipmentMovePlan {
    pub path: PathBuf,
    pub equipment: RefNo,
    pub delta_mm: [f64; 3],
    pub databases: Vec<u32>,
    pub report: Value,
}
impl EquipmentMovePlan {
    pub fn into_json(self) -> Value {
        self.report
    }
}

fn session(user: &str, comment: &str) -> Result<Value> {
    ensure(
        user.trim() == user
            && comment.trim() == comment
            && !user.is_empty()
            && !comment.trim().is_empty()
            && user.len() <= 36
            && comment.len() <= 632
            && !user.chars().chain(comment.chars()).any(char::is_control),
        "invalid session user or comment",
    )?;
    Ok(json!({"user":user,"comment":comment}))
}

fn stage(
    ctx: &ProjectContext,
    cfg: &ProjectOpenConfig,
    impact: &Impact,
    delta: [f64; 3],
    file: PageFile,
    metadata: &Value,
) -> Result<(StagedSession, Value)> {
    let mut templates = TemplateProvider::open(ctx.schema.template("DESI")?, None)?;
    let mut tx = ctx.open_transaction(file.path(), SessionSelector::Latest, &mut templates, cfg)?;
    let dbno = tx.dbno();
    let mut row = geometry::apply(ctx, impact, delta, &mut tx)?;
    let req = SessionRequest {
        user: string(metadata, "user")?,
        comment: string(metadata, "comment")?,
        clock: None,
    };
    let subes = (dbno == impact.equipment.dbno()).then_some(impact.subes.as_slice());
    let (staged, renumbered) = tx.stage_guarded(&req, file, subes)?;
    let spatial = staged.spatial();
    if !renumbered.is_empty() || !spatial.skipped.is_empty() || !spatial.unreachable.is_empty() {
        staged.rollback()?;
        return Err(bad(format!(
            "incomplete SPAMAP or unexpected renumbering in {dbno}"
        )));
    }
    row["dbno"] = json!(dbno);
    row["previous"] = json!(staged.previous().sesno);
    row["written"] = json!(staged.staged().sesno);
    row["append_pages"] = json!(staged.appended_pages().len());
    row["spatial_elements"] = json!(spatial
        .elements
        .keys()
        .map(ToString::to_string)
        .collect::<Vec<_>>());
    row["spatial_pages"] = json!(spatial.pages.len());
    Ok((staged, row))
}

fn preview_rows(
    ctx: &ProjectContext,
    cfg: &ProjectOpenConfig,
    snap: &Snapshot,
    impact: &Impact,
    delta: [f64; 3],
    dir: &Path,
    metadata: &Value,
) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    snap.check_tree(&cfg.roots[0])?;
    for dbno in impact.order() {
        let source = snap.design(dbno)?;
        let path = dir.join(format!("preview-{dbno}.db"));
        let fingerprint = source.fingerprint()?;
        storage::space(
            dir,
            source
                .handle()
                .metadata()?
                .len()
                .saturating_add(1024 * 1024),
        )
        .map_err(bad)?;
        storage::publish_copy(&source.path, source.handle(), &path, &fingerprint, false)
            .map_err(bad)?;
        let result = (|| -> Result<Value> {
            let (pending, row) =
                stage(ctx, cfg, impact, delta, PageFile::guarded(&path)?, metadata)?;
            let expected = storage::projected(&pending).map_err(bad)?;
            let (_, guard) = pending.commit_locked()?;
            let actual = storage::fingerprint(&path, guard.handle()).map_err(bad)?;
            ensure(
                actual["sha256"] == expected["sha256"],
                "preview readback mismatch",
            )?;
            Ok(row)
        })();
        fs::remove_file(&path)?;
        rows.push(result?);
    }
    Ok(rows)
}

fn load_plan(path: &Path) -> Result<Value> {
    let bytes = fs::read(path)?;
    let name = format!("move-{}.json", storage::hex(&bytes));
    ensure(
        path.file_name() == Some(name.as_ref()),
        "plan renamed or changed",
    )?;
    let data: Value = crate::write::parse_recovery_json(&bytes).map_err(bad)?;
    ensure(
        data["format"] == "move-equipment/1"
            && path
                .parent()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                == Some(string(&data, "operation_id")?),
        "invalid move plan or directory",
    )?;
    ensure(
        data["dependencies"]["files"].is_object()
            && data["identities"].is_object()
            && data["dependencies"]["schema"].is_object()
            && data["dependencies"]["dirs"].is_array(),
        "invalid plan dependencies",
    )?;
    let meta = &data["session"];
    ensure(
        session(string(meta, "user")?, string(meta, "comment")?)? == *meta,
        "invalid session",
    )?;
    Ok(data)
}

impl ProjectContext {
    /// Discover every reciprocal connection and stage only in disposable copies.
    pub fn preview_equipment_move(
        config: &ProjectOpenConfig,
        target: &DesignTarget,
        delta_mm: [f64; 3],
        state_dir: &Path,
    ) -> Result<EquipmentMovePlan> {
        Self::preview_equipment_move_with_session(
            config,
            target,
            delta_mm,
            state_dir,
            "e3dio",
            "equipment translation",
        )
    }

    /// Bind the session author and description to the same plan as the geometry.
    pub fn preview_equipment_move_with_session(
        config: &ProjectOpenConfig,
        target: &DesignTarget,
        delta_mm: [f64; 3],
        state_dir: &Path,
        user: &str,
        comment: &str,
    ) -> Result<EquipmentMovePlan> {
        let metadata = session(user, comment)?;
        validate_shift(delta_mm)?;
        ensure(
            config.roots.len() == 1
                && config.load_dictionary
                && config.peer_policy == PeerWritePolicy::RequireBoth
                && config.on_clash == OnClash::Refuse
                && config.base_sesno.is_none()
                && matches!(config.spatial, SpatialPolicy::Require),
            "a single project root, latest sessions, dictionary, reciprocal links and required spatial checks are mandatory")?;
        let mut cfg = config.clone();
        cfg.roots = vec![checked(&config.roots[0])?];
        cfg.schema = checked(&config.schema)?;
        let src = &cfg.roots[0];
        let snap = Snapshot::open(&cfg, None)?;
        let ctx = ProjectContext::open(&cfg)?;
        let impact = discover(&ctx, target, &Published::new())?;
        let order = impact.order();
        let state = if state_dir.try_exists()? {
            checked(state_dir)?
        } else {
            storage::destination(state_dir).map_err(bad)?
        };
        ensure(
            !state.starts_with(src) && !state.starts_with(&cfg.schema),
            "state directory must be outside project root and schema",
        )?;
        let state = storage::state_dir(&state).map_err(bad)?;
        let op = storage::operation_id();
        let dir = state.join(&op);
        fs::create_dir(&dir)?;
        let rows = match preview_rows(&ctx, &cfg, &snap, &impact, delta_mm, &dir, &metadata) {
            Ok(rows) => rows,
            Err(e) => {
                let _ = fs::remove_dir(&dir);
                return Err(e);
            }
        };
        snap.check_tree(src)?;
        let backup_bytes = order
            .iter()
            .map(|&n| {
                snap.design(n)?
                    .handle()
                    .metadata()
                    .map(|v| v.len())
                    .map_err(Into::into)
            })
            .collect::<Result<Vec<u64>>>()?
            .iter()
            .sum::<u64>();
        let data = json!({"format":"move-equipment/1","operation_id":op,"project":cfg.project,"mdb":cfg.mdb,
            "schema":cfg.schema,"root":src,"session":metadata,"equipment":impact.equipment.to_string(),"delta_mm":delta_mm,
            "identities":snap.identities()?,"catalogue_inputs":snap.catalogue_inputs(&ctx, src)?,
            "dependencies":snap.manifest,"databases":rows,"backup_bytes":backup_bytes,
            "in_place":order.len()==1,"copy_bytes":snap.bytes});
        let bytes = serde_json::to_vec_pretty(&data).map_err(bad)?;
        let path = dir.join(format!("move-{}.json", storage::hex(&bytes)));
        storage::write_new(&path, &bytes).map_err(bad)?;
        let mut report = data;
        report["plan"] = json!(path);
        report["status"] = json!("previewed");
        Ok(EquipmentMovePlan {
            path,
            equipment: impact.equipment,
            delta_mm,
            databases: order,
            report,
        })
    }

    /// Publish exactly one protected DESI database, never a cross-database plan.
    pub fn commit_equipment_move(root: &Path, plan: &Path) -> Result<Value> {
        persistence::execute(root, plan, None)
    }

    /// Explicit opt-in. The ordinary commit command is still single-file.
    /// Every participant is backed up. A failed publication may be partial.
    pub fn commit_equipment_move_across_databases(root: &Path, plan: &Path) -> Result<Value> {
        persistence::execute_multi_move(root, plan)
    }

    /// Produce a complete independent project without opening an original for write.
    pub fn export_equipment_move_copy(root: &Path, plan: &Path, output: &Path) -> Result<Value> {
        persistence::execute(root, plan, Some(output))
    }
}

/// Read-only project recovery, scoped to a caller-supplied project root.
pub fn verify_equipment_move(root: &Path, journal: &Path, schema: Option<&Path>) -> Result<Value> {
    recovery::verify(root, journal, schema)
}
