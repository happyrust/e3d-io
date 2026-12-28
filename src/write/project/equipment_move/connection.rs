//! Managed connection writes. Only an operation (not an arbitrary list of
//! mutations) can be frozen. Rebuild its drafts against the guarded MDB.
use super::*;
use crate::index::{read_spamap, SpamapRead};
use crate::session::DbView;
use std::collections::BTreeSet;

mod readback;
mod receipt;
pub(super) use readback::check_old;
pub(super) use receipt::{load, order};
use receipt::{operation, participants, rows, validate_receipt};

pub(super) const FORMAT: &str = "project/5";

/// An edit on a PIPE, a ZONE, or a BRAN, respectively. The target is supplied
/// separately. Unlike project-apply, this route never permits a one-way link.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectConnection {
    CreateBranch {
        spec: Box<BranchCreateSpec>,
    },
    CreatePipe {
        spec: Box<PipeCreateSpec>,
        additional: Vec<BranchCreateSpec>,
    },
    ReconnectNozzle {
        spec: ReconnectSpec,
    },
}

impl ProjectConnection {
    fn validate(&self) -> Result<()> {
        let (first, rest): (&BranchCreateSpec, &[BranchCreateSpec]) = match self {
            Self::CreateBranch { spec } => (spec, &[]),
            Self::CreatePipe { spec, additional } => (&spec.branch, additional),
            Self::ReconnectNozzle { .. } => return Ok(()),
        };
        for branch in std::iter::once(first).chain(rest) {
            branch.validate_geometry()?;
            branch.validate_extras()?;
            for end in [&branch.head, &branch.tail] {
                ensure(
                    !matches!(
                        end,
                        BranchEndSpec::ConnectTo {
                            write_peer_cref: false,
                            ..
                        } | BranchEndSpec::Unset
                    ),
                    "managed branches require two explicit or reciprocal endpoints",
                )?;
            }
            for member in &branch.members {
                ensure(
                    !member
                        .extra_attrs
                        .keys()
                        .any(|key| db1_hash(key) == db1_hash("CREF")),
                    "member CREF requires a managed connection",
                )?;
                if let Some(q) = &member.spec_query {
                    let finite_answers = q.answers.values().all(|answer| {
                        !matches!(answer, crate::write::SpecAnswer::Number(n) if !n.is_finite())
                    });
                    ensure(
                        !q.bores_mm.is_empty()
                            && q.bores_mm.iter().all(|x| x.is_finite() && *x > 0.)
                            && finite_answers,
                        "invalid managed SPEC query",
                    )?;
                }
            }
        }
        Ok(())
    }
}

pub(super) struct Prepared<'a> {
    primary: Option<Transaction<'a>>,
    impact: Value,
    peers: BTreeMap<u32, Vec<(RefNo, Option<RefNo>)>>,
}

fn point(p: &ResolvedConnectionPoint) -> Value {
    json!({"target":p.target.to_string(),"noun":p.noun,"point":p.ppoint_number,
        "world_mm":p.world_pos_mm.map(|v|v.to_string()),"direction":p.world_dir.map(|v|v.to_string()),
        "bore_mm":p.bore_mm.to_string(),"connection":p.connection})
}

fn branch(
    id: RefNo,
    members: impl Iterator<Item = RefNo>,
    head: Option<Value>,
    tail: Option<Value>,
) -> Value {
    json!({"branch":id.to_string(),"members":members.map(|id|id.to_string()).collect::<Vec<_>>(),
           "head":head,"tail":tail})
}

impl<'a> Prepared<'a> {
    fn new(
        ctx: &'a ProjectContext,
        cfg: &ProjectOpenConfig,
        snap: &Snapshot,
        templates: &'a mut TemplateProvider,
        primary: &Path,
        target: RefNo,
        action: &ProjectConnection,
    ) -> Result<Self> {
        action.validate()?;
        let scope = Some(ConnectionScope {
            primary,
            snapshot: snap,
        });
        let id = DesignTarget::RefNo(target);
        let mut peers: BTreeMap<u32, Vec<(RefNo, Option<RefNo>)>> = BTreeMap::new();
        let (tx, impact) = match action {
            ProjectConnection::ReconnectNozzle { spec } => {
                let draft = ctx.prepare_reconnect(&id, spec, cfg, templates, scope)?;
                let change = &draft.change;
                for (n, (_, targets)) in draft.peers {
                    for nozzle in targets {
                        peers
                            .entry(n)
                            .or_default()
                            .push((nozzle, (nozzle == change.new_nozzle).then_some(target)));
                    }
                }
                let mut old = Vec::new();
                for id in std::iter::once(target).chain(draft.members.iter().copied()) {
                    let el = ctx.db_set.element(id).extraction()?;
                    old.push(ReconnectChange::stored_route_fields(&el, id == target).map_err(bad)?);
                }
                let ports = draft.port_record;
                let fixed = ports.get("fixed").filter(|x| !x.is_null()).cloned();
                let moved = Some(ports["new"].clone());
                let (head, tail) = if change.end == NozzleEnd::Head {
                    (moved, fixed)
                } else {
                    (fixed, moved)
                };
                let mut row = branch(target, draft.members.into_iter(), head, tail);
                for k in ["head", "tail"] {
                    if let Some(value) = row[k].as_object_mut() {
                        let r = value
                            .remove("refno")
                            .ok_or_else(|| bad("missing port reference"))?;
                        value.insert("target".into(), r);
                    }
                }
                let impact = json!({"kind":"reconnect_nozzle","parent_pipe":draft.parent_pipe.to_string(),
                   "branches":[row],"ports":ports,"route_before":old,"old_nozzle":change.old_nozzle.to_string(),
                   "new_nozzle":change.new_nozzle.to_string(),"fixed":change.other_end.map(|r|r.to_string()),
                   "head":change.end==NozzleEnd::Head,
                   "change":change.journal_evidence(&SpatialReport::default())["change"]});
                (draft.transaction, impact)
            }
            _ => {
                let (spec, new_pipe, kind) = match action {
                    ProjectConnection::CreateBranch { spec } => {
                        (spec.as_ref(), None, "create_branch")
                    }
                    ProjectConnection::CreatePipe { spec, additional } => (
                        &spec.branch,
                        Some((spec.as_ref(), additional.as_slice())),
                        "create_pipe",
                    ),
                    _ => unreachable!(),
                };
                let draft = ctx.prepare_creation(&id, spec, new_pipe, cfg, templates, scope)?;
                ensure(
                    draft.connections.notices.is_empty(),
                    "managed connection cannot omit a CREF",
                )?;
                for (n, (_, targets)) in draft.connections.writes.peers {
                    for target in targets {
                        let owner = draft
                            .connections
                            .owners
                            .get(&target)
                            .ok_or_else(|| bad("unknown CREF owner"))?;
                        peers.entry(n).or_default().push((target, Some(*owner)));
                    }
                }
                let branches: Vec<_> = draft
                    .branches
                    .iter()
                    .map(|b| {
                        branch(
                            b.branch,
                            b.members.iter().map(|m| m.0),
                            b.head_connection.as_ref().map(point),
                            b.tail_connection.as_ref().map(point),
                        )
                    })
                    .collect();
                let impact = json!({"kind":kind,"parent_pipe":draft.parent_pipe.to_string(),
                    "branches":branches,"pspe":draft.pspe.map(|r|r.to_string())});
                (draft.transaction, impact)
            }
        };
        ensure(
            tx.dbno() == target.dbno(),
            "connection routed to different primary",
        )?;
        let result = Self {
            primary: Some(tx),
            impact,
            peers,
        };
        let derived = participants(target, &result.impact)?;
        ensure(
            derived
                .iter()
                .skip(1)
                .copied()
                .eq(result.peers.keys().copied()),
            "wrong connection write set",
        )?;
        Ok(result)
    }

    pub(super) fn inspect(
        ctx: &'a ProjectContext,
        cfg: &ProjectOpenConfig,
        snap: &Snapshot,
        plan: &Value,
        templates: &'a mut TemplateProvider,
    ) -> Result<Self> {
        let target = refno(plan, "target")?;
        let op = operation(plan)?;
        let prepared = Self::new(
            ctx,
            cfg,
            snap,
            templates,
            &snap.design(target.dbno())?.path,
            target,
            &op,
        )?;
        ensure(
            plan["impact"] == prepared.impact,
            "connection intent or geometry changed since preview",
        )?;
        Ok(prepared)
    }

    pub(super) fn stage(
        &mut self,
        ctx: &ProjectContext,
        cfg: &ProjectOpenConfig,
        n: u32,
        file: PageFile,
        meta: &Value,
    ) -> Result<(StagedSession, Value)> {
        let mut provider;
        let tx = if let Some(tx) = self.primary.take() {
            ensure(tx.dbno() == n, "primary must be staged first")?;
            tx
        } else {
            let edits = self
                .peers
                .remove(&n)
                .ok_or_else(|| bad("unplanned connection peer"))?;
            provider = TemplateProvider::open(ctx.schema.template("DESI")?, None)?;
            let mut tx = ctx.open_transaction_with_spatial(
                file.path(),
                SessionSelector::Latest,
                &mut provider,
                cfg,
                SpatialPolicy::Off,
            )?;
            ensure(tx.dbno() == n, "wrong peer binding")?;
            for (id, value) in edits {
                reconnect::require_wide(&mut tx, id, "peer target")?;
                tx.set_value(
                    id,
                    "CREF",
                    &DescriptorValue::RefNo(value.unwrap_or(RefNo::new(0, 0))),
                )?;
                tx.preserve_existing_spamap(id);
            }
            tx
        };
        let req = SessionRequest {
            user: string(meta, "user")?,
            comment: string(meta, "comment")?,
            clock: None,
        };
        let (pending, renumbered) = tx.stage_guarded(&req, file, None)?;
        let spatial = pending.spatial();
        if !renumbered.is_empty() || !spatial.skipped.is_empty() || !spatial.unreachable.is_empty()
        {
            pending.rollback()?;
            return Err(bad(format!(
                "incomplete spatial result or renumbered connection in {n}"
            )));
        }
        let mut changes = Vec::new();
        for (id, el) in &spatial.elements {
            for (action, entries) in [("remove", &el.removed), ("register", &el.registered)] {
                for entry in entries {
                    changes.push(json!({"refno":id.to_string(),"action":action,"key":entry.key,"value":entry.value}));
                }
            }
        }
        let row = json!({"dbno":n,"previous":pending.previous().sesno,"written":pending.staged().sesno,
            "append_pages":pending.appended_pages().len(),"spatial_changes":changes});
        Ok((pending, row))
    }
}

/// Recompute the entire preview using guarded originals, including the
/// decoded readback. No log, pending marker or source append exists yet.
pub(super) fn recheck(
    ctx: &ProjectContext,
    cfg: &ProjectOpenConfig,
    snap: &Snapshot,
    dir: &Path,
    plan: &Value,
) -> Result<()> {
    let op = operation(plan)?;
    let mut current = plan.clone();
    preview(cfg, ctx, snap, dir, &mut current, &op)?;
    ensure(
        current == *plan,
        "connection readback or staging changed since preview",
    )
}

pub(super) fn validate(ctx: &ProjectContext, plan: &Value) -> Result<()> {
    let actual = readback::capture(ctx, plan)?;
    ensure(
        actual == plan["readback"],
        "published branch, port, catalogue or spatial data differ from preview",
    )
}

/// Read only the supplied incident project, plan, journal and backup set.
pub fn verify_project_connection(root: &Path, journal: &Path, schema: &Path) -> Result<Value> {
    change::verify_guarded_project(root, journal, schema, FORMAT)
}

fn preview(
    cfg: &ProjectOpenConfig,
    ctx: &ProjectContext,
    snap: &Snapshot,
    dir: &Path,
    plan: &mut Value,
    action: &ProjectConnection,
) -> Result<()> {
    let target = refno(plan, "target")?;
    snap.with_preview_files(dir, |copy| {
        let primary = copy(target.dbno())?;
        let mut templates = TemplateProvider::open(ctx.schema.template("DESI")?, None)?;
        let mut draft = Prepared::new(ctx, cfg, snap, &mut templates, &primary, target, action)?;
        let order = participants(target, &draft.impact)?;
        let mut binding = ctx.binding.clone();
        let mut guards = Vec::new();
        let mut changes = Vec::new();
        let mut total = 0u64;
        for &n in &order {
            let path = if n == target.dbno() {
                primary.clone()
            } else {
                copy(n)?
            };
            let input = snap.design(n)?;
            total = total
                .checked_add(input.handle().metadata()?.len())
                .ok_or_else(|| bad("backup size overflow"))?;
            let (stage, row) =
                draft.stage(ctx, cfg, n, PageFile::guarded(&path)?, &plan["session"])?;
            let projected = storage::projected(&stage).map_err(bad)?;
            let (_, guard) = stage.commit_locked()?;
            let actual = storage::fingerprint(&path, guard.handle()).map_err(bad)?;
            ensure(
                actual["sha256"] == projected["sha256"],
                "preview differs from projection",
            )?;
            guards.push(guard);
            changes.push(row);
            let bound = binding
                .databases
                .iter_mut()
                .find(|b| b.declared.dbno == n)
                .ok_or_else(|| bad("unbound preview participant"))?;
            bound.path = Some(path);
        }
        plan["backup_bytes"] = json!(total);
        plan["databases"] = json!(changes);
        plan["impact"] = draft.impact;
        let view = ProjectContext::from_binding(
            cfg,
            SchemaPack::open(&cfg.schema)?,
            ctx.location_code.clone(),
            binding,
        )?;
        plan["readback"] = readback::capture(&view, plan)?;
        Ok(())
    })
}

impl ProjectContext {
    /// Freeze one reciprocal connection operation. No source DESI file is
    /// staged, even temporarily. The returned plan can be consumed only once.
    pub fn preview_project_connection(
        cfg: &ProjectOpenConfig,
        target: &DesignTarget,
        action: &ProjectConnection,
        state: &Path,
        user: &str,
        comment: &str,
    ) -> Result<Value> {
        ensure(
            cfg!(windows),
            "managed connection publication requires Windows",
        )?;
        ensure(
            cfg.roots.len() == 1
                && cfg.load_dictionary
                && cfg.base_sesno.is_none()
                && cfg.on_clash == OnClash::Refuse
                && cfg.spatial == SpatialPolicy::Require
                && cfg.peer_policy == PeerWritePolicy::RequireBoth,
            "expected one latest, reciprocal MDB with dictionary and spatial validation",
        )?;
        action.validate()?;
        let session = session(user, comment)?;
        let mut cfg = cfg.clone();
        cfg.roots = vec![checked(&cfg.roots[0])?];
        cfg.schema = checked(&cfg.schema)?;
        let root = &cfg.roots[0];
        let state = if state.try_exists()? {
            checked(state)?
        } else {
            storage::destination(state).map_err(bad)?
        };
        ensure(
            !restore::within(&state, root) && !restore::within(&state, &cfg.schema),
            "state must be outside project and schema",
        )?;
        let snap = Snapshot::open(&cfg, None)?;
        let ctx = ProjectContext::open(&cfg)?;
        ensure(ctx.dictionary.is_some(), "missing project dictionary")?;
        let id = ctx.resolve_target(target)?.refno;
        let op = storage::operation_id();
        let dir = storage::state_dir(&state).map_err(bad)?.join(&op);
        let mut plan = json!({"format":FORMAT,"operation_id":op,"project":cfg.project,"mdb":cfg.mdb,
            "schema":cfg.schema,"root":root,"session":session,"target":id.to_string(),
            "action":serde_json::to_value(action).map_err(bad)?,"identities":snap.identities()?,
            "dependencies":snap.manifest,"catalogue_inputs":snap.catalogue_inputs(&ctx,root)?,
            "copy_bytes":snap.bytes});
        fs::create_dir(&dir)?;
        let result = (|| -> Result<Value> {
            preview(&cfg, &ctx, &snap, &dir, &mut plan, action)?;
            validate_receipt(&plan, action, &order(&plan)?)?;
            snap.check_tree(root)?;
            let bytes = serde_json::to_vec_pretty(&plan).map_err(bad)?;
            let path = dir.join(format!("connection-{}.json", storage::hex(&bytes)));
            storage::write_new(&path, &bytes).map_err(bad)?;
            plan["plan"] = json!(path);
            plan["status"] = json!("previewed");
            plan["replay_allowed"] = json!(false);
            plan.as_object_mut().unwrap().remove("dependencies");
            Ok(plan)
        })();
        if result.is_err() {
            let _ = fs::remove_dir(&dir);
        }
        result
    }

    /// Commit to the isolated project specified at preview. Publication is not atomic.
    pub fn commit_project_connection(root: &Path, plan: &Path) -> Result<Value> {
        persistence::execute_connection(root, plan, None)
    }

    /// Publish to a new directory, never to the source project.
    pub fn export_project_connection_copy(
        root: &Path,
        plan: &Path,
        destination: &Path,
    ) -> Result<Value> {
        persistence::execute_connection(root, plan, Some(destination))
    }
}
