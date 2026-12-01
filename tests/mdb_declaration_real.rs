//! The Marine sample's `/ALL` read from its SYS database, against what
//! gen-model's `[SYS 解析]` reported for the same file on 2026-12-01: root
//! `24575/2178`, 71 `CURD` entries, all 71 decoded, none skipped, and the
//! metadata databases next to it (`MISC` 8189, `COMM` 8190, `SYST` 8191).

use std::collections::BTreeMap;
use std::path::Path;

use e3d_io::mdb::MdbDeclaration;
use e3d_io::refno::RefNo;
use e3d_io::SchemaPack;

mod common;

const AMSSYS: &str = common::ams000!("amssys");

fn read(mdb: &str) -> Option<MdbDeclaration> {
    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("open the E3D 3.1 schema pack");
    MdbDeclaration::read(&schema, Path::new(AMSSYS), mdb).expect("read the AMS SYS database")
}

#[test]
fn ams_all_declares_seventy_one_databases() {
    if common::missing(&[AMSSYS, common::ATTLIB]) {
        return;
    }
    let declaration = read("/ALL").expect("AMS declares /ALL");
    assert_eq!(declaration.root, RefNo::new(24575, 2178));
    assert_eq!(declaration.named_matches, 1);
    assert_eq!(declaration.curd_entries, 71);
    assert_eq!(declaration.databases.len(), 71);
    assert!(declaration.complete(), "{:#?}", declaration.problems);

    let metadata: Vec<_> = declaration
        .metadata_files
        .iter()
        .map(|file| {
            let name = file.file.file_name().and_then(|name| name.to_str());
            (
                file.dbno,
                file.db_type.as_str(),
                name.unwrap_or_default().to_ascii_lowercase(),
            )
        })
        .collect();
    assert_eq!(
        metadata,
        [
            (8189, "MISC", "amsmis".to_string()),
            (8190, "COMM", "amscom".to_string()),
            (8191, "SYST", "amssys".to_string()),
        ]
    );

    let mut by_styp: BTreeMap<Option<i64>, usize> = BTreeMap::new();
    for database in &declaration.databases {
        *by_styp.entry(database.styp).or_default() += 1;
    }
    assert_eq!(
        by_styp,
        BTreeMap::from([
            (Some(1), 29),
            (Some(2), 26),
            (Some(4), 5),
            (Some(7), 5),
            (Some(8), 6)
        ])
    );

    let dictionaries: Vec<_> = declaration
        .databases
        .iter()
        .filter(|database| database.styp == Some(8))
        .collect();
    let foreign = dictionaries
        .iter()
        .filter(|database| database.project_code.is_some())
        .count();
    assert_eq!(foreign, 4, "{dictionaries:#?}");
}

#[test]
fn an_mdb_the_sys_does_not_hold_reads_as_none() {
    if common::missing(&[AMSSYS, common::ATTLIB]) {
        return;
    }
    assert!(read("/NO-SUCH-MDB").is_none());
}
