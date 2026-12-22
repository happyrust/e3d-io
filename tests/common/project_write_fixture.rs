//! Disposable project roots for the project-write integration tests.
//! Set E3DIO_SAMPLES_AMS000 to use a frozen corpus: missing files are errors,
//! and neither the CLI nor the library is given the installed project as a fallback.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// Check every byte without holding an entire catalogue in memory.
pub fn file_sha256(path: &Path) -> sha2::digest::Output<sha2::Sha256> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).unwrap_or_else(|e| panic!("hash {}: {e}", path.display()));
    hash.finalize()
}

const FROZEN_ENV: &str = "E3DIO_SAMPLES_AMS000";
const INSTALLED_ROOT: &str = r"D:\AVEVA\Projects\E3D3.1";
const FROZEN_DEFAULT: &str = r"D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000";

const SANDBOX_FILES: &[&str] = &[
    "amssys",
    "amscom",
    "ams1112_0001",
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams6890_0001",
    "ams7000_0001",
    "ams7326_0001",
    "ams7327_0001",
    "ams7742_0001",
    "ams7997_0001",
    "ams7998_0001",
    "ams7999_0001",
    "ams8000_0001",
];

fn configured_frozen() -> Option<PathBuf> {
    env::var_os(FROZEN_ENV).map(PathBuf::from)
}

fn copy_files(source: &Path, files: &[&str], allow_missing: bool) -> io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let db_dir = dir.path().join("AvevaMarineSample/ams000");
    fs::create_dir_all(&db_dir)?;
    for name in files {
        let from = source.join(name);
        if allow_missing && !from.exists() {
            continue;
        }
        fs::copy(&from, db_dir.join(name))
            .map_err(|err| io::Error::new(err.kind(), format!("copy {}: {err}", from.display())))?;
    }
    Ok(dir)
}

fn frozen_copy(source: &Path, files: &[&str]) -> tempfile::TempDir {
    copy_files(source, files, false).unwrap_or_else(|err| {
        panic!("cannot copy frozen project: {err}; set {FROZEN_ENV} to a frozen AMS ams000")
    })
}

/// Existing tests still support the installed corpus when no override was requested.
pub fn legacy_sandbox() -> Option<tempfile::TempDir> {
    if let Some(source) = configured_frozen() {
        return Some(frozen_copy(&source, SANDBOX_FILES));
    }
    let source = Path::new(INSTALLED_ROOT).join("AvevaMarineSample/ams000");
    if !source.join("amssys").is_file() {
        return None;
    }
    copy_files(&source, SANDBOX_FILES, true).ok()
}

/// Under a frozen override, all lookups must resolve within the temporary directory.
pub fn project_roots(sandbox: &Path) -> Vec<PathBuf> {
    let mut roots = vec![sandbox.to_owned()];
    if configured_frozen().is_none() {
        roots.push(PathBuf::from(INSTALLED_ROOT));
    }
    roots
}

/// New refusal tests have no installed-project mode and cannot pass by skipping.
#[allow(dead_code)] // This module also serves the project_write integration binary.
pub fn phase3_sandbox(files: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let source = configured_frozen().unwrap_or_else(|| PathBuf::from(FROZEN_DEFAULT));
    (frozen_copy(&source, files), source)
}

/// Complete the design set of the sandbox's original AMS /ALL declaration.
/// Preserve any databases already edited in the sandbox. Additional project
/// roots are inputs only and are never passed to the writer.
#[allow(dead_code)]
pub fn complete_design_set(sandbox: &Path) {
    use e3d_io::write::{ProjectContext, ProjectOpenConfig};
    let extra = env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT")
        .map(PathBuf::from)
        .expect("set E3DIO_EQUIPMENT_MOVE_ROOT to isolated AMS + ACP + SCB for MDB-wide writes");
    let cfg = |root: &Path| {
        ProjectOpenConfig::new(
            vec![root.to_owned()],
            "AMS",
            "/ALL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31"),
        )
    };
    let source = ProjectContext::open(&cfg(&extra)).unwrap();
    assert!(source.binding.declaration_complete);
    let copy = |file: &Path| {
        let rel = file.strip_prefix(&extra).expect("database outside input");
        let dest = sandbox.join(rel);
        if !dest.exists() {
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            assert!(file.symlink_metadata().unwrap().is_file());
            fs::copy(file, &dest).unwrap();
            assert_eq!(file_sha256(&dest), file_sha256(file));
        }
    };
    for (project, code) in [("AvevaCatalogue", "acp"), ("SCB", "scb")] {
        for suffix in ["sys", "com"] {
            copy(
                &extra
                    .join(project)
                    .join(format!("{code}000/{code}{suffix}")),
            );
        }
    }
    for (_, file) in source.binding.design_databases() {
        copy(file);
    }
    let local = ProjectContext::open(&cfg(sandbox)).unwrap();
    assert!(local.binding.declaration_complete);
    assert!(local
        .binding
        .databases
        .iter()
        .all(|d| d.declared.styp.is_some()
            && (d.declared.styp != Some(e3d_io::mdb::DESI_STYP)
                || d.path.as_ref().is_some_and(|p| p.starts_with(sandbox)))));
    assert_eq!(
        source.binding.design_databases().len(),
        local.binding.design_databases().len()
    );
}
