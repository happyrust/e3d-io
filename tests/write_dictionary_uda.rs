//! Use the frozen, ordered AMS dictionary with a disposable design database.
use e3d_attlib::AttlibData;
use e3d_io::record::{
    descriptor::DescriptorValue, element::ParsedElement, template::TemplateProvider,
};
use e3d_io::uda_catalog::UdaCatalog;
use e3d_io::write::{SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use std::{fs, path::Path};
mod common;

const BRAN: RefNo = RefNo::new(24383, 73930);
fn definition() -> UdaCatalog {
    let lib = AttlibData::parse_file(common::ATTLIB).unwrap();
    UdaCatalog::read(common::ams000!("ams5100_0001"), common::DICVIR, &lib).unwrap()
}
fn read(db: &Path, session: u32, catalog: &UdaCatalog, name: &str) -> (bool, DescriptorValue) {
    let mut reader = ReadOnlyEngine::open_at(db, session).unwrap();
    let raw = reader.find_element(BRAN).unwrap().unwrap();
    let parsed = ParsedElement::parse(&raw.raw_bytes).unwrap();
    let def = catalog.by_name(name)[0];
    (
        def.stored_value(&parsed.explicit_attributes).is_some(),
        def.value_for(&parsed.explicit_attributes).1,
    )
}
#[test]
fn dictionary_assignments_and_unsets_preserve_the_historical_view() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams7999_0001");
    fs::copy(common::ams000!("ams7999_0001"), &db).unwrap();
    let catalog = definition();
    let mut templates = TemplateProvider::open(common::DESVIR, None).unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "dictionary UDA",
        clock: None,
    };
    let base = ReadOnlyEngine::open(&db).unwrap().session().sesno;
    let cases = [
        (
            "H-AIRQUANTITY",
            DescriptorValue::Real(145.125),
            DescriptorValue::Real(0.0),
        ),
        (
            "H-FLOWDIRECTION",
            DescriptorValue::Bool(false),
            DescriptorValue::Bool(true),
        ),
        (
            "H-PRESSURESPEC",
            DescriptorValue::Text("HP".into()),
            DescriptorValue::Text("TRUE".into()),
        ),
    ];
    let prev = cases
        .each_ref()
        .map(|(name, _, _)| read(&db, base, &catalog, name));
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    for (name, value, _) in &cases {
        assert_eq!(
            tx.set_dictionary_uda(BRAN, &catalog, &format!(":{name}"), value)
                .unwrap(),
            *value
        );
    }
    let written = tx.commit(&request).unwrap().written.sesno;
    for (name, value, _) in &cases {
        assert_eq!(read(&db, written, &catalog, name), (true, value.clone()));
    }
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    for (name, _, default) in &cases {
        assert_eq!(
            tx.set_dictionary_uda(BRAN, &catalog, name, &DescriptorValue::Unset)
                .unwrap(),
            *default
        );
    }
    let cleared = tx.commit(&request).unwrap().written.sesno;
    for ((name, value, default), expected) in cases.iter().zip(prev) {
        assert_eq!(read(&db, base, &catalog, name), expected);
        assert_eq!(read(&db, written, &catalog, name), (true, value.clone()));
        assert_eq!(read(&db, cleared, &catalog, name), (false, default.clone()));
    }
}

#[test]
fn invalid_or_ambiguous_dictionary_assignments_are_not_published() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams7999_0001");
    fs::copy(common::ams000!("ams7999_0001"), &db).unwrap();
    let before = fs::read(&db).unwrap();
    let catalog = definition();
    let mut templates = TemplateProvider::open(common::DESVIR, None).unwrap();
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    for (name, value) in [
        (":UNKNOWN-TEST-UDA", DescriptorValue::Bool(true)),
        ("H-AIRQUANTITY", DescriptorValue::Real(f64::INFINITY)),
        ("H-AIRQUANTITY", DescriptorValue::Bool(true)),
        ("H-PRESSURESPEC", DescriptorValue::Text("x".repeat(300000))),
    ] {
        assert!(tx.set_dictionary_uda(BRAN, &catalog, name, &value).is_err());
    }
    let mut def = catalog.by_name("H-AIRQUANTITY")[0].clone();
    def.name = "Test-Dynamic".into();
    def.dynamic_name = true;
    def.is_pseudo = true;
    let v = DescriptorValue::Real(23.25);
    assert!(tx
        .set_dictionary_uda(
            BRAN,
            &UdaCatalog::from_definitions(vec![def.clone()]),
            ":test-dynamic",
            &v
        )
        .is_err());
    def.is_pseudo = false;
    let defs = UdaCatalog::from_definitions(vec![def.clone()]);
    tx.set_dictionary_uda(BRAN, &defs, "Test-Dynamic", &v)
        .unwrap();
    def.key = def.old_key.unwrap();
    def.old_key = Some(defs.definitions()[0].key);
    let aliases = UdaCatalog::from_definitions(vec![defs.definitions()[0].clone(), def]);
    assert!(tx
        .set_dictionary_uda(BRAN, &aliases, "Test-Dynamic", &v)
        .is_err());
    drop(tx);
    assert!(before == fs::read(db).unwrap());
}

#[test]
fn first_assignment_does_not_create_an_ambiguous_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams7999_0001");
    fs::copy(common::ams000!("ams7999_0001"), &db).unwrap();
    let base = ReadOnlyEngine::open(&db).unwrap().session().sesno;
    let catalog = definition();
    let mut a = catalog.by_name("H-AIRQUANTITY")[0].clone();
    a.key = 0x3abc_1234;
    a.old_key = None;
    a.name = "UNWRITTEN".into();
    let mut b = a.clone();
    b.name = "OTHER".into();
    b.key += 1;
    b.old_key = Some(a.key);
    let aliases = UdaCatalog::from_definitions(vec![a.clone(), b.clone()]);
    assert!(!read(&db, base, &aliases, &a.name).0);
    let mut templates = TemplateProvider::open(common::DESVIR, None).unwrap();
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    let value = DescriptorValue::Real(12.5);
    assert!(
        tx.set_dictionary_uda(BRAN, &aliases, &a.name, &value)
            .is_err(),
        "new UKEY would also materialize another definition's OLDKEY"
    );
    b.key = a.key;
    b.old_key = None;
    let same = UdaCatalog::from_definitions(vec![a.clone(), b]);
    assert!(tx.set_dictionary_uda(BRAN, &same, &a.name, &value).is_err());
    tx.set_dictionary_uda(BRAN, &catalog, "H-AIRQUANTITY", &value)
        .unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "isolated UDA",
        clock: None,
    };
    let next = tx.commit(&request).unwrap().written.sesno;
    assert_eq!(next, base + 1);
    assert!(!read(&db, next, &aliases, &a.name).0);
    assert!(!read(&db, next, &aliases, "OTHER").0);
    assert_eq!(read(&db, next, &catalog, "H-AIRQUANTITY"), (true, value));
}

#[test]
fn work_views_apply_one_ordered_dynamic_dictionary_to_all_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams7999_0001");
    fs::copy(common::ams000!("ams7999_0001"), &db).unwrap();
    let mut dynamic = definition().by_name("H-AIRQUANTITY")[0].clone();
    dynamic.name = "WORK-DYNAMIC".into();
    dynamic.dynamic_name = true;
    let catalog = UdaCatalog::from_definitions(vec![dynamic]);
    let request = SessionRequest {
        user: "test",
        comment: "dynamic views",
        clock: None,
    };
    let mut templates = TemplateProvider::open(common::DESVIR, None).unwrap();
    let mut tx = Transaction::open(&db, &mut templates).unwrap();
    tx.set_dictionary_uda(
        BRAN,
        &catalog,
        ":WORK-DYNAMIC",
        &DescriptorValue::Real(9.75),
    )
    .unwrap();
    tx.commit(&request).unwrap();
    let before = fs::read(&db).unwrap();
    let mut work = e3d_io::write::WorkingSession::open(&db, Path::new("schema/e3d31")).unwrap();
    work.append(
        r#"{"ops":[{"op":"set","refno":"24383/73930","attrs":{"DESC":"new description"}}]}"#,
    )
    .unwrap();
    let report = work
        .preview_element_with_uda(BRAN, &request, Some(&catalog))
        .unwrap();
    for view in [report.base, report.working, report.latest, report.new] {
        let obj = view.unwrap();
        let attr = obj.element.find_attribute(":WORK-DYNAMIC").unwrap();
        assert_eq!(attr.value, Some(DescriptorValue::Real(9.75)));
    }
    assert_eq!(before, fs::read(db).unwrap());
}
