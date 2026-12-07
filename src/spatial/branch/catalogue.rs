//! Catalogue databases, mounted read-only (`.kiro/specs/write-path-phase-4-
//! branch-spamap`, D2 and requirement 6).
//!
//! A [`CatalogueSource`] is the only way the branch read side touches a
//! catalogue file. It owns its own [`DbSet`], separate from the design
//! database's, and every mount pins the session that was newest at the moment
//! of the call: `DbFilePin::sesno = None` freezes the session on open, so a
//! catalogue E3D saves onto afterwards cannot change the answers this source
//! gives (D4).
//!
//! Two properties are load-bearing and are pinned by tests rather than by
//! intent:
//!
//! * **Read-only.** The pool opens each file through `ReadOnlyEngine`, which
//!   opens the file for reading and nothing else. A mount that fails leaves
//!   the source exactly as it was: the file is opened and checked on a scratch
//!   slot first, and only a successful check is registered.
//! * **Explicit.** Nothing is discovered by scanning a project. A caller names
//!   each catalogue database, and a reference into a database nobody named is
//!   a [`CatalogueBreak::NotMounted`], not a guess.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::db_element::{template_file_for, DbElement, DbFilePin, DbSet};
use crate::engine::ReadOnlyEngine;
use crate::refno::RefNo;
use crate::schema::SchemaPack;

use super::{CatalogueBreak, CatalogueUnreachable};

/// One mounted catalogue database.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueMount {
    /// The path as the caller spelled it.
    pub path: PathBuf,
    /// The same file, canonicalized: what the duplicate check compares.
    pub canonical: PathBuf,
    /// The database number the file reports about itself.
    pub dbno: u32,
    /// The session pinned when this database was opened.
    pub sesno: u32,
}

/// Why a catalogue database could not be mounted.
///
/// The three kinds are the three answers requirement 6.6 needs: the path is
/// not there, it is not an E3D 3.1 database, or it is the design database the
/// caller is writing (that last one is decided by `Transaction`, which is the
/// only party that knows the design path).
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogueMountError {
    #[error("catalogue {}: no such file or directory", path.display())]
    NotFound { path: PathBuf },
    #[error("catalogue {}: cannot open as an E3D 3.1 database: {detail}", path.display())]
    NotOpenable { path: PathBuf, detail: String },
    #[error("catalogue {}: the same file as the design database", path.display())]
    SameAsDesign { path: PathBuf },
}

/// The catalogue databases one computation reads, each pinned at mount time.
pub struct CatalogueSource {
    /// This source's own pool: the design database is never registered here,
    /// so a catalogue reference can never resolve to a design element.
    set: Arc<DbSet>,
    /// Mount order, which is also the order a report lists them in.
    mounts: Vec<CatalogueMount>,
    /// The pack the templates come from, kept for later mounts.
    schema: SchemaPack,
    /// Where a `*vir.dat` is looked for, in the order the pack tries them.
    template_dirs: Vec<PathBuf>,
    /// Lazy design-side noun templates (`desvir.dat`), for callers that build
    /// a `BranchGeometry` or `BranchCodec` without their own `TemplateProvider`.
    desi_templates: std::sync::Mutex<Option<crate::record::template::TemplateProvider>>,
}

impl std::fmt::Debug for CatalogueSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogueSource")
            .field("mounts", &self.mounts)
            .finish_non_exhaustive()
    }
}

impl CatalogueSource {
    /// A source with no database mounted, reading templates from `schema`.
    pub fn new(schema: &SchemaPack) -> Result<Self, CatalogueMountError> {
        let attlib_path = schema
            .attlib()
            .map_err(|error| CatalogueMountError::NotOpenable {
                path: schema.root().to_path_buf(),
                detail: format!("resolve the attribute library: {error}"),
            })?;
        let attlib = e3d_attlib::AttlibData::parse_file(&attlib_path).map_err(|error| {
            CatalogueMountError::NotOpenable {
                path: attlib_path.clone(),
                detail: format!("parse the attribute library: {error}"),
            }
        })?;
        Self::new_with_attlib(schema, Arc::new(attlib))
    }

    /// A source with no database mounted, sharing a pre-parsed `attlib` and bounded element cache.
    pub fn new_with_attlib(
        schema: &SchemaPack,
        attlib: Arc<e3d_attlib::AttlibData>,
    ) -> Result<Self, CatalogueMountError> {
        let mut template_dirs: Vec<PathBuf> = Vec::new();
        for candidate in schema.binary_candidates("desvir.dat") {
            if let Some(dir) = candidate.parent() {
                if !template_dirs.iter().any(|known| known == dir) {
                    template_dirs.push(dir.to_path_buf());
                }
            }
        }
        Ok(Self {
            set: Arc::new(DbSet::new(attlib).with_element_cache_limit(65_536)),
            mounts: Vec::new(),
            schema: schema.clone(),
            template_dirs,
            desi_templates: std::sync::Mutex::new(None),
        })
    }

    /// Shared attribute dictionary retained by this catalogue pool.
    pub fn attlib(&self) -> &Arc<e3d_attlib::AttlibData> {
        self.set.attlib()
    }

    /// Mount one catalogue database, or return the mount already holding it.
    ///
    /// The path is canonicalized first: two spellings of one file are one
    /// mount, and the second call does not reopen it (requirement 6.1). A
    /// failure registers nothing — the file is opened and its type checked
    /// before it is added to the pool.
    pub fn mount(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<&CatalogueMount, CatalogueMountError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(CatalogueMountError::NotFound {
                path: path.to_path_buf(),
            });
        }
        let canonical =
            std::fs::canonicalize(path).map_err(|error| CatalogueMountError::NotOpenable {
                path: path.to_path_buf(),
                detail: error.to_string(),
            })?;
        if let Some(at) = self
            .mounts
            .iter()
            .position(|mount| mount.canonical == canonical)
        {
            return Ok(&self.mounts[at]);
        }

        let not_openable = |detail: String| CatalogueMountError::NotOpenable {
            path: path.to_path_buf(),
            detail,
        };
        // Read the descriptor once to learn the database type, so the template
        // is the one for the type the file reports rather than a guess from
        // its name.
        let engine =
            ReadOnlyEngine::open(&canonical).map_err(|error| not_openable(error.to_string()))?;
        let db_type = engine
            .descriptor()
            .db_type_name()
            .ok_or_else(|| not_openable("the header names no database type".into()))?;
        drop(engine);

        let template = self.template_for(&db_type)?;
        let dbno = self
            .set
            .add_db(DbFilePin {
                file: canonical.clone(),
                template,
                db_type: Some(db_type.clone()),
                sesno: None,
            })
            .map_err(|error| not_openable(error.to_string()))?;
        let sesno = self
            .set
            .pinned_sesno(dbno)
            .ok_or_else(|| not_openable("the database opened without a session".into()))?;

        self.mounts.push(CatalogueMount {
            path: path.to_path_buf(),
            canonical,
            dbno,
            sesno,
        });
        Ok(self.mounts.last().expect("just pushed"))
    }

    /// The mounted databases, in mount order.
    pub fn mounts(&self) -> &[CatalogueMount] {
        &self.mounts
    }

    /// The session pinned for `dbno` at mount time, or `None` when this source
    /// has not mounted that database.
    ///
    /// A caller that reports what it read has to say which point in time it
    /// read: the same catalogue resolves differently after E3D saves onto it,
    /// and this number is the answer this source will keep giving (D4).
    pub fn session_of(&self, dbno: u32) -> Option<u32> {
        self.mounts
            .iter()
            .find(|mount| mount.dbno == dbno)
            .map(|mount| mount.sesno)
    }

    /// Resolve one catalogue reference: `from`'s `attr` holding `target`.
    ///
    /// One hop only. A chain (`SPRE → SPCO.CATR → SCOM.PTRE`) is walked by the
    /// caller one reference at a time, so every break names the attribute and
    /// the value that broke it (requirement 2.5, requirement 4.9).
    ///
    /// `from` is not required to be mounted: the first hop starts at a design
    /// element, which this source never opens. What is required is that the
    /// value's database is one of the mounted ones — a reference into a
    /// database nobody named is a break, not a guess.
    pub fn element(
        &self,
        from: RefNo,
        attr: &'static str,
        target: RefNo,
    ) -> Result<DbElement, CatalogueUnreachable> {
        let unreachable = |value: RefNo, cause: CatalogueBreak| CatalogueUnreachable {
            element: from,
            attr,
            value,
            cause,
        };
        if !self.mounted(target.dbno()) {
            return Err(unreachable(
                target,
                CatalogueBreak::NotMounted {
                    dbno: target.dbno(),
                },
            ));
        }
        match self.set.element_exists(target) {
            Ok(true) => Ok(self.set.element(target)),
            Ok(false) => Err(unreachable(
                target,
                CatalogueBreak::NoSuchElement { refno: target },
            )),
            // A database that will not answer is not a database that has the
            // element; saying so is the difference between a break and a miss.
            Err(_) => Err(unreachable(
                target,
                CatalogueBreak::BrokenLink { at: target, attr },
            )),
        }
    }

    fn mounted(&self, dbno: u32) -> bool {
        self.mounts.iter().any(|mount| mount.dbno == dbno)
    }

    pub(crate) fn component_hop_attr(noun: &str) -> Option<&'static str> {
        match noun {
            "SPCO" | "GPART" | "PRTELE" => Some("CATR"),
            "TABITE" | "TABITEM" => Some("PRTREF"),
            _ => None,
        }
    }

    /// Follow `SPCO`/`GPART`/`PRTELE` (`CATR`) and `TABITE`/`TABITEM` (`PRTREF`)
    /// up to 8 hops to reach the component element (`SCOM`), reporting the
    /// exact breaking link when unreachable.
    pub(crate) fn resolve_component(
        &self,
        from_element: RefNo,
        first_attr: &'static str,
        spec: RefNo,
    ) -> Result<DbElement, super::BranchGeometryError> {
        const MAX_COMPONENT_HOPS: usize = 8;
        let mut cursor = self.element(from_element, first_attr, spec)?;
        for _ in 0..MAX_COMPONENT_HOPS {
            let noun = cursor
                .element_type()
                .map_err(|error| super::BranchGeometryError::Unevaluable {
                    at: cursor.refno(),
                    attr: "TYPE".to_string(),
                    text: error.to_string(),
                })?;
            let Some(via) = Self::component_hop_attr(noun.as_str()) else {
                return Ok(cursor);
            };
            let from = cursor.refno();
            let target = cursor
                .get_ref(via)
                .map_err(|error| super::BranchGeometryError::Unevaluable {
                    at: from,
                    attr: via.to_string(),
                    text: error.to_string(),
                })?;
            let Some(target) = target.filter(RefNo::is_valid) else {
                return Err(super::BranchGeometryError::Catalogue(
                    super::CatalogueUnreachable {
                        element: from,
                        attr: via,
                        value: RefNo::new(0, 0),
                        cause: super::CatalogueBreak::BrokenLink { at: from, attr: via },
                    },
                ));
            };
            cursor = self.element(from, via, target)?;
        }
        Err(super::BranchGeometryError::Catalogue(
            super::CatalogueUnreachable {
                element: from_element,
                attr: first_attr,
                value: RefNo::new(0, 0),
                cause: super::CatalogueBreak::BrokenLink {
                    at: from_element,
                    attr: first_attr,
                },
            },
        ))
    }

    /// Look up `target` when its database is mounted and holds the element.
    pub(crate) fn get(&self, target: RefNo) -> Option<DbElement> {
        if !target.is_valid() || !self.mounted(target.dbno()) {
            return None;
        }
        match self.set.element_exists(target) {
            Ok(true) => Some(self.set.element(target)),
            _ => None,
        }
    }

    /// Whether `target` exists in its mounted database, or `DbNotRegistered`
    /// when its database was not mounted here.
    pub(crate) fn element_exists(
        &self,
        target: RefNo,
    ) -> Result<bool, crate::db_element::DbElementError> {
        if !self.mounted(target.dbno()) {
            return Err(crate::db_element::DbElementError::DbNotRegistered {
                dbno: target.dbno(),
            });
        }
        self.set.element_exists(target)
    }

    /// Attribute names of a `DESI` noun from the schema pack's `desvir.dat`.
    pub(crate) fn design_attr_names(&self, noun: u32) -> Result<Vec<String>, String> {
        const DESI_TEMPLATE_TYPE: u32 = 0x000B_0692;
        let mut guard = self
            .desi_templates
            .lock()
            .map_err(|_| "design template lock poisoned".to_string())?;
        if guard.is_none() {
            let path = self.template_for("DESI").map_err(|e| e.to_string())?;
            let provider =
                crate::record::template::TemplateProvider::open(&path, Some(DESI_TEMPLATE_TYPE))
                    .map_err(|e| e.to_string())?;
            *guard = Some(provider);
        }
        let provider = guard.as_mut().expect("initialized");
        let template = provider
            .template_for(noun)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no template for noun 0x{noun:08X}"))?;
        Ok(template
            .attrs
            .iter()
            .map(|attr| crate::schema_compile::attribute_name(attr.hash))
            .collect())
    }

    /// The `*vir.dat` for `db_type`: the pack's manifest first, then the
    /// template naming convention in each directory the pack searches.
    fn template_for(&self, db_type: &str) -> Result<PathBuf, CatalogueMountError> {
        if let Ok(path) = self.schema.template(db_type) {
            if path.is_file() {
                return Ok(path);
            }
        }
        for dir in &self.template_dirs {
            if let Ok(path) = template_file_for(dir, db_type) {
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        Err(CatalogueMountError::NotOpenable {
            path: self.schema.root().to_path_buf(),
            detail: format!("no template for database type {db_type}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ScanTier;
    use crate::schema::bundled_schema_root;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeSet;
    use std::fs;

    /// The pinned snapshot of a small design database: the only fixture the
    /// mount tests use, so they never read a file E3D is writing.
    const PINNED: &str = {
        use crate::sample_roots::{joined, PINNED_DIR};
        const FILE: &str = "ams251142_0001";
        const LEN: usize = PINNED_DIR.len() + 1 + FILE.len();
        const BYTES: [u8; LEN] = joined::<LEN>(PINNED_DIR, FILE);
        match core::str::from_utf8(&BYTES) {
            Ok(path) => path,
            Err(_) => panic!("a sample path is not UTF-8"),
        }
    };

    fn schema() -> SchemaPack {
        SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("the shipped pack opens")
    }

    fn sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect()
    }

    /// `(name, length)` of every file beside `path`, sorted: a mount that
    /// created, deleted or renamed anything in the directory shows up here.
    fn listing(path: &Path) -> Vec<(String, u64)> {
        let dir = path.parent().expect("the fixture has a directory");
        let mut out: Vec<(String, u64)> = fs::read_dir(dir)
            .expect("list the fixture directory")
            .filter_map(Result::ok)
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.metadata().map(|meta| meta.len()).unwrap_or(0),
                )
            })
            .collect();
        out.sort();
        out
    }

    fn skip_without_fixture() -> bool {
        if Path::new(PINNED).is_file() {
            return false;
        }
        eprintln!("skipped: fixtures not installed: {PINNED}");
        true
    }

    /// A refno the file actually indexes, found the way every other corpus
    /// test finds one: the index states existence, so the index is asked.
    fn an_existing_refno(path: &Path) -> RefNo {
        let mut engine = ReadOnlyEngine::open(path).expect("open the fixture read-only");
        engine
            .scan_elements(ScanTier::Header)
            .expect("walk the session's index")
            .next()
            .expect("the fixture indexes at least one element")
            .expect("read the first header")
            .refno
    }

    #[test]
    fn a_missing_path_is_an_error_naming_it() {
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let missing = crate::sample_roots::pinned("no-such-catalogue_0001");
        let error = source
            .mount(&missing)
            .expect_err("a missing path is an error");
        match &error {
            CatalogueMountError::NotFound { path } => assert_eq!(path, &missing),
            other => panic!("expected NotFound, got {other:?}"),
        }
        let message = error.to_string();
        assert!(
            message.contains(missing.to_string_lossy().as_ref()),
            "the error must name the path: {message}"
        );
        assert!(
            source.mounts().is_empty(),
            "a failed mount registers nothing"
        );
    }

    #[test]
    fn a_file_that_is_not_a_database_is_not_openable() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("not-a-database_0001");
        fs::write(&path, b"this is not a dabacon file").expect("write the decoy");
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let error = source
            .mount(&path)
            .expect_err("a text file is not a database");
        assert!(
            matches!(error, CatalogueMountError::NotOpenable { .. }),
            "expected NotOpenable, got {error:?}"
        );
        assert!(
            error.to_string().contains(path.to_string_lossy().as_ref()),
            "the error must name the path: {error}"
        );
        assert!(
            source.mounts().is_empty(),
            "a failed mount registers nothing"
        );
    }

    #[test]
    fn mounting_leaves_the_file_and_its_directory_unchanged() {
        if skip_without_fixture() {
            return;
        }
        let path = Path::new(PINNED);
        let before_bytes = fs::read(path).expect("read the fixture");
        let before_listing = listing(path);
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let mount = source.mount(path).expect("mount the fixture").clone();
        assert!(mount.sesno > 0, "the mount pins a session");
        let reported = ReadOnlyEngine::open(path)
            .expect("read the fixture's own descriptor")
            .descriptor()
            .db_mark;
        assert_eq!(
            mount.dbno, reported,
            "the database number comes from the file itself"
        );
        // Touch the pool the way a reader would, then compare bytes again.
        let refno = an_existing_refno(path);
        assert!(source.element(refno, "SPRE", refno).is_ok());
        drop(source);

        let after_bytes = fs::read(path).expect("read the fixture again");
        assert_eq!(
            sha256(&before_bytes),
            sha256(&after_bytes),
            "SHA-256 changed"
        );
        assert_eq!(before_bytes.len(), after_bytes.len(), "length changed");
        assert_eq!(before_listing, listing(path), "the directory changed");
    }

    #[test]
    fn the_same_path_in_two_spellings_is_one_mount() {
        if skip_without_fixture() {
            return;
        }
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let plain = PathBuf::from(PINNED);
        // A spelling with a `.` component: canonicalization has to fold it.
        let dotted = Path::new(PINNED)
            .parent()
            .expect("a directory")
            .join(".")
            .join(
                Path::new(PINNED)
                    .file_name()
                    .expect("the fixture has a file name"),
            );
        let first = source.mount(&plain).expect("mount").clone();
        let second = source
            .mount(&dotted)
            .expect("mount the dotted spelling")
            .clone();
        assert_eq!(first, second, "one file, one mount");
        assert_eq!(
            source.mounts().len(),
            1,
            "the second call did not reopen it"
        );
    }

    #[test]
    fn two_sources_open_the_same_catalogue_read_only() {
        if skip_without_fixture() {
            return;
        }
        let path = Path::new(PINNED);
        let mut left = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let mut right = CatalogueSource::new(&schema()).expect("a second source");
        let left_mount = left.mount(path).expect("mount on the first source").clone();
        let right_mount = right
            .mount(path)
            .expect("mount on the second source")
            .clone();
        assert_eq!(left_mount.dbno, right_mount.dbno);
        assert_eq!(
            left_mount.sesno, right_mount.sesno,
            "both pin the same session when nothing writes in between"
        );
        let refno = an_existing_refno(path);
        let a = left
            .element(refno, "SPRE", refno)
            .expect("first source resolves it");
        let b = right
            .element(refno, "SPRE", refno)
            .expect("second source resolves it");
        assert_eq!(a.refno(), b.refno());
        assert_eq!(a.db_no(), b.db_no());
    }

    #[test]
    fn a_reference_into_an_unmounted_database_is_not_mounted() {
        let source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let from = RefNo::new(1, 1);
        let target = RefNo::new(2, 1);
        let error = source
            .element(from, "SPRE", target)
            .expect_err("an unmounted database is a break");
        assert!(
            matches!(error.cause, CatalogueBreak::NotMounted { dbno } if dbno == target.dbno()),
            "expected NotMounted, got {error:?}"
        );
        assert_eq!(error.attr, "SPRE");
        assert_eq!(error.value, target);
        assert!(source.mounts().is_empty());
    }

    #[test]
    fn an_element_absent_from_its_database_is_no_such_element() {
        if skip_without_fixture() {
            return;
        }
        let path = Path::new(PINNED);
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let mount = source.mount(path).expect("mount").clone();
        let existing = an_existing_refno(path);
        // Same database and extent, an element number the index cannot hold.
        let absent = RefNo::new(existing.word0, 0x7FFF_FFFF);
        let error = source
            .element(existing, "LSTU", absent)
            .expect_err("an absent element is a break");
        assert!(
            matches!(error.cause, CatalogueBreak::NoSuchElement { refno } if refno == absent),
            "expected NoSuchElement, got {error:?}"
        );
        assert_eq!(error.element, existing);
        assert_eq!(error.attr, "LSTU");
        assert_eq!(error.value, absent);
        assert_eq!(mount.dbno, existing.dbno());
    }

    #[test]
    fn the_first_hop_starts_at_a_design_element_the_source_never_opened() {
        if skip_without_fixture() {
            return;
        }
        let path = Path::new(PINNED);
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        source.mount(path).expect("mount");
        let inside = an_existing_refno(path);
        // A design element: a database number this source has not mounted.
        let design = RefNo::new(1, 1);
        assert!(!source
            .mounts()
            .iter()
            .any(|mount| mount.dbno == design.dbno()));
        let resolved = source.element(design, "SPRE", inside).expect(
            "the first hop leaves the design database, which is not this source's business",
        );
        assert_eq!(resolved.refno(), inside);
        assert_eq!(
            source.session_of(inside.dbno()),
            Some(
                source
                    .mounts()
                    .iter()
                    .find(|mount| mount.dbno == inside.dbno())
                    .expect("mounted")
                    .sesno
            )
        );
    }

    #[test]
    fn the_pinned_session_is_reported_per_database() {
        if skip_without_fixture() {
            return;
        }
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let mount = source.mount(PINNED).expect("mount").clone();
        assert_eq!(source.session_of(mount.dbno), Some(mount.sesno));
        assert_eq!(
            source.session_of(9_999),
            None,
            "a database this source has not mounted has no pinned session"
        );
    }

    #[test]
    fn the_mount_order_is_the_order_they_were_named() {
        if skip_without_fixture() {
            return;
        }
        let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
        let first = source.mount(PINNED).expect("mount").clone();
        let second_path = Path::new(PINNED)
            .parent()
            .expect("a directory")
            .join("ams5100_0001");
        if !second_path.is_file() {
            eprintln!("skipped: fixtures not installed: {}", second_path.display());
            return;
        }
        let second = source
            .mount(&second_path)
            .expect("mount the dictionary")
            .clone();
        let order: Vec<u32> = source.mounts().iter().map(|mount| mount.dbno).collect();
        assert_eq!(order, vec![first.dbno, second.dbno]);
        assert_eq!(
            source
                .mounts()
                .iter()
                .map(|mount| mount.path.clone())
                .collect::<BTreeSet<_>>()
                .len(),
            2
        );
    }
}
