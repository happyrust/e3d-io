//! Explicit, reciprocal pipeline changes. A user selects a domain action,
//! never arbitrary per-database instructions from a saved receipt.
use super::*;
use std::collections::BTreeSet;

const FORMAT: &str = "project/4";

/// The expected peer is mandatory for disconnection. A stale command must
/// never disconnect the replacement peer.
#[derive(Clone, Debug)]
pub enum ProjectChange {
    DisconnectBranchEnd { head: bool, expected_old: RefNo },
    DeleteBranch,
    DeletePipe,
}

#[derive(Clone, Debug)]
pub(super) struct ChangeSet {
    pub(super) target: RefNo,
    owner: RefNo,
    action: ProjectChange,
    removed: BTreeSet<RefNo>,
    // Keep both sides for audit, even if one or both will be deleted.
    edges: BTreeSet<(RefNo, bool, RefNo)>,
}

fn ident(id: RefNo) -> DesignTarget {
    DesignTarget::RefNo(id)
}
fn end(head: bool) -> &'static str {
    if head {
        "HREF"
    } else {
        "TREF"
    }
}
fn refs(set: &BTreeSet<RefNo>) -> Vec<String> {
    set.iter().map(ToString::to_string).collect()
}

impl ChangeSet {
    pub(super) fn order(&self) -> Vec<u32> {
        let main = self.target.dbno();
        let mut dbs = BTreeSet::new();
        for (branch, _, peer) in &self.edges {
            dbs.insert(branch.dbno());
            dbs.insert(peer.dbno());
        }
        dbs.remove(&main);
        std::iter::once(main).chain(dbs).collect()
    }
    /// Confirm that a receipt's old subtree and cleared endpoints actually
    /// existed, using the checked backups rather than trusting the request.
    fn check_old_identity(&self, dir: &Path, schema: &Path) -> Result<()> {
        let mut provider = TemplateProvider::open(schema.join("binaries/desvir.dat"), None)?;
        let mut input = BTreeMap::new();
        for n in self.order() {
            input.insert(n, ReadOnlyEngine::open(dir.join(format!("backup-{n}.db")))?);
        }
        let load = |files: &mut BTreeMap<u32, ReadOnlyEngine>,
                    id: RefNo|
         -> Result<crate::write::RecordDraft> {
            let file = files
                .get_mut(&id.dbno())
                .ok_or_else(|| bad("unlisted original connection database"))?;
            let view = file
                .find_element(id)?
                .ok_or_else(|| bad(format!("missing original element {id}")))?;
            crate::write::RecordDraft::from_record_bytes(&view.raw_bytes).map_err(bad)
        };
        let target = load(&mut input, self.target)?;
        let parent = load(&mut input, self.owner)?;
        let (expected, owner) = if matches!(self.action, ProjectChange::DeletePipe) {
            ("PIPE", "ZONE")
        } else {
            ("BRAN", "PIPE")
        };
        ensure(
            target.noun_hash == db1_hash(expected)
                && target.owner == self.owner
                && parent.noun_hash == db1_hash(owner)
                && parent
                    .members()
                    .iter()
                    .filter(|x| **x == self.target)
                    .count()
                    == 1,
            "incorrect preimage hierarchy",
        )?;
        if !self.removed.is_empty() {
            let mut stack = vec![self.target];
            let mut removed = BTreeSet::new();
            while let Some(id) = stack.pop() {
                ensure(
                    removed.insert(id) && self.removed.contains(&id),
                    "invalid recorded subtree",
                )?;
                let prior = load(&mut input, id)?;
                for child in prior.members() {
                    ensure(
                        load(&mut input, *child)?.owner == id,
                        "old child belongs to another owner",
                    )?;
                    stack.push(*child);
                }
            }
            ensure(removed == self.removed, "unexpected removed object")?;
        }
        for &(branch, head, peer) in &self.edges {
            for (id, attr, expected) in [(branch, end(head), peer), (peer, "CREF", branch)] {
                let record = load(&mut input, id)?;
                let t = provider
                    .template_for(record.noun_hash)?
                    .ok_or_else(|| bad("missing old descriptor"))?;
                let old = crate::write::attr::read_reference_attribute(&record, t, db1_hash(attr));
                ensure(
                    old == Some(expected),
                    format!("incorrect old connection on {id}.{attr}"),
                )?;
            }
        }
        Ok(())
    }

    fn intent(&self) -> Value {
        let action = match &self.action {
            ProjectChange::DisconnectBranchEnd { head, expected_old } => {
                json!({"kind":"disconnect_branch_end","end":if *head {"head"} else {"tail"},"expected_old":expected_old.to_string()})
            }
            ProjectChange::DeleteBranch => json!({"kind":"delete_branch"}),
            ProjectChange::DeletePipe => json!({"kind":"delete_pipe"}),
        };
        let edges:Vec<Value>=self.edges.iter().map(|(b,h,p)|json!({"branch":b.to_string(),"attribute":end(*h),"peer":p.to_string()})).collect();
        json!({"action":action,"owner":self.owner.to_string(),"removed":refs(&self.removed),"connections":edges})
    }
    fn decode(plan: &Value) -> Result<Self> {
        ensure(plan["format"] == FORMAT, "wrong project change format")?;
        let target = refno(plan, "target")?;
        let body = &plan["impact"];
        let owner = refno(body, "owner")?;
        ensure(
            target.dbno() == owner.dbno() && target != owner,
            "wrong project change parent",
        )?;
        let mut removed = BTreeSet::new();
        for r in body["removed"]
            .as_array()
            .ok_or_else(|| bad("missing deletion set"))?
        {
            let id = refno(&json!({"id":r}), "id")?;
            ensure(
                id.dbno() == target.dbno() && id != owner && removed.insert(id),
                "invalid deletion set",
            )?;
        }
        let mut edges = BTreeSet::new();
        let mut peers = BTreeSet::new();
        for row in body["connections"]
            .as_array()
            .ok_or_else(|| bad("missing connections"))?
        {
            let branch = refno(row, "branch")?;
            let peer = refno(row, "peer")?;
            let head = match string(row, "attribute")? {
                "HREF" => true,
                "TREF" => false,
                _ => return Err(bad("invalid branch end")),
            };
            ensure(
                branch != peer && peers.insert(peer) && edges.insert((branch, head, peer)),
                "duplicated end or peer",
            )?;
        }
        let a = &body["action"];
        let action = match string(a, "kind")? {
            "disconnect_branch_end" => {
                let expected_old = refno(a, "expected_old")?;
                let head = match string(a, "end")? {
                    "head" => true,
                    "tail" => false,
                    _ => return Err(bad("invalid end")),
                };
                ensure(
                    removed.is_empty()
                        && edges.len() == 1
                        && edges.contains(&(target, head, expected_old)),
                    "invalid disconnection intent",
                )?;
                ProjectChange::DisconnectBranchEnd { head, expected_old }
            }
            kind @ ("delete_branch" | "delete_pipe") => {
                ensure(
                    removed.contains(&target)
                        && edges
                            .iter()
                            .all(|(b, _, p)| removed.contains(b) || removed.contains(p)),
                    "invalid deletion intent",
                )?;
                if kind == "delete_branch" {
                    ProjectChange::DeleteBranch
                } else {
                    ProjectChange::DeletePipe
                }
            }
            _ => return Err(bad("unknown project action")),
        };
        let result = Self {
            target,
            owner,
            action,
            removed,
            edges,
        };
        ensure(result.intent() == *body, "noncanonical change intent")?;
        Ok(result)
    }
    pub(super) fn inspect(ctx: &ProjectContext, plan: &Value) -> Result<Self> {
        let old = Self::decode(plan)?;
        let actual = discover_change(ctx, old.target, old.action)?;
        ensure(
            plan["impact"] == actual.intent(),
            "project connections or deletion set changed",
        )?;
        Ok(actual)
    }
    pub(super) fn validate(&self, ctx: &ProjectContext) -> Result<()> {
        if !self.removed.is_empty() {
            let path = ctx
                .binding
                .bound_db(self.target.dbno())
                .and_then(|d| d.path.as_deref())
                .ok_or_else(|| bad("removed object database missing"))?;
            let mut view = ReadOnlyEngine::open(path)?;
            for &id in &self.removed {
                ensure(
                    view.find_element(id)?.is_none(),
                    format!("deleted element {id} still exists"),
                )?;
            }
        }
        if !self.removed.contains(&self.target) {
            let obj = ctx.db_set.element(self.target);
            ensure(
                obj.element_type()? == "BRAN"
                    && obj.owner()?.is_some_and(|p| p.refno() == self.owner),
                "surviving object has wrong owner",
            )?;
        }
        let owner = ctx.db_set.element(self.owner);
        let count = owner
            .member_refnos()?
            .iter()
            .filter(|r| **r == self.target)
            .count();
        ensure(
            count == usize::from(!self.removed.contains(&self.target)),
            "unexpected parent membership",
        )?;
        for &(branch, head, peer) in &self.edges {
            if !self.removed.contains(&branch) {
                ensure(
                    ctx.db_set.element(branch).get_ref(end(head))?.is_none(),
                    "branch end was not released",
                )?;
            }
            if !self.removed.contains(&peer) {
                ensure(
                    ctx.db_set.element(peer).get_ref("CREF")?.is_none(),
                    "peer was not released",
                )?;
            }
        }
        Ok(())
    }
}

/// Check all declared DESI files under the project snapshot. Inbound
/// references may exist even when the selected object has no outgoing edge.
fn discover_change(
    ctx: &ProjectContext,
    target: RefNo,
    action: ProjectChange,
) -> Result<ChangeSet> {
    let resolved = ctx.resolve_target(&ident(target))?;
    ctx.validate_writable_single_extent(resolved.db)?;
    let el = ctx.db_set.element(target);
    let expected = if matches!(action, ProjectChange::DeletePipe) {
        "PIPE"
    } else {
        "BRAN"
    };
    ensure(
        el.element_type()? == expected,
        format!("expected {expected}"),
    )?;
    let owner = el.owner()?.ok_or_else(|| bad("missing parent"))?;
    ensure(
        owner.element_type()? == if expected == "PIPE" { "ZONE" } else { "PIPE" }
            && owner.refno().dbno() == target.dbno()
            && owner
                .member_refnos()?
                .iter()
                .filter(|x| **x == target)
                .count()
                == 1,
        "invalid parent or membership",
    )?;
    let mut changed = ChangeSet {
        target,
        owner: owner.refno(),
        action,
        removed: BTreeSet::new(),
        edges: BTreeSet::new(),
    };
    let selected = match changed.action {
        ProjectChange::DisconnectBranchEnd { head, expected_old } => {
            ensure(
                expected_old.is_valid() && el.get_ref(end(head))? == Some(expected_old),
                "unexpected old branch connection",
            )?;
            Some((target, head, expected_old))
        }
        _ => {
            let mut stack = vec![target];
            while let Some(id) = stack.pop() {
                ensure(
                    id.dbno() == target.dbno() && changed.removed.insert(id),
                    "cycle, duplicate or foreign child",
                )?;
                let obj = ctx.db_set.element(id);
                let ty = obj.element_type()?;
                ensure(
                    !matches!(
                        ty.as_str(),
                        "GROU"
                            | "GPITEM"
                            | "GPSET"
                            | "GPWL"
                            | "NOZZ"
                            | "EQUI"
                            | "ZONE"
                            | "WORL"
                            | "SITE"
                    ),
                    format!("unsupported owned noun {ty}"),
                )?;
                for child in obj.member_refnos()? {
                    let child_obj = ctx.db_set.element(child);
                    ensure(
                        child_obj.owner()?.is_some_and(|o| o.refno() == id),
                        "invalid child ownership",
                    )?;
                    if ty == "PIPE" {
                        ensure(
                            child_obj.element_type()? == "BRAN",
                            "PIPE contains a non-BRAN member",
                        )?;
                    }
                    stack.push(child);
                }
            }
            None
        }
    };
    use crate::write::integrity::{
        visit_connections,
        ConnectionAttribute::{Head, Reverse, Tail},
    };
    let mut branches = BTreeMap::new();
    let mut reverse = BTreeMap::new();
    ctx.visit_design_databases(&Published::new(), |_, reader, templates| {
        visit_connections(
            reader,
            templates,
            &[Head, Tail, Reverse],
            |id, attr, target| {
                match attr {
                    Head | Tail => branches
                        .entry(target)
                        .or_insert_with(Vec::new)
                        .push((id, attr == Head)),
                    Reverse => {
                        if reverse.insert(id, target).is_some() {
                            return Err(TransactionError::Integrity {
                                detail: "duplicate connection owner".into(),
                            });
                        }
                    }
                }
                Ok(())
            },
        )?;
        Ok(())
    })?;
    for (peer, ends) in &branches {
        for &(branch, head) in ends {
            let applies = selected.is_some_and(|(_, _, p)| p == *peer)
                || changed.removed.contains(&branch)
                || changed.removed.contains(peer);
            if !applies {
                continue;
            }
            ensure(
                ends.len() == 1 && reverse.get(peer) == Some(&branch),
                format!("one-way, unsupported or occupied connection {branch} -> {peer}"),
            )?;
            changed.edges.insert((branch, head, *peer));
        }
    }
    for (peer, branch) in reverse {
        if changed.removed.contains(&peer)
            || changed.removed.contains(&branch)
            || selected.is_some_and(|(_, _, p)| p == peer)
        {
            ensure(
                changed
                    .edges
                    .iter()
                    .any(|(b, _, p)| *p == peer && *b == branch),
                format!("unresolved CREF {peer} -> {branch}"),
            )?;
        }
    }
    if let Some(edge) = selected {
        ensure(
            changed.edges.len() == 1 && changed.edges.contains(&edge),
            "wrong endpoint identity",
        )?;
    }
    for n in changed.order() {
        ctx.validate_writable_single_extent(
            ctx.binding
                .bound_db(n)
                .ok_or_else(|| bad("unbound participant"))?,
        )?;
    }
    Ok(changed)
}

pub(super) fn stage_change(
    ctx: &ProjectContext,
    cfg: &ProjectOpenConfig,
    impact: &ChangeSet,
    file: PageFile,
    meta: &Value,
) -> Result<(StagedSession, Value)> {
    let mut templates = TemplateProvider::open(ctx.schema.template("DESI")?, None)?;
    let mut tx = ctx.open_transaction(file.path(), SessionSelector::Latest, &mut templates, cfg)?;
    let n = tx.dbno();
    let mut cleared = Vec::new();
    for &(branch, head, peer) in &impact.edges {
        for (id, name, old) in [(branch, end(head), peer), (peer, "CREF", branch)] {
            if id.dbno() != n || impact.removed.contains(&id) {
                continue;
            }
            ensure(
                tx.layout_of(id)? == StorageLayout::Wide
                    && tx.read_reference_attr(id, db1_hash(name))? == Some(old),
                format!("wrong connection on {id}.{name}"),
            )?;
            tx.set(id, name, "UNSET")?;
            cleared.push(json!({"refno":id.to_string(),"attribute":name,"old":old.to_string()}));
        }
    }
    if impact.target.dbno() == n && !impact.removed.is_empty() {
        for &id in &impact.removed {
            ensure(
                tx.layout_of(id)? == StorageLayout::Wide,
                format!("compact deletion refused at {id}"),
            )?;
        }
        tx.require_no_group_dependents(&impact.removed)?;
        tx.delete(impact.target)?;
    }
    let req = SessionRequest {
        user: string(meta, "user")?,
        comment: string(meta, "comment")?,
        clock: None,
    };
    let (staged, reminted) = tx.stage_guarded(&req, file, None)?;
    let spatial = staged.spatial();
    if !reminted.is_empty() || !spatial.skipped.is_empty() || !spatial.unreachable.is_empty() {
        staged.rollback()?;
        return Err(bad("incomplete spatial result or unexpected renumbering"));
    }
    let deleted = if n == impact.target.dbno() {
        refs(&impact.removed)
    } else {
        Vec::new()
    };
    let row = json!({"dbno":n,"previous":staged.previous().sesno,"written":staged.staged().sesno,
        "append_pages":staged.appended_pages().len(),"spatial_pages":spatial.pages.len(),
        "cleared":cleared,"removed":deleted});
    Ok((staged, row))
}

pub(super) fn order(plan: &Value) -> Result<Vec<u32>> {
    let impact = ChangeSet::decode(plan)?;
    let order = impact.order();
    let rows = plan["databases"]
        .as_array()
        .ok_or_else(|| bad("missing changes"))?;
    ensure(
        rows.len() == order.len() && plan["in_place"] == true,
        "invalid participants",
    )?;
    for (&n, row) in order.iter().zip(rows) {
        ensure(
            number(row, "dbno")? == n
                && number(row, "previous")?.checked_add(1) == Some(number(row, "written")?)
                && number(row, "append_pages")? > 0,
            "invalid planned session",
        )?;
        let removed = if n == impact.target.dbno() {
            refs(&impact.removed)
        } else {
            Vec::new()
        };
        let mut expected = Vec::new();
        for &(b, h, p) in &impact.edges {
            for (id, key, old) in [(b, end(h), p), (p, "CREF", b)] {
                if id.dbno() == n && !impact.removed.contains(&id) {
                    expected.push(
                        json!({"refno":id.to_string(),"attribute":key,"old":old.to_string()}),
                    );
                }
            }
        }
        ensure(
            row["removed"] == json!(removed) && row["cleared"] == json!(expected),
            "receipt disagrees with intended change",
        )?;
    }
    Ok(order)
}

pub(super) fn load(path: &Path) -> Result<Value> {
    let bytes = fs::read(path)?;
    let name = format!("change-{}.json", storage::hex(&bytes));
    ensure(
        path.file_name() == Some(name.as_ref()),
        "changed or renamed project plan",
    )?;
    let data: Value = crate::write::parse_recovery_json(&bytes).map_err(bad)?;
    ensure(
        data["format"] == FORMAT
            && path
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                == Some(string(&data, "operation_id")?),
        "project plan identity mismatch",
    )?;
    let meta = &data["session"];
    ensure(
        session(string(meta, "user")?, string(meta, "comment")?)? == *meta,
        "invalid session",
    )?;
    order(&data)?;
    Ok(data)
}

impl ProjectContext {
    /// Produce an immutable change plan. The live project is never staged here.
    pub fn preview_project_change(
        cfg: &ProjectOpenConfig,
        target: &DesignTarget,
        action: ProjectChange,
        state: &Path,
    ) -> Result<Value> {
        ensure(cfg.roots.len()==1 && cfg.load_dictionary && cfg.peer_policy==PeerWritePolicy::RequireBoth &&
            cfg.on_clash==OnClash::Refuse && cfg.base_sesno.is_none() && matches!(cfg.spatial,SpatialPolicy::Require),
            "one latest MDB root, dictionary, reciprocal writes and spatial validation are required")?;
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
        let impact = discover_change(&ctx, id, action)?;
        let op = storage::operation_id();
        let dir = storage::state_dir(&state).map_err(bad)?.join(&op);
        fs::create_dir(&dir)?;
        let meta = session("e3dio", "explicit project change")?;
        let mut rows = Vec::new();
        let mut total = 0u64;
        for n in impact.order() {
            let input = snap.design(n)?;
            let path = dir.join(format!("preview-{n}.db"));
            let bytes = input.handle().metadata()?.len();
            total = total
                .checked_add(bytes)
                .ok_or_else(|| bad("size overflow"))?;
            storage::space(&dir, bytes.saturating_add(1024 * 1024)).map_err(bad)?;
            storage::publish_copy(
                &input.path,
                input.handle(),
                &path,
                &input.fingerprint()?,
                false,
            )
            .map_err(bad)?;
            let result = (|| -> Result<Value> {
                let (staged, row) =
                    stage_change(&ctx, &cfg, &impact, PageFile::guarded(&path)?, &meta)?;
                let expected = storage::projected(&staged).map_err(bad)?;
                let (_, file) = staged.commit_locked()?;
                ensure(
                    storage::fingerprint(&path, file.handle()).map_err(bad)?["sha256"]
                        == expected["sha256"],
                    "preview mismatch",
                )?;
                Ok(row)
            })();
            fs::remove_file(&path)?;
            rows.push(result?);
        }
        snap.check_tree(root)?;
        let mut plan = json!({"format":FORMAT,"operation_id":op,"root":root,"project":cfg.project,"mdb":cfg.mdb,"schema":cfg.schema,
            "target":id.to_string(),"impact":impact.intent(),"session":meta,"in_place":true,"databases":rows,"backup_bytes":total,
            "copy_bytes":snap.bytes,"identities":snap.identities()?,"dependencies":snap.manifest});
        order(&plan)?;
        let bytes = serde_json::to_vec_pretty(&plan).map_err(bad)?;
        let path = dir.join(format!("change-{}.json", storage::hex(&bytes)));
        storage::write_new(&path, &bytes).map_err(bad)?;
        plan["plan"] = json!(path);
        plan["status"] = json!("previewed");
        plan.as_object_mut().unwrap().remove("dependencies");
        Ok(plan)
    }

    /// Commit the exact, revalidated plan, with a backup per participant.
    pub fn commit_project_change(root: &Path, plan: &Path) -> Result<Value> {
        persistence::execute_change(root, plan, None)
    }
    /// Publish to a new project without writing any source file.
    pub fn export_project_change_copy(
        root: &Path,
        plan: &Path,
        destination: &Path,
    ) -> Result<Value> {
        persistence::execute_change(root, plan, Some(destination))
    }
}

/// Verify the immutable receipt, backup bytes, publication prefix and both
/// sides of every endpoint. Do not open any path taken directly from a log.
pub fn verify_project_change(root: &Path, journal: &Path, schema: &Path) -> Result<Value> {
    verify_guarded_project(root, journal, schema, FORMAT)
}

pub(super) fn verify_guarded_project(
    root: &Path,
    journal: &Path,
    schema: &Path,
    format: &str,
) -> Result<Value> {
    let connection = format == connection::FORMAT;
    let root = checked(root)?;
    let schema = checked(schema)?;
    let journal = checked(journal)?;
    let dir = journal
        .parent()
        .ok_or_else(|| bad("missing state directory"))?;
    ensure(
        !restore::within(dir, &root) && !restore::within(dir, &schema),
        "overlapping state directory",
    )?;
    let _guard = storage::reader(&journal).map_err(bad)?;
    let records = storage::read_log(&journal).map_err(bad)?;
    let first = &records[0];
    let begin = &first["data"];
    ensure(
        first["phase"] == "project_prepared" && begin["format"] == format,
        format!("not a {format} journal"),
    )?;
    let digest = string(begin, "plan_sha256")?;
    ensure(
        digest.len() == 64 && digest.bytes().all(|v| v.is_ascii_hexdigit()),
        "invalid plan digest",
    )?;
    let prefix = if connection { "connection" } else { "change" };
    let receipt = checked(&dir.join(format!("{prefix}-{digest}.json")))?;
    let _pin = storage::reader(&receipt).map_err(bad)?;
    let (plan, wanted, impact) = if connection {
        let plan = connection::load(&receipt)?;
        let wanted = connection::order(&plan)?;
        ensure(
            journal == dir.join("journal.jsonl")
                && begin["action"] == plan["action"]
                && begin["readback"] == plan["readback"],
            "wrong managed connection receipt",
        )?;
        (plan, wanted, None)
    } else {
        let plan = load(&receipt)?;
        let wanted = order(&plan)?;
        let impact = ChangeSet::decode(&plan)?;
        (plan, wanted, Some(impact))
    };
    let copy = begin["copy"]
        .as_bool()
        .ok_or_else(|| bad("missing copy mode"))?;
    ensure(
        [
            "operation_id",
            "target",
            "project",
            "mdb",
            "session",
            "impact",
        ]
        .iter()
        .all(|&k| begin[k] == plan[k])
            && begin["changes"] == plan["databases"]
            && begin["schema"] == plan["dependencies"]["schema"]
            && begin["dependencies_sha256"]
                == storage::hex(&serde_json::to_vec(&plan["dependencies"]).map_err(bad)?),
        "journal does not match original intent",
    )?;
    ensure(
        if copy {
            begin["destination"].is_string()
        } else {
            begin["destination"].is_null() && begin["root"] == plan["root"]
        },
        "invalid destination",
    )?;
    let n = wanted.len();
    let originals = begin["databases"]
        .as_array()
        .ok_or_else(|| bad("missing participants"))?;
    ensure(n == originals.len(), "participant mismatch")?;
    if connection {
        let total = originals.iter().try_fold(0u64, |sum, row| {
            let source = &row["source"];
            let id = number(row, "dbno")?.to_string();
            ensure(
                string(&begin["design_ids"], &id)? == string(source, "file_id")?,
                "wrong participant file identity",
            )?;
            sum.checked_add(
                source["bytes"]
                    .as_u64()
                    .ok_or_else(|| bad("missing backup length"))?,
            )
            .ok_or_else(|| bad("backup size overflow"))
        })?;
        ensure(plan["backup_bytes"] == total, "wrong backup length")?;
        if !copy {
            ensure(
                begin["design_ids"] == plan["identities"]
                    && begin["catalogue_inputs"] == plan["catalogue_inputs"],
                "wrong frozen design or catalogue identities",
            )?;
        }
    }
    // file_id is stable when a staged directory is renamed on the same
    // volume. A byte-equivalent database in another project is not evidence.
    let original_root = Path::new(string(begin, "root")?);
    let progress = recovery::phases(&records, &wanted, copy)?;
    let finalised = progress.finalised;
    let expected_root = if copy && finalised {
        Path::new(string(begin, "destination")?)
    } else {
        original_root
    };
    ensure(
        root == expected_root
            || (copy && !finalised && root == Path::new(string(begin, "destination")?)),
        "journal belongs to another project",
    )?;
    if copy {
        ensure(
            plan["root"] != begin["root"] && plan["root"] != begin["destination"],
            "copy intent aliases source",
        )?;
    }
    let mut files = Vec::new();
    let publication =
        recovery::participants(&root, &journal, &progress, &plan, &wanted, &mut files)?;
    if progress.backed_up {
        let pack = SchemaPack::open(&schema)?;
        ensure(
            pack.version().id == "e3d31",
            "unqualified schema for recovery",
        )?;
        let schema_reader = storage::reader(&schema.join("binaries/desvir.dat")).map_err(bad)?;
        files.push(schema_reader);
        ensure(
            begin["schema"]["DESI"] == hash(&schema.join("binaries/desvir.dat"))?,
            "wrong recovery schema",
        )?;
        match &impact {
            Some(change) => change.check_old_identity(dir, &schema)?,
            None => connection::check_old(&plan, dir, &schema)?,
        }
    }
    let incomplete = publication.incomplete(finalised);
    let status = if let Some((state, _)) = incomplete {
        state
    } else {
        let cfg = ProjectOpenConfig::new(
            vec![root.clone()],
            string(&plan, "project")?,
            string(&plan, "mdb")?,
            schema,
        );
        let check = Snapshot::open(&cfg, None)?;
        let mut dependencies = plan["dependencies"].clone();
        for (entry, current) in originals.iter().zip(&publication.databases) {
            let rel = string(entry, "relative")?;
            dependencies["files"][rel] =
                json!({"bytes":current["bytes"],"sha256":current["sha256"]});
        }
        ensure(
            check.manifest == dependencies,
            "project content or schema differs",
        )?;
        let ctx = ProjectContext::open(&cfg)?;
        for (i, &dbno) in wanted.iter().enumerate() {
            ensure(
                check.relative(dbno)? == Path::new(string(&originals[i], "relative")?),
                "incorrect MDB binding",
            )?;
        }
        match impact {
            Some(change) => change.validate(&ctx)?,
            None => {
                check.check_catalogues(&ctx, &root, &plan, copy)?;
                ensure(
                    check.identities()? == begin["design_ids"]
                        && check.catalogue_inputs(&ctx, &root)? == begin["catalogue_inputs"],
                    "published design or catalogue identity changed",
                )?;
                connection::validate(&ctx, &plan)?;
            }
        }
        "verified"
    };
    Ok(
        json!({"status":status,"journal_format":format,"operation_id":begin["operation_id"],
        "databases":publication.databases,"impact":plan["impact"],"finalised":finalised,
        "reason":incomplete.map(|(_, reason)|reason),"replay_allowed":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt() -> Value {
        let mut batch = ChangeSet {
            target: RefNo::new(24384, 26732),
            owner: RefNo::new(24384, 26731),
            action: ProjectChange::DisconnectBranchEnd {
                head: true,
                expected_old: RefNo::new(24381, 57710),
            },
            removed: BTreeSet::new(),
            edges: BTreeSet::new(),
        };
        batch
            .edges
            .insert((batch.target, true, RefNo::new(24381, 57710)));
        json!({"format":"project/4","target":batch.target.to_string(),"in_place":true,
        "impact":batch.intent(),"databases":[
            {"dbno":8000,"previous":1215,"written":1216,"append_pages":1,"cleared":[{"refno":"24384/26732","attribute":"HREF","old":"24381/57710"}],"removed":[]},
            {"dbno":7997,"previous":524,"written":525,"append_pages":2,"cleared":[{"refno":"24381/57710","attribute":"CREF","old":"24384/26732"}],"removed":[]}
        ]})
    }

    #[test]
    fn project_change_order_requires_both_ends_and_the_original_peer() {
        let initial = receipt();
        assert_eq!(order(&initial).unwrap(), vec![8000, 7997]);
        for (pointer, value) in [
            ("/impact/action/expected_old", json!("24381/100")),
            ("/impact/action/end", json!("tail")),
            ("/impact/connections/0/attribute", json!("TREF")),
            ("/impact/connections/0/peer", json!("24381/10")),
            ("/impact/removed", json!(["24384/26732"])),
            ("/databases/1/dbno", json!(8000)),
            ("/databases/0/cleared", json!([])),
            ("/databases/1/cleared/0/refno", json!("24381/100")),
            ("/databases/0/append_pages", json!(0)),
            ("/databases/0/written", json!(1217)),
        ] {
            let mut wrong = initial.clone();
            *wrong.pointer_mut(pointer).unwrap() = value;
            assert!(order(&wrong).is_err(), "{pointer}");
        }
        let mut incomplete = initial.clone();
        incomplete["databases"].as_array_mut().unwrap().pop();
        assert!(order(&incomplete).is_err());
        let mut reverse = initial;
        reverse["databases"].as_array_mut().unwrap().reverse();
        assert!(order(&reverse).is_err());
    }
}
