//! NF-X0-01: extra_attrs keys that differ only in case name one attribute, so the stored
//! value would depend on map order. Both entry points must refuse them before any write.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use e3d_io::mdb::DesignTarget;
use e3d_io::write::{
    BranchCreateSpec, BranchEndSpec, BranchMemberSpec, ProjectContext, ProjectOpenConfig,
    ProjectWriteError, SessionRequest, SpecQuery,
};
use e3d_io::RefNo;
use serde_json::json;
use sha2::{Digest, Sha256};

// The shared fixture also serves binaries that use its legacy helpers.
#[allow(dead_code)]
#[path = "common/project_write_fixture.rs"]
mod project_write_fixture;

const PIPE: RefNo = RefNo::new(24383, 66458);
const FILES: &[&str] = &[
    "amssys",
    "amscom",
    "ams1112_0001",
    "ams5052_0001",
    "ams5053_0001",
    "ams5054_0001",
    "ams6890_0001",
    "ams7000_0001",
    "ams7326_0001",
    "ams7327_0001",
    "ams7742_0001",
    "ams7997_0001",
    "ams7998_0001",
    "ams7999_0001",
    "ams8000_0001",
];

fn hashes(dir: &Path) -> Vec<(String, String)> {
    FILES
        .iter()
        .map(|n| {
            let bytes = fs::read(dir.join(n)).unwrap_or_else(|e| panic!("read {n}: {e}"));
            (n.to_string(), format!("{:X}", Sha256::digest(&bytes)))
        })
        .collect()
}

struct Fx {
    dir: tempfile::TempDir,
    source: PathBuf,
    config: ProjectOpenConfig,
    frozen_before: Vec<(String, String)>,
}

impl Fx {
    fn new() -> Self {
        let (dir, source) = project_write_fixture::phase3_sandbox(FILES);
        let frozen_before = hashes(&source);
        let schema = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31");
        let config = ProjectOpenConfig::new(vec![dir.path().into()], "AMS", "/ALL", schema);
        Self { dir, source, config, frozen_before }
    }
    fn db_dir(&self) -> PathBuf {
        self.dir.path().join("AvevaMarineSample/ams000")
    }
    fn assert_frozen_untouched(&self) {
        assert_eq!(hashes(&self.source), self.frozen_before, "frozen AvevaMarineSample changed");
    }
}

fn elbo() -> BranchMemberSpec {
    let mut m = BranchMemberSpec::new("ELBO", [10800.0, 9341.29, -4004.8]);
    m.spec_query = Some(SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA"));
    m.ori_deg = Some([0.0, 0.0, 0.0]);
    m.arrive = Some(1);
    m.leave = Some(2);
    m
}

fn spec(name: &str, attrs: &[(&str, &str)], member_attrs: &[(&str, &str)]) -> BranchCreateSpec {
    let to_map = |a: &[(&str, &str)]| -> BTreeMap<String, String> {
        a.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    };
    let mut m = elbo();
    m.extra_attrs = to_map(member_attrs);
    BranchCreateSpec {
        name: Some(name.to_string()),
        pspe: None,
        head: BranchEndSpec::Explicit {
            pos_mm: [10000.0, 9341.29, -4004.8],
            dir: [1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [10800.0, 10141.29, -4004.8],
            dir: [0.0, 1.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        members: vec![m],
        extra_attrs: to_map(attrs),
        ..Default::default()
    }
}

fn req() -> SessionRequest<'static> {
    SessionRequest { user: "e3dio", comment: "nf-x0-01", clock: None }
}

fn assert_api_refuses(attrs: &[(&str, &str)], member_attrs: &[(&str, &str)], scope: &str) {
    let fx = Fx::new();
    let before = hashes(&fx.db_dir());
    let ctx = ProjectContext::open(&fx.config).expect("open isolated AMS /ALL");
    let err = ctx
        .create_branch(
            &DesignTarget::RefNo(PIPE),
            &spec("/NF-X0-01-REFUSED", attrs, member_attrs),
            &fx.config,
            &req(),
            false,
        )
        .expect_err("case-duplicate extra_attrs must be refused");
    println!("[{scope}] refusal: {err}");
    assert!(
        matches!(&err, ProjectWriteError::DuplicateExtraAttr { scope: s, .. } if s == scope),
        "unexpected error: {err:?}"
    );
    let after = hashes(&fx.db_dir());
    println!("[{scope}] ams7999_0001 before={} after={}", before[13].1, after[13].1);
    assert_eq!(after, before, "sandbox DB bytes changed after refusal");
    fx.assert_frozen_untouched();
}

#[test]
fn api_refuses_deldsg_case_duplicate() {
    assert_api_refuses(&[("DELDSG", "true"), ("deldsg", "false")], &[], "extra_attrs");
}

#[test]
fn api_refuses_other_attr_case_duplicate() {
    assert_api_refuses(&[("DESC", "upper"), ("desc", "lower")], &[], "extra_attrs");
}

#[test]
fn api_refuses_member_attr_case_duplicate() {
    assert_api_refuses(&[], &[("PURP", "AAA"), ("purp", "BBB")], "members[0].extra_attrs");
}

#[test]
fn cli_refuses_case_duplicate_extra_attrs() {
    let fx = Fx::new();
    let before = hashes(&fx.db_dir());
    let ops = fx.dir.path().join("ops.json");
    let report = fx.dir.path().join("report.json");
    fs::write(
        &ops,
        json!({
            "kind": "create_branch",
            "name": "/NF-X0-01-CLI",
            "extra_attrs": {"DELDSG": "true", "deldsg": "false"}
        })
        .to_string(),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_e3d-write"))
        .arg("project-apply")
        .arg("--root")
        .arg(fx.dir.path())
        .args(["--project", "AMS", "--mdb", "/ALL", "--target", "24383/66458", "--schema"])
        .arg(&fx.config.schema)
        .arg("--ops")
        .arg(&ops)
        .arg("--report")
        .arg(&report)
        .output()
        .expect("start e3d-write project-apply");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let report_text = fs::read_to_string(&report).unwrap_or_default();
    println!("[CLI] exit={:?}\n[CLI] stderr={stderr}\n[CLI] report={report_text}", out.status.code());
    assert_ne!(out.status.code(), Some(0), "CLI must refuse");
    let text = format!("{stderr}{report_text}");
    assert!(
        text.contains("differ only in case") && text.contains("DELDSG") && text.contains("deldsg"),
        "refusal must name both keys"
    );
    assert_eq!(hashes(&fx.db_dir()), before, "sandbox DB bytes changed after CLI refusal");
    fx.assert_frozen_untouched();
}

fn create_and_read_deldsg(value: &str) -> (String, String) {
    let fx = Fx::new();
    let ctx = ProjectContext::open(&fx.config).expect("open isolated AMS /ALL");
    let name = format!("/NF-X0-01-SINGLE-{value}");
    let report = ctx
        .create_branch(
            &DesignTarget::RefNo(PIPE),
            &spec(&name, &[("DELDSG", value)], &[]),
            &fx.config,
            &req(),
            false,
        )
        .expect("single DELDSG key must still be accepted");
    let member = report.members[0].0;
    let after = ProjectContext::open(&fx.config).expect("reopen");
    let bran = after.resolve_target(&DesignTarget::Name(name)).unwrap().refno;
    let b = after.db_set.element(bran).attribute("DELDSG").unwrap();
    let m = after.db_set.element(member).attribute("DELDSG").unwrap();
    println!("[SINGLE {value}] branch DELDSG = {b:?}; member DELDSG = {m:?}");
    fx.assert_frozen_untouched();
    (format!("{b:?}"), format!("{m:?}"))
}

#[test]
fn single_key_extra_attrs_still_written_and_agree() {
    let (bf, mf) = create_and_read_deldsg("false");
    let (bt, mt) = create_and_read_deldsg("true");
    assert_eq!(bf, mf, "DELDSG=false: branch and member differ");
    assert_eq!(bt, mt, "DELDSG=true: branch and member differ");
    assert_ne!(bf, bt, "true and false must store different values");
}
