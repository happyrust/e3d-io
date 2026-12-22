//! In-memory work sets for ordinary local DESI batch edits.
//!
//! History contains the user's instructions, not database pages. Each preview
//! reconstructs the staged change against the pinned base. A rejected action
//! leaves the prior work set intact. Nothing is published until save.
#[path = "working/dependencies.rs"]
mod dependencies;

use super::{
    batch::{apply_batch, BatchSpec},
    dictionary::Dictionary,
    transaction::{Transaction, TransactionCommit},
    SessionRequest,
};
use crate::{
    record::{descriptor::ElementExtraction, element::ParsedElement, template::TemplateProvider},
    session::{SessionPage, SessionSelector},
    ReadOnlyEngine, RefNo,
};
use std::path::{Path, PathBuf};

/// An opaque marker is valid only in the originating session. Restoring a
/// mark on a discarded redo branch is refused.
#[derive(Clone, Debug)]
pub struct WorkMark {
    owner: std::sync::Arc<()>,
    ids: Vec<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum WorkError {
    #[error("invalid working batch: {0}")]
    Invalid(String),
    #[error("work set has no pending edits")]
    Empty,
    #[error("mark belongs to a different session or an abandoned branch")]
    InvalidMark,
    #[error("the previous save is unresolved; read back the database before continuing")]
    Uncertain,
    #[error(transparent)]
    Transaction(#[from] super::transaction::TransactionError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    Stored(crate::RefNo),
    Created { batch: u64, operation: usize },
}

#[derive(Clone)]
struct Entry {
    id: u64,
    instructions: String,
    operands: Vec<Operand>,
}

/// Pinned identities prevent instructions and saved marks from being replayed
/// on a replacement file at the same path, or against a different schema.
#[derive(Debug, PartialEq, Eq)]
struct WorkIdentity {
    file: String,
    dbno: u32,
    base_page: u32,
    schema: [String; 3],
}

impl WorkIdentity {
    fn read(path: &Path, schema: &Path, base: u32) -> Result<Self, WorkError> {
        use super::equipment::storage;
        let guard = storage::reader(path).map_err(invalid)?;
        super::pages::ensure_no_pending(path).map_err(invalid)?;
        super::pages::ensure_single_extent(path).map_err(invalid)?;
        let file = storage::file_id(&guard).map_err(invalid)?;
        let view =
            crate::ReadOnlyEngine::open_at(path, SessionSelector::Exact(base)).map_err(invalid)?;
        if view.session().sesno != base
            || view.extent_paths().len() != 1
            || view.descriptor().db_type_name().as_deref() != Some("DESI")
        {
            return Err(invalid("invalid work session base"));
        }
        let pack = crate::schema::SchemaPack::open(schema).map_err(invalid)?;
        if pack.version().id != "e3d31" {
            return Err(invalid("local edit history requires the E3D 3.1 schema"));
        }
        let hash = |rel: &str| storage::hash(&schema.join(rel)).map_err(invalid);
        Ok(Self {
            file,
            dbno: view.descriptor().db_mark,
            base_page: view.session().page.page,
            schema: [
                hash("manifest.json")?,
                hash("binaries/desvir.dat")?,
                hash("catalog/noun_attr_fields.json")?,
            ],
        })
    }
}

/// The same query across the saved base, local edits, current disk and staged merge.
/// The projected references are provisional until the save actually commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkPreview<T> {
    pub base_session: u32,
    pub latest_session: u32,
    pub new_session: u32,
    pub base: Option<T>,
    pub working: Option<T>,
    pub latest: Option<T>,
    pub new: Option<T>,
    pub reminted: Vec<(RefNo, RefNo)>,
}

/// Name resolution before and after a guarded merge preview.
pub type WorkNamePreview = WorkPreview<RefNo>;

/// Descriptor values, owner and ordered membership for one object.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkElement {
    pub element: ElementExtraction,
    pub members: Vec<RefNo>,
}

/// Element contents before and after a guarded merge preview.
pub type WorkElementPreview = WorkPreview<WorkElement>;

impl<T> WorkPreview<T> {
    fn json_with(&self, render: impl Fn(&T) -> serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "base_session": self.base_session,
            "latest_session": self.latest_session,
            "new_session": self.new_session,
            "base": self.base.as_ref().map(&render),
            "working": self.working.as_ref().map(&render),
            "latest": self.latest.as_ref().map(&render),
            "new": self.new.as_ref().map(&render),
            "reminted": self.reminted.iter().map(|(a,b)| [a.to_string(),b.to_string()]).collect::<Vec<_>>()
        })
    }
}

impl WorkNamePreview {
    /// Common wire representation for CLI and language bindings.
    pub fn to_json(&self) -> serde_json::Value {
        self.json_with(|id| serde_json::json!(id.to_string()))
    }
}

impl WorkElementPreview {
    /// Attributes remain in descriptor order, including repeated names and unset values.
    pub fn to_json(&self) -> serde_json::Value {
        use crate::schema_compile::{attribute_status_json, descriptor_value_json};
        use serde_json::json;
        self.json_with(|view| {
            let e = &view.element;
            json!({
                "refno": e.refno.to_string(),
                "owner": e.owner.to_string(),
                "noun_hash": e.noun_hash,
                "noun_name": e.noun_name,
                "members": view.members.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "attributes": e.attributes.iter().map(|a| json!({
                    "name": a.name, "hash": a.hash,
                    "storage_type_code": a.storage_type_code,
                    "status": attribute_status_json(&a.status),
                    "value": a.value.as_ref().map(descriptor_value_json),
                })).collect::<Vec<_>>()
            })
        })
    }
}

pub(super) fn stored_record(
    engine: &mut ReadOnlyEngine,
    root: crate::page::PageId,
    id: RefNo,
) -> Result<Option<ParsedElement>, super::TransactionError> {
    let Some(view) = engine.find_element_at_root(root, id)? else {
        return Ok(None);
    };
    let parse = |detail| super::TransactionError::Parse { refno: id, detail };
    let mut parsed =
        ParsedElement::parse_as(&view.raw_bytes, engine.text_format()).map_err(parse)?;
    engine
        .resolve_hunks(&mut parsed)
        .map_err(|e| parse(e.to_string()))?;
    Ok(Some(parsed))
}

/// A local edit history over one DESI file, not an online E3D login.
/// Each appended batch has its own @id namespace. Use stored names for
/// dependencies between batches. An ordinary save commits the active work set.
pub struct WorkingSession {
    identity: WorkIdentity,
    allocation: std::sync::OnceLock<super::alloc::Allocator>,
    path: PathBuf,
    schema: PathBuf,
    base: u32,
    entries: Vec<Entry>,
    cursor: usize,
    next_id: u64,
    owner: std::sync::Arc<()>,
    uncertain: bool,
    peers: std::collections::BTreeMap<u32, super::integrity::DesignFile>,
    compact: bool,
    on_clash: super::OnClash,
}

impl WorkingSession {
    pub fn open(db: &Path, schema: &Path) -> Result<Self, WorkError> {
        let path = super::equipment::storage::checked(db).map_err(invalid)?;
        let schema = schema.canonicalize().map_err(invalid)?;
        let view = crate::ReadOnlyEngine::open(&path).map_err(invalid)?;
        if view.descriptor().db_type_name().as_deref() != Some("DESI")
            || view.extent_paths().len() != 1
        {
            return Err(invalid("expected one local DESI extent"));
        }
        let base = view.session().sesno;
        let result = Self {
            identity: WorkIdentity::read(&path, &schema, base)?,
            allocation: Default::default(),
            path,
            schema,
            base,
            entries: Vec::new(),
            cursor: 0,
            next_id: 0,
            owner: std::sync::Arc::new(()),
            uncertain: false,
            peers: Default::default(),
            compact: false,
            on_clash: super::OnClash::Refuse,
        };
        result.validate(&[])?;
        Ok(result)
    }

    /// Pin the identity of a visible design peer before appending the first instruction.
    pub fn bind_design_peer(&mut self, dbno: u32, path: &Path) -> Result<(), WorkError> {
        if self.next_id != 0 || self.peers.contains_key(&dbno) || dbno == self.dbno() {
            return Err(invalid("cannot change the active design bindings"));
        }
        let input = super::integrity::DesignFile::new(path);
        input.open(dbno)?;
        self.peers.insert(dbno, input);
        Ok(())
    }

    /// Select an explicit merge policy for full saves. Partial saves always
    /// require the exact base. Writer priority cannot bypass integrity checks.
    pub fn set_on_clash(&mut self, policy: super::OnClash) -> Result<(), WorkError> {
        self.ready()?;
        self.on_clash = policy;
        Ok(())
    }

    /// Allow conversion of compact drafts on first modification only.
    /// The fresh-base rule of Transaction::with_compact_widening still applies.
    pub fn enable_compact_widening(&mut self) -> Result<(), WorkError> {
        self.ready()?;
        if self.next_id != 0 {
            return Err(invalid("set compact policy before appending edits"));
        }
        self.compact = true;
        Ok(())
    }

    /// Latest committed session of the same database, without rebasing edits.
    pub fn latest_session(&self) -> Result<u32, WorkError> {
        self.verify_base()?;
        let guard = super::equipment::storage::reader(&self.path).map_err(invalid)?;
        if super::equipment::storage::file_id(&guard).map_err(invalid)? != self.identity.file {
            return Err(invalid("database identity changed"));
        }
        Ok(crate::ReadOnlyEngine::open(&self.path)
            .map_err(invalid)?
            .session()
            .sesno)
    }

    /// Resolve a name against the current edits, including unsaved changes.
    pub fn find_by_name(&self, name: &str) -> Result<Option<crate::RefNo>, WorkError> {
        let (mut t, d) = self.resources()?;
        let mut tx = self.build(&self.entries[..self.cursor], &mut t, &d)?;
        Ok(tx.find_by_name(name)?)
    }

    /// Database number bound to this work set.
    pub fn dbno(&self) -> u32 {
        self.identity.dbno
    }

    /// Session on which the current instructions are based.
    pub fn base_session(&self) -> u32 {
        self.base
    }
    pub fn pending(&self) -> usize {
        self.cursor
    }

    fn ready(&self) -> Result<(), WorkError> {
        if self.uncertain {
            Err(WorkError::Uncertain)
        } else {
            Ok(())
        }
    }

    fn build<'a>(
        &self,
        entries: &[Entry],
        templates: &'a mut TemplateProvider,
        dictionary: &'a Dictionary,
    ) -> Result<Transaction<'a>, WorkError> {
        self.replay(entries, templates, dictionary, None)
    }

    // A numeric operand alone cannot identify a pending element. The same
    // number may belong to a different INSERT after dropping an earlier batch.
    fn replay<'a>(
        &self,
        entries: &[Entry],
        templates: &'a mut TemplateProvider,
        dictionary: &'a Dictionary,
        mut capture: Option<(u64, &mut Vec<Operand>)>,
    ) -> Result<Transaction<'a>, WorkError> {
        self.ready()?;
        let mut origins = std::collections::HashMap::new();
        let mut tx =
            Transaction::open_at(&self.path, SessionSelector::Exact(self.base), templates)?
                .with_dictionary(dictionary)
                .with_on_clash(self.on_clash);
        if self.compact {
            tx = tx.with_compact_widening();
        }
        tx.pin_file_identity(self.identity.file.clone());
        tx.pin_work_allocation(&self.allocation)?;
        for (&n, input) in &self.peers {
            input.open(n)?;
            tx.batch_checks.bind_design(n, input.clone());
        }
        for entry in entries {
            let spec = BatchSpec::from_json_str(&entry.instructions).map_err(invalid)?;
            if spec.ops.is_empty() {
                return Err(invalid("empty instruction batch"));
            }
            tx.trace_work_operands();
            let applied = apply_batch(&mut tx, &spec.ops)
                .map_err(|e| invalid(format!("batch {}: {e}", entry.id)))?;
            for (operation, id) in applied.inserts {
                origins.insert(
                    id,
                    Operand::Created {
                        batch: entry.id,
                        operation,
                    },
                );
            }
            let actual: Vec<_> = tx
                .take_work_operands()
                .into_iter()
                .map(|id| origins.get(&id).copied().unwrap_or(Operand::Stored(id)))
                .collect();
            if let Some((_, dst)) = capture.as_mut().filter(|(id, _)| *id == entry.id) {
                **dst = actual;
            } else if actual != entry.operands {
                return Err(invalid(format!(
                    "batch {} would refer to a different element after replay",
                    entry.id
                )));
            }
        }
        Ok(tx)
    }

    fn verify_base(&self) -> Result<(), WorkError> {
        self.ready()?;
        if WorkIdentity::read(&self.path, &self.schema, self.base)? != self.identity {
            return Err(invalid("database identity, base or schema changed"));
        }
        Ok(())
    }
    fn resources(&self) -> Result<(TemplateProvider, Dictionary), WorkError> {
        self.verify_base()?;
        let templates = TemplateProvider::open(self.schema.join("binaries/desvir.dat"), None)
            .map_err(invalid)?;
        let dictionary =
            Dictionary::read(self.schema.join("catalog/noun_attr_fields.json")).map_err(invalid)?;
        Ok((templates, dictionary))
    }
    fn validate(&self, entries: &[Entry]) -> Result<(), WorkError> {
        let (mut t, d) = self.resources()?;
        self.build(entries, &mut t, &d)?;
        Ok(())
    }

    /// Validate an edit in memory. Publication-time checks such as latest
    /// session, spatial output and reference reminting still run on save.
    pub fn append(&mut self, instructions: &str) -> Result<u64, WorkError> {
        self.ready()?;
        let id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| invalid("too many edits"))?;
        let mut entries = self.entries[..self.cursor].to_vec();
        entries.push(Entry {
            id,
            instructions: instructions.into(),
            operands: Vec::new(),
        });
        let (mut t, d) = self.resources()?;
        let mut operands = Vec::new();
        self.replay(&entries, &mut t, &d, Some((id, &mut operands)))?;
        entries.last_mut().expect("appended above").operands = operands;
        self.entries = entries;
        self.cursor += 1;
        self.next_id = id;
        Ok(id)
    }

    /// Remove selected unsaved batches. Dependencies are rebuilt first. A
    /// rejected subset leaves the previous edit history intact.
    pub fn discard_batches(&mut self, ids: &[u64]) -> Result<(), WorkError> {
        self.ready()?;
        let (kept, _) = self.partition(ids, false)?;
        self.validate(&kept)?;
        if kept.is_empty() {
            self.allocation.take();
        }
        self.entries = kept;
        self.cursor = self.entries.len();
        self.owner = std::sync::Arc::new(());
        Ok(())
    }

    /// Stable IDs in this session, in application order.
    pub fn pending_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.entries[..self.cursor].iter().map(|e| e.id)
    }

    fn partition(
        &self,
        ids: &[u64],
        selected_first: bool,
    ) -> Result<(Vec<Entry>, Vec<Entry>), WorkError> {
        let unique: std::collections::BTreeSet<_> = ids.iter().copied().collect();
        if ids.is_empty()
            || unique.len() != ids.len()
            || !unique.iter().all(|&id| self.pending_ids().any(|i| i == id))
        {
            return Err(invalid("expected distinct, active batch IDs"));
        }
        Ok(self.entries[..self.cursor]
            .iter()
            .cloned()
            .partition(|e| unique.contains(&e.id) == selected_first))
    }

    /// Save independent metadata, system references, group membership,
    /// reordering and local BOX/CYLI edits. Shared ownership and dependencies
    /// are checked before staging either subset.
    pub fn save_batches(
        &mut self,
        ids: &[u64],
        request: &SessionRequest<'_>,
    ) -> Result<TransactionCommit, WorkError> {
        self.ready()?;
        let (selected, remaining) = self.partition(ids, true)?;
        if remaining.is_empty() {
            return self.save(request);
        }
        let (mut t, d) = self.resources()?;
        {
            let mut base = self.build(&[], &mut t, &d)?;
            let chosen = dependencies::Dependencies::collect(&mut base, &selected)?;
            chosen.check(&dependencies::Dependencies::collect(&mut base, &remaining)?)?;
        }
        self.build(&remaining, &mut t, &d)?;
        let tx = self.build(&selected, &mut t, &d)?;
        // Do not silently advance the base of pending edits past another
        // writer. A guarded commit is valid only at our exact base.
        let file = super::PageFile::guarded(&self.path)
            .map_err(super::transaction::TransactionError::from)?;
        if super::equipment::storage::file_id(file.handle()).map_err(invalid)? != self.identity.file
        {
            return Err(invalid("database replaced before partial save"));
        }
        let (stage, reminted) = match tx.stage_guarded(request, file, None) {
            Ok(staged) => staged,
            Err(e) => {
                if uncertain_transaction(&e) {
                    self.uncertain = true;
                }
                return Err(e.into());
            }
        };
        if !reminted.is_empty() {
            stage
                .rollback()
                .map_err(super::transaction::TransactionError::from)?;
            return Err(invalid("partial save cannot remint"));
        }
        let spatial = stage.spatial().clone();
        self.uncertain = true;
        let report = stage
            .commit()
            .map_err(super::transaction::TransactionError::from)?;
        let result = TransactionCommit {
            report,
            base_sesno: self.base,
            merged_onto: None,
            reminted,
            retried_after_move: false,
            spatial,
        };
        self.identity.base_page = result.report.written.page.page;
        self.base = result.report.written.sesno;
        self.allocation.take();
        self.entries = remaining;
        self.cursor = self.entries.len();
        self.owner = std::sync::Arc::new(());
        self.uncertain = false;
        Ok(result)
    }

    /// Inverse selection, corresponding to the all-but use case.
    pub fn save_all_but(
        &mut self,
        retained: &[u64],
        request: &SessionRequest<'_>,
    ) -> Result<TransactionCommit, WorkError> {
        self.ready()?;
        let (selected, _) = self.partition(retained, false)?;
        if selected.is_empty() {
            return Err(WorkError::Empty);
        }
        let ids: Vec<_> = selected.iter().map(|e| e.id).collect();
        self.save_batches(&ids, request)
    }

    pub fn undo(&mut self) -> bool {
        if self.cursor == 0 || self.uncertain {
            return false;
        }
        if self.validate(&self.entries[..self.cursor - 1]).is_err() {
            return false;
        }
        self.cursor -= 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.cursor == self.entries.len() || self.uncertain {
            return false;
        }
        if self.validate(&self.entries[..=self.cursor]).is_err() {
            return false;
        }
        self.cursor += 1;
        true
    }

    pub fn mark(&self) -> WorkMark {
        WorkMark {
            owner: self.owner.clone(),
            ids: self.entries[..self.cursor].iter().map(|e| e.id).collect(),
        }
    }

    pub fn restore(&mut self, mark: &WorkMark) -> Result<(), WorkError> {
        self.ready()?;
        if !std::sync::Arc::ptr_eq(&self.owner, &mark.owner)
            || !self
                .entries
                .iter()
                .take(mark.ids.len())
                .map(|e| e.id)
                .eq(mark.ids.iter().copied())
        {
            return Err(WorkError::InvalidMark);
        }
        self.validate(&self.entries[..mark.ids.len()])?;
        self.cursor = mark.ids.len();
        Ok(())
    }

    /// Discard without touching the file. An earlier mark cannot resurrect
    /// instructions after discard or publication.
    pub fn discard(&mut self) -> Result<(), WorkError> {
        self.ready()?;
        self.allocation.take();
        self.entries.clear();
        self.cursor = 0;
        self.owner = std::sync::Arc::new(());
        Ok(())
    }

    /// Inspect a name in the base, working, latest and staged new views.
    /// Requires a pending batch and a writable copy, like preview(). The
    /// staged NAME root is read before rollback, without publishing page 0.
    pub fn preview_name(
        &mut self,
        name: &str,
        request: &SessionRequest<'_>,
    ) -> Result<WorkNamePreview, WorkError> {
        self.ready()?;
        if self.cursor == 0 {
            return Err(WorkError::Empty);
        }
        if name.is_empty() || name.contains('\0') {
            return Err(invalid("invalid name"));
        }
        self.preview_views(
            request,
            |tx| Ok(tx.find_by_name(name)?),
            |engine, page, _| {
                let hash = crate::index::name_table_hash();
                let format = engine.text_format();
                match page.table_root(hash) {
                    Some(root) => crate::index::NamedTable::at_root(engine.pages_mut(), root, hash)
                        .lookup_name_as(name, format)
                        .map_err(invalid),
                    None => Ok(None),
                }
            },
        )
    }

    /// Inspect one numeric reference in four views without publishing a session.
    /// Base, working and latest use the requested number. Only the new view
    /// follows the local insert's remint, even if another writer took its number.
    pub fn preview_element(
        &mut self,
        id: RefNo,
        request: &SessionRequest<'_>,
    ) -> Result<WorkElementPreview, WorkError> {
        self.preview_element_with_uda(id, request, None)
    }

    /// Use one ordered, read-only project dictionary for all four views.
    /// The catalog supplies stored and default values without enabling new writes.
    pub fn preview_element_with_uda(
        &mut self,
        id: RefNo,
        request: &SessionRequest<'_>,
        catalog: Option<&crate::uda_catalog::UdaCatalog>,
    ) -> Result<WorkElementPreview, WorkError> {
        self.ready()?;
        if self.cursor == 0 {
            return Err(WorkError::Empty);
        }
        if !id.is_valid() || id.dbno() != self.dbno() {
            return Err(invalid("expected a local RefNo"));
        }
        let pack = crate::schema::SchemaPack::open(&self.schema).map_err(invalid)?;
        let attlib_path = super::equipment::storage::checked(&pack.attlib().map_err(invalid)?)
            .map_err(invalid)?;
        if !attlib_path.starts_with(&self.schema) {
            return Err(invalid("attribute library is outside the selected schema"));
        }
        let _attlib_guard = super::equipment::storage::reader(&attlib_path).map_err(invalid)?;
        let attlib = pack.load_attlib().map_err(invalid)?;
        let records = self.preview_views(
            request,
            |tx| Ok(tx.work_record(id)?),
            |engine, page, reminted| {
                let target = reminted
                    .iter()
                    .find(|(old, _)| *old == id)
                    .map_or(id, |m| m.1);
                Ok(stored_record(engine, page.index_root, target)?)
            },
        )?;
        let mut templates = TemplateProvider::open(self.schema.join("binaries/desvir.dat"), None)
            .map_err(invalid)?;
        let mut decode = |parsed: ParsedElement| -> Result<WorkElement, WorkError> {
            let template = templates
                .template_for(parsed.noun_hash)
                .map_err(invalid)?
                .ok_or_else(|| invalid("missing noun template"))?;
            let mut element = crate::engine::extract_parsed_element_with_descriptors(
                parsed.refno,
                &parsed,
                &attlib,
                template,
            )
            .map_err(invalid)?;
            if let Some(catalog) = catalog {
                catalog.materialize_for_element(&mut element, &parsed.explicit_attributes);
            }
            Ok(WorkElement {
                element,
                members: parsed.members,
            })
        };
        Ok(WorkPreview {
            base_session: records.base_session,
            latest_session: records.latest_session,
            new_session: records.new_session,
            base: records.base.map(&mut decode).transpose()?,
            working: records.working.map(&mut decode).transpose()?,
            latest: records.latest.map(&mut decode).transpose()?,
            new: records.new.map(&mut decode).transpose()?,
            reminted: records.reminted,
        })
    }

    fn preview_views<T>(
        &mut self,
        request: &SessionRequest<'_>,
        pending: impl FnOnce(&mut Transaction<'_>) -> Result<Option<T>, WorkError>,
        read: impl Fn(
            &mut ReadOnlyEngine,
            &SessionPage,
            &[(RefNo, RefNo)],
        ) -> Result<Option<T>, WorkError>,
    ) -> Result<WorkPreview<T>, WorkError> {
        let (mut t, d) = self.resources()?;
        let mut tx = self.build(&self.entries[..self.cursor], &mut t, &d)?;
        let working = pending(&mut tx)?;
        Self::with_preview_stage(tx, request, &mut self.uncertain, |stage, reminted| {
            let mut saved =
                crate::ReadOnlyEngine::open_at(&self.path, self.base).map_err(invalid)?;
            let mut current = crate::ReadOnlyEngine::open(&self.path).map_err(invalid)?;
            for view in [&mut saved, &mut current] {
                let handle = view.pages_mut().reader().primary_file();
                if super::equipment::storage::file_id(handle).map_err(invalid)?
                    != self.identity.file
                {
                    return Err(invalid("database replaced during preview"));
                }
            }
            let prior = stage.previous();
            let written = stage.staged();
            if current.session().page != prior.page
                || current.session().sesno != prior.sesno
                || saved.session().page.page != self.identity.base_page
            {
                return Err(invalid("session changed during preview"));
            }
            let format = current.text_format();
            let bytes = stage.file.read_page(written.page.page).map_err(invalid)?;
            let next = crate::session::SessionPage::parse_as(written.page, &bytes, format)
                .map_err(invalid)?;
            if next.sesno != written.sesno || next.previous != Some(prior.page) {
                return Err(invalid("unexpected staged session"));
            }
            let base_page = saved.session().clone();
            let latest_page = current.session().clone();
            Ok(WorkPreview {
                base_session: self.base,
                latest_session: prior.sesno,
                new_session: written.sesno,
                base: read(&mut saved, &base_page, &[])?,
                working,
                latest: read(&mut current, &latest_page, &[])?,
                new: read(&mut current, &next, &reminted)?,
                reminted,
            })
        })
    }

    // Both previews own the same rollback obligation, including a failed
    // projection. A failed rollback takes precedence over the read result.
    fn with_preview_stage<T>(
        tx: Transaction<'_>,
        request: &SessionRequest<'_>,
        uncertain: &mut bool,
        inspect: impl FnOnce(&mut super::StagedSession, Vec<(RefNo, RefNo)>) -> Result<T, WorkError>,
    ) -> Result<T, WorkError> {
        let (mut stage, reminted) = match tx.stage_reporting(request) {
            Ok(pair) => pair,
            Err(e) => {
                *uncertain = uncertain_transaction(&e);
                return Err(e.into());
            }
        };
        let result = inspect(&mut stage, reminted);
        if let Err(e) = stage.rollback() {
            *uncertain = true;
            return Err(invalid(e));
        }
        result
    }

    /// Stage and roll back using the same validation path as a real save.
    pub fn preview(&mut self, request: &SessionRequest<'_>) -> Result<u32, WorkError> {
        self.ready()?;
        if self.cursor == 0 {
            return Err(WorkError::Empty);
        }
        let (mut t, d) = self.resources()?;
        let tx = self.build(&self.entries[..self.cursor], &mut t, &d)?;
        Self::with_preview_stage(tx, request, &mut self.uncertain, |stage, _| {
            Ok(stage.staged().sesno)
        })
    }

    /// Use the ordinary Transaction merge policy. A failed call cannot be
    /// automatically replayed: close the session and inspect the actual file.
    pub fn save(&mut self, request: &SessionRequest<'_>) -> Result<TransactionCommit, WorkError> {
        self.ready()?;
        if self.cursor == 0 {
            return Err(WorkError::Empty);
        }
        let (mut t, d) = self.resources()?;
        let tx = self.build(&self.entries[..self.cursor], &mut t, &d)?;
        match tx.commit_reporting(request) {
            Ok(result) => {
                self.identity.base_page = result.report.written.page.page;
                self.base = result.report.written.sesno;
                self.discard()?;
                Ok(result)
            }
            Err(e) => {
                self.uncertain = uncertain_transaction(&e);
                Err(e.into())
            }
        }
    }
}
fn uncertain_transaction(error: &super::transaction::TransactionError) -> bool {
    use super::transaction::TransactionError;
    // Only pure pre-publication failures may be edited and tried again.
    !matches!(
        error,
        TransactionError::Integrity { .. }
            | TransactionError::Clashes(_)
            | TransactionError::Conflicts(_)
            | TransactionError::Spatial(_)
            | TransactionError::Write(
                super::WriteError::Locked { .. } | super::WriteError::Moved { .. }
            )
    )
}

fn invalid(reason: impl std::fmt::Display) -> WorkError {
    WorkError::Invalid(reason.to_string())
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn projection_failure_rolls_back_and_failed_cleanup_blocks_the_next_save() {
        let src = crate::sample_roots::AMS000_DIR;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ams8000_0001");
        std::fs::copy(Path::new(src).join("ams8000_0001"), &path).unwrap();
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
        let mut work = WorkingSession::open(&path, &schema).unwrap();
        work.append(r#"{"ops":[{"op":"set","refno":"24384/24776","attrs":{"DESC":"preview"}}]}"#)
            .unwrap();
        let request = SessionRequest {
            user: "test",
            comment: "failed projection",
            clock: None,
        };
        let original = super::super::equipment::storage::hash(&path).unwrap();
        let base = work.base_session();
        for fail_cleanup in [false, true] {
            let (mut t, d) = work.resources().unwrap();
            let tx = work
                .build(&work.entries[..work.cursor], &mut t, &d)
                .unwrap();
            let value: Result<(), WorkError> = WorkingSession::with_preview_stage(
                tx,
                &request,
                &mut work.uncertain,
                |stage, _| {
                    stage.file.fail_next_sync = fail_cleanup;
                    Err(invalid("failed projection"))
                },
            );
            let err = value.unwrap_err();
            assert_eq!(work.pending(), 1);
            assert_eq!(work.base_session(), base);
            assert_eq!(
                super::super::equipment::storage::hash(&path).unwrap(),
                original
            );
            if fail_cleanup {
                assert!(err.to_string().contains("injected sync failure"));
                assert!(matches!(work.save(&request), Err(WorkError::Uncertain)));
                assert!(matches!(work.preview(&request), Err(WorkError::Uncertain)));
            } else {
                assert!(err.to_string().contains("failed projection"));
                assert_eq!(work.preview(&request).unwrap(), base + 1);
            }
        }
    }
}
