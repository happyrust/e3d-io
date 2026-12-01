//! Declarations bound to files on the installed projects, every bound file's
//! own page 0 checked against the database number it was bound for.
//!
//! The Marine sample's `/ALL` reaches four other projects. The `TEST`
//! project's `/工艺` names files by `FINO`, not by `DBNO`: the HVAC
//! catalogue (7002) is `TES003`, the piping design (3) is `TES503`, and
//! `TES007` and `tes0007_0001` are two different databases with one file
//! number.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_io::db_element::{DbFileResolver, DbSet};
use e3d_io::mdb::{scan_roots, MdbBinding, MdbDeclaration, DEFAULT_ROOT_SCAN_TIMEOUT};
use e3d_io::meta::DbDescriptor;
use e3d_io::refno::RefNo;
use e3d_io::SchemaPack;

mod common;

const AMSSYS: &str = common::ams000!("amssys");
const TESSYS: &str = common::tes000!("tessys");

fn header_dbno(path: &Path) -> u32 {
    let mut header = [0u8; 0x40];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    DbDescriptor::parse(&header).unwrap().db_mark
}

fn bind(sys: &str, mdb: &str, code: &str, own_dir: &str) -> MdbBinding {
    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("open the E3D 3.1 schema pack");
    let declaration = MdbDeclaration::read(&schema, Path::new(sys), mdb)
        .expect("read the SYS database")
        .unwrap_or_else(|| panic!("{sys} declares {mdb}"));
    let projects_root = Path::new(common::PLANT_PADD_DIR)
        .parent()
        .and_then(Path::parent)
        .expect("the installed projects folder")
        .to_path_buf();
    let scans = scan_roots(&[projects_root], DEFAULT_ROOT_SCAN_TIMEOUT);
    let binding = MdbBinding::bind(&declaration, code, &[PathBuf::from(own_dir)], &scans)
        .expect("bind the declaration");
    for bound in &binding.databases {
        if let Some(path) = &bound.path {
            assert_eq!(
                header_dbno(path),
                bound.declared.dbno,
                "{} bound for {}",
                path.display(),
                bound.declared.name
            );
        }
    }
    binding
}

fn file_name_for(binding: &MdbBinding, dbno: u32) -> String {
    let bound = binding
        .databases
        .iter()
        .find(|bound| bound.declared.dbno == dbno)
        .unwrap_or_else(|| panic!("database {dbno} is declared"));
    bound
        .path
        .as_ref()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| panic!("database {dbno} is bound"))
        .to_string()
}

#[test]
fn ams_all_binds_every_declaration_across_five_projects() {
    if common::missing(&[AMSSYS, common::ATTLIB, common::PLANT_PADD_DIR]) {
        return;
    }
    let binding = bind(AMSSYS, "/ALL", "AMS", common::AMS000_DIR);
    assert_eq!(binding.databases.len(), 71);
    assert_eq!(binding.unbound(), 0, "{:#?}", binding.problems);
    assert!(binding.problems.is_empty(), "{:#?}", binding.problems);
    let codes: Vec<&str> = binding
        .projects
        .iter()
        .map(|project| project.code.as_str())
        .collect();
    assert_eq!(codes, ["AMS", "ACP", "APS", "SCB", "ZDJ"]);
}

#[test]
fn every_bound_database_opens_through_the_resolver() {
    if common::missing(&[AMSSYS, common::ATTLIB, common::PLANT_PADD_DIR]) {
        return;
    }
    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("open the E3D 3.1 schema pack");
    let binding = bind(AMSSYS, "/ALL", "AMS", common::AMS000_DIR);
    let (resolver, problems) = binding.resolver(&schema);
    assert!(problems.is_empty(), "{problems:#?}");
    let set = DbSet::with_attlib_file(schema.attlib().unwrap()).unwrap();
    for bound in &binding.databases {
        let dbno = bound.declared.dbno;
        let pin = resolver
            .resolve(dbno)
            .unwrap_or_else(|| panic!("database {dbno} resolves"));
        assert_eq!(Some(&pin.file), bound.path.as_ref());
        assert_eq!(set.add_db(pin).unwrap(), dbno);
    }
    assert!(resolver.outside_mdb(9999));
    assert!(!resolver.outside_mdb(binding.databases[0].declared.dbno));
}

#[test]
fn names_and_sites_are_read_across_the_mdb_world() {
    if common::missing(&[AMSSYS, common::ATTLIB, common::PLANT_PADD_DIR]) {
        return;
    }
    let schema = SchemaPack::open(common::SCHEMA_PACK).expect("open the E3D 3.1 schema pack");
    let binding = bind(AMSSYS, "/ALL", "AMS", common::AMS000_DIR);

    let (axis, problems) = binding.find_named("/1AXIS");
    assert!(problems.is_empty(), "{problems:#?}");
    assert_eq!(axis, [RefNo::new(24383, 80151)]);
    let (hangers, _) = binding.find_named("/MDS/HANGERS");
    for refno in [
        RefNo::new(23710, 1),
        RefNo::new(23711, 1),
        RefNo::new(23717, 2),
    ] {
        assert!(hangers.contains(&refno), "{hangers:?}");
    }

    let (resolver, _) = binding.resolver(&schema);
    let set = Arc::new(
        DbSet::with_attlib_file_and_resolver(schema.attlib().unwrap(), Box::new(resolver)).unwrap(),
    );
    let sites = binding.site_roots(&set).unwrap();
    assert!(sites
        .iter()
        .enumerate()
        .all(|(index, site)| site.ordinal == index + 1));
    let axis_site = sites
        .iter()
        .find(|site| site.site == RefNo::new(24383, 80151))
        .expect("/1AXIS is a SITE under a WORL");
    assert_eq!(axis_site.name.as_deref(), Some("/1AXIS"));
}

#[test]
fn test_project_files_are_named_by_file_number() {
    if common::missing(&[TESSYS, common::ATTLIB, common::PLANT_PADD_DIR]) {
        return;
    }
    let binding = bind(TESSYS, "/工艺", "TES", common::TES000_DIR);
    assert_eq!(binding.databases.len(), 54);
    assert_eq!(binding.unbound(), 0, "{:#?}", binding.problems);
    assert_eq!(file_name_for(&binding, 7002), "TES003");
    assert_eq!(file_name_for(&binding, 3), "TES503");
    assert_eq!(file_name_for(&binding, 7015), "TES007");
    assert_eq!(file_name_for(&binding, 7), "tes0007_0001");
}
