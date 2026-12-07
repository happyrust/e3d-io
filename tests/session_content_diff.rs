//! `session::content_diff` on real files, and `e3d-descriptor session-diff
//! --content` over it (A1 of
//! `docs/plans/2026-12-03-full-database-write-out-plan.md`).
//!
//! Two copies of the pinned `ams8000_0001` each get the same session from
//! e3d-io: a named BOX under a fresh ZONE, which writes two records, the
//! `NAME` table, the claim tree, `SPAMAP` and page 1. The two sessions then
//! hold the same content, and the comparison has to find no difference. One
//! thing is then changed in the second copy behind the writer's back — a word
//! of a record, a key of the `NAME` table, a value word of `SPAMAP` — and the
//! comparison has to report exactly that one thing.

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::Command;

use common::write_fixture::{DbCopy, AMS8000};
use common::DESVIR;
use e3d_attlib::db1_hash;
use e3d_io::index::{
    encode_name, read_spamap, ClaimTable, NamedTable, SpamapRead, SPAMAP_NAME_HASH,
};
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::session::content_diff::{compare, ContentDiff, Side, TableDifferenceKind};
use e3d_io::session::DbView;
use e3d_io::write::{CommitReport, Transaction, TransactionError};
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::Value;
use spatial_write::{fixture, provider, request};

const EXE: &str = env!("CARGO_BIN_EXE_e3d-descriptor");

/// The name the box is given, and so the key the `NAME` table gains.
const BOX_NAME: &str = "/E3DIO-CONTENT-DIFF";

/// A word of the box's implicit region, for the test that changes one.
const IMPLICIT_WORD: usize = 12;

/// A value word of a `SPAMAP` entry, for the test that changes one.
const SPAMAP_VALUE_WORD: usize = 3;

fn skip() -> bool {
    common::missing(&[AMS8000, DESVIR])
}

/// One copy with the session under test on it.
struct Twin {
    copy: DbCopy,
    the_box: RefNo,
    commit: CommitReport,
}

impl Twin {
    fn path(&self) -> &Path {
        &self.copy.path
    }
}

fn twin() -> Twin {
    let (copy, zone) = fixture();
    let mut templates = provider();
    let mut tx = Transaction::open(&copy.path, &mut templates).expect("open the copy to write");
    let text = tx.text_format();
    let the_box = tx
        .insert(zone, db1_hash("BOX"), Some(BOX_NAME), |draft, template| {
            let values = [
                ("XLEN", DescriptorValue::Real(301.0)),
                ("YLEN", DescriptorValue::Real(400.0)),
                ("ZLEN", DescriptorValue::Real(500.0)),
                (
                    "POS",
                    DescriptorValue::RealArray(vec![1000.0, 2000.0, 3000.0]),
                ),
            ];
            for (name, value) in values {
                draft
                    .set_attribute(template, db1_hash(name), &value, text)
                    .map_err(TransactionError::from)?;
            }
            Ok(())
        })
        .expect("insert the box");
    let commit = tx.commit(&request()).expect("commit the session");
    Twin {
        copy,
        the_box,
        commit,
    }
}

fn compared(a: &Twin, b: &Twin) -> ContentDiff {
    compare(&Side::latest(a.path()), &Side::latest(b.path()), None).expect("the two copies compare")
}

/// Nothing differs outside the records and the tables, which each test
/// checks for itself.
fn assert_the_rest_is_the_same(diff: &ContentDiff) {
    assert_eq!(diff.base.differing, 0, "the common base: {:?}", diff.base);
    assert!(diff.elements.is_empty(), "{:?}", diff.elements);
    assert!(diff.page1.is_empty(), "{:?}", diff.page1);
}

fn tables_that_differ(diff: &ContentDiff) -> Vec<&str> {
    diff.tables
        .iter()
        .filter(|table| !table.differences.is_empty())
        .map(|table| table.name.as_str())
        .collect()
}

fn page_bytes(path: &Path) -> usize {
    DbView::open(path)
        .expect("open the copy")
        .pages()
        .page_size() as usize
}

fn read_page(path: &Path, page_no: u32) -> Vec<u32> {
    let size = page_bytes(path);
    let mut file = fs::File::open(path).expect("open the copy");
    file.seek(SeekFrom::Start(u64::from(page_no) * size as u64))
        .expect("seek");
    let mut bytes = vec![0u8; size];
    file.read_exact(&mut bytes).expect("read a page");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_be_bytes(*word))
        .collect()
}

fn write_page(path: &Path, page_no: u32, words: &[u32]) {
    let size = page_bytes(path);
    assert_eq!(words.len() * 4, size);
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
    let mut file = OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open the copy to patch");
    file.seek(SeekFrom::Start(u64::from(page_no) * size as u64))
        .expect("seek");
    file.write_all(&bytes).expect("write a page");
}

/// The pages the session appended that are leaves of the table `name_hash`.
fn appended_leaves(twin: &Twin, name_hash: u32) -> Vec<(u32, Vec<u32>)> {
    twin.commit
        .appended_pages
        .iter()
        .map(|&page_no| (page_no, read_page(twin.path(), page_no)))
        .filter(|(_, words)| words[0] == 5 && words[1] == name_hash && words[2] == 0)
        .collect()
}

/// Flip one bit of word `IMPLICIT_WORD` of the box's record, where it lies.
fn change_a_word_of_the_box(twin: &Twin) {
    let record = ReadOnlyEngine::open(twin.path())
        .expect("open the copy")
        .find_element(twin.the_box)
        .expect("look the box up")
        .expect("the box is there");
    let implicit_words = u32::from_be_bytes(record.raw_bytes[..4].try_into().unwrap()) as usize;
    assert!(
        IMPLICIT_WORD < implicit_words,
        "word {IMPLICIT_WORD} is in the {implicit_words}-word implicit region"
    );
    let mut page = read_page(twin.path(), record.page_no);
    page[record.byte_offset as usize / 4 + IMPLICIT_WORD] ^= 1;
    write_page(twin.path(), record.page_no, &page);
}

#[test]
fn the_same_session_on_two_copies_differs_nowhere() {
    if skip() {
        return;
    }
    let (a, b) = (twin(), twin());
    let diff = compared(&a, &b);
    assert!(diff.is_same(), "{diff:#?}");

    // It is the session just written that was compared, against the one
    // before it, over every page that one had written.
    assert_eq!(
        (diff.session_a, diff.session_b),
        (a.commit.written.sesno, b.commit.written.sesno)
    );
    assert_eq!(diff.base_session, a.commit.previous.sesno);
    assert_eq!(
        diff.base.pages_compared,
        a.commit.previous.end.page - 1,
        "pages 2 to the base's last"
    );
    // The box and the zone that gained it.
    assert_eq!(
        (diff.changed_a, diff.changed_b, diff.records_compared),
        (2, 2, 2)
    );

    // The tables the session wrote were walked, and the walk counts what the
    // typed readers count; a table it did not write was left alone.
    let walked = |name: &str| {
        diff.tables
            .iter()
            .find(|table| table.name == name)
            .and_then(|table| table.entries_a)
            .unwrap_or_else(|| panic!("{name} was written and has to be walked"))
    };
    let mut view = DbView::open(a.path()).expect("open the copy");
    let names = NamedTable::open(&mut view, db1_hash("NAME"))
        .expect("the NAME table")
        .iter()
        .map(Result::unwrap)
        .count();
    assert_eq!(walked("NAME"), names);
    let claims = ClaimTable::open(&mut view)
        .iter()
        .map(Result::unwrap)
        .count();
    assert_eq!(walked("CLAIM"), claims);
    let SpamapRead::Table { table, .. } = read_spamap(&mut view).expect("read SPAMAP") else {
        panic!("the session registered the box in SPAMAP");
    };
    assert_eq!(walked("SPAMAP"), table.entries().len());
    assert!(
        diff.tables.iter().any(|table| table.untouched),
        "some table was not written by the session"
    );

    // A file compared with itself, which is the same question asked of one copy.
    let itself = compare(&Side::latest(a.path()), &Side::latest(a.path()), None)
        .expect("a file compares with itself");
    assert!(itself.is_same(), "{itself:#?}");
}

#[test]
fn one_changed_word_of_a_record_is_the_one_difference() {
    if skip() {
        return;
    }
    let (a, b) = (twin(), twin());
    change_a_word_of_the_box(&b);

    let diff = compared(&a, &b);
    assert_eq!(diff.records.len(), 1, "{:#?}", diff.records);
    let record = &diff.records[0];
    assert_eq!((record.refno, record.noun().as_str()), (b.the_box, "BOX"));
    let keys: Vec<&str> = record
        .differences
        .iter()
        .map(|difference| difference.key.as_str())
        .collect();
    assert_eq!(keys, [format!("implicit:{IMPLICIT_WORD}").as_str()]);
    let (ours, theirs) = (
        record.differences[0].a.as_deref().unwrap(),
        record.differences[0].b.as_deref().unwrap(),
    );
    assert_eq!(ours[0] ^ theirs[0], 1, "the one bit that was flipped");

    assert!(
        tables_that_differ(&diff).is_empty(),
        "{:?}",
        tables_that_differ(&diff)
    );
    assert_the_rest_is_the_same(&diff);
}

#[test]
fn one_key_gone_from_the_name_table_is_the_one_difference() {
    if skip() {
        return;
    }
    let (a, b) = (twin(), twin());
    let key = encode_name(BOX_NAME);

    // A leaf entry is `[key words][key…][RefNo]`. Close the gap the entry
    // leaves and hand its words back to the page's free count.
    let mut removed = false;
    for (page_no, mut words) in appended_leaves(&b, db1_hash("NAME")) {
        let end = words.len() - words[6] as usize;
        let mut at = 7;
        while at < end {
            let entry = 1 + words[at] as usize + 2;
            if words[at + 1..at + entry - 2] == *key.words() {
                words.copy_within(at + entry..end, at);
                words[end - entry..end].fill(0);
                words[6] += entry as u32;
                write_page(b.path(), page_no, &words);
                removed = true;
                break;
            }
            at += entry;
        }
    }
    assert!(removed, "a NAME leaf the session wrote holds {BOX_NAME}");

    let diff = compared(&a, &b);
    assert_eq!(tables_that_differ(&diff), ["NAME"]);
    let table = diff
        .tables
        .iter()
        .find(|table| table.name == "NAME")
        .unwrap();
    assert_eq!(table.differences.len(), 1, "{:#?}", table.differences);
    let difference = &table.differences[0];
    assert_eq!(difference.kind, TableDifferenceKind::OnlyA);
    assert_eq!(difference.key, key.words());
    assert_eq!(
        difference.a.as_deref(),
        Some(&[b.the_box.word0, b.the_box.word1][..])
    );
    assert_eq!(table.entries_a.unwrap(), table.entries_b.unwrap() + 1);
    assert!(
        difference.value_keys("NAME").is_empty(),
        "a missing key cannot be accepted by a key"
    );

    assert!(diff.records.is_empty(), "{:#?}", diff.records);
    assert_the_rest_is_the_same(&diff);
}

#[test]
fn one_changed_value_word_of_spamap_is_the_one_difference() {
    if skip() {
        return;
    }
    let (a, b) = (twin(), twin());

    // A leaf entry is four key words, the RefNo in the second and third, and
    // seven value words.
    let mut changed = false;
    for (page_no, mut words) in appended_leaves(&b, SPAMAP_NAME_HASH) {
        let end = words.len() - words[6] as usize;
        for at in (7..end).step_by(11) {
            if (words[at + 1], words[at + 2]) == (b.the_box.word0, b.the_box.word1) {
                words[at + 4 + SPAMAP_VALUE_WORD] += 1;
                write_page(b.path(), page_no, &words);
                changed = true;
            }
        }
    }
    assert!(changed, "a SPAMAP leaf the session wrote holds the box");

    let diff = compared(&a, &b);
    assert_eq!(tables_that_differ(&diff), ["SPAMAP"]);
    let table = diff
        .tables
        .iter()
        .find(|table| table.name == "SPAMAP")
        .unwrap();
    assert_eq!(table.differences.len(), 1, "{:#?}", table.differences);
    let difference = &table.differences[0];
    assert_eq!(difference.kind, TableDifferenceKind::Value);
    assert_eq!(
        (difference.key[1], difference.key[2]),
        (b.the_box.word0, b.the_box.word1)
    );
    assert_eq!(
        difference.value_keys("SPAMAP"),
        [format!("SPAMAP:value:{SPAMAP_VALUE_WORD}")]
    );

    assert!(diff.records.is_empty(), "{:#?}", diff.records);
    assert_the_rest_is_the_same(&diff);
}

/// Run `session-diff --page0 --content` on the two copies with `exempt` as the
/// exemption table: the exit code and the report.
fn session_diff(a: &Twin, b: &Twin, exempt: &str, more: &[&str]) -> (Option<i32>, Value, String) {
    let table = a.path().with_file_name("exempt.tsv");
    fs::write(&table, exempt).expect("write the exemption table");
    let output = Command::new(EXE)
        .arg("session-diff")
        .arg("--input-a")
        .arg(a.path())
        .arg("--input-b")
        .arg(b.path())
        .arg("--exempt-file")
        .arg(&table)
        .args(more)
        .output()
        .expect("run e3d-descriptor");
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (
        output.status.code(),
        report,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn the_command_counts_by_scope_and_exits_on_what_is_not_exempted() {
    if skip() {
        return;
    }
    let (a, b) = (twin(), twin());
    let flags = ["--page0", "--content"];

    // The same session twice: nothing differs in any scope, exit 0.
    let (code, report, stderr) = session_diff(&a, &b, "# nothing is exempted\n", &flags);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(report["summary"]["pass"], true);
    let scopes = report["summary"]["scopes"]
        .as_object()
        .expect("the summary lists its scopes");
    let mut names: Vec<&str> = scopes.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["base", "elements", "page0", "page1", "record", "session", "table"]
    );
    for (scope, counts) in scopes {
        assert_eq!(
            (counts["diffs"].as_u64(), counts["unexempted"].as_u64()),
            (Some(0), Some(0)),
            "{scope}"
        );
    }
    assert_eq!(report["content"]["record"]["compared"], 2);

    // Every shape of row the table may hold is read, and changes nothing here.
    let rows = "session\t13\tx\npage0\t94\tx\npage1\t5\tx\nrecord\texplicit:NAME\tx\nrecord\tZONE/members:order\tx\n\
                table\tCLAIM:value:0\tx\ntable\tCLAIM:value:0@DBMETA\tx\n";
    let (code, _, stderr) = session_diff(&a, &b, rows, &flags);
    assert_eq!(code, Some(0), "{stderr}");

    // One word of one record changed: one difference, not exempted, exit 1.
    change_a_word_of_the_box(&b);
    let key = format!("implicit:{IMPLICIT_WORD}");
    let (code, report, stderr) = session_diff(&a, &b, "", &flags);
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(report["summary"]["pass"], false);
    assert_eq!(
        report["summary"]["scopes"]["record"],
        serde_json::json!({ "diffs": 1, "unexempted": 1 })
    );
    let listed = &report["content"]["record"]["diffs"][0];
    assert_eq!(
        (
            listed["noun"].as_str(),
            listed["key"].as_str(),
            listed["exempt"].as_bool()
        ),
        (Some("BOX"), Some(key.as_str()), Some(false))
    );

    // The same difference under an exemption for that key of that noun: exit 0,
    // and the report still shows it.
    let (code, report, stderr) = session_diff(
        &a,
        &b,
        &format!("record\tBOX/{key}\tseeded by this test\n"),
        &flags,
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        report["summary"]["scopes"]["record"],
        serde_json::json!({ "diffs": 1, "unexempted": 0 })
    );
    assert_eq!(report["content"]["record"]["diffs"][0]["exempt"], true);
    // An exemption for another noun does not reach it.
    let (code, _, _) = session_diff(
        &a,
        &b,
        &format!("record\tEQUI/{key}\tanother noun\n"),
        &flags,
    );
    assert_eq!(code, Some(1));

    // Without --content the command is what it was: the two session pages and
    // page 0, which the changed record word does not touch.
    let (code, report, stderr) = session_diff(&a, &b, "", &["--page0"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(report.get("content").is_none());

    // What cannot be exempted is refused when the table is read, as is --base
    // without --content.
    let refused = [
        "record\tunreadable\tno\n",
        "table\tNAME:only_a\tno\n",
        "table\tCLAIM:value:x\tno\n",
        "table\tCLAIM:value:0@\tno\n",
        "elements\t24384/1\tno\n",
        "page1\tfour\tno\n",
        "record\texplicit:NAME\n",
    ];
    for row in refused {
        let (code, _, stderr) = session_diff(&a, &b, row, &flags);
        assert_eq!(code, Some(2), "{row:?}: {stderr}");
        assert!(stderr.contains("exempt.tsv:1"), "{row:?}: {stderr}");
    }
    let (code, _, stderr) = session_diff(&a, &b, "", &["--base", "1"]);
    assert_eq!(code, Some(2), "{stderr}");
}
