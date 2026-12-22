//! Locally assigned, explicit type 9 fields. No native populated fixture is assumed.
mod common;

use common::{ATTLIB, DESVIR};
use e3d_attlib::{db1_hash, AttlibData};
use e3d_io::record::descriptor::{AttributeExtractionStatus, DescriptorValue};
use e3d_io::record::template::TemplateProvider;
use e3d_io::write::{RecordDraft, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};

const SOURCE: &str = common::ams000!("ams251008_0001");

#[test]
fn explicit_bitsets_keep_bit_order_and_count_through_save_and_unset() {
    if option_env!("E3DIO_SAMPLES_AMS000").is_none() && common::missing(&[SOURCE, DESVIR, ATTLIB]) {
        return;
    }
    let original = std::fs::read(SOURCE).expect("frozen AMS 251008");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ams251008_0001");
    std::fs::write(&path, &original).unwrap();
    let id = RefNo::new(2_013_287_552, 336);
    let hash = db1_hash("RULPAR");
    let attlib = AttlibData::parse_file(ATTLIB).unwrap();
    let mut templates = TemplateProvider::open(DESVIR, None).unwrap();
    let base = ReadOnlyEngine::open(&path).unwrap().session().sesno;
    let mut history = vec![None];
    let request = SessionRequest {
        user: "e3dio",
        comment: "type 9 explicit bitset",
        clock: None,
    };

    // Exceeding the declared 100-bit capacity must not publish a session.
    {
        let mut tx = Transaction::open(&path, &mut templates).unwrap();
        assert!(tx
            .set_value(id, "RULPAR", &DescriptorValue::BoolArray(vec![true; 101]))
            .is_err());
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);

    for count in [34, 32, 33, 100, 1, 0] {
        let bits: Vec<_> = (0..count)
            .map(|i| matches!(i, 0 | 2 | 31 | 32 | 33 | 63 | 95 | 99))
            .collect();
        let value = if count == 0 {
            DescriptorValue::Unset
        } else {
            DescriptorValue::BoolArray(bits.clone())
        };
        let mut tx = Transaction::open(&path, &mut templates).unwrap();
        tx.set_value(id, "RULPAR", &value).unwrap();
        let written = tx.commit(&request).unwrap().written.sesno;
        assert_eq!(written, base + history.len() as u32);
        history.push((count != 0).then_some(bits));
        assert_eq!(
            ReadOnlyEngine::open(&path).unwrap().session().sesno,
            written
        );
        for (i, expected) in history.iter().enumerate() {
            let mut db = ReadOnlyEngine::open_at(&path, base + i as u32).unwrap();
            let bytes = db.find_element(id).unwrap().unwrap().raw_bytes;
            let draft = RecordDraft::from_record_bytes(&bytes).unwrap();
            assert_eq!(draft.noun_hash, db1_hash("FIXING"));
            let attrs = db
                .extract_element_with_descriptors(id, &attlib, &mut templates)
                .unwrap();
            let attr = attrs.attributes.iter().find(|a| a.hash == hash).unwrap();
            assert_eq!(attr.storage_type_code, 9);
            let Some(bits) = expected else {
                assert!(draft.explicit_words(hash).is_none());
                assert_ne!(attr.status, AttributeExtractionStatus::DecodedExplicit);
                continue;
            };
            let mut words = vec![bits.len() as u32];
            words.extend(bits.chunks(32).map(|chunk| {
                chunk
                    .iter()
                    .rev()
                    .fold(0u32, |word, &bit| (word << 1) | u32::from(bit))
            }));
            assert_eq!(draft.explicit_words(hash), Some((9 << 10, words)));
            assert_eq!(attr.status, AttributeExtractionStatus::DecodedExplicit);
            assert_eq!(attr.value, Some(DescriptorValue::BoolArray(bits.clone())));
        }
    }
    assert_eq!(std::fs::read(SOURCE).unwrap(), original);
}

#[test]
fn working_preview_preserves_bitset_across_a_word_boundary() {
    if option_env!("E3DIO_SAMPLES_AMS000").is_none() && common::missing(&[SOURCE, DESVIR, ATTLIB]) {
        return;
    }
    let original = std::fs::read(SOURCE).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ams251008_0001");
    std::fs::write(&db, &original).unwrap();
    let id = RefNo::new(2_013_287_552, 336);
    let mut work =
        e3d_io::write::WorkingSession::open(&db, std::path::Path::new("schema/e3d31")).unwrap();
    let bits = DescriptorValue::BoolArray((0..34).map(|i| matches!(i, 0 | 31 | 32)).collect());
    let set = |value: &str| {
        serde_json::json!({"ops":[{"op":"set","refno":id.to_string(),
        "attrs":{"RULPAR":value}}]})
        .to_string()
    };
    let request = SessionRequest {
        user: "test",
        comment: "bitset preview",
        clock: None,
    };
    work.append(&set(&bits.to_string())).unwrap();
    let views = work.preview_element(id, &request).unwrap();
    assert_eq!(views.base, views.latest);
    for view in [views.working, views.new.clone()] {
        let e = view.unwrap().element;
        assert_eq!(
            e.find_attribute("RULPAR").unwrap().value.as_ref(),
            Some(&bits)
        );
    }
    assert_eq!(std::fs::read(&db).unwrap(), original);
    work.save(&request).unwrap();
    work.append(&set("unset")).unwrap();
    let cleared = work.preview_element(id, &request).unwrap();
    assert_eq!(cleared.base, views.new);
    for view in [cleared.working, cleared.new] {
        let e = view.unwrap().element;
        assert_ne!(
            e.find_attribute("RULPAR").unwrap().status,
            AttributeExtractionStatus::DecodedExplicit
        );
    }
    assert_eq!(std::fs::read(SOURCE).unwrap(), original);
}
