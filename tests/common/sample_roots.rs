//! Where the tests read the two live sample projects from.
//!
//! `ams000` and `TES000` are live: E3D saves onto them, so a count, a hash or
//! a gate measured on the installed files stops being comparable the next time
//! someone works in the project. A frozen copy of a project directory does not
//! move, and these two variables point the tests at one:
//!
//! ```text
//! set E3DIO_SAMPLES_AMS000=D:\e3dio-parity\project\ams000
//! set E3DIO_SAMPLES_TES000=<a copy of TES000>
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
//! This file is the one place that spells the installed directories out. It is
//! also compiled into the library's own unit tests (`src/lib.rs`), which is
//! why it sits apart from the rest of `tests/common`.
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
