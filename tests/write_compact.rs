use e3d_io::{
    record::template::{StorageLayout, TemplateProvider},
    write::Transaction,
    RefNo,
};
use std::{fs, path::PathBuf};

#[test]
fn an_opt_in_edit_of_a_wide_record_is_identical_to_a_normal_edit() {
    let root =
        PathBuf::from(std::env::var_os("E3DIO_SAMPLES_AMS000").unwrap_or_else(|| {
            r"D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000".into()
        }));
    let temp = tempfile::tempdir().unwrap();
    let mut results = Vec::new();
    let clock = e3d_io::write::SessionClock::now(0);
    for opt in [false, true] {
        let p = temp
            .path()
            .join(if opt { "enabled.db" } else { "normal.db" });
        fs::copy(root.join("ams8000_0001"), &p).unwrap();
        let mut templates =
            TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
        let mut tx = Transaction::open(&p, &mut templates).unwrap();
        if opt {
            tx = tx.with_compact_widening();
        }
        let id = RefNo::new(24384, 24776);
        assert_eq!(tx.layout_of(id).unwrap(), StorageLayout::Wide);
        tx.set(id, "DESC", "wide unchanged").unwrap();
        tx.commit(&e3d_io::write::SessionRequest {
            user: "test",
            comment: "same operation",
            clock: Some(clock),
        })
        .unwrap();
        results.push(fs::read(p).unwrap());
    }
    assert!(results[0] == results[1]);
}

fn sample() -> PathBuf {
    let dir = std::env::var_os("E3DIO_SAMPLES_TES000")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\work\plant-code\e3d-io-samples\TEST\TES000"));
    dir.join("TES6809_0001")
}
fn read_record(reader: &mut e3d_io::ReadOnlyEngine, id: RefNo) -> Vec<u8> {
    reader.find_element(id).unwrap().unwrap().raw_bytes.to_vec()
}
fn format(bytes: &[u8]) -> StorageLayout {
    e3d_io::record::template::NounTemplate::layout_from_format_word(u32::from_be_bytes(
        bytes[40..44].try_into().unwrap(),
    ))
}
fn explicit_fields_except(bytes: &[u8], skip: u32) -> Vec<(u32, u16, Vec<u32>)> {
    let record = e3d_io::write::RecordDraft::from_record_bytes(bytes).unwrap();
    record
        .parse_explicit_fields()
        .into_iter()
        .filter(|(h, _, _)| *h != skip)
        .collect()
}
fn compare_except(before: &[u8], after: &[u8], field: &str) {
    use e3d_io::record::{descriptor::extract_attribute, element::ParsedElement, text::TextFormat};
    let a = ParsedElement::parse_as(before, TextFormat::Detect).unwrap();
    let b = ParsedElement::parse_as(after, TextFormat::Detect).unwrap();
    assert_eq!(a.refno, b.refno);
    assert_eq!(a.owner, b.owner);
    assert_eq!(a.noun_hash, b.noun_hash);
    assert_eq!(a.members, b.members);
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let t = templates.template_for(a.noun_hash).unwrap().unwrap();
    let changed = e3d_attlib::db1_hash(field);
    let mut found = false;
    for descriptor in &t.attrs {
        let left = extract_attribute(&a, descriptor, None, format(before), String::new());
        let right = extract_attribute(&b, descriptor, None, format(after), String::new());
        if descriptor.hash == changed {
            if descriptor.wide.location.word_offset() == 0 {
                let old = e3d_io::write::RecordDraft::from_record_bytes(before).unwrap();
                let new = e3d_io::write::RecordDraft::from_record_bytes(after).unwrap();
                assert_ne!(
                    old.explicit_words(changed),
                    new.explicit_words(changed),
                    "{field} is unchanged"
                );
                assert!(new.explicit_words(changed).is_some());
            } else {
                assert_ne!(left.value, right.value, "{field} did not change");
            }
            found = true;
        } else {
            assert_eq!(
                left.value, right.value,
                "{} attr {} unexpectedly changed",
                a.refno, descriptor.hash
            );
            assert_eq!(
                left.status, right.status,
                "{} attr {} status changed",
                a.refno, descriptor.hash
            );
        }
    }
    assert!(found);
    // Neither selected sample carries another real-valued explicit entry.
    assert_eq!(
        explicit_fields_except(before, changed),
        explicit_fields_except(after, changed)
    );
}
fn independent_readback(path: &std::path::Path, id: RefNo, field: &str, expected: &str) {
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_e3d-descriptor"))
        .arg("extract")
        .arg("--db")
        .arg(path)
        .args(["--schema", "schema/e3d31", "--refno", &id.to_string()])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let attr = data["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == field)
        .unwrap();
    if field == "DESC" {
        assert_eq!(attr["value"], expected);
    } else {
        assert_eq!(
            attr["value"].as_f64(),
            Some(expected.parse::<f64>().unwrap())
        );
    }
}
fn compact_write(id: RefNo, field: &str, one: &str, two: &str) {
    use e3d_io::write::SessionRequest;
    use e3d_io::ReadOnlyEngine;
    let source = sample();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("TES6809_0001");
    fs::copy(&source, &path).unwrap();
    let untouched = RefNo::new(15001, 7);
    let mut base = ReadOnlyEngine::open(&path).unwrap();
    let initial = base.session().sesno;
    let raw = read_record(&mut base, id);
    let peer = read_record(&mut base, untouched);
    assert_eq!(format(&raw), StorageLayout::Compact);
    assert_eq!(format(&peer), StorageLayout::Compact);
    drop(base);
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "compact fixture",
        clock: None,
    };
    let mut prior = raw.clone();
    for (i, value) in [one, two].into_iter().enumerate() {
        let mut tx = Transaction::open(&path, &mut templates)
            .unwrap()
            .with_compact_widening();
        assert_eq!(
            tx.layout_of(id).unwrap(),
            if i == 0 {
                StorageLayout::Compact
            } else {
                StorageLayout::Wide
            }
        );
        tx.set(id, field, value).unwrap();
        assert_eq!(tx.layout_of(id).unwrap(), StorageLayout::Wide);
        let result = tx.commit(&request).unwrap();
        assert_eq!(result.written.sesno, initial + 1 + i as u32);
        let mut current = ReadOnlyEngine::open(&path).unwrap();
        let saved = read_record(&mut current, id);
        assert_eq!(format(&saved), StorageLayout::Wide);
        assert_eq!(read_record(&mut current, untouched), peer);
        compare_except(&prior, &saved, field);
        independent_readback(&path, id, field, value);
        prior = saved;
        let mut history = ReadOnlyEngine::open_at(&path, initial).unwrap();
        assert_eq!(read_record(&mut history, id), raw);
    }
}

#[test]
fn a_real_compact_box_and_its_history_survive_two_writes() {
    compact_write(RefNo::new(15001, 6), "XLEN", "875", "940");
}
#[test]
fn a_real_header_only_record_with_explicit_attributes_widens() {
    compact_write(
        RefNo::new(15001, 12),
        "DESC",
        "explicit one",
        "explicit two",
    );
}
#[test]
fn compact_mode_rejects_an_advanced_base_before_modifying_pages() {
    let s = sample();
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("TES6809_0001");
    fs::copy(s, &p).unwrap();
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    let mut edit = Transaction::open(&p, &mut templates)
        .unwrap()
        .with_compact_widening();
    edit.set(RefNo::new(15001, 12), "DESC", "stale").unwrap();
    let request = e3d_io::write::SessionRequest {
        user: "test",
        comment: "conflict",
        clock: None,
    };
    e3d_io::write::write_empty_session(&p, &request).unwrap();
    let bytes = fs::read(&p).unwrap();
    let err = edit.commit(&request).unwrap_err();
    assert!(err.to_string().contains("fresh base"), "{err}");
    assert_eq!(fs::read(&p).unwrap(), bytes);
}

#[test]
fn all_frozen_compact_drafts_preserve_implicit_and_explicit_data() {
    use e3d_io::engine::ScanTier;
    use e3d_io::write::RecordDraft;
    use e3d_io::ReadOnlyEngine;
    let directory = sample().parent().unwrap().to_owned();
    let mut count = 0;
    let mut slots = 0;
    let mut templates = TemplateProvider::open("schema/e3d31/binaries/desvir.dat", None).unwrap();
    for name in [
        "TES6809_0001",
        "TES1038_0001",
        "TES1069_0001",
        "TES2001_0001",
    ] {
        let mut original = ReadOnlyEngine::open(directory.join(name)).unwrap();
        let ids = original
            .scan_elements(ScanTier::Header)
            .unwrap()
            .map(|r| r.unwrap().refno)
            .collect::<Vec<_>>();
        for id in ids {
            let raw = read_record(&mut original, id);
            if format(&raw) == StorageLayout::Wide {
                continue;
            }
            let mut draft = RecordDraft::from_record_bytes(&raw).unwrap();
            let template = templates.template_for(draft.noun_hash).unwrap().unwrap();
            assert!(draft.widen_compact(template).unwrap());
            let bytes = draft.encode(8, 0, 1).bytes;
            let before =
                e3d_io::record::element::ParsedElement::parse_as(&raw, original.text_format())
                    .unwrap();
            let after =
                e3d_io::record::element::ParsedElement::parse_as(&bytes, original.text_format())
                    .unwrap();
            assert_eq!(
                (before.refno, before.owner, &before.members),
                (after.refno, after.owner, &after.members)
            );
            for d in &template.attrs {
                use e3d_io::record::descriptor::extract_attribute;
                let old =
                    extract_attribute(&before, d, None, StorageLayout::Compact, String::new());
                let new = extract_attribute(&after, d, None, StorageLayout::Wide, String::new());
                assert_eq!(
                    (old.status, old.value),
                    (new.status, new.value),
                    "{id} / {}",
                    d.hash
                );
                slots += 1;
            }
            let incoming = RecordDraft::from_record_bytes(&raw)
                .unwrap()
                .parse_explicit_fields();
            let outgoing = RecordDraft::from_record_bytes(&bytes)
                .unwrap()
                .parse_explicit_fields();
            assert_eq!(incoming.len(), outgoing.len());
            for ((k, t, data), (new_k, new_t, stored)) in incoming.iter().zip(outgoing.iter()) {
                assert_eq!((k, t), (new_k, new_t));
                if !matches!(t >> 10, 2 | 6) {
                    assert_eq!(data, stored);
                } else {
                    let prefix = usize::from(t >> 10 == 6);
                    assert_eq!(stored.len(), 2 * data.len() - prefix);
                    assert_eq!(&data[..prefix], &stored[..prefix]);
                    for (&v, pair) in data[prefix..]
                        .iter()
                        .zip(stored[prefix..].as_chunks::<2>().0)
                    {
                        assert_eq!(
                            f64::from(f32::from_bits(v)).to_bits(),
                            u64::from(pair[0]) | (u64::from(pair[1]) << 32)
                        );
                    }
                }
            }
            count += 1;
        }
    }
    assert_eq!((count, slots), (1877, 39890));
}

#[test]
fn cli_widening_is_explicit_and_a_preview_does_not_modify_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("TES6809_0001");
    let input = tmp.path().join("edit.json");
    fs::copy(sample(), &db).unwrap();
    let before = fs::read(&db).unwrap();
    fs::write(
        &input,
        r#"{"ops":[{"op":"set","refno":"15001/6","attrs":{"XLEN":"850"}}]}"#,
    )
    .unwrap();
    let apply = |flags: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_e3d-write"))
            .args(["apply", "--db"])
            .arg(&db)
            .arg("--ops")
            .arg(&input)
            .args(["--schema", "schema/e3d31"])
            .args(flags)
            .output()
            .unwrap()
    };
    for flags in [
        vec![],
        vec!["--no-dictionary", "--widen-compact"],
        vec!["--widen-compact", "--widen-compact"],
    ] {
        let out = apply(&flags);
        assert!(
            !out.status.success(),
            "unexpected successful command {flags:?}"
        );
        assert_eq!(fs::read(&db).unwrap(), before);
    }
    let dry = apply(&["--dry-run", "--widen-compact"]);
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    assert_eq!(fs::read(&db).unwrap(), before);
    let saved = apply(&["--widen-compact"]);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    independent_readback(&db, RefNo::new(15001, 6), "XLEN", "850");
}

#[test]
fn working_session_widens_only_the_modified_record_and_preserves_history() {
    use e3d_io::write::{SessionRequest, WorkingSession};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("TES6809_0001");
    fs::copy(sample(), &db).unwrap();
    let mut work = WorkingSession::open(&db, std::path::Path::new("schema/e3d31")).unwrap();
    let base = work.base_session();
    let original = fs::read(&db).unwrap();
    let id = RefNo::new(15001, 6);
    let before = read_record(&mut e3d_io::ReadOnlyEngine::open(&db).unwrap(), id);
    work.enable_compact_widening().unwrap();
    let request = SessionRequest {
        user: "test",
        comment: "compact",
        clock: None,
    };
    for value in ["850", "870"] {
        work.append(
            &serde_json::json!({"ops":[{"op":"set","refno":"15001/6","attrs":{"XLEN":value}}]})
                .to_string(),
        )
        .unwrap();
        work.preview(&request).unwrap();
        let preview = work.preview_element(id, &request).unwrap();
        let prior = preview.base.as_ref().unwrap();
        let local = preview.working.as_ref().unwrap();
        let staged = preview.new.as_ref().unwrap();
        assert_eq!(preview.base, preview.latest);
        assert_eq!(
            local.element.layout,
            e3d_io::record::template::StorageLayout::Wide
        );
        assert_eq!(
            local.element.find_attribute("XLEN"),
            staged.element.find_attribute("XLEN")
        );
        assert_eq!(
            staged
                .element
                .find_attribute("XLEN")
                .unwrap()
                .value
                .as_ref()
                .unwrap()
                .to_string(),
            value
        );
        if value == "850" {
            assert_eq!(
                prior.element.layout,
                e3d_io::record::template::StorageLayout::Compact
            );
            assert!(original == fs::read(&db).unwrap());
        }
        work.save(&request).unwrap();
        independent_readback(&db, id, "XLEN", value);
        assert_eq!(
            read_record(&mut e3d_io::ReadOnlyEngine::open_at(&db, base).unwrap(), id),
            before
        );
    }
    assert_eq!(work.base_session(), base + 2);
}
