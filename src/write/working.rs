//! In-memory work sets for ordinary local DESI batch edits.
//!
//! History contains the user's instructions, not database pages. Each preview
//! reconstructs the staged change against the pinned base. A rejected action
//! leaves the prior work set intact. Nothing is published until save.
use super::{
    batch::{apply_batch, BatchSpec},
    dictionary::Dictionary,
    transaction::{Transaction, TransactionCommit},
    SessionRequest,
};
use crate::{record::template::TemplateProvider, session::SessionSelector};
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

#[derive(Clone)]
struct Entry {
    id: u64,
    instructions: String,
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

/// A local edit history over one DESI file, not an online E3D login.
/// Each appended batch has its own @id namespace. Use stored names for
/// dependencies between batches. An ordinary save commits the active work set.
pub struct WorkingSession {
    identity: WorkIdentity,
    path: PathBuf,
    schema: PathBuf,
    base: u32,
    entries: Vec<Entry>,
    cursor: usize,
    next_id: u64,
    owner: std::sync::Arc<()>,
    uncertain: bool,
}

impl WorkingSession {
    pub fn open(db: &Path, schema: &Path) -> Result<Self, WorkError> {
        let path = db.canonicalize().map_err(invalid)?;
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
            path,
            schema,
            base,
            entries: Vec::new(),
            cursor: 0,
            next_id: 0,
            owner: std::sync::Arc::new(()),
            uncertain: false,
        };
        result.validate(&[])?;
        Ok(result)
    }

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
        self.ready()?;
        let mut tx =
            Transaction::open_at(&self.path, SessionSelector::Exact(self.base), templates)?
                .with_dictionary(dictionary);
        tx.pin_file_identity(self.identity.file.clone());
        for entry in entries {
            let spec = BatchSpec::from_json_str(&entry.instructions).map_err(invalid)?;
            if spec.ops.is_empty() {
                return Err(invalid("empty instruction batch"));
            }
            apply_batch(&mut tx, &spec.ops)
                .map_err(|e| invalid(format!("batch {}: {e}", entry.id)))?;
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
        });
        self.validate(&entries)?;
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

    /// Save a set of independent scalar edits, retaining the rest. This
    /// deliberately rejects name dependencies, topology changes and overlapping
    /// objects. Arbitrary element-based DPSWRK is a separate native operation.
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
        let targets =
            |entries: &[Entry]| -> Result<std::collections::BTreeSet<crate::RefNo>, WorkError> {
                use super::batch::{BatchOp, ElementRef};
                let mut ids = std::collections::BTreeSet::new();
                for entry in entries {
                    let ops = BatchSpec::from_json_str(&entry.instructions).map_err(invalid)?;
                    for op in ops.ops {
                        let BatchOp::Set {
                            refno: ElementRef::RefNo(id),
                            attrs,
                            aabb: None,
                        } = op
                        else {
                            return Err(invalid(
                                "partial save needs independent scalar sets by RefNo",
                            ));
                        };
                        if attrs.is_empty()
                            || attrs.iter().any(|a| {
                                a.hunk
                                    || !matches!(
                                        a.name.to_ascii_uppercase().as_str(),
                                        "DESC" | "PURP" | "FUNC" | "NUMB" | "BUIL"
                                    )
                            })
                        {
                            return Err(invalid("unqualified partial-save attribute"));
                        }
                        ids.insert(id);
                    }
                }
                Ok(ids)
            };
        if !targets(&selected)?.is_disjoint(&targets(&remaining)?) {
            return Err(invalid(
                "the selected and retained batches affect the same element",
            ));
        }
        self.validate(&remaining)?;
        let (mut t, d) = self.resources()?;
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
        self.cursor -= 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.cursor == self.entries.len() || self.uncertain {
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
        self.cursor = mark.ids.len();
        Ok(())
    }

    /// Discard without touching the file. An earlier mark cannot resurrect
    /// instructions after discard or publication.
    pub fn discard(&mut self) -> Result<(), WorkError> {
        self.ready()?;
        self.entries.clear();
        self.cursor = 0;
        self.owner = std::sync::Arc::new(());
        Ok(())
    }

    /// Stage and roll back using the same validation path as a real save.
    pub fn preview(&mut self, request: &SessionRequest<'_>) -> Result<u32, WorkError> {
        self.ready()?;
        if self.cursor == 0 {
            return Err(WorkError::Empty);
        }
        let (mut t, d) = self.resources()?;
        let tx = self.build(&self.entries[..self.cursor], &mut t, &d)?;
        let staged = match tx.stage(request) {
            Ok(staged) => staged,
            Err(e) => {
                self.uncertain = uncertain_transaction(&e);
                return Err(e.into());
            }
        };
        let next = staged.staged().sesno;
        if let Err(e) = staged.rollback() {
            self.uncertain = true;
            return Err(invalid(e));
        }
        Ok(next)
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
