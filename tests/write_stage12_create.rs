//! `write::create` against the two databases ADMIN made
//! (`docs/evidence/2026-12-06-core-dll-db-create.md`): with the parameters
//! each was made with, the file e3d-io writes is the sample word for word,
//! except the words this crate always writes as its own. The new database
//! then opens, reports its two sessions, and takes a transaction.
//!
//! `ams0001_0001` is in the frozen Marine samples. `aps0101_0001` is the APS
//! blank project's DESI database (gen-model's
//! `tests/fixtures/e3d-blank-project/PortableBlank.zip`), copied into
//! `tests/fixtures/create/` because nothing frozen holds it.

mod common;

use std::path::Path;
use std::process::Command;

use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::page::PageSize;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::write::{
    create_database, database_image, CreateError, CreateRequest, SessionClock, SessionRequest, Transaction,
};
use e3d_io::{ReadOnlyEngine, RefNo};
use sha2::{Digest, Sha256};

const AMS0001: &str = common::ams000!("ams0001_0001");
const AMS0001_SHA256: &str = "6EF43CDE9E5FE2362DD564E9B2E2C87BBA5BEB4F10FEA82C323976C6255FEB60";
const APS0101: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/create/aps0101_0001");
const APS0101_SHA256: &str = "5C3D236CDB7DB317209C99E517EA8050BDDB3578349246051F53AC454C1214F2";
const DESCRIPTOR_EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");
const WRITE_EXE: &str = env!("CARGO_BIN_EXE_e3d-write");

/// The banner both samples carry after the user and the time.
const ADMIN_1_8_BANNER: &str = "using WINDOWS-NT 0.0 on DESKTOP-NGJ2UUD with AVEVA Administration Admin Mk1.8.0.0[A1800-020]  (WINDOWS-NT 6.3)  (27 Mar 2020 : 05:27)";

/// The words e3d-io writes as its own on every session page, and so cannot
/// equal what ADMIN wrote: `(page, word, name)`.
const OWN_WORDS: [(usize, usize, &str); 5] = [
    (4, 503, "session 1 DBVRSN engine tag, first half"),
    (4, 504, "session 1 DBVRSN engine tag, second half"),
    (8, 503, "session 2 DBVRSN engine tag, first half"),
    (8, 504, "session 2 DBVRSN engine tag, second half"),
    (8, 505, "session 2 RUNUM, the ADMIN session's writer number"),
];

fn date(year: u32, month: u32, day: u32, hour: u32, minute: u32, second: u32, millisecond: u32) -> SessionDate {
    SessionDate { year, month, day, hour, minute, second, millisecond }
}

fn page_size() -> PageSize {
    PageSize::from_header_words(512).unwrap()
}

/// `ams0001_0001` as ADMIN made it: user `dpc`, local 2026-08-28 02:16:34
/// (+8 h), session 2 three milliseconds after session 1 in `UDATE`.
fn ams0001_request(banner: &str) -> CreateRequest<'_> {
    CreateRequest {
        db_type: "DESI",
        dbno: 1,
        page_size: page_size(),
        format: 1,
        sub_type: 1,
        user: "dpc",
        creation_info: banner,
        created: SessionClock::fixed(date(2026, 8, 28, 2, 16, 34, 0), date(2026, 8, 27, 18, 16, 34, 226)),
        initial_elements: SessionClock::fixed(date(2026, 8, 28, 2, 16, 34, 0), date(2026, 8, 27, 18, 16, 34, 229)),
    }
}

fn ams0001_banner() -> String {
    format!("dpc at 02:16:34 on Fri, 28 Aug 2026 {ADMIN_1_8_BANNER}")
}

/// `aps0101_0001`: DBNO 101, not a Marine project, 2026-12-04 22:12:51.
fn aps0101_request(banner: &str) -> CreateRequest<'_> {
    CreateRequest {
        dbno: 101,
        sub_type: 0,
        created: SessionClock::fixed(date(2026, 12, 4, 22, 12, 51, 0), date(2026, 12, 4, 14, 12, 51, 916)),
        initial_elements: SessionClock::fixed(date(2026, 12, 4, 22, 12, 51, 0), date(2026, 12, 4, 14, 12, 51, 919)),
        ..ams0001_request(banner)
    }
}

fn aps0101_banner() -> String {
    format!("dpc at 22:12:51 on Fri, 4  Dec 2026 {ADMIN_1_8_BANNER}")
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02X}")).collect()
}

fn word(bytes: &[u8], index: usize) -> u32 {
    u32::from_be_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap())
}

/// Every `(page, word)` where the two files differ.
fn differing_words(ours: &[u8], theirs: &[u8]) -> Vec<(usize, usize, u32, u32)> {
    assert_eq!(ours.len(), theirs.len(), "both are ten 2048-byte pages");
    (0..ours.len() / 4)
        .filter(|&i| word(ours, i) != word(theirs, i))
        .map(|i| (i / 512, i % 512, word(ours, i), word(theirs, i)))
        .collect()
}

fn assert_only_own_words_differ(name: &str, ours: &[u8], sample: &[u8]) {
    let differ = differing_words(ours, sample);
    let at: Vec<(usize, usize)> = differ.iter().map(|&(p, w, _, _)| (p, w)).collect();
    let own: Vec<(usize, usize)> = OWN_WORDS.iter().map(|&(p, w, _)| (p, w)).collect();
    for &(page, word, ours, theirs) in &differ {
        eprintln!("{name}: page {page} word {word}: e3d-io {ours:#010X}, ADMIN {theirs:#010X}");
    }
    assert_eq!(at, own, "{name}: only {} differ", OWN_WORDS.map(|(_, _, n)| n).join(", "));
    let nonzero = (0..sample.len() / 4).filter(|&i| word(sample, i) != 0).count();
    eprintln!("{name}: {nonzero} non-zero words in the sample, {} different, all e3d-io's own", differ.len());
    assert_eq!(&ours[4 * 2048 + 503 * 4..4 * 2048 + 505 * 4], e3d_io::write::E3DIO_VERSION_TAG);
}

#[test]
fn ams0001_is_written_word_for_word_but_for_e3d_ios_own_words() {
    if common::missing(&[AMS0001]) {
        return;
    }
    let sample = std::fs::read(AMS0001).unwrap();
    assert_eq!(sha256(&sample), AMS0001_SHA256, "the frozen sample");
    let banner = ams0001_banner();
    let ours = database_image(&ams0001_request(&banner)).unwrap();
    assert_eq!(ours.len(), 20_480);
    assert_only_own_words_differ("ams0001_0001", &ours, &sample);
}

#[test]
fn aps0101_is_written_word_for_word_but_for_e3d_ios_own_words() {
    let sample = std::fs::read(APS0101).unwrap();
    assert_eq!(sha256(&sample), APS0101_SHA256, "the APS blank project's DESI database");
    let banner = aps0101_banner();
    let ours = database_image(&aps0101_request(&banner)).unwrap();
    assert_only_own_words_differ("aps0101_0001", &ours, &sample);
}

#[test]
fn a_new_database_opens_with_its_two_sessions_and_takes_a_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ams0001_0001");
    let banner = ams0001_banner();
    let created = create_database(&path, &ams0001_request(&banner)).unwrap();
    assert_eq!(created.world, RefNo::new(0x2001, 0));
    assert_eq!(created.mnum, RefNo::new(0x2001, 1));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 20_480);

    let mut engine = ReadOnlyEngine::open(&path).unwrap();
    let sessions = engine.sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    let world = engine.world().unwrap().expect("the WORL is where page 0 says");
    assert_eq!(world.refno, created.world);
    drop(engine);

    let output = Command::new(DESCRIPTOR_EXE).args(["sessions", "--db"]).arg(&path).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["retained"], 2, "{report:#}");
    assert_eq!(report["newest"], 2);
    assert_eq!(report["db_type"], "DESI");

    let mut provider = TemplateProvider::open(DESVIR, Some(db1_hash("DESI"))).unwrap();
    let site = {
        let mut tx = Transaction::open(&path, &mut provider).unwrap();
        assert_eq!(tx.find_by_name("/*").unwrap(), Some(created.world));
        assert_eq!(tx.find_by_name("/**").unwrap(), Some(created.mnum));
        let site = tx.insert(created.world, db1_hash("SITE"), Some("/B3-SITE"), |_, _| Ok(())).unwrap();
        tx.commit(&SessionRequest { user: "e3dio", comment: "B3: a SITE in a new database", clock: None }).unwrap();
        site
    };
    let mut engine = ReadOnlyEngine::open(&path).unwrap();
    assert_eq!(engine.sessions().unwrap().len(), 3);
    drop(engine);
    let mut tx = Transaction::open(&path, &mut provider).unwrap();
    assert_eq!(tx.find_by_name("/B3-SITE").unwrap(), Some(site));
    // AF-60: page 1 has no bucket to claim, so the session opens bucket 2
    // (`NXTBKT`), extent `1 | 2 << 13`, as E3D 3.1 does on this database.
    assert_eq!(site, RefNo::new(1 | (2 << 13), 1), "the SITE opens extent 2");
    let bytes = std::fs::read(&path).unwrap();
    let word = |page: usize, i: usize| u32::from_be_bytes(bytes[page * 2048 + i * 4..page * 2048 + i * 4 + 4].try_into().unwrap());
    assert_eq!(word(0, 12), 3, "NXTBKT: bucket 2 is taken");
    assert_eq!((0..6).map(|i| word(1, i)).collect::<Vec<_>>(), [1, 0xFFFF_FFFF, 5, 1 | (2 << 13), 2, 0]);
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("taken");
    std::fs::write(&path, b"somebody's file").unwrap();
    let banner = ams0001_banner();
    let err = create_database(&path, &ams0001_request(&banner)).unwrap_err();
    assert!(matches!(err, CreateError::Exists { .. }), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), b"somebody's file");
}

#[test]
fn what_the_samples_do_not_cover_is_refused() {
    let banner = ams0001_banner();
    let base = ams0001_request(&banner);
    let unsupported = |request: CreateRequest<'_>, field: &str| match database_image(&request) {
        Err(CreateError::Unsupported { field: got, .. }) => assert_eq!(got, field),
        other => panic!("{field}: expected a refusal, got {:?}", other.map(|bytes| bytes.len())),
    };
    unsupported(CreateRequest { db_type: "CATA", ..base.clone() }, "db_type");
    unsupported(CreateRequest { dbno: 0, ..base.clone() }, "dbno");
    unsupported(CreateRequest { dbno: 0x4_0000, ..base.clone() }, "dbno");
    unsupported(CreateRequest { page_size: PageSize::from_header_words(1024).unwrap(), ..base.clone() }, "page_size");
    unsupported(CreateRequest { format: 0, ..base.clone() }, "format");
    unsupported(CreateRequest { sub_type: 2, ..base.clone() }, "sub_type");

    let long = "x".repeat(213);
    for bad in ["", "中文", long.as_str()] {
        let err = database_image(&CreateRequest { creation_info: bad, ..base.clone() }).unwrap_err();
        assert!(matches!(err, CreateError::Invalid { field: "creation_info", .. }), "{err}");
    }
    let fits = "x".repeat(212);
    assert!(database_image(&CreateRequest { creation_info: &fits, ..base.clone() }).is_ok(), "53 words fit");
    assert!(database_image(&CreateRequest { user: "a-user-name-longer-than-36-bytes-xxxxx", ..base.clone() }).is_err());
    assert_eq!(database_image(&CreateRequest { dbno: 7000, ..base.clone() }).unwrap().len(), 20_480);
    assert_eq!(database_image(&CreateRequest { dbno: 8000, ..base.clone() }).unwrap().len(), 20_480);
    assert_eq!(database_image(&CreateRequest { dbno: 251_142, ..base }).unwrap().len(), 20_480);
}

/// `e3d-write create` writes the same file for the same parameters, and
/// refuses a path that is taken.
#[test]
fn the_cli_creates_the_same_database_and_refuses_a_taken_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ams0001_0001");
    let banner = ams0001_banner();
    let run = |path: &Path| {
        Command::new(WRITE_EXE)
            .args(["create", "--db"])
            .arg(path)
            .args(["--type", "DESI", "--dbno", "1", "--sub-type", "1", "--user", "dpc", "--creation-info", &banner])
            .args(["--created-local", "2026-08-28T02:16:34", "--created-utc", "2026-08-27T18:16:34.226"])
            .args(["--initial-local", "2026-08-28T02:16:34", "--initial-utc", "2026-08-27T18:16:34.229"])
            .output()
            .unwrap()
    };
    let output = run(&path);
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(std::fs::read(&path).unwrap(), database_image(&ams0001_request(&banner)).unwrap());

    let again = run(&path);
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"), "{}", String::from_utf8_lossy(&again.stderr));
}

/// Without clocks or a banner the CLI takes now, the machine's user and host,
/// and still writes a database the reader opens at session 2.
#[test]
fn the_cli_defaults_make_a_database_that_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fresh_0001");
    let output = Command::new(WRITE_EXE).args(["create", "--db"]).arg(&path).args(["--dbno", "6901"]).output().unwrap();
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let engine = ReadOnlyEngine::open(&path).unwrap();
    assert_eq!(engine.session().sesno, 2);
    assert_eq!(engine.descriptor().db_mark, 6901);
    let banner = engine.descriptor().creation_info.clone().unwrap();
    assert!(banner.contains(" with e3d-io "), "{banner}");
}
