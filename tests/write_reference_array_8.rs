//! Storage type 8 stores a count and exactly that many RefNo pairs.
//! Exercise the real explicit field independently of type 17 reverse tables.
mod common;

use std::path::Path;

use common::{ATTLIB, DESVIR};
use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::record::descriptor::{AttributeExtractionStatus, DescriptorValue};
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{RecordDraft, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

const SOURCE: &str = common::ams000!("ams251095_0001");
const FIELD: &str = "AELRFA";
const EXTENT: u32 = 2_013_287_639;

fn element(id: u32) -> RefNo {
    RefNo::new(EXTENT, id)
}

fn check_array(
    path: &Path,
    session: u32,
    expected: &[RefNo],
    attlib: &AttlibData,
    templates: &mut TemplateProvider,
) {
    let mut db = ReadOnlyEngine::open_at(path, session).expect("open exact session");
    assert_eq!(db.session().sesno, session);
    let id = element(31);
    let record = db.find_element(id).unwrap().expect("PPIECE in snapshot");
    let draft = RecordDraft::from_record_bytes(&record.raw_bytes).unwrap();
    assert_eq!(draft.noun_hash, db1_hash("PPIECE"));
    let hash = db1_hash(FIELD);
    let field = draft.explicit_words(hash);
    let attrs = db
        .extract_element_with_descriptors(id, attlib, templates)
        .unwrap();
    let attr = attrs.attributes.iter().find(|a| a.hash == hash).unwrap();
    assert_eq!(attr.storage_type_code, 8);
    if expected.is_empty() {
        assert!(field.is_none());
        assert_ne!(attr.status, AttributeExtractionStatus::DecodedExplicit);
    } else {
        assert_eq!(attr.status, AttributeExtractionStatus::DecodedExplicit);
        assert_eq!(
            attr.value,
            Some(DescriptorValue::RefNoArray(expected.to_vec()))
        );
        let mut words = vec![expected.len() as u32];
        for r in expected {
            assert!(db.find_element(*r).unwrap().is_some());
            words.extend([r.word0, r.word1]);
        }
        assert_eq!(field, Some((8 << 10, words)), "no stale or padded pairs");
    }
}

#[test]
fn explicit_reference_array_updates_keep_old_sessions_and_exact_counts() {
    if option_env!("E3DIO_SAMPLES_AMS000").is_none() && common::missing(&[SOURCE, DESVIR, ATTLIB]) {
        return;
    }
    let original = std::fs::read(SOURCE).expect("frozen AMS 251095");
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("ams251095_0001");
    std::fs::write(&copy, &original).unwrap();
    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let mut templates = TemplateProvider::open(DESVIR, None).unwrap();
    let base = ReadOnlyEngine::open(&copy).unwrap().session().sesno;
    let a = element(8);
    let b = element(9);
    let history: &[&[RefNo]] = &[&[a, b], &[b, a], &[a], &[], &[a, b]];
    check_array(&copy, base, history[0], &attlib, &mut templates);
    for (step, refs) in history.iter().enumerate().skip(1) {
        let mut tx = Transaction::open(&copy, &mut templates).unwrap();
        let value = if refs.is_empty() {
            DescriptorValue::Unset
        } else {
            DescriptorValue::RefNoArray(refs.to_vec())
        };
        tx.set_value(element(31), FIELD, &value).unwrap();
        let report = tx
            .commit(&SessionRequest {
                user: "e3dio",
                comment: "type 8 explicit array",
                clock: None,
            })
            .unwrap();
        assert_eq!(report.written.sesno, base + step as u32);
        assert_eq!(
            ReadOnlyEngine::open(&copy).unwrap().session().sesno,
            report.written.sesno
        );
        for (i, old) in history[..=step].iter().enumerate() {
            check_array(&copy, base + i as u32, old, &attlib, &mut templates);
        }
    }
    assert_eq!(std::fs::read(SOURCE).unwrap(), original);
}

#[test]
fn working_preview_preserves_reversed_reference_order_in_the_staged_index() {
    if option_env!("E3DIO_SAMPLES_AMS000").is_none() && common::missing(&[SOURCE, DESVIR, ATTLIB]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams251095_0001");
    let original = std::fs::read(SOURCE).unwrap();
    std::fs::write(&db, &original).unwrap();
    let mut work = e3d_io::write::WorkingSession::open(&db, Path::new("schema/e3d31")).unwrap();
    let (a, b) = (element(8), element(9));
    work.append(
        &serde_json::json!({"ops":[{"op":"set","refno":element(31).to_string(),
        "attrs":{"AELRFA":format!("{b} {a}")}}]})
        .to_string(),
    )
    .unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "array preview",
        clock: None,
    };
    let views = work.preview_element(element(31), &request).unwrap();
    assert_eq!(views.base, views.latest);
    for (view, ids) in [
        (views.base, vec![a, b]),
        (views.working, vec![b, a]),
        (views.new, vec![b, a]),
    ] {
        assert_eq!(
            view.unwrap().element.find_attribute(FIELD).unwrap().value,
            Some(DescriptorValue::RefNoArray(ids))
        );
    }
    assert_eq!(std::fs::read(db).unwrap(), original);
}
