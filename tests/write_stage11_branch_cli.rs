//! Real-binary CLI tests for `e3d-write apply --catalogue` and branch reports
//! (`.kiro/specs/write-path-phase-4-branch-spamap`, task 11.3;
//! Properties 23 and 24; requirements 8.1–8.7).

mod common;
#[path = "common/spatial_write.rs"]
mod spatial_write;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use common::catalogue::{self, AMS_DIR, CATALOGUE_DBS};
use common::corpus::AMS251142;
use common::write_fixture::{DbCopy, AMS8000};
use e3d_attlib::{AttlibData, db1_hash};
use e3d_io::index::SpamapEntry;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::spatial::state::ReadState;
use e3d_io::spatial::SpatialState;
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use spatial_write::*;

const EXE: &str = env!("CARGO_BIN_EXE_e3d-write");

struct SeededCli {
    base_bytes: Vec<u8>,
    zone: RefNo,
    spre: RefNo,
    lstu: RefNo,
    gmre_less_scom: RefNo,
}

fn find_gmre_less_scom(source: &e3d_io::spatial::branch::catalogue::CatalogueSource) -> RefNo {
    for name in &CATALOGUE_DBS[..2] {
        let p = Path::new(AMS_DIR).join(name);
        let mut eng = ReadOnlyEngine::open(&p).unwrap();
        let scom_hash = db1_hash("SCOM");
        for el in eng
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .unwrap()
            .filter_map(Result::ok)
        {
            if el.noun_hash == scom_hash {
                if let Ok(scom) = source.element(el.refno, "SPRE", el.refno) {
                    if matches!(scom.get_ref("GMRE"), Ok(None)) {
                        return el.refno;
                    }
                }
            }
        }
    }
    panic!("expected at least one SCOM with GMRE = 0/0 in CATALOGUE_DBS[..2]");
}

fn sha256_file(path: &Path) -> (u64, String) {
    let bytes = fs::read(path).expect("read file");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    (bytes.len() as u64, format!("{:X}", hasher.finalize()))
}

fn parse_refno(text: &str) -> RefNo {
    let (a, b) = text.split_once('/').expect("w0/w1");
    RefNo::new(a.parse().unwrap(), b.parse().unwrap())
}

fn shared_seeded_cli() -> &'static SeededCli {
    static SEEDED: OnceLock<SeededCli> = OnceLock::new();
    SEEDED.get_or_init(|| {
        let ams8000 = common::write_fixture::copy_source(AMS8000);
        let source = catalogue::source().expect("catalogues installed");
        let sesno = ReadOnlyEngine::open(&ams8000).unwrap().session().sesno;
        let attlib = AttlibData::parse_file(common::ATTLIB).unwrap();
        let state = ReadState::open(&ams8000, sesno, attlib, provider()).unwrap();
        let mut eng = ReadOnlyEngine::open(&ams8000).unwrap();
        let ftub = db1_hash("FTUB");
        let (mut spre, mut lstu) = (RefNo::new(0, 0), RefNo::new(0, 0));
        for el in eng
            .scan_elements(e3d_io::engine::ScanTier::Header)
            .unwrap()
            .filter_map(Result::ok)
        {
            if el.noun_hash != ftub {
                continue;
            }
            if let (Some(DescriptorValue::RefNo(s)), Some(DescriptorValue::RefNo(l))) = (
                state.attr(el.refno, db1_hash("SPRE")).unwrap(),
                state.attr(el.refno, db1_hash("LSTU")).unwrap(),
            ) {
                if s.is_valid()
                    && l.is_valid()
                    && source.element(el.refno, "SPRE", s).is_ok()
                    && source.element(el.refno, "LSTU", l).is_ok()
                {
                    spre = s;
                    lstu = l;
                    break;
                }
            }
        }
        assert!(spre.is_valid());

        let copy = DbCopy::of(AMS251142);
        let world = {
            let mut e = ReadOnlyEngine::open(&copy.path).unwrap();
            e.scan_elements(e3d_io::engine::ScanTier::Header)
                .unwrap()
                .map(Result::unwrap)
                .find(|x| x.noun_hash == db1_hash("WORL"))
                .unwrap()
                .refno
        };
        let mut templates = provider();
        let mut tx = e3d_io::write::Transaction::open(&copy.path, &mut templates)
            .unwrap()
            .with_spatial(e3d_io::spatial::SpatialPolicy::Off);
        let zone = tx.insert(world, db1_hash("ZONE"), None, |_, _| Ok(())).unwrap();
        tx.commit(&request()).unwrap();

        let gmre_less_scom = find_gmre_less_scom(&source);
        SeededCli {
            base_bytes: fs::read(&copy.path).unwrap(),
            zone,
            spre,
            lstu,
            gmre_less_scom,
        }
    })
}

fn run_cli(db: &Path, ops: &Value, extra_args: &[String]) -> (i32, Value, String, String) {
    let dir = db.parent().unwrap();
    let ops_path = dir.join("ops.json");
    let report_path = dir.join("report.json");
    fs::write(&ops_path, serde_json::to_vec_pretty(ops).unwrap()).unwrap();
    let _ = fs::remove_file(&report_path);

    let output = Command::new(EXE)
        .arg("apply")
        .arg("--db")
        .arg(db)
        .arg("--ops")
        .arg(&ops_path)
        .arg("--report")
        .arg(&report_path)
        .args(extra_args)
        .output()
        .expect("e3d-write executes");

    let code = output.status.code().unwrap_or(-1);
    let report = fs::read(&report_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    (
        code,
        report,
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn usage_text_mentions_catalogue_flag() {
    let output = Command::new(EXE).arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("[--catalogue <file>...]") || stderr.contains("--catalogue"),
        "USAGE must document --catalogue: {stderr}"
    );
}

// Feature: write-path-phase-4-branch-spamap, Property 23: CLI `--catalogue` 校验（真跑部分）
#[test]
fn invalid_duplicate_and_same_as_db_catalogue_flags_fail_without_writing_any_bytes() {
    let Some(cat_paths) = catalogue::catalogue_paths() else {
        return;
    };
    if common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR]) {
        return;
    }
    let seeded = shared_seeded_cli();
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("ams251142_0001");
    fs::write(&db_path, &seeded.base_bytes).unwrap();

    let not_a_db = temp.path().join("decoy_0001");
    fs::write(&not_a_db, b"not a dabacon file").unwrap();
    let absent = temp.path().join("absent_catalogue_0001");

    let before_db = sha256_file(&db_path);
    let before_cat0 = sha256_file(&cat_paths[0]);
    let ops = json!([
        {"op": "insert", "owner": seeded.zone.to_string(), "noun": "PIPE"}
    ]);

    // 1. Missing value after `--catalogue` -> exit code 2
    let out_missing_val = Command::new(EXE)
        .args(["apply", "--db"])
        .arg(&db_path)
        .arg("--ops")
        .arg(&not_a_db)
        .arg("--catalogue")
        .output()
        .unwrap();
    assert_eq!(out_missing_val.status.code(), Some(2));
    assert_eq!(sha256_file(&db_path), before_db);

    // 2. Absent path -> exit code 1, names path
    let (code, _, _, stderr) = run_cli(
        &db_path,
        &ops,
        &["--catalogue".into(), absent.to_string_lossy().into_owned()],
    );
    assert_eq!(code, 1);
    assert!(stderr.contains(absent.to_string_lossy().as_ref()), "{stderr}");
    assert_eq!(sha256_file(&db_path), before_db);

    // 3. Non-database file -> exit code 1, names path
    let (code, _, _, stderr) = run_cli(
        &db_path,
        &ops,
        &[
            "--catalogue".into(),
            not_a_db.to_string_lossy().into_owned(),
        ],
    );
    assert_eq!(code, 1);
    assert!(
        stderr.contains(not_a_db.to_string_lossy().as_ref()),
        "{stderr}"
    );
    assert_eq!(sha256_file(&db_path), before_db);

    // 4. Duplicate `--catalogue` via two different spellings -> exit code 1
    let alt_cat0 = cat_paths[0]
        .parent()
        .unwrap()
        .join(".")
        .join(cat_paths[0].file_name().unwrap().to_string_lossy().to_uppercase());
    let (code, _, _, stderr) = run_cli(
        &db_path,
        &ops,
        &[
            "--catalogue".into(),
            cat_paths[0].to_string_lossy().into_owned(),
            "--catalogue".into(),
            alt_cat0.to_string_lossy().into_owned(),
        ],
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("duplicate"), "{stderr}");
    assert_eq!(sha256_file(&db_path), before_db);
    assert_eq!(sha256_file(&cat_paths[0]), before_cat0);

    // 5. `--catalogue` pointing to `--db` via alternate spelling -> exit code 1
    let alt_db = db_path
        .parent()
        .unwrap()
        .join(".")
        .join(db_path.file_name().unwrap());
    let (code, _, _, stderr) = run_cli(
        &db_path,
        &ops,
        &["--catalogue".into(), alt_db.to_string_lossy().into_owned()],
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("same file as --db") || stderr.contains("duplicate"), "{stderr}");
    assert_eq!(sha256_file(&db_path), before_db);
}

// Feature: write-path-phase-4-branch-spamap, Property 24: CLI 分支报告等于读回差集
#[test]
fn cli_branch_entries_report_matches_read_side_diff_and_dry_run_parity() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_cli();
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("ams251142_0001");
    fs::write(&db_path, &seeded.base_bytes).unwrap();

    // Pass two catalogues in deliberate order (`ams7351_0001` then `ams5052_0001`)
    // to verify Requirement 8.1 / 8.4 CLI mount order!
    let cat_a: PathBuf = Path::new(AMS_DIR).join(CATALOGUE_DBS[3]);
    let cat_b: PathBuf = Path::new(AMS_DIR).join(CATALOGUE_DBS[0]);
    let cat_flags: Vec<String> = vec![
        "--catalogue".into(),
        cat_a.to_string_lossy().into_owned(),
        "--catalogue".into(),
        cat_b.to_string_lossy().into_owned(),
    ];

    let before_cat_a = sha256_file(&cat_a);
    let before_cat_b = sha256_file(&cat_b);

    // Step 1: Insert a BRAN (with `aabb` on BRAN to verify `unused_aabb`) + 2 members.
    let ops_insert = json!([
        {"op": "insert", "id": "pipe", "owner": seeded.zone.to_string(), "noun": "PIPE"},
        {
            "op": "insert",
            "id": "bran",
            "owner": "@pipe",
            "noun": "BRAN",
            "attrs": {
                "HPOS": "0 0 0",
                "HDIR": "0 0 1",
                "HBOR": "100",
                "TPOS": "0 0 2000",
                "TDIR": "0 0 -1",
                "TBOR": "100",
                "HSTU": format!("={}", seeded.lstu)
            },
            "aabb": [-500, -500, -500, 500, 500, 500]
        },
        {
            "op": "insert",
            "id": "m1",
            "owner": "@bran",
            "noun": "FTUB",
            "attrs": {
                "POS": "0 0 600",
                "SPRE": format!("={}", seeded.spre),
                "LSTU": format!("={}", seeded.lstu),
                "ARRI": "1",
                "LEAV": "2"
            },
            "aabb": [-30, -30, 570, 30, 30, 630]
        },
        {
            "op": "insert",
            "id": "m2",
            "owner": "@bran",
            "noun": "FTUB",
            "attrs": {
                "POS": "0 0 1400"
            }
        }
    ]);

    let before_db = sha256_file(&db_path);
    let table_s0 = table(&db_path);

    // Dry-run first
    let mut dry_flags = cat_flags.clone();
    dry_flags.push("--dry-run".into());
    let (code, dry_rep, dry_stdout, stderr) = run_cli(&db_path, &ops_insert, &dry_flags);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        sha256_file(&db_path),
        before_db,
        "Requirement 8.5: --dry-run rollback keeps --db byte-identical"
    );
    assert!(
        dry_stdout.contains("Branch_Owner 没有 k = 0 条目"),
        "stdout notes unused BRAN box: {dry_stdout}"
    );

    // Real commit
    let (code, commit_rep, _, stderr) = run_cli(&db_path, &ops_insert, &cat_flags);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(dry_rep["catalogues"], commit_rep["catalogues"]);
    assert_eq!(dry_rep["branch_entries"], commit_rep["branch_entries"]);

    let cats_arr = commit_rep["catalogues"].as_array().unwrap();
    assert_eq!(cats_arr.len(), 2);
    assert_eq!(cats_arr[0]["path"], cat_a.to_string_lossy().as_ref());
    assert_eq!(cats_arr[1]["path"], cat_b.to_string_lossy().as_ref());
    assert!(cats_arr[0]["sesno"].as_u64().unwrap() > 0);

    let bran_ref = parse_refno(commit_rep["ops"][1]["refno"].as_str().unwrap());
    let m1_ref = parse_refno(commit_rep["ops"][2]["refno"].as_str().unwrap());
    assert_eq!(
        commit_rep["spatial"]["unused_aabb"],
        json!([bran_ref.to_string()])
    );

    let table_s1 = table(&db_path);
    assert_branch_entries_equal_diff(&commit_rep, &table_s0, &table_s1);

    // Step 2: Move `m1`'s `POS` so old entries are `"remove"`d and new entries `"register"`ed!
    let ops_update = json!([
        {
            "op": "set",
            "refno": m1_ref.to_string(),
            "attrs": { "POS": "100 0 700" },
            "aabb": [70, -30, 670, 130, 30, 730]
        }
    ]);
    let (code, update_rep, _, stderr) = run_cli(&db_path, &ops_update, &cat_flags);
    assert_eq!(code, 0, "{stderr}");
    let table_s2 = table(&db_path);
    assert_branch_entries_equal_diff(&update_rep, &table_s1, &table_s2);

    assert_eq!(sha256_file(&cat_a), before_cat_a);
    assert_eq!(sha256_file(&cat_b), before_cat_b);
}

fn assert_branch_entries_equal_diff(
    report: &Value,
    before: &[SpamapEntry],
    after: &[SpamapEntry],
) {
    type EntryRowsByRef = BTreeMap<RefNo, Vec<([u32; 4], [u32; 7])>>;

    let arr = report["branch_entries"]
        .as_array()
        .expect("branch_entries is array");
    let mut prev_refno: Option<RefNo> = None;
    let mut reported_reg: EntryRowsByRef = BTreeMap::new();
    let mut reported_rem: EntryRowsByRef = BTreeMap::new();

    for group in arr {
        let r = parse_refno(group["refno"].as_str().unwrap());
        if let Some(prev) = prev_refno {
            assert!(prev < r, "branch_entries must be sorted by RefNo ascending");
        }
        prev_refno = Some(r);

        let entries = group["entries"].as_array().unwrap();
        assert!(!entries.is_empty());
        let mut prev_key: Option<[u32; 4]> = None;
        for item in entries {
            let key: [u32; 4] = serde_json::from_value(item["key"].clone()).unwrap();
            let val: [u32; 7] = serde_json::from_value(item["value"].clone()).unwrap();
            let k = item["k"].as_u64().unwrap() as u32;
            assert_eq!(k, key[3], "k field equals key[3]");
            if let Some(pk) = prev_key {
                assert!(pk <= key, "entries within a RefNo must be sorted by key");
            }
            prev_key = Some(key);
            match item["action"].as_str().unwrap() {
                "register" => reported_reg.entry(r).or_default().push((key, val)),
                "remove" => reported_rem.entry(r).or_default().push((key, val)),
                other => panic!("unexpected action {other}"),
            }
        }
    }

    // Compare against 11-word set difference between `before` and `after`!
    let mut expected_reg: EntryRowsByRef = BTreeMap::new();
    let mut expected_rem: EntryRowsByRef = BTreeMap::new();
    for e in after {
        if !before.contains(e) {
            expected_reg.entry(e.refno()).or_default().push((e.key, e.value));
        }
    }
    for e in before {
        if !after.contains(e) {
            expected_rem.entry(e.refno()).or_default().push((e.key, e.value));
        }
    }
    assert_eq!(reported_reg, expected_reg, "Property 24: registered branch_entries == after \\ before");
    assert_eq!(reported_rem, expected_rem, "Property 24: removed branch_entries == before \\ after");
}

// Example 8.6 & Requirement 8.7: Chinese refusal reasons, exit code 1, and
// empty arrays when `--catalogue` is omitted on a non-branch batch.
#[test]
fn refusal_reasons_list_refnos_in_chinese_and_unmounted_non_branch_batch_has_empty_arrays() {
    if catalogue::catalogue_paths().is_none()
        || common::missing(&[AMS8000, AMS251142, common::ATTLIB, common::DESVIR])
    {
        return;
    }
    let seeded = shared_seeded_cli();
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("ams251142_0001");
    fs::write(&db_path, &seeded.base_bytes).unwrap();

    // 1. Non-branch batch without `--catalogue`: `catalogues` and `branch_entries` are `[]`!
    let ops_box = json!([
        {
            "op": "insert",
            "owner": seeded.zone.to_string(),
            "noun": "BOX",
            "attrs": { "XLEN": "100", "YLEN": "200", "ZLEN": "300" }
        }
    ]);
    let (code, box_rep, _, stderr) = run_cli(&db_path, &ops_box, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(box_rep["catalogues"], json!([]));
    assert_eq!(box_rep["branch_entries"], json!([]));

    let before_refuse_hash = sha256_file(&db_path);

    // 2. Branch batch without `--catalogue` under `--spatial require` -> exit 1, `"未挂目录"`
    let ops_branch_unmounted = json!([
        {"op": "insert", "id": "p", "owner": seeded.zone.to_string(), "noun": "PIPE"},
        {"op": "insert", "id": "b", "owner": "@p", "noun": "BRAN"},
        {"op": "insert", "owner": "@b", "noun": "FTUB", "attrs": {"POS": "10 20 30"}}
    ]);
    let (code, rep_no_cat, _, stderr) = run_cli(&db_path, &ops_branch_unmounted, &[]);
    assert_eq!(code, 1);
    assert!(stderr.contains("未挂目录"), "{stderr}");
    assert!(
        rep_no_cat["error"]["message"]
            .as_str()
            .unwrap()
            .contains("未挂目录")
    );
    assert_eq!(sha256_file(&db_path), before_refuse_hash);

    // 3. Branch batch WITH `--catalogue`, missing caller box (`"成员框须调用方给出"`)
    //    and unmounted `SPRE` (`"目录不可达: SPRE = 15512/100"`) -> both listed!
    let cat0 = Path::new(AMS_DIR).join(CATALOGUE_DBS[0]);
    let cat1 = Path::new(AMS_DIR).join(CATALOGUE_DBS[1]);
    let ops_two_faults = json!([
        {"op": "insert", "id": "p", "owner": seeded.zone.to_string(), "noun": "PIPE"},
        {"op": "insert", "id": "b", "owner": "@p", "noun": "BRAN"},
        {
            "op": "insert",
            "owner": "@b",
            "noun": "FTUB",
            "attrs": { "SPRE": "=15512/100" },
            "aabb": [0, 0, 0, 10, 10, 10]
        },
        {
            "op": "insert",
            "owner": "@b",
            "noun": "BEND",
            "attrs": { "SPRE": format!("={}", seeded.gmre_less_scom) }
        }
    ]);
    let (code, rep_faults, _, stderr) = run_cli(
        &db_path,
        &ops_two_faults,
        &[
            "--catalogue".into(),
            cat0.to_string_lossy().into_owned(),
            "--catalogue".into(),
            cat1.to_string_lossy().into_owned(),
        ],
    );
    assert_eq!(code, 1);
    let err_msg = rep_faults["error"]["message"].as_str().unwrap();
    assert!(err_msg.contains("成员框须调用方给出"), "{err_msg}");
    assert!(err_msg.contains("目录不可达: SPRE = 15512/100"), "{err_msg}");
    assert!(stderr.contains("成员框须调用方给出"), "{stderr}");
    assert_eq!(sha256_file(&db_path), before_refuse_hash);
}
