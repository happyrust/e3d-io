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
    watched: BTreeSet<RefNo>,
    arrays: BTreeSet<RefNo>,
    design_files: BTreeMap<u32, PathBuf>,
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

impl BatchChecks {
    pub(super) fn mount(&mut self, dbno: u32, path: &Path) {
        self.design_files.insert(dbno, path.to_owned());
    }

    pub(super) fn watch(&mut self, id: RefNo) {
        self.watched.insert(id);
    }

    pub(super) fn array(&mut self, id: RefNo) {
        self.arrays.insert(id);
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
        use crate::engine::ScanTier;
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
        if !self.design_files.is_empty() {
            for edit in edits {
                let ElementWrite::Delete(id) = edit else {
                    continue;
                };
                if current
                    .find_element(*id)?
                    .is_some_and(|v| v.header().noun_hash == db1_hash("SYSGRP"))
                {
                    groups.insert(*id);
                }
            }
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
            let mut candidates = Vec::new();
            for entry in db.scan_elements(ScanTier::Header)? {
                let h = entry?;
                let branch = h.noun_hash == db1_hash("BRAN");
                let peer = h.noun_hash == db1_hash("NOZZ") || h.noun_hash == db1_hash("TEE");
                if (branch && !targets.is_empty()) || (peer && !branches.is_empty()) {
                    candidates.push((h.refno, branch));
                }
            }
            for (source, is_branch) in candidates {
                let v = db
                    .find_element(source)?
                    .ok_or(TransactionError::NotFound { refno: source })?;
                let parsed =
                    crate::record::element::ParsedElement::parse_as(&v.raw_bytes, db.text_format())
                        .map_err(|detail| TransactionError::Parse {
                            refno: source,
                            detail,
                        })?;
                let template = templates.template_for(parsed.noun_hash)?.ok_or(
                    TransactionError::NoTemplate {
                        noun: parsed.noun_hash,
                    },
                )?;
                let (keys, watched): (&[&str], _) = if is_branch {
                    (&["HREF", "TREF"], &targets)
                } else {
                    (&["CREF"], &branches)
                };
                for key in keys {
                    let link = super::attr::checked_reference(&parsed, template, db1_hash(key))
                        .map_err(|e| {
                            violation(format!(
                                "cannot verify connected object {source}.{key}: {e}"
                            ))
                        })?;
                    if let Some(id) = link.filter(|r| watched.contains(r)) {
                        return Err(violation(format!("connected object {id} has an incoming {source}.{key}; use an explicit project change")));
                    }
                }
            }
            Ok(())
        };
        let own = current.descriptor().db_mark;
        check(current, true)?;
        for (&n, path) in &self.design_files {
            if n == own {
                continue;
            }
            let guard = super::equipment::storage::reader(path)
                .map_err(|e| violation(format!("cannot check design database {n}: {e}")))?;
            super::pages::ensure_no_pending(path)
                .map_err(|e| violation(format!("cannot check design database {n}: {e}")))?;
            let mut db = ReadOnlyEngine::open(path)?;
            if db.descriptor().db_mark != n || db.extent_paths().len() != 1 {
                return Err(violation(format!("invalid design database binding {n}")));
            }
            check(&mut db, false)?;
            guards.push(guard);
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
                    let path = self
                        .design_files
                        .get(&n)
                        .ok_or_else(|| invalid("is not in a bound design database"))?;
                    if let std::collections::btree_map::Entry::Vacant(slot) = external.entry(n) {
                        guards.push(
                            super::equipment::storage::reader(path)
                                .map_err(|_| invalid("is being modified"))?,
                        );
                        super::pages::ensure_no_pending(path)
                            .map_err(|_| invalid("has a pending or inaccessible database"))?;
                        let reader =
                            ReadOnlyEngine::open(path).map_err(|_| invalid("is inaccessible"))?;
                        if reader.descriptor().db_mark != n || reader.extent_paths().len() != 1 {
                            return Err(invalid("has an inconsistent database binding"));
                        }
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
    use crate::record::descriptor::{DescriptorValue, UNSET_SENTINELS};
    const NULL_REFERENCE: RefNo = RefNo::new(0, 0);
    let hash = db1_hash(&attr.name);
    let system = hash == db1_hash("MDSYSF");
    if !system
        && (![db1_hash("HREF"), db1_hash("TREF"), db1_hash("CREF")].contains(&hash)
            || !is_endpoint(tx.noun_of(id).map_err(|e| e.to_string())?, hash))
    {
        return Ok(());
    }
    let value = tx
        .parse_attr_value(id, &attr.name, &attr.text)
        .map_err(|e| e.to_string())?;
    if system {
        // Reverse-index extraction skips unset sentinels. Reject them in
        // user-supplied pairs before they can disappear from the final check.
        if let DescriptorValue::RefNoArray(refs) = &value {
            if let Some(r) = refs.iter().find(|&&r| {
                r != NULL_REFERENCE && (!r.is_valid() || UNSET_SENTINELS.contains(&r.word0))
            }) {
                return Err(format!("MDSYSF on {id}: invalid reference {r}"));
            }
        }
        tx.batch_checks.array(id);
    } else if !matches!(
        value,
        DescriptorValue::Unset | DescriptorValue::RefNo(NULL_REFERENCE)
    ) {
        return Err(format!(
            "connected endpoint {id}.{} requires a dedicated project operation",
            attr.name
        ));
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
