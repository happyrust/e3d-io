//! Page 0 and page 1 of every database in the frozen samples, parsed and
//! written back, are the pages that were read: `DbDescriptor::to_page` and
//! `BucketTable::to_page` are the inverses of their parsers on real files,
//! the words no field names included.
//!
//! The roots are the three the sample freeze covers (`sample_roots`): the
//! Marine `ams000`, the `TEST` project's `TES000` and the pinned write
//! fixtures. A file is a database when `DbDescriptor::probe_file` takes it
//! (page 0 parses and page 1 carries the signature); the others are listed by
//! name so a database the probe missed would show.

mod common;

use std::io::Read;
use std::path::{Path, PathBuf};

use common::sample_roots::PINNED_DIR;
use common::{AMS000_DIR, TES000_DIR};
use e3d_io::meta::bucket::BucketTable;
use e3d_io::DbDescriptor;

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Pages 0 and 1 of `path`, `page_bytes` each.
fn first_two_pages(path: &Path, page_bytes: usize) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut file = std::fs::File::open(path)?;
    let mut pages = vec![0u8; 2 * page_bytes];
    file.read_exact(&mut pages)?;
    let page1 = pages.split_off(page_bytes);
    Ok((pages, page1))
}

/// What went wrong on one file, or `None` when both pages came back.
fn round_trip(path: &Path, descriptor: &DbDescriptor) -> Option<String> {
    let (page0, page1) = match first_two_pages(path, descriptor.page_size as usize) {
        Ok(pages) => pages,
        Err(e) => return Some(format!("read pages 0 and 1: {e}")),
    };
    let mut problems = Vec::new();
    match DbDescriptor::parse(&page0).map_err(|e| e.to_string()).and_then(|d| d.to_page().map_err(|e| e.to_string())) {
        Ok(written) if written == page0 => {}
        Ok(written) => problems.push(format!("page 0 differs at {} byte(s)", differing(&written, &page0))),
        Err(e) => problems.push(format!("page 0: {e}")),
    }
    let size = descriptor.page_size_typed();
    match BucketTable::parse(&page1).and_then(|t| t.to_page(size).map_err(|e| e.to_string())) {
        Ok(written) if written == page1 => {}
        Ok(written) => problems.push(format!("page 1 differs at {} byte(s)", differing(&written, &page1))),
        Err(e) => problems.push(format!("page 1: {e}")),
    }
    (!problems.is_empty()).then(|| problems.join("; "))
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count() + a.len().abs_diff(b.len())
}

#[test]
fn every_sample_database_writes_its_pages_0_and_1_back_byte_for_byte() {
    let roots = [("ams000", AMS000_DIR), ("TES000", TES000_DIR), ("phase3", PINNED_DIR)];
    if common::missing(&roots.map(|(_, root)| root)) {
        return;
    }

    let mut databases = 0;
    let mut others = Vec::new();
    let mut exceptions = Vec::new();
    let mut per_root = Vec::new();
    for (name, root) in roots {
        let mut here = 0;
        for path in files_under(Path::new(root)) {
            let descriptor = match DbDescriptor::probe_file(&path) {
                Ok(Some(descriptor)) => descriptor,
                Ok(None) => {
                    others.push(path.display().to_string());
                    continue;
                }
                Err(e) => {
                    exceptions.push(format!("{}: probe: {e}", path.display()));
                    continue;
                }
            };
            here += 1;
            if let Some(problem) = round_trip(&path, &descriptor) {
                exceptions.push(format!("{}: {problem}", path.display()));
            }
        }
        databases += here;
        per_root.push(format!("{name} {here} ({root})"));
    }

    eprintln!(
        "pages 0 and 1 written back: {databases} database files [{}], {} exception(s); {} other file(s) are not databases: {others:?}",
        per_root.join(", "),
        exceptions.len(),
        others.len(),
    );
    assert!(databases > 0, "no database file under the sample roots");
    assert!(exceptions.is_empty(), "{} of {databases} database files do not round-trip:\n{}", exceptions.len(), exceptions.join("\n"));
}
