//! `CatalogueSource` against real catalogue files
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, requirement 2.10 and 6.3).
//!
//! Read-side tests open the pinned corpus databases where they are; nothing
//! here copies a database, because the point is exactly that a mount does not
//! touch the file. The two fixtures are the pinned snapshot's `DESI` design
//! database (a database whose type resolves `desvir.dat`) and its `DICT`
//! dictionary (a different type, so the template is chosen from the file
//! rather than from the caller).
//!
//! None of these report a skip: the pinned snapshot is part of the fixture set
//! the mission froze, and `skip_messages` has no headroom left.

use std::fs;
use std::path::{Path, PathBuf};

use e3d_io::engine::ScanTier;
use e3d_io::refno::RefNo;
use e3d_io::schema::{bundled_schema_root, SchemaPack};
use e3d_io::spatial::branch::catalogue::{CatalogueMountError, CatalogueSource};
use e3d_io::spatial::branch::CatalogueBreak;
use e3d_io::ReadOnlyEngine;
use sha2::{Digest, Sha256};

const PINNED_DIR: &str = r"D:\e3dio-fixtures\phase3";
const DESI_DB: &str = r"D:\e3dio-fixtures\phase3\ams251142_0001";
const DICT_DB: &str = r"D:\e3dio-fixtures\phase3\ams5100_0001";

fn schema() -> SchemaPack {
    SchemaPack::open_version(bundled_schema_root(), "e3d31").expect("the shipped pack opens")
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

/// `(name, length)` of every entry beside `path`, sorted.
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
fn mounting_a_real_catalogue_leaves_every_byte_and_the_directory_alone() {
    let path = Path::new(DESI_DB);
    let before = fs::read(path).expect("read the pinned database");
    let before_listing = listing(path);

    let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
    let mount = source
        .mount(path)
        .expect("mount the pinned database")
        .clone();
    let refno = an_existing_refno(path);
    source
        .element(refno, "SPRE", refno)
        .expect("the element resolves inside its own database");
    drop(source);

    let after = fs::read(path).expect("read the pinned database again");
    assert_eq!(sha256(&before), sha256(&after), "SHA-256 changed");
    assert_eq!(before.len(), after.len(), "length changed");
    assert_eq!(before_listing, listing(path), "the directory changed");
    assert_eq!(
        mount.canonical,
        fs::canonicalize(path).expect("canonicalize")
    );
    assert!(mount.sesno > 0);
}

#[test]
fn the_template_follows_the_database_type_the_file_reports() {
    // `ams5100_0001` is a DICT database and `ams251142_0001` a DESI one; both
    // open through the same source, which is only possible if the template is
    // resolved from the descriptor rather than assumed.
    let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
    let desi = source
        .mount(DESI_DB)
        .expect("mount the design-type file")
        .clone();
    let dict = source.mount(DICT_DB).expect("mount the dictionary").clone();
    assert_ne!(desi.dbno, dict.dbno);
    assert_eq!(source.mounts().len(), 2, "two files, two mounts");
    let order: Vec<PathBuf> = source
        .mounts()
        .iter()
        .map(|mount| mount.path.clone())
        .collect();
    assert_eq!(order, vec![PathBuf::from(DESI_DB), PathBuf::from(DICT_DB)]);
}

#[test]
fn a_missing_catalogue_path_is_an_error_that_names_it() {
    let missing = Path::new(PINNED_DIR).join("no-such-catalogue_0001");
    let mut source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
    let error = source
        .mount(&missing)
        .expect_err("a missing path is an error");
    assert!(
        matches!(error, CatalogueMountError::NotFound { .. }),
        "expected NotFound, got {error:?}"
    );
    assert!(
        error
            .to_string()
            .contains(missing.to_string_lossy().as_ref()),
        "the error must name the path: {error}"
    );
    assert!(
        source.mounts().is_empty(),
        "a failed mount registers nothing"
    );
}

#[test]
fn the_same_catalogue_opens_in_two_sources_read_only() {
    let mut left = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
    let mut right = CatalogueSource::new(&schema()).expect("a second source");
    let left_mount = left.mount(DESI_DB).expect("mount on the first").clone();
    let right_mount = right.mount(DESI_DB).expect("mount on the second").clone();
    assert_eq!(left_mount, right_mount);
    let refno = an_existing_refno(Path::new(DESI_DB));
    assert_eq!(
        left.element(refno, "LSTU", refno)
            .expect("left resolves")
            .refno(),
        right
            .element(refno, "LSTU", refno)
            .expect("right resolves")
            .refno()
    );
}

#[test]
fn a_reference_into_a_database_nobody_mounted_is_a_not_mounted_break() {
    let source = CatalogueSource::new(&schema()).expect("a source from the shipped pack");
    let from = RefNo::new(1, 1);
    let target = RefNo::new(9_999, 1);
    let error = source
        .element(from, "SPRE", target)
        .expect_err("nothing is mounted, so nothing resolves");
    assert!(
        matches!(error.cause, CatalogueBreak::NotMounted { dbno } if dbno == target.dbno()),
        "expected NotMounted, got {error:?}"
    );
    assert_eq!(error.element, from);
    assert_eq!(error.attr, "SPRE");
    assert_eq!(error.value, target);
}
