use super::{fs, HashMap, Path, PathBuf, ReadOnlyEngine};
use e3d_io::page::io::extent_path;

pub struct CopyFiles {
    root: PathBuf,
    names: HashMap<String, Vec<PathBuf>>,
}

impl CopyFiles {
    pub fn scan(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| format!("--root: {e}"))?;
        let mut names: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| e.to_string())?;
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                if kind.is_symlink() {
                    continue;
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if entry
                        .metadata()
                        .map_err(|e| e.to_string())?
                        .file_attributes()
                        & 0x400
                        != 0
                    {
                        continue;
                    }
                }
                if kind.is_dir() {
                    dirs.push(entry.path());
                } else if kind.is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        names
                            .entry(name.to_ascii_lowercase())
                            .or_default()
                            .push(entry.path());
                    }
                }
            }
        }
        Ok(Self { root, names })
    }

    pub fn locate(&self, reported: &str) -> Result<PathBuf, String> {
        let mut parts = reported.rsplit(['/', '\\']);
        let name = parts.next().unwrap_or_default();
        if parts.any(|s| s == "..")
            || name.is_empty()
            || name == "."
            || name == ".."
            || name.contains([':', '\0'])
            || name.ends_with([' ', '.'])
        {
            return Err("unsafe database path in report".into());
        }
        let [file] = self
            .names
            .get(&name.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or_default()
        else {
            return Err(format!("missing or ambiguous file {name} under --root"));
        };
        let file = file.canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(&self.root) {
            return Err(format!("{name} resolves outside --root"));
        }
        if let Some(next) = extent_path(&file, 2) {
            if extent_path(&file, 1).as_ref() != Some(&file)
                || !matches!(fs::symlink_metadata(next), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(format!("expected a single primary extent for {name}"));
            }
        }
        Ok(file)
    }
}

pub fn open(path: &Path, dbno: u32) -> Result<ReadOnlyEngine, String> {
    let engine = ReadOnlyEngine::open(path).map_err(|e| e.to_string())?;
    let desc = engine.descriptor();
    if desc.db_mark != dbno {
        return Err(format!(
            "database number mismatch: expected {dbno}, found {}",
            desc.db_mark
        ));
    }
    if desc.db_type_name().as_deref() != Some("DESI") || desc.ext_no != 1 {
        return Err(format!(
            "database {dbno} is not a single-extent DESI database"
        ));
    }
    Ok(engine)
}
