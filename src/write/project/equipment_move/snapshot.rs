use super::*;
use std::collections::BTreeSet;
use std::io::{self, Write};

pub(super) enum FileGuard {
    Read(File),
    Write(PageFile),
}

pub(super) struct Input {
    pub path: PathBuf,
    guard: Option<FileGuard>,
    fingerprint: Option<Value>,
}
impl Input {
    pub fn handle(&self) -> &File {
        match self.guard.as_ref().expect("guard before staging") {
            FileGuard::Read(file) => file,
            FileGuard::Write(file) => file.handle(),
        }
    }
    pub fn fingerprint(&self) -> Result<Value> {
        self.fingerprint
            .clone()
            .ok_or_else(|| bad("missing design fingerprint"))
    }
    fn take(&mut self) -> Result<PageFile> {
        match self.guard.take() {
            Some(FileGuard::Write(file)) => Ok(file),
            _ => Err(bad("missing writer guard")),
        }
    }
}

pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Input>,
    designs: BTreeMap<u32, PathBuf>,
    pub manifest: Value,
    pub bytes: u64,
    _schema_files: Vec<File>,
}

fn project_dirs(ctx: &ProjectContext, root: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut allowed = BTreeSet::new();
    for project in &ctx.binding.projects {
        for db in &project.db_dirs {
            let db = checked(db)?;
            let dir = db.parent().ok_or_else(|| bad("invalid project folder"))?;
            ensure(
                dir.parent() == Some(root),
                "expected a parent containing project folders only",
            )?;
            allowed.insert(dir.to_owned());
        }
    }
    let gaps = crate::write::integrity::design_gaps(&ctx.binding);
    if !gaps.is_empty() {
        return Err(bad(gaps.into_iter().collect::<Vec<_>>().join(", ")));
    }
    for db in &ctx.binding.databases {
        if let Some(p) = &db.path {
            ensure(
                checked(p)?.starts_with(root),
                "external database path refused",
            )?;
        }
    }
    ensure(!allowed.is_empty(), "no project directories")?;
    Ok(allowed)
}

fn list_tree(root: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    list_tree_except(root, &BTreeSet::new())
}

fn list_tree_except(
    root: &Path,
    markers: &BTreeSet<PathBuf>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut dirs = vec![PathBuf::new()];
    let mut files = Vec::new();
    let mut i = 0;
    while i < dirs.len() {
        let current = root.join(&dirs[i]);
        i += 1;
        for e in fs::read_dir(&current)? {
            let e = e?;
            let path = e.path();
            let rel = path.strip_prefix(root).map_err(bad)?.to_owned();
            ensure(
                !rel.as_os_str().is_empty() && rel.to_str().is_some(),
                "invalid project file name",
            )?;
            ensure(
                checked(&path)? == path,
                format!("unexpected path {}", path.display()),
            )?;
            let t = e.file_type()?;
            if t.is_file() && markers.contains(&path) {
                continue;
            }
            ensure(
                !e.file_name().to_string_lossy().eq_ignore_ascii_case(".git")
                    && !e
                        .file_name()
                        .to_string_lossy()
                        .eq_ignore_ascii_case(".codegraph")
                    && !e
                        .file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .ends_with(".e3dio-pending"),
                "unresolved pending operation or unrelated repository",
            )?;
            if t.is_dir() {
                dirs.push(rel)
            } else {
                ensure(
                    t.is_file(),
                    "unsupported file or unresolved pending operation",
                )?;
                files.push(rel);
            }
        }
    }
    dirs.sort();
    files.sort();
    Ok((dirs, files))
}

pub(super) fn schema_hashes(ctx: &ProjectContext) -> Result<Value> {
    Ok(guard_schema(ctx)?.0)
}
fn guard_schema(ctx: &ProjectContext) -> Result<(Value, Vec<File>)> {
    let mut handles = Vec::new();
    let base = checked(ctx.schema.root())?;
    ensure(
        ctx.schema.version().id == "e3d31",
        "only the E3D 3.1 schema is qualified",
    )?;
    let mut result = BTreeMap::new();
    for (key, path) in [
        ("manifest", ctx.schema.root().join("manifest.json")),
        (
            "dictionary",
            ctx.schema
                .catalog_file("noun_attr_fields")
                .ok_or_else(|| bad("missing dictionary path"))?,
        ),
        ("attlib", ctx.schema.attlib()?),
        ("DESI", ctx.schema.template("DESI")?),
        ("SYST", ctx.schema.template("SYST")?),
        ("CATA", ctx.schema.template("CATA")?),
    ] {
        let source = checked(&path)?;
        ensure(
            source.starts_with(&base),
            "schema file outside schema directory",
        )?;
        handles.push(storage::reader(&source).map_err(bad)?);
        result.insert(key, hash(&source)?);
    }
    Ok((json!(result), handles))
}

// Before any journal exists the staging directory contains only files
// we just created. Never recursively delete a directory supplied by a caller.
struct PartialCopy<'a> {
    root: &'a Path,
    dirs: Vec<PathBuf>,
    created: BTreeMap<PathBuf, String>,
    keep: bool,
}
impl<'a> PartialCopy<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            dirs: Vec::new(),
            created: BTreeMap::new(),
            keep: false,
        }
    }
}
impl Drop for PartialCopy<'_> {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for (rel, id) in &self.created {
            let path = &self.root.join(rel);
            if !path.starts_with(self.root) || checked(path).ok().as_ref() != Some(path) {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let result = fs::OpenOptions::new()
                    .access_mode(0x10000 | 0x80)
                    .share_mode(1)
                    .open(path);
                if let Ok(owned) = result {
                    if storage::file_id(&owned).as_ref().ok() == Some(id) {
                        let _ = storage::discard_owned(&owned);
                    }
                }
            }
            #[cfg(not(windows))]
            if File::open(path)
                .ok()
                .and_then(|f| storage::file_id(&f).ok())
                .as_ref()
                == Some(id)
            {
                let _ = fs::remove_file(path);
            }
        }
        for path in self
            .dirs
            .iter()
            .rev()
            .map(PathBuf::as_path)
            .chain(std::iter::once(self.root))
        {
            if path.starts_with(self.root) && checked(path).ok().as_deref() == Some(path) {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

impl Snapshot {
    pub fn design(&self, db: u32) -> Result<&Input> {
        self.designs
            .get(&db)
            .and_then(|p| self.files.get(p))
            .ok_or_else(|| bad(format!("unbound DESI {db}")))
    }
    pub(super) fn writer(&mut self, db: u32) -> Result<PageFile> {
        let rel = self.designs.get(&db).ok_or_else(|| bad("missing design"))?;
        self.files
            .get_mut(rel)
            .ok_or_else(|| bad("missing guard"))?
            .take()
    }
    pub(super) fn relative(&self, db: u32) -> Result<&Path> {
        self.designs
            .get(&db)
            .map(PathBuf::as_path)
            .ok_or_else(|| bad("unknown database"))
    }
    pub fn open(cfg: &ProjectOpenConfig, writers: Option<&BTreeSet<u32>>) -> Result<Self> {
        let root = &cfg.roots[0];
        ensure(root.is_dir(), "project root is not a directory")?;
        ensure(
            !restore::overlaps(&cfg.schema, root),
            "project and schema must be separate",
        )?;
        let ctx = ProjectContext::open(cfg)?;
        let allowed = project_dirs(&ctx, root)?;
        for item in fs::read_dir(root)? {
            ensure(
                allowed.contains(&item?.path()),
                "root contains unrelated entries; use a dedicated project parent",
            )?;
        }
        let (schema, schema_files) = guard_schema(&ctx)?;
        let (dirs, paths) = list_tree(root)?;
        let mut designs = BTreeMap::new();
        for (number, file) in ctx.binding.design_databases() {
            let path = checked(file)?;
            let rel = path
                .strip_prefix(root)
                .map_err(|_| bad("external database outside isolated root"))?
                .to_owned();
            ensure(
                designs.insert(number, rel).is_none(),
                format!("duplicate DBNO {number}"),
            )?;
        }
        // Acquire the complete write set in numerical DBNO order before
        // reading any preimage. Publication order is independently primary-first.
        let mut locked = BTreeMap::new();
        if let Some(writes) = writers {
            for &n in writes {
                let rel = designs
                    .get(&n)
                    .ok_or_else(|| bad(format!("missing participant {n}")))?;
                locked.insert(n, PageFile::guarded(&root.join(rel))?);
            }
        }
        let mut files = BTreeMap::new();
        let mut manifest = BTreeMap::new();
        let mut bytes = 0u64;
        for rel in paths {
            let path = root.join(&rel);
            let db = designs.iter().find(|(_, p)| *p == &rel).map(|(&n, _)| n);
            let guard = if let Some(file) = db.and_then(|n| locked.remove(&n)) {
                FileGuard::Write(file)
            } else {
                FileGuard::Read(storage::reader(&path).map_err(bad)?)
            };
            let mut input = Input {
                path,
                guard: Some(guard),
                fingerprint: None,
            };
            let size = input.handle().metadata()?.len();
            bytes = bytes
                .checked_add(size)
                .ok_or_else(|| bad("project size overflow"))?;
            let digest = if let Some(number) = db {
                let fp = storage::fingerprint(&input.path, input.handle()).map_err(bad)?;
                ensure(fp["dbno"] == number, "incorrect design binding")?;
                let digest = string(&fp, "sha256")?.to_owned();
                input.fingerprint = Some(fp);
                digest
            } else {
                storage::file_id(input.handle()).map_err(bad)?;
                hash(&input.path)?
            };
            manifest.insert(rel.clone(), json!({"sha256":digest,"bytes":size}));
            files.insert(rel, input);
        }
        let snap = Self {
            files,
            designs,
            manifest: json!({"files":manifest,"dirs":dirs,"schema":schema}),
            _schema_files: schema_files,
            bytes,
        };
        snap.check_tree(root)?;
        let pinned = ProjectContext::open(cfg)?;
        ensure(
            project_dirs(&pinned, root)? == allowed
                && pinned.binding.databases == ctx.binding.databases
                && schema_hashes(&pinned)? == snap.manifest["schema"],
            "project binding changed while opening",
        )?;
        Ok(snap)
    }

    /// Rebind only participants to disposable copies. Non-participants and
    /// catalogues stay protected by this snapshot for the whole preview.
    pub(super) fn with_preview_files<T>(
        &self,
        dir: &Path,
        mut run: impl FnMut(&mut dyn FnMut(u32) -> Result<PathBuf>) -> Result<T>,
    ) -> Result<T> {
        let root = dir.join("preview");
        fs::create_dir(&root)?;
        let mut cleanup = PartialCopy::new(&root);
        let mut copy = |number: u32| {
            let input = self.design(number)?;
            let rel = PathBuf::from(format!("preview-{number}.db"));
            let dst = root.join(&rel);
            storage::space(
                &root,
                input.handle().metadata()?.len().saturating_add(1024 * 1024),
            )
            .map_err(bad)?;
            let fp = storage::publish_copy(
                &input.path,
                input.handle(),
                &dst,
                &input.fingerprint()?,
                false,
            )
            .map_err(bad)?;
            cleanup
                .created
                .insert(rel, string(&fp, "file_id")?.to_owned());
            Ok(dst)
        };
        let result = run(&mut copy);
        drop(cleanup);
        ensure(
            !root.try_exists()?,
            format!("preview cleanup incomplete: {}", root.display()),
        )?;
        result
    }

    pub(super) fn copy_to(&self, dst: &Path) -> Result<BTreeMap<PathBuf, String>> {
        copy_tree(&self.files, &self.manifest, self.bytes, dst)
    }

    // Publication and recovery must preserve every file we created. The
    // design-only identities in a write plan have a separate, narrower scope.
    pub(super) fn verify_copy_ids(&self, created: &BTreeMap<PathBuf, String>) -> Result<()> {
        ensure(
            self.files.len() == created.len(),
            "restored file count changed",
        )?;
        for (rel, input) in &self.files {
            let id = storage::file_id(input.handle()).map_err(bad)?;
            ensure(
                created.get(rel) == Some(&id),
                format!("restored file identity changed: {}", rel.display()),
            )?;
        }
        Ok(())
    }
}

// The source can contain a mixture of old and newly published heads. Enumerate
// the real tree, never create a path taken solely from a supplied JSON file.
pub(super) fn copy_preimages(
    root: &Path,
    dst: &Path,
    dependencies: &Value,
    replacements: &BTreeMap<PathBuf, PathBuf>,
    markers: &BTreeSet<PathBuf>,
    guards: &mut Vec<File>,
) -> Result<BTreeMap<PathBuf, String>> {
    let (dirs, paths) = list_tree_except(root, markers)?;
    let expected = dependencies["files"]
        .as_object()
        .ok_or_else(|| bad("missing file list"))?;
    ensure(
        dependencies["dirs"] == json!(dirs) && paths.len() == expected.len(),
        "recovery tree differs from preview",
    )?;
    let mut files = BTreeMap::new();
    let mut total = 0u64;
    for rel in paths {
        let key = rel
            .to_str()
            .ok_or_else(|| bad("invalid project file name"))?;
        let data = expected
            .get(key)
            .ok_or_else(|| bad("unexpected recovery input"))?;
        let path = replacements
            .get(&rel)
            .cloned()
            .unwrap_or_else(|| root.join(&rel));
        let handle = storage::reader(&path).map_err(bad)?;
        storage::file_id(&handle).map_err(bad)?;
        let length = handle.metadata()?.len();
        ensure(
            data["bytes"] == length && data["sha256"] == hash(&path)?,
            format!("changed recovery input {key}"),
        )?;
        total = total
            .checked_add(length)
            .ok_or_else(|| bad("project size overflow"))?;
        files.insert(
            rel,
            Input {
                path,
                guard: Some(FileGuard::Read(handle)),
                fingerprint: None,
            },
        );
    }
    ensure(
        replacements.keys().all(|p| files.contains_key(p)),
        "participant absent from manifest",
    )?;
    let created = copy_tree(&files, dependencies, total, dst)?;
    ensure(
        list_tree_except(root, markers)? == (dirs, files.keys().cloned().collect()),
        "recovery source tree changed",
    )?;
    for mut file in files.into_values() {
        if let Some(FileGuard::Read(handle)) = file.guard.take() {
            guards.push(handle);
        }
    }
    Ok(created)
}

fn copy_tree(
    files: &BTreeMap<PathBuf, Input>,
    manifest: &Value,
    bytes: u64,
    dst: &Path,
) -> Result<BTreeMap<PathBuf, String>> {
    storage::space(dst, bytes.saturating_add(64 * 1024 * 1024)).map_err(bad)?;
    fs::create_dir(dst)?;
    let mut partial = PartialCopy::new(dst);
    populate(files, manifest, dst, &mut partial)?;
    partial.keep = true;
    Ok(std::mem::take(&mut partial.created))
}

fn populate(
    files: &BTreeMap<PathBuf, Input>,
    manifest: &Value,
    dst: &Path,
    partial: &mut PartialCopy<'_>,
) -> Result<()> {
    for rel in manifest["dirs"]
        .as_array()
        .ok_or_else(|| bad("missing directory list"))?
        .iter()
        .skip(1)
    {
        let path = dst.join(rel.as_str().ok_or_else(|| bad("invalid directory"))?);
        let parent = path.parent().ok_or_else(|| bad("invalid directory"))?;
        ensure(checked(parent)? == parent, "redirected copy parent")?;
        fs::create_dir(&path)?;
        partial.dirs.push(path);
    }
    for (rel, src) in files {
        let path = dst.join(rel);
        let parent = path.parent().ok_or_else(|| bad("invalid file parent"))?;
        ensure(checked(parent)? == parent, "redirected copy parent")?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        partial
            .created
            .insert(rel.clone(), storage::file_id(&file).map_err(bad)?);
        io::copy(&mut File::open(&src.path)?, &mut file)?;
        file.flush()?;
        file.sync_all()?;
        let expected = &manifest["files"][rel.to_str().ok_or_else(|| bad("invalid file name"))?];
        ensure(
            hash(&path)? == expected["sha256"],
            "short or changed project copy",
        )?;
    }
    Ok(())
}

impl Snapshot {
    /// Use the MDB order. Equal bytes in another project file do not identify a catalogue.
    pub(super) fn catalogue_inputs(&self, ctx: &ProjectContext, root: &Path) -> Result<Value> {
        let mut rows = Vec::new();
        let mut seen = BTreeSet::new();
        for mount in ctx.catalogue.mounts() {
            let path = checked(&mount.path)?;
            let rel = path
                .strip_prefix(root)
                .map_err(|_| bad("external catalogue"))?;
            let input = self
                .files
                .get(rel)
                .ok_or_else(|| bad("unbound catalogue"))?;
            let mut reader = ReadOnlyEngine::open(&path)?;
            ensure(
                seen.insert(mount.dbno)
                    && reader.descriptor().db_mark == mount.dbno
                    && reader.descriptor().db_type_name().as_deref() == Some("CATA")
                    && reader.session().sesno == mount.sesno
                    && reader.extent_paths().len() == 1
                    && storage::file_id(input.handle()).map_err(bad)?
                        == storage::file_id(reader.pages_mut().reader().primary_file())
                            .map_err(bad)?,
                format!("invalid catalogue binding {}", mount.dbno),
            )?;
            let key = rel.to_str().ok_or_else(|| bad("invalid catalogue name"))?;
            rows.push(json!({"dbno":mount.dbno, "session":mount.sesno,
                "relative":key, "sha256":self.manifest["files"][key]["sha256"],
                "file_id":storage::file_id(input.handle()).map_err(bad)?}));
        }
        Ok(json!(rows))
    }

    pub(super) fn check_catalogues(
        &self,
        ctx: &ProjectContext,
        root: &Path,
        plan: &Value,
        copy: bool,
    ) -> Result<()> {
        let mut actual = self.catalogue_inputs(ctx, root)?;
        let mut expected = plan["catalogue_inputs"].clone();
        if !copy {
            return ensure(actual==expected, "catalogue identity, session or mount order changed since preview; create a new plan");
        }
        for rows in [&mut actual, &mut expected] {
            for item in rows
                .as_array_mut()
                .ok_or_else(|| bad("missing catalogue inputs"))?
            {
                item.as_object_mut()
                    .ok_or_else(|| bad("invalid catalogue input"))?
                    .remove("file_id");
            }
        }
        ensure(
            actual == expected,
            "copied catalogue binding differs from preview",
        )
    }

    pub(super) fn identities(&self) -> Result<Value> {
        let mut ids = BTreeMap::new();
        for &n in self.designs.keys() {
            ids.insert(n, self.design(n)?.fingerprint()?["file_id"].clone());
        }
        Ok(json!(ids))
    }
    pub(super) fn check_tree(&self, root: &Path) -> Result<()> {
        let (dirs, paths) = list_tree(root)?;
        ensure(
            self.manifest["dirs"] == json!(dirs) && self.files.keys().eq(&paths),
            "project tree changed",
        )
    }
    pub(super) fn recheck(&self, root: &Path) -> Result<()> {
        let (dirs, paths) = list_tree(root)?;
        ensure(
            self.manifest["dirs"] == json!(dirs) && paths.len() == self.files.len(),
            "source tree changed",
        )?;
        for rel in paths {
            ensure(
                hash(&root.join(&rel))?
                    == self.manifest["files"]
                        [rel.to_str().ok_or_else(|| bad("invalid file name"))?]["sha256"],
                "source bytes changed",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_copy_only_discards_files_it_created() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("partial");
        fs::create_dir(&root).unwrap();
        let owned = root.join("owned");
        let changed = root.join("swapped");
        let user = root.join("unrelated");
        fs::write(&owned, b"ours").unwrap();
        fs::write(&changed, b"original").unwrap();
        fs::write(&user, b"other").unwrap();
        {
            let mut partial = PartialCopy::new(&root);
            for path in [&owned, &changed] {
                partial.created.insert(
                    path.strip_prefix(&root).unwrap().to_owned(),
                    storage::file_id(&File::open(path).unwrap()).unwrap(),
                );
            }
            fs::rename(&changed, root.join("old")).unwrap();
            fs::write(&changed, b"replacement").unwrap();
        }
        assert!(!owned.exists());
        assert_eq!(fs::read(&changed).unwrap(), b"replacement");
        assert_eq!(fs::read(&user).unwrap(), b"other");
    }
}
