//! Where the tests read the two live sample projects from.
//!
//! `ams000` and `TES000` are live: E3D saves onto them, so a count, a hash or
//! a gate measured on the installed files stops being comparable the next time
//! someone works in the project. A frozen copy of a project directory does not
//! move, and these two variables point the tests at one:
//!
//! ```text
//! set E3DIO_SAMPLES_AMS000=D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000
//! set E3DIO_SAMPLES_TES000=D:\work\plant-code\e3d-io-samples\TEST\TES000
//! cargo test
//! ```
//!
//! Unset, each root is the installed directory, so a plain `cargo test` reads
//! what it always read.
//!
//! The variables are read when the tests are **compiled** (`option_env!`), not
//! when they run: a sample path stays a `const`, which is what lets a test
//! keep naming its database once at the top of the file. Cargo tracks the two
//! variables and rebuilds the tests that use them when either changes, and
//! `tests/sample_roots.rs` compares the compiled-in roots with the variables
//! at run time.
//!
//! The pinned write fixtures (`PINNED_DIR`) are defined here too. They are a
//! third thing: copies of single files, taken once, that the write tests copy
//! again before writing. `E3DIO_WRITE_FIXTURES` selects the same directory
//! for constant paths and for runtime copies in `tests/common/write_fixture.rs`.
//!
//! This file is the one place that spells the installed directories and the
//! pinned directory out. It is also compiled into the library's own unit tests
//! (`src/lib.rs`), which is why it sits apart from the rest of `tests/common`.
//!
//! Not covered: the other installed projects (`AvevaCatalogue`,
//! `AvevaPlantSample`, the E3D 2.1 installation), which nothing freezes, and
//! `examples/`, which are run by hand on a path given on the command line.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Names another directory than the installed `ams000`.
pub const AMS000_ENV: &str = "E3DIO_SAMPLES_AMS000";
/// Names another directory than the installed `TES000`.
pub const TES000_ENV: &str = "E3DIO_SAMPLES_TES000";

/// The E3D 3.1 Marine sample project as installed.
pub const AMS000_INSTALLED: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000";
/// The local `TEST` project as installed.
pub const TES000_INSTALLED: &str = r"D:\AVEVA\Projects\E3D3.1\TEST\TES000";

/// The directory the Marine sample's databases are read from.
pub const AMS000_DIR: &str = match option_env!("E3DIO_SAMPLES_AMS000") {
    Some(root) if !root.is_empty() => root,
    _ => AMS000_INSTALLED,
};
/// The directory the `TEST` project's databases are read from.
pub const TES000_DIR: &str = match option_env!("E3DIO_SAMPLES_TES000") {
    Some(root) if !root.is_empty() => root,
    _ => TES000_INSTALLED,
};

/// Names another directory than [`PINNED_DIR`] for the pinned write fixtures.
/// Read when a test runs, by `write_fixture::copy_source`.
pub const PINNED_ENV: &str = "E3DIO_WRITE_FIXTURES";

/// The pinned write fixtures: the copies `tools/golden/snapshot.ps1` takes of
/// the samples the write tests copy, on which the golden hashes were recorded.
///
/// Not at a drive root and not under a gate's scratch directory. The earlier
/// home, `D:\e3dio-fixtures\phase3`, was lost twice (before 2026-11-29 and
/// on 2026-12-02), and the second time the frozen project copy under
/// `D:\e3dio-parity`, a gate's scratch directory, went with it. Nothing in
/// this repository deletes either.
pub const PINNED_DIR: &str = match option_env!("E3DIO_WRITE_FIXTURES") {
    Some(root) if !root.is_empty() => root,
    _ => r"D:\work\plant-code\e3d-io-samples\phase3",
};

/// Where the pinned fixtures and the frozen project copy used to be. Named
/// here, in the one file `tests/sample_roots.rs` does not scan, so that the
/// guard there can refuse them.
pub const RETIRED_SAMPLE_DIRS: [&str; 2] = [r"D:\e3dio-fixtures", r"D:\e3dio-parity"];

/// `root<sep>file` as bytes, for a `const` path: the `sample!` macro in
/// `tests/common/mod.rs` is the caller. `N` is `root.len() + 1 + file.len()`.
pub const fn joined<const N: usize>(root: &str, file: &str) -> [u8; N] {
    const PATH_SEP: u8 = if cfg!(windows) { b'\\' } else { b'/' };
    let (root, file) = (root.as_bytes(), file.as_bytes());
    assert!(N == root.len() + 1 + file.len());
    let mut out = [PATH_SEP; N];
    let mut at = 0;
    while at < root.len() {
        out[at] = root[at];
        at += 1;
    }
    let mut from = 0;
    while from < file.len() {
        out[root.len() + 1 + from] = file[from];
        from += 1;
    }
    out
}

/// `file` under the Marine sample root, for a path built at run time.
pub fn ams000(file: &str) -> PathBuf {
    Path::new(AMS000_DIR).join(file)
}

/// `file` in the pinned write fixtures, for a path built at run time.
pub fn pinned(file: &str) -> PathBuf {
    Path::new(PINNED_DIR).join(file)
}
