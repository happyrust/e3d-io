//! The Corpus of the write path's third phase (`.kiro/specs/write-path-phase-3`,
//! requirements, Glossary): the installed databases every Corpus check runs
//! over, named here once.
//!
//! A list, not `E3D_CORPUS_ROOTS`: a check the spec makes a gate (requirement
//! 2.2 — a Corpus test, 0 failed and not skipped) must not turn into a skip
//! because a variable is unset. That variable names whole installations for
//! the release-mode gates that walk them (`refno_dbno_corpus.rs`), which is a
//! different question.

#![allow(dead_code)]

pub const AMS8000: &str = super::ams000!("ams8000_0001");
pub const AMS7999: &str = super::ams000!("ams7999_0001");
pub const AMS7351: &str = super::ams000!("ams7351_0001");
pub const AMS251142: &str = super::ams000!("ams251142_0001");
pub const TES023: &str = super::tes000!("TES023");

/// The databases the requirements name.
pub const CORPUS: &[&str] = &[AMS8000, AMS7999, AMS7351, AMS251142, TES023];

/// SPAMAP_Baseline: `ams8000_0001` as of session 640, the table the
/// 2026-09-22 evidence counted. Selected by number, so the sessions E3D has
/// saved onto the file since do not move it.
pub const SPAMAP_BASELINE: &str = AMS8000;
pub const SPAMAP_BASELINE_SESSION: u32 = 640;

/// Requirement 4.20's input: `ams8000_0001` after
/// `tools/e3d/spamap_probes/selfcheck_e3dio_box_xlen.pml` — e3d-io inserts
/// the BOX `24384/26484` in session 647, E3D sets its XLEN to 301 and
/// SAVEWORKs session 648 — pinned with its SHA-256 (`MANIFEST.tsv` beside it).
pub const SPAMAP_4_20: &str = super::pinned!(r"spamap-4-20\ams8000_0001");
pub const SPAMAP_4_20_SESSION: u32 = 648;
pub const SPAMAP_4_20_SHA256: &str = "F2BB27BDCCD9C2EDDCA0B928F5D0BBF64C01521CE1F6DC8BC9E62858D27A33B2";

fn page0_word(path: &str, word: usize) -> u32 {
    let bytes = std::fs::read(path).expect("read the database");
    u32::from_be_bytes(bytes[word * 4..word * 4 + 4].try_into().unwrap())
}

/// Page 0's `ACCMOD` (word 4) is 1, `ACCESS Multiwrite`.
pub fn is_multiwrite(path: &str) -> bool {
    page0_word(path, 4) == 1
}

/// The bucket a new session numbers in, as `2GNE` picks it
/// (`docs/evidence/2026-12-07-b3-new-extent.md`): page 1's first entry nobody
/// claims, else the bucket `NXTBKT` (page 0 word 12) opens.
pub fn session_bucket(path: &str, page1: &e3d_io::meta::bucket::BucketTable) -> u32 {
    if let Some(entry) = page1.entries.iter().find(|entry| entry.extra == 0) {
        return entry.extent_word0;
    }
    let (dbno, nxtbkt) = (page0_word(path, 2), page0_word(path, 12));
    (dbno & 0x1FFF) | ((nxtbkt | (dbno & 0x3E000)) << 13)
}
