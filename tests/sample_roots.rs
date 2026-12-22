//! The sample roots (`tests/common/sample_roots.rs`): how a sample path is
//! made, that this binary runs under the roots it was built for, and that no
//! test goes around them.

mod common;

use std::path::{Path, PathBuf};

use common::sample_roots::{
    ams000, AMS000_DIR, AMS000_ENV, AMS000_INSTALLED, DEFAULT_PINNED_DIR, DRAFT31_DIR, DRAFT31_ENV,
    DRAFT31_INSTALLED, PINNED_DIR, PINNED_ENV, RETIRED_SAMPLE_DIRS, TES000_DIR, TES000_ENV,
    TES000_INSTALLED,
};

const AMS8000: &str = common::ams000!("ams8000_0001");
const TES023: &str = common::tes000!("TES023");

/// A path the macros make is the root, a separator and the file, and it is a
/// constant, so a test can still name its database once at the top.
#[test]
fn a_sample_path_is_its_root_and_its_file() {
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(AMS8000, format!("{AMS000_DIR}{sep}ams8000_0001"));
    assert_eq!(TES023, format!("{TES000_DIR}{sep}TES023"));
    assert_eq!(Path::new(AMS8000), ams000("ams8000_0001"));
    assert_eq!(Path::new(common::DRAFT31_LISTS), Path::new(DRAFT31_DIR).join("lists"));
    assert_eq!(
        Path::new(common::DRAFT31_THUMBS),
        Path::new(DRAFT31_DIR).join("gw").join("thumbs")
    );
}

/// The roots are compiled in. A binary built for one root and run while the
/// variable names another would read the wrong files and say nothing, so the
/// two are compared: unset means the installed directory, set means that
/// directory.
#[test]
fn this_binary_was_built_for_the_roots_the_environment_names() {
    for (variable, built, installed) in [
        (AMS000_ENV, AMS000_DIR, AMS000_INSTALLED),
        (TES000_ENV, TES000_DIR, TES000_INSTALLED),
        (PINNED_ENV, PINNED_DIR, DEFAULT_PINNED_DIR),
        (DRAFT31_ENV, DRAFT31_DIR, DRAFT31_INSTALLED),
    ] {
        let named = std::env::var(variable).ok().filter(|root| !root.is_empty());
        assert_eq!(
            built,
            named.as_deref().unwrap_or(installed),
            "{variable} is {named:?} now and this binary was built for {built}: rebuild the tests"
        );
    }
}

/// No test spells an installed sample root out. Every `ams000` / `TES000` path
/// is made from `common::AMS000_DIR`, `common::ams000!` or their `TES000`
/// twins (`crate::sample_roots` in the library's unit tests); a path written
/// out in full would stay on the installed directory when the variables point
/// the rest of the tests at a frozen copy.
#[test]
fn no_test_names_an_installed_sample_root_directly() {
    let offenders = lines_naming(&[spelled(AMS000_INSTALLED), spelled(TES000_INSTALLED)]);
    assert!(
        offenders.is_empty(),
        "{} line(s) name an installed sample root directly:\n{}",
        offenders.len(),
        offenders.join("\n")
    );
}

/// Nor the pinned fixtures. `sample_roots::PINNED_DIR` is their one
/// definition; a path written out in full stays behind when they move, and
/// the directories they moved out of must not come back.
#[test]
fn no_test_names_the_pinned_fixtures_directly() {
    let mut roots = vec![spelled(DEFAULT_PINNED_DIR), spelled(PINNED_DIR)];
    roots.extend(RETIRED_SAMPLE_DIRS.iter().copied().map(spelled));
    let offenders = lines_naming(&roots);
    assert!(
        offenders.is_empty(),
        "{} line(s) name a pinned-fixture directory directly:\n{}",
        offenders.len(),
        offenders.join("\n")
    );
}

/// Every code line under `tests/` and `src/`, outside the file that defines
/// the roots, that spells one of `roots` out. `roots` are as [`spelled`].
fn lines_naming(roots: &[String]) -> Vec<String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let definition = crate_dir
        .join("tests")
        .join("common")
        .join("sample_roots.rs");

    let mut offenders = Vec::new();
    for dir in ["tests", "src"] {
        for file in rust_files(&crate_dir.join(dir)) {
            if file == definition {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("a source file reads");
            for (at, line) in text.lines().enumerate() {
                // A comment may say where a sample is installed; code may not.
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let line = spelled(line);
                if roots.iter().any(|root| line.contains(root.as_str())) {
                    let shown = file.strip_prefix(crate_dir).unwrap_or(&file);
                    offenders.push(format!("{}:{}", shown.display(), at + 1));
                }
            }
        }
    }
    offenders
}

/// A path as it is compared here: one separator between components, however
/// the source wrote it (`\`, `\\` or `/`), and one case.
fn spelled(text: &str) -> String {
    text.split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\\")
        .to_ascii_lowercase()
}

/// Every `.rs` file under `dir`, in a stable order.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a source directory lists") {
            let path = entry.expect("a directory entry reads").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}
