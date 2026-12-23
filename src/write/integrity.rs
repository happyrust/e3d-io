//! Invariants that apply to business batches. Raw RecordDraft import and
//! dedicated connection operations use their own qualification rules.
use super::transaction::{Transaction, TransactionError};
use super::ElementWrite;
use crate::record::template::TemplateProvider;
use crate::{ReadOnlyEngine, RefNo};
use e3d_attlib::db1_hash;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct BatchChecks {
    pub(super) managed: bool,
    pub(super) direct: bool,
    topology: bool,
    prior_topology: bool,
    added: Option<Vec<(RefNo, bool)>>,
    watched: BTreeSet<RefNo>,
    arrays: BTreeSet<RefNo>,
    design_files: BTreeMap<u32, DesignFile>,
    ambiguous: BTreeSet<u32>,
    // A list of manually bound peers cannot prove that all declarations
    // in the MDB have been accounted for.
    project: bool,
    gaps: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConnectionAttribute {
    Head,
    Tail,
    Reverse,
}

impl ConnectionAttribute {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Head => "HREF",
            Self::Tail => "TREF",
            Self::Reverse => "CREF",
        }
    }
}

/// Read live references from one database snapshot, independent of reverse tables.
pub(super) fn visit_connections(
    db: &mut ReadOnlyEngine,
    templates: &mut TemplateProvider,
    attributes: &[ConnectionAttribute],
    mut visit: impl FnMut(RefNo, ConnectionAttribute, RefNo) -> Result<(), TransactionError>,
) -> Result<(), TransactionError> {
    use crate::engine::ScanTier;
    use ConnectionAttribute::{Head, Reverse, Tail};

    let mut candidates = Vec::new();
    let branches = attributes.contains(&Head) || attributes.contains(&Tail);
    let peers = attributes.contains(&Reverse);
    for entry in db.scan_elements(ScanTier::Header)? {
        let h = entry?;
        let branch = h.noun_hash == db1_hash("BRAN");
        if (branches && branch)
            || (peers && (h.noun_hash == db1_hash("NOZZ") || h.noun_hash == db1_hash("TEE")))
        {
            candidates.push((h.refno, branch));
        }
    }
    for (source, branch) in candidates {
        let v = db
            .find_element(source)?
            .ok_or(TransactionError::NotFound { refno: source })?;
        let parsed =
            crate::record::element::ParsedElement::parse_as(&v.raw_bytes, db.text_format())
                .map_err(|detail| TransactionError::Parse {
                    refno: source,
                    detail,
                })?;
        let template =
            templates
                .template_for(parsed.noun_hash)?
                .ok_or(TransactionError::NoTemplate {
                    noun: parsed.noun_hash,
                })?;
        for &attr in attributes {
            if !matches!((branch, attr), (true, Head | Tail) | (false, Reverse)) {
                continue;
            }
            let key = attr.name();
            let link =
                super::attr::checked_reference(&parsed, template, db1_hash(key)).map_err(|e| {
                    violation(format!(
                        "cannot verify connected object {source}.{key}: {e}"
                    ))
                })?;
            if let Some(target) = link {
                visit(source, attr, target)?;
            }
        }
    }
    Ok(())
}

pub(super) fn check_incoming_connections(
    db: &mut ReadOnlyEngine,
    templates: &mut TemplateProvider,
    targets: &BTreeSet<RefNo>,
    branches: &BTreeSet<RefNo>,
    allowed_branch: Option<RefNo>,
) -> Result<(), TransactionError> {
    use ConnectionAttribute::{Head, Reverse, Tail};
    let attrs: &[_] = match (targets.is_empty(), branches.is_empty()) {
        (true, true) => return Ok(()),
        (true, false) => &[Reverse],
        (false, true) => &[Head, Tail],
        (false, false) => &[Head, Tail, Reverse],
    };
    visit_connections(db, templates, attrs, |source, attr, target| {
        let occupied = match attr {
            Reverse => branches.contains(&target),
            Head | Tail => Some(source) != allowed_branch && targets.contains(&target),
        };
        if occupied {
            return Err(violation(format!(
                "connected object {target} has an incoming {source}.{}; use an explicit project change",
                attr.name()
            )));
        }
        Ok(())
    })
}

fn violation(detail: impl Into<String>) -> TransactionError {
    TransactionError::Integrity {
        detail: detail.into(),
    }
}

fn is_endpoint(noun: u32, attr: u32) -> bool {
    (noun == db1_hash("BRAN") && (attr == db1_hash("HREF") || attr == db1_hash("TREF")))
        || ((noun == db1_hash("NOZZ") || noun == db1_hash("TEE")) && attr == db1_hash("CREF"))
}

fn file_identity(file: &std::fs::File) -> Result<String, TransactionError> {
    super::equipment::storage::file_id(file).map_err(|e| violation(e.to_string()))
}

/// All declared design databases contribute to inbound-reference checks.
/// Keep declaration errors separate from missing non-design catalogues.
pub(super) fn design_gaps(binding: &crate::mdb::MdbBinding) -> BTreeSet<String> {
    let mut gaps = BTreeSet::new();
    if !binding.declaration_complete {
        gaps.insert("incomplete MDB declaration".into());
    }
    let mut declared = BTreeSet::new();
    for db in &binding.databases {
        let n = db.declared.dbno;
        if !declared.insert(n) {
            gaps.insert(format!("duplicate database {n}"));
        }
        match (db.declared.styp, &db.path) {
            (None, _) => {
                gaps.insert(format!("unknown database type {n}"));
            }
            (Some(crate::mdb::DESI_STYP), None) => {
                gaps.insert(format!("missing DESI {n}"));
            }
            _ => {}
        }
    }
    gaps
}

#[derive(Clone)]
pub(super) struct DesignFile {
    path: PathBuf,
    identity: Result<String, String>,
}

fn confirm_reader(guard: &std::fs::File, db: &mut ReadOnlyEngine) -> Result<(), TransactionError> {
    if file_identity(guard)? != file_identity(db.pages_mut().reader().primary_file())? {
        return Err(violation("database identity changed while opening"));
    }
    Ok(())
}

impl DesignFile {
    pub(super) fn matches_path(&self, path: &Path) -> bool {
        self.path == path
    }

    pub(super) fn new(path: &Path) -> Self {
        use super::equipment::storage;
        let identity = storage::checked(path)
            .and_then(|p| storage::file_id(&std::fs::File::open(p)?))
            .map_err(|e| e.to_string());
        Self {
            path: path.to_owned(),
            identity,
        }
    }

    fn confirm(&self, n: u32, db: &mut ReadOnlyEngine) -> Result<(), TransactionError> {
        let identity = self
            .identity
            .as_ref()
            .map_err(|e| violation(format!("cannot verify DESI {n} in MDB: {e}")))?;
        if db.descriptor().db_mark != n
            || db.descriptor().ext_no != 1
            || db.extent_paths().len() != 1
            || db.descriptor().db_type_name().as_deref() != Some("DESI")
            || file_identity(db.pages_mut().reader().primary_file())? != *identity
        {
            return Err(violation(format!(
                "invalid design database binding or identity for DESI {n}"
            )));
        }
        Ok(())
    }

    pub(super) fn open_unlocked(&self, n: u32) -> Result<ReadOnlyEngine, TransactionError> {
        self.open_for_scan(n, None)
    }

    pub(super) fn open_for_scan(
        &self,
        n: u32,
        published: Option<(&std::fs::File, &super::equipment::storage::PendingMarker)>,
    ) -> Result<ReadOnlyEngine, TransactionError> {
        use super::equipment::storage;
        let invalid = |e: String| violation(format!("cannot check DESI {n} in MDB: {e}"));
        let path = storage::checked(&self.path).map_err(|e| invalid(e.to_string()))?;
        match published {
            Some((_, marker)) => marker.confirm(&path).map_err(|e| invalid(e.to_string()))?,
            None => super::pages::ensure_no_pending(&path).map_err(|e| invalid(e.to_string()))?,
        }
        super::pages::ensure_single_extent(&path).map_err(|e| invalid(e.to_string()))?;
        let mut db = ReadOnlyEngine::open(&path).map_err(|e| invalid(e.to_string()))?;
        self.confirm(n, &mut db)?;
        if let Some((file, _)) = published {
            confirm_reader(file, &mut db)?;
        }
        Ok(db)
    }

    pub(super) fn open_participant(
        &self,
        n: u32,
        guard: &std::fs::File,
    ) -> Result<ReadOnlyEngine, TransactionError> {
        let mut db = self.open_unlocked(n)?;
        confirm_reader(guard, &mut db)?;
        Ok(db)
    }

    pub(super) fn open(&self, n: u32) -> Result<(ReadOnlyEngine, std::fs::File), TransactionError> {
        use super::equipment::storage;
        let invalid = |e: String| violation(format!("cannot check DESI {n} in MDB: {e}"));
        let path = storage::checked(&self.path).map_err(|e| invalid(e.to_string()))?;
        let guard = storage::reader(&path).map_err(|e| invalid(e.to_string()))?;
        Ok((self.open_participant(n, &guard)?, guard))
    }
}

impl BatchChecks {
    pub(super) fn mount(&mut self, dbno: u32, path: &Path) {
        self.bind_design(dbno, DesignFile::new(path));
    }

    pub(super) fn bind_design(&mut self, dbno: u32, input: DesignFile) {
        if self.design_files.insert(dbno, input).is_some() {
            self.ambiguous.insert(dbno);
            self.gaps.insert(format!("duplicate DESI {dbno}"));
        }
    }

    pub(super) fn bind_project(&mut self, binding: &crate::mdb::MdbBinding) {
        self.project = true;
        self.gaps.extend(design_gaps(binding));
        for (n, path) in binding.design_databases() {
            self.mount(n, path);
        }
    }

    fn require_project(&self, own: u32) -> Result<(), TransactionError> {
        if !self.project || !self.design_files.contains_key(&own) || !self.gaps.is_empty() {
            let reason = self.gaps.iter().cloned().collect::<Vec<_>>().join(", ");
            return Err(violation(format!("checking inbound MDSYSF and connected objects requires a complete MDB for DESI {own}; use project-apply with all design databases. {reason}")));
        }
        Ok(())
    }

    pub(super) fn begin_instruction(&mut self) {
        self.prior_topology = self.topology;
        self.added = Some(Vec::new());
    }

    pub(super) fn finish_instruction(&mut self, accepted: bool) {
        let added = self.added.take().expect("instruction in progress");
        if !accepted {
            self.topology = self.prior_topology;
            for (id, array) in added {
                if array {
                    self.arrays.remove(&id);
                } else {
                    self.watched.remove(&id);
                }
            }
        }
    }

    pub(super) fn topology_change(&mut self) {
        self.topology = true;
    }

    pub(super) fn watch(&mut self, id: RefNo) {
        if self.watched.insert(id) {
            if let Some(added) = &mut self.added {
                added.push((id, false));
            }
        }
    }

    pub(super) fn array(&mut self, id: RefNo) {
        if self.arrays.insert(id) {
            if let Some(added) = &mut self.added {
                added.push((id, true));
            }
        }
    }

    /// A normal merge can combine disjoint edits, but may not invalidate
    /// the topology walk performed against the original session.
    pub(super) fn confirm_standing(
        &self,
        base: &mut ReadOnlyEngine,
        latest: &mut ReadOnlyEngine,
    ) -> Result<(), TransactionError> {
        for &id in &self.watched {
            let Some(old) = base.find_element(id)? else {
                continue;
            };
            let valid = latest
                .find_element(id)?
                .is_some_and(|current| current.raw_bytes == old.raw_bytes);
            if !valid {
                return Err(violation(format!("connected object or owner {id} changed since the batch base; reopen and validate again")));
            }
        }
        Ok(())
    }

    /// Do not let deleting a system group leave existing MDSYSF entries
    /// in this database. The reverse table is keyed by target RefNo.
    fn validate_target_removals(
        &self,
        db: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        edits: &[ElementWrite],
    ) -> Result<(), TransactionError> {
        if !self.managed {
            return Ok(());
        }
        let hash = db1_hash("MDSYSF");
        let mut removed = BTreeSet::new();
        for edit in edits {
            if let ElementWrite::Delete(id) = edit {
                if db
                    .find_element(*id)?
                    .is_some_and(|v| v.header().noun_hash == db1_hash("SYSGRP"))
                {
                    removed.insert(*id);
                }
            }
        }
        if removed.is_empty() {
            return Ok(());
        }
        let affected: BTreeMap<_, _> = edits
            .iter()
            .map(|edit| match edit {
                ElementWrite::Delete(id) => (*id, None),
                ElementWrite::Insert(draft) | ElementWrite::Update(draft) => {
                    (draft.refno, Some(draft))
                }
            })
            .collect();
        for target in removed {
            for source in db.referrers_of(hash, target)? {
                let still_points = match affected.get(&source) {
                    Some(None) => false,
                    Some(Some(draft)) => {
                        let tmpl = templates.template_for(draft.noun_hash)?.ok_or(
                            TransactionError::NoTemplate {
                                noun: draft.noun_hash,
                            },
                        )?;
                        super::reverse::reference_array(draft, tmpl, hash)
                            .unwrap_or_default()
                            .contains(&target)
                    }
                    None => true,
                };
                if still_points {
                    return Err(violation(format!(
                        "MDSYSF on {source} still refers to deleted SYSGRP {target}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// A blank CREF does not rule out an inbound BRAN reference. Hold the
    /// checked files until the staged writer publishes or rolls back.
    fn protect_inbound(
        &self,
        current: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        edits: &[ElementWrite],
    ) -> Result<Vec<std::fs::File>, TransactionError> {
        if !self.managed {
            return Ok(Vec::new());
        }
        let mut groups = BTreeSet::new();
        let mut targets = BTreeSet::new();
        let mut branches = BTreeSet::new();
        for &id in &self.watched {
            if let Some(v) = current.find_element(id)? {
                let noun = v.header().noun_hash;
                if noun == db1_hash("NOZZ") || noun == db1_hash("TEE") {
                    targets.insert(id);
                }
                if noun == db1_hash("BRAN") {
                    branches.insert(id);
                }
            }
        }
        // Inspect the final deletion set, including descendants of a
        // parent and objects moved between parents in this same batch.
        let mut destructive = false;
        for edit in edits {
            let ElementWrite::Delete(id) = edit else {
                continue;
            };
            let Some(v) = current.find_element(*id)? else {
                continue;
            };
            let noun = v.header().noun_hash;
            if noun == db1_hash("SYSGRP") {
                groups.insert(*id);
            } else if noun == db1_hash("BRAN") {
                branches.insert(*id);
            } else if noun == db1_hash("NOZZ") || noun == db1_hash("TEE") {
                targets.insert(*id);
            } else {
                continue;
            }
            destructive = true;
        }
        if targets.is_empty() && branches.is_empty() && groups.is_empty() {
            return Ok(Vec::new());
        }
        let mut guards = Vec::new();
        let mut check = |db: &mut ReadOnlyEngine, local: bool| -> Result<(), TransactionError> {
            if !local {
                for &id in &groups {
                    if let Some(source) =
                        db.referrers_of(db1_hash("MDSYSF"), id)?.into_iter().next()
                    {
                        return Err(violation(format!(
                            "MDSYSF on {source} still refers to deleted SYSGRP {id}"
                        )));
                    }
                }
            }
            if targets.is_empty() && branches.is_empty() {
                return Ok(());
            }
            check_incoming_connections(db, templates, &targets, &branches, None)
        };
        let own = current.descriptor().db_mark;
        check(current, true)?;
        for (&n, input) in &self.design_files {
            if n == own {
                input.confirm(n, current)?;
                continue;
            }
            let (mut db, guard) = input.open(n)?;
            check(&mut db, false)?;
            guards.push(guard);
        }
        // Surface a known dangling edge first, even if another MDB member
        // is unavailable. Never infer absence from an incomplete scan.
        // A nozzle or tee can have an incoming BRAN even if its CREF
        // is empty. Local, unlinked BRAN attribute edits do not themselves
        // remove a target or transfer ownership.
        if destructive || self.topology || !targets.is_empty() {
            self.require_project(own)?;
        }
        Ok(guards)
    }

    /// Use the actual post-merge array and final RefNos. References removed
    /// again by the same batch do not become edges in the published view.
    pub(super) fn check_arrays(
        &self,
        db: &mut ReadOnlyEngine,
        templates: &mut TemplateProvider,
        edits: &[ElementWrite],
        reminted: &[(RefNo, RefNo)],
    ) -> Result<Vec<std::fs::File>, TransactionError> {
        self.validate_target_removals(db, templates, edits)?;
        let mut guards = self.protect_inbound(db, templates, edits)?;
        if self.arrays.is_empty() {
            return Ok(guards);
        }
        let mut changes = BTreeMap::new();
        for edit in edits {
            match edit {
                ElementWrite::Delete(id) => {
                    changes.insert(*id, None);
                }
                ElementWrite::Insert(d) | ElementWrite::Update(d) => {
                    changes.insert(d.refno, Some(d));
                }
            }
        }
        let mut external = BTreeMap::new();
        for original in &self.arrays {
            let source = reminted
                .iter()
                .find_map(|(old, new)| (old == original).then_some(*new))
                .unwrap_or(*original);
            let Some(Some(record)) = changes.get(&source) else {
                continue;
            };
            let template =
                templates
                    .template_for(record.noun_hash)?
                    .ok_or(TransactionError::NoTemplate {
                        noun: record.noun_hash,
                    })?;
            let targets = super::reverse::reference_array(record, template, db1_hash("MDSYSF"))
                .unwrap_or_default();
            for target in targets {
                let invalid = |reason: &str| {
                    violation(format!(
                        "MDSYSF on {source}: target {target} {reason}; expected a visible SYSGRP"
                    ))
                };
                let noun = if target.dbno() == db.descriptor().db_mark {
                    match changes.get(&target) {
                        Some(Some(d)) => d.noun_hash,
                        Some(None) => return Err(invalid("was deleted in this batch")),
                        None => {
                            db.find_element(target)?
                                .ok_or_else(|| invalid("does not exist"))?
                                .header()
                                .noun_hash
                        }
                    }
                } else {
                    let n = target.dbno();
                    if self.ambiguous.contains(&n) {
                        return Err(invalid("is ambiguously bound"));
                    }
                    let input = self
                        .design_files
                        .get(&n)
                        .ok_or_else(|| invalid("is not in a bound design database"))?;
                    if let std::collections::btree_map::Entry::Vacant(slot) = external.entry(n) {
                        let (reader, guard) = input.open(n).map_err(|e| invalid(&e.to_string()))?;
                        guards.push(guard);
                        slot.insert(reader);
                    }
                    external
                        .get_mut(&n)
                        .expect("opened above")
                        .find_element(target)?
                        .ok_or_else(|| invalid("is not indexed"))?
                        .header()
                        .noun_hash
                };
                if noun != db1_hash("SYSGRP") {
                    return Err(invalid("has an illegal noun"));
                }
            }
        }
        Ok(guards)
    }
}

/// Check the proposed value before mutating a draft. A caller can
/// continue using a Transaction after an individual operation was refused.
pub(super) fn qualify_attr(
    tx: &mut Transaction<'_>,
    id: RefNo,
    attr: &super::batch::AttrInput,
) -> Result<(), String> {
    let hash = db1_hash(&attr.name);
    if hash != db1_hash("MDSYSF")
        && ![db1_hash("HREF"), db1_hash("TREF"), db1_hash("CREF")].contains(&hash)
    {
        return Ok(());
    }
    let value = tx
        .parse_attr_value(id, &attr.name, &attr.text)
        .map_err(|e| e.to_string())?;
    qualify_value(tx, id, &attr.name, &value)
}

pub(super) fn independent_attribute(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "DESC" | "PURP" | "FUNC" | "NUMB" | "BUIL"
    )
}

pub(super) fn metadata_only(name: &str) -> bool {
    independent_attribute(name) || name.eq_ignore_ascii_case("NAME")
}

/// MDSYSF targets are qualified separately after merge. Assigning system
/// membership cannot move a nozzle or sever a pipe connection.
pub(super) fn touches_geometry(name: &str) -> bool {
    !metadata_only(name) && !name.eq_ignore_ascii_case("MDSYSF")
}

pub(super) fn qualify_value(
    tx: &mut Transaction<'_>,
    id: RefNo,
    name: &str,
    value: &crate::record::descriptor::DescriptorValue,
) -> Result<(), String> {
    use crate::record::descriptor::{DescriptorValue, UNSET_SENTINELS};
    const NULL_REFERENCE: RefNo = RefNo::new(0, 0);
    let hash = db1_hash(name);
    if hash == db1_hash("MDSYSF") {
        match value {
            DescriptorValue::RefNoArray(refs) => {
                if let Some(r) = refs.iter().find(|&&r| {
                    r != NULL_REFERENCE && (!r.is_valid() || UNSET_SENTINELS.contains(&r.word0))
                }) {
                    return Err(format!("MDSYSF on {id}: invalid reference {r}"));
                }
            }
            DescriptorValue::Unset => {}
            _ => return Err(format!("MDSYSF on {id}: expected a reference array")),
        }
        tx.batch_checks.array(id);
    } else if [db1_hash("HREF"), db1_hash("TREF"), db1_hash("CREF")].contains(&hash)
        && is_endpoint(tx.noun_of(id).map_err(|e| e.to_string())?, hash)
    {
        // protect() has already refused live endpoints. Null -> null
        // does not create an edge or change the topology of an empty BRAN.
        if !matches!(
            value,
            DescriptorValue::Unset | DescriptorValue::RefNo(NULL_REFERENCE)
        ) {
            return Err(format!(
                "connected endpoint {id}.{name} requires a dedicated project operation"
            ));
        }
    }
    Ok(())
}

/// Follow ownership only. GROU members are references, not descendants.
/// A geometry change on an individual fitting affects its enclosing BRAN.
pub(super) fn protect(tx: &mut Transaction<'_>, id: RefNo) -> Result<(), String> {
    let mut stack = vec![id];
    let mut seen = BTreeSet::new();
    let owner = tx.owner_of(id).map_err(|e| e.to_string())?;
    if let Some(parent) = owner.filter(|p| p.is_valid() && *p != id && p.dbno() == id.dbno()) {
        if tx.contains(parent).map_err(|e| e.to_string())?
            && tx.noun_of(parent).map_err(|e| e.to_string())? == db1_hash("BRAN")
        {
            tx.batch_checks.watch(parent);
            ensure_unlinked(tx, parent, db1_hash("BRAN"))?;
        }
    }
    while let Some(current) = stack.pop() {
        if !seen.insert(current) {
            return Err(format!("cycle or duplicate ownership at {current}"));
        }
        let noun = tx.noun_of(current).map_err(|e| e.to_string())?;
        if [
            "WORL", "SITE", "ZONE", "PIPE", "BRAN", "EQUI", "SUBE", "NOZZ", "TEE",
        ]
        .iter()
        .any(|name| db1_hash(name) == noun)
        {
            tx.batch_checks.watch(current);
            ensure_unlinked(tx, current, noun)?;
            if noun != db1_hash("NOZZ") && noun != db1_hash("TEE") {
                stack.extend(tx.members_after_batch(current).map_err(|e| e.to_string())?);
            }
        }
    }
    Ok(())
}
fn ensure_unlinked(tx: &mut Transaction<'_>, id: RefNo, noun: u32) -> Result<(), String> {
    for attr in ["HREF", "TREF", "CREF"] {
        let hash = db1_hash(attr);
        if is_endpoint(noun, hash)
            && tx
                .read_reference_attr(id, hash)
                .map_err(|e| e.to_string())?
                .is_some()
        {
            return Err(if noun == db1_hash("NOZZ") {
                format!("connected nozzle {id} requires a project-move-preview")
            } else {
                format!("connected endpoint {id}.{attr} requires an explicit project operation")
            });
        }
    }
    Ok(())
}
