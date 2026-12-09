use std::fs;
use std::path::{Path, PathBuf};

use e3d_io::mdb::DesignTarget;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::write::{
    BatchSpec, BranchCreateSpec, BranchEndSpec, BranchMemberSpec, PageFile, PeerWritePolicy,
    ProjectContext, ProjectOpenConfig, ProjectWriteError, SessionRequest, SpecQuery,
};
use e3d_io::{ReadOnlyEngine, RefNo};
use sha2::{Digest, Sha256};

const ORIGINAL_AMS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaMarineSample";
const ORIGINAL_ROOT: &str = r"D:\AVEVA\Projects\E3D3.1";

const SANDBOX_FILES: &[&str] = &[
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

fn setup_sandbox() -> Option<(tempfile::TempDir, ProjectOpenConfig)> {
    let src = Path::new(ORIGINAL_AMS);
    if !src.join("ams000/amssys").exists() {
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let ams000 = dir.path().join("AvevaMarineSample").join("ams000");
    fs::create_dir_all(&ams000).ok()?;
    for name in SANDBOX_FILES {
        let from = src.join("ams000").join(name);
        if from.exists() {
            fs::copy(&from, ams000.join(name)).ok()?;
        }
    }
    let config = ProjectOpenConfig::new(
        vec![dir.path().to_path_buf(), PathBuf::from(ORIGINAL_ROOT)],
        "AMS",
        "/ALL",
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31"),
    );
    Some((dir, config))
}

fn file_sha256(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).expect("read db bytes");
    Sha256::digest(&bytes).to_vec()
}

#[test]
fn rejects_branch_under_zone_and_keeps_db_identical() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let db8000 = dir
        .path()
        .join("AvevaMarineSample/ams000/ams8000_0001");
    let before = file_sha256(&db8000);

    let zone = DesignTarget::Name("/1RX03-MSUP".to_string());
    let spec = BranchCreateSpec {
        name: Some("/E3DIO-BAD-BRAN".to_string()),
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "zone-reject",
        clock: None,
    };
    let err = ctx
        .create_branch(&zone, &spec, &config, &req, false)
        .expect_err("ZONE -> BRAN must be rejected");
    assert!(
        matches!(err, ProjectWriteError::Hierarchy(_)),
        "unexpected error: {err:?}"
    );
    assert_eq!(file_sha256(&db8000), before);
}

#[test]
fn rejects_ambiguous_name_across_dbs() {
    let Some((_dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let err = ctx
        .resolve_target(&DesignTarget::Name("/MDS/HANGERS".to_string()))
        .expect_err("duplicate /MDS/HANGERS must fail");
    assert!(
        matches!(
            err,
            ProjectWriteError::Target(e3d_io::mdb::TargetResolveError::AmbiguousName { .. })
        ),
        "unexpected error: {err:?}"
    );
}

#[test]
fn dry_run_leaves_primary_and_peer_bytes_identical() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let before_7999 = file_sha256(&db7999);
    let before_7997 = file_sha256(&db7997);

    let spec = BranchCreateSpec {
        name: Some("/E3DIO-DRY-BRAN".to_string()),
        pspe: Some(DesignTarget::Name("/A1A".to_string())),
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        hstu: None,
        members: Vec::new(),
        extra_attrs: Default::default(),
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "dry-run",
        clock: None,
    };
    let report = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            true,
        )
        .expect("dry run succeeds");
    assert!(report.dry_run);
    assert!(report.primary_commit.is_none());
    assert!(report.staged_spatial.is_some());
    assert_eq!(
        report.selected_hstu.as_ref().map(|s| s.spco),
        Some(RefNo::new(15192, 235100))
    );
    assert_eq!(file_sha256(&db7999), before_7999);
    assert_eq!(file_sha256(&db7997), before_7997);
}

#[test]
fn creates_branch_with_spec_members_and_cross_db_nozz_connection() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");

    let mut elbo = BranchMemberSpec::new("ELBO", [10800.0, 9341.29, -4004.8]);
    elbo.spec_query = Some(SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA"));
    elbo.ori_deg = Some([0.0, 0.0, 0.0]);
    elbo.arrive = Some(1);
    elbo.leave = Some(2);

    let spec = BranchCreateSpec {
        name: Some("/E3DIO-PROJ-CONN".to_string()),
        pspe: None,
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        hstu: None,
        members: vec![elbo],
        extra_attrs: Default::default(),
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "phase2-3-conn",
        clock: None,
    };
    let report = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            false,
        )
        .expect("create branch with cross-DB connection");

    assert!(!report.dry_run);
    assert!(report.primary_commit.is_some());
    assert_eq!(report.peer_commits.len(), 1);
    assert_eq!(report.peer_commits[0].dbno, 7997);
    assert!(report.one_way_notices.is_empty());
    let expected_pspe = RefNo::new(13245, 838763);
    assert_eq!(report.pspe, Some(expected_pspe));
    let expected_hstu = report
        .selected_hstu
        .as_ref()
        .expect("HSTU auto-selected from /UAC1")
        .spco;
    let expected_elbo_spco = report
        .selected_members
        .first()
        .expect("ELBO SPCO auto-selected from /UAC1")
        .1
        .spco;
    assert_eq!(report.selected_members.len(), 1);
    assert_eq!(report.members.len(), 1);

    let ctx_after = ProjectContext::open(&config).expect("reopen AMS");
    let bran_el = ctx_after.db_set.element(report.branch);
    assert_eq!(
        bran_el.stored_name().unwrap().as_deref(),
        Some("/E3DIO-PROJ-CONN")
    );
    assert_eq!(
        bran_el.attribute("PSPE").unwrap(),
        Some(DescriptorValue::RefNo(expected_pspe))
    );
    assert_eq!(
        bran_el.attribute("HREF").unwrap(),
        Some(DescriptorValue::RefNo(RefNo::new(24381, 57710)))
    );
    assert_eq!(
        bran_el.attribute("HSTU").unwrap(),
        Some(DescriptorValue::RefNo(expected_hstu))
    );
    assert_eq!(
        bran_el.attribute("HBOR").unwrap(),
        Some(DescriptorValue::Real(65.0))
    );
    assert_eq!(
        bran_el.attribute("LHEA").unwrap(),
        Some(DescriptorValue::Bool(true))
    );
    let elbo_el = ctx_after.db_set.element(report.members[0].0);
    assert_eq!(
        elbo_el.attribute("SPRE").unwrap(),
        Some(DescriptorValue::RefNo(expected_elbo_spco))
    );
    assert_eq!(
        elbo_el.attribute("LSTU").unwrap(),
        Some(DescriptorValue::RefNo(expected_hstu))
    );
    let nozz_el = ctx_after.db_set.element(RefNo::new(24381, 57710));
    assert_eq!(
        nozz_el.attribute("CREF").unwrap(),
        Some(DescriptorValue::RefNo(report.branch))
    );

    let eng7999 = ReadOnlyEngine::open(&db7999).unwrap();
    let eng7997 = ReadOnlyEngine::open(&db7997).unwrap();
    assert_eq!(
        eng7999.session().sesno,
        report.primary_commit.as_ref().unwrap().report.written.sesno
    );
    assert_eq!(
        eng7997.session().sesno,
        report.peer_commits[0].commit.written.sesno
    );
}

#[test]
fn rolls_back_primary_when_peer_is_locked_under_require_both() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let ses_before_7999 = ReadOnlyEngine::open(&db7999).unwrap().session().sesno;
    let ses_before_7997 = ReadOnlyEngine::open(&db7997).unwrap().session().sesno;

    let mut lock_file = PageFile::open(&db7997).unwrap();
    lock_file.lock_for_write().unwrap();

    let spec = BranchCreateSpec {
        name: Some("/E3DIO-LOCK-ROLLBACK".to_string()),
        pspe: Some(DesignTarget::Name("/A1A".to_string())),
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "lock-rollback",
        clock: None,
    };
    let err = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            false,
        )
        .expect_err("locked peer DB must fail RequireBoth");
    drop(lock_file);

    assert!(
        matches!(err, ProjectWriteError::Transaction(_) | ProjectWriteError::Write(_)),
        "unexpected error: {err:?}"
    );
    assert_eq!(
        ReadOnlyEngine::open(&db7999).unwrap().session().sesno,
        ses_before_7999
    );
    assert_eq!(
        ReadOnlyEngine::open(&db7997).unwrap().session().sesno,
        ses_before_7997
    );
}

#[test]
fn allows_one_way_connection_when_peer_is_locked_or_readonly() {
    let Some((dir, mut config)) = setup_sandbox() else {
        return;
    };
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let before_7997 = file_sha256(&db7997);

    let mut lock_file = PageFile::open(&db7997).unwrap();
    lock_file.lock_for_write().unwrap();

    config.peer_policy = PeerWritePolicy::AllowOneWay;
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let spec = BranchCreateSpec {
        name: Some("/E3DIO-ONE-WAY".to_string()),
        pspe: Some(DesignTarget::Name("/A1A".to_string())),
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "one-way",
        clock: None,
    };
    let report = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            false,
        )
        .expect("AllowOneWay commits primary BRAN");
    drop(lock_file);

    assert!(report.primary_commit.is_some());
    assert!(report.peer_commits.is_empty());
    assert_eq!(report.one_way_notices.len(), 1);
    assert_eq!(report.one_way_notices[0].target, RefNo::new(24381, 57710));
    assert_eq!(file_sha256(&db7997), before_7997);
    assert!(ReadOnlyEngine::open(&db7999)
        .unwrap()
        .search_index(report.branch)
        .unwrap()
        .is_some());
}

#[test]
fn merges_second_branch_from_old_base_sesno() {
    let Some((dir, mut config)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let base_sesno = ReadOnlyEngine::open(&db8000).unwrap().session().sesno;

    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let spec1 = BranchCreateSpec {
        name: Some("/E3DIO-MERGE-1".to_string()),
        head: BranchEndSpec::Explicit {
            pos_mm: [50000.0, 50000.0, 50000.0],
            dir: [1.0, 0.0, 0.0],
            bore_mm: 50.0,
            connection: None,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [54000.0, 50000.0, 50000.0],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 50.0,
            connection: None,
        },
        hstu: Some(RefNo::new(13244, 108774)),
        ..Default::default()
    };
    let req1 = SessionRequest {
        user: "e3dio",
        comment: "merge-1",
        clock: None,
    };
    let r1 = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24384, 2516)),
            &spec1,
            &config,
            &req1,
            false,
        )
        .expect("commit first branch");
    let latest_after_1 = r1.primary_commit.as_ref().unwrap().report.written.sesno;

    config.base_sesno = Some(base_sesno);
    let spec2 = BranchCreateSpec {
        name: Some("/E3DIO-MERGE-2".to_string()),
        head: BranchEndSpec::Explicit {
            pos_mm: [60000.0, 50000.0, 50000.0],
            dir: [1.0, 0.0, 0.0],
            bore_mm: 50.0,
            connection: None,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [64000.0, 50000.0, 50000.0],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 50.0,
            connection: None,
        },
        hstu: Some(RefNo::new(13244, 108774)),
        ..Default::default()
    };
    let req2 = SessionRequest {
        user: "e3dio",
        comment: "merge-2",
        clock: None,
    };
    let r2 = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24384, 2516)),
            &spec2,
            &config,
            &req2,
            false,
        )
        .expect("merge second branch from old base");
    let commit2 = r2.primary_commit.as_ref().unwrap();
    assert_eq!(commit2.base_sesno, base_sesno);
    assert_eq!(commit2.merged_onto, Some(latest_after_1));
    assert_ne!(r1.branch, r2.branch);

    let ctx_final = ProjectContext::open(&ProjectOpenConfig {
        base_sesno: None,
        ..config
    })
    .unwrap();
    assert!(ctx_final.db_set.element(r1.branch).exists().unwrap());
    assert!(ctx_final.db_set.element(r2.branch).exists().unwrap());
}

#[test]
fn rejects_broken_catalogue_ref_under_require_spatial() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let before_7999 = file_sha256(&db7999);
    let before_7997 = file_sha256(&db7997);

    let mut elbo = BranchMemberSpec::new("ELBO", [10800.0, 9341.29, -4004.8]);
    elbo.spec_query = Some(SpecQuery::new("ELBO", 65.0));
    let spec = BranchCreateSpec {
        name: Some("/E3DIO-BAD-CATR".to_string()),
        pspe: Some(DesignTarget::Name("/A1A".to_string())),
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        members: vec![elbo],
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "bad-catr",
        clock: None,
    };
    let err = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            false,
        )
        .expect_err("missing CATR under SpatialPolicy::Require must fail");
    assert!(
        matches!(
            err,
            ProjectWriteError::Transaction(e3d_io::write::TransactionError::Spatial(_))
        ),
        "unexpected error: {err:?}"
    );
    assert_eq!(file_sha256(&db7999), before_7999);
    assert_eq!(file_sha256(&db7997), before_7997);
}

#[test]
fn dry_run_checks_cross_db_peer_lock_and_one_way_notices() {
    let Some((dir, mut config)) = setup_sandbox() else {
        return;
    };
    let db7999 = dir.path().join("AvevaMarineSample/ams000/ams7999_0001");
    let db7997 = dir.path().join("AvevaMarineSample/ams000/ams7997_0001");
    let before_7999 = file_sha256(&db7999);
    let before_7997 = file_sha256(&db7997);

    let mut lock_7997 = PageFile::open(&db7997).unwrap();
    lock_7997.lock_for_write().unwrap();

    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let spec = BranchCreateSpec {
        name: Some("/E3DIO-DRY-PEER-LOCK".to_string()),
        pspe: None,
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(RefNo::new(24381, 57710)),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "dry-run-peer-lock",
        clock: None,
    };

    let err = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            true,
        )
        .expect_err("dry_run under RequireBoth must reject locked peer");
    assert!(
        matches!(err, ProjectWriteError::Transaction(_) | ProjectWriteError::Write(_)),
        "unexpected error: {err:?}"
    );

    config.peer_policy = PeerWritePolicy::AllowOneWay;
    let one_way = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            true,
        )
        .expect("dry_run under AllowOneWay reports notice");
    drop(lock_7997);

    assert!(one_way.dry_run);
    assert!(one_way.primary_commit.is_none());
    assert_eq!(one_way.one_way_notices.len(), 1);
    assert_eq!(one_way.one_way_notices[0].dbno, 7997);
    assert_eq!(file_sha256(&db7999), before_7999);
    assert_eq!(file_sha256(&db7997), before_7997);
}

fn find_first_nozz_in_db(ctx: &ProjectContext, dbno: u32) -> Option<RefNo> {
    fn walk(ctx: &ProjectContext, node: RefNo, depth: usize) -> Option<RefNo> {
        if depth > 4 {
            return None;
        }
        let el = ctx.db_set.element(node);
        if el.element_type().ok().as_deref() == Some("NOZZ")
            && el.has_attribute("CREF").unwrap_or(false)
            && ctx
                .evaluate_connection_point(&DesignTarget::RefNo(node), Some(1))
                .is_ok()
        {
            return Some(node);
        }
        for child in el.member_refnos().ok()? {
            if let Some(hit) = walk(ctx, child, depth + 1) {
                return Some(hit);
            }
        }
        None
    }
    let sites = ctx.binding.site_roots(&ctx.db_set).ok()?;
    for site in sites.into_iter().filter(|s| s.dbno == dbno) {
        if let Some(hit) = walk(ctx, site.site, 0) {
            return Some(hit);
        }
    }
    None
}

#[test]
fn connects_to_same_db_nozz_and_merges_old_base_cleanly() {
    let Some((_dir, mut config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let nozz = find_first_nozz_in_db(&ctx, 7999).expect("ams7999_0001 contains a valid NOZZ");
    let cp = ctx
        .evaluate_connection_point(&DesignTarget::RefNo(nozz), Some(1))
        .expect("NOZZ P1");
    assert_eq!(cp.dbno, 7999);

    let pipe_target = DesignTarget::RefNo(RefNo::new(24383, 66458));
    let pre_sesno = ReadOnlyEngine::open(
        ctx.binding.bound_db(7999).unwrap().path.as_ref().unwrap(),
    )
    .unwrap()
    .session()
    .sesno;

    let first_spec = BranchCreateSpec {
        name: Some("/E3DIO-ADVANCE-7999".to_string()),
        pspe: None,
        head: BranchEndSpec::Explicit {
            pos_mm: [40000.0, 40000.0, 0.0],
            dir: [1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [42000.0, 40000.0, 0.0],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        ..Default::default()
    };
    let req1 = SessionRequest {
        user: "e3dio",
        comment: "advance-7999",
        clock: None,
    };
    ctx.create_branch(&pipe_target, &first_spec, &config, &req1, false)
        .expect("advance 7999");

    config.base_sesno = Some(pre_sesno);
    let tail_pos = [
        cp.world_pos_mm[0] + cp.world_dir[0] * 1000.0,
        cp.world_pos_mm[1] + cp.world_dir[1] * 1000.0,
        cp.world_pos_mm[2] + cp.world_dir[2] * 1000.0,
    ];
    let conn_spec = BranchCreateSpec {
        name: Some("/E3DIO-SAME-DB-CONN".to_string()),
        pspe: None,
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(nozz),
            ppoint: Some(1),
            write_peer_cref: true,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: tail_pos,
            dir: [-cp.world_dir[0], -cp.world_dir[1], -cp.world_dir[2]],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        hstu: Some(RefNo::new(13245, 838807)),
        ..Default::default()
    };
    let req2 = SessionRequest {
        user: "e3dio",
        comment: "same-db-nozz-merge",
        clock: None,
    };
    let report = ctx
        .create_branch(&pipe_target, &conn_spec, &config, &req2, false)
        .expect("same-DB NOZZ connection under Require + old-base merge succeeds");
    assert_eq!(report.primary_dbno, 7999);
    assert!(report.peer_commits.is_empty());
    let commit = report.primary_commit.as_ref().unwrap();
    assert_eq!(commit.base_sesno, pre_sesno);
    assert!(commit.merged_onto.is_some());

    let ctx_after = ProjectContext::open(&ProjectOpenConfig {
        base_sesno: None,
        ..config
    })
    .unwrap();
    assert_eq!(
        ctx_after.db_set.element(nozz).attribute("CREF").unwrap(),
        Some(DescriptorValue::RefNo(report.branch))
    );
}

#[test]
fn apply_batch_enforces_move_hierarchy_and_allows_world_sentinel() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let before_8000 = file_sha256(&db8000);
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");

    let bad_move = BatchSpec::from_json_str(
        r#"{
            "ops": [
                { "op": "insert", "id": "b1", "owner": "24384/2516", "noun": "BRAN", "name": "/BAD-MOVE-BRAN" },
                { "op": "move", "refno": "@b1", "owner": "/1RX03-MSUP" }
            ]
        }"#,
    )
    .unwrap();
    let req = SessionRequest {
        user: "e3dio",
        comment: "batch-move-guard",
        clock: None,
    };
    let err = ctx
        .apply_batch(None, &bad_move, &config, &req, false)
        .expect_err("moving BRAN under ZONE must be refused");
    assert!(
        matches!(err, ProjectWriteError::Hierarchy(_)),
        "unexpected error: {err:?}"
    );
    assert_eq!(file_sha256(&db8000), before_8000);

    let worl_batch = BatchSpec::from_json_str(
        r#"{
            "ops": [
                { "op": "insert", "id": "s1", "owner": "/*", "noun": "SITE", "name": "/BATCH-WORL-SITE" },
                { "op": "insert", "id": "z1", "owner": "@s1", "noun": "ZONE", "name": "/BATCH-WORL-ZONE" },
                { "op": "insert", "owner": "@z1", "noun": "PIPE", "name": "/BATCH-EXIST-PIPE" },
                { "op": "insert", "owner": "@z1", "noun": "PIPE", "name": "/BATCH-EXIST-PIPE-2" }
            ]
        }"#,
    )
    .unwrap();
    let ok = ctx
        .apply_batch(
            Some(&DesignTarget::RefNo(RefNo::new(24384, 2516))),
            &worl_batch,
            &config,
            &req,
            false,
        )
        .expect("batch referencing /* with target hint succeeds");
    assert!(ok.commit.is_some());

    let ctx_after = ProjectContext::open(&config).expect("reopen AMS /ALL after worl_batch");
    let rename_and_cross_name_batch = BatchSpec::from_json_str(
        r#"{
            "ops": [
                { "op": "insert", "id": "b2", "owner": "24384/2516", "noun": "BRAN", "name": "/1WCC1135" },
                { "op": "rename", "refno": "@b2", "name": "/BATCH-RENAMED-BRAN" },
                { "op": "rename", "refno": "/BATCH-EXIST-PIPE", "name": "/BATCH-PIPE-NEW" },
                { "op": "move", "refno": "@b2", "owner": "/BATCH-PIPE-NEW" },
                { "op": "rename", "refno": "/BATCH-EXIST-PIPE-2", "name": "/BATCH-PIPE-2-NEW" },
                { "op": "delete", "refno": "/BATCH-PIPE-2-NEW" }
            ]
        }"#,
    )
    .unwrap();
    let multi_op = ctx_after
        .apply_batch(None, &rename_and_cross_name_batch, &config, &req, false)
        .expect("in-batch name colliding with another DB and Rename+Move/Delete by new name must succeed");
    assert!(multi_op.commit.is_some());
}

#[test]
fn create_branch_puts_new_bran_first_and_copies_pipe_attributes_before_name() {
    let Some((dir, config)) = setup_sandbox() else {
        return;
    };
    let db8000 = dir.path().join("AvevaMarineSample/ams000/ams8000_0001");
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let req = SessionRequest {
        user: "e3dio",
        comment: "nf1-nf3-setup",
        clock: None,
    };

    let spec_ref = ctx
        .resolve_spec(&DesignTarget::Name("/UAC1".to_string()))
        .expect("resolve /UAC1");
    let spec_text = format!("={}/{}", spec_ref.word0, spec_ref.word1);

    let setup_batch = BatchSpec::from_json_str(&format!(
        r#"{{
            "ops": [
                {{
                    "op": "insert",
                    "id": "pipe",
                    "owner": "24384/47",
                    "noun": "PIPE",
                    "name": "/NF13-TEST-PIPE",
                    "attrs": {{
                        "PSPE": "{spec_text}",
                        "BUIL": "true",
                        "SHOP": "true",
                        "LNTP": "ABCD",
                        "TEMP": "123",
                        "PRES": "4.5",
                        "CCEN": "7",
                        "CCLA": "8",
                        "DELDSG": "true",
                        "DUTY": "STEAM",
                        "INSC": "INS1",
                        "DSCO": "DSC1",
                        "PTSP": "PTS1",
                        "TPRESS": "6.5",
                        "PLANU": "NO-COPY"
                    }}
                }},
                {{
                    "op": "insert",
                    "id": "existing_bran",
                    "owner": "@pipe",
                    "noun": "BRAN",
                    "name": "/NF13-EXIST-BRAN"
                }}
            ]
        }}"#
    ))
    .unwrap();
    let _setup_report = ctx
        .apply_batch(
            Some(&DesignTarget::RefNo(RefNo::new(24384, 47))),
            &setup_batch,
            &config,
            &req,
            false,
        )
        .expect("setup PIPE with inherited attrs and existing member");

    let ctx_after_setup = ProjectContext::open(&config).expect("reopen after setup");
    let pipe_refno = ctx_after_setup
        .resolve_target(&DesignTarget::Name("/NF13-TEST-PIPE".to_string()))
        .expect("resolve /NF13-TEST-PIPE")
        .refno;
    let existing_bran = ctx_after_setup
        .resolve_target(&DesignTarget::Name("/NF13-EXIST-BRAN".to_string()))
        .expect("resolve /NF13-EXIST-BRAN")
        .refno;
    let expected_pspe = ctx_after_setup
        .resolve_spec(&DesignTarget::Name("/UAC1".to_string()))
        .expect("resolve /UAC1");
    let branch_spec = BranchCreateSpec {
        name: Some("/NF13-NEW-BRAN".to_string()),
        pspe: None,
        head: BranchEndSpec::Explicit {
            pos_mm: [50000.0, 50000.0, 50000.0],
            dir: [1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [54000.0, 50000.0, 50000.0],
            dir: [-1.0, 0.0, 0.0],
            bore_mm: 65.0,
            connection: Some("FBD".to_string()),
        },
        ..Default::default()
    };
    let req_branch = SessionRequest {
        user: "e3dio",
        comment: "nf1-nf3-create-branch",
        clock: None,
    };
    let branch_report = ctx_after_setup
        .create_branch(
            &DesignTarget::RefNo(pipe_refno),
            &branch_spec,
            &config,
            &req_branch,
            false,
        )
        .expect("create_branch under PIPE with inherited attributes");
    let new_bran = branch_report.branch;

    let ctx_final = ProjectContext::open(&config).expect("reopen after create_branch");
    let mut engine = ReadOnlyEngine::open(&db8000).expect("open db8000");
    let pipe_view = engine
        .find_element(pipe_refno)
        .expect("find PIPE")
        .expect("PIPE present");
    let pipe_parsed = e3d_io::record::element::ParsedElement::parse_as(
        &pipe_view.raw_bytes,
        engine.text_format(),
    )
    .expect("parse PIPE record");
    assert_eq!(
        pipe_parsed.members,
        vec![new_bran, existing_bran],
        "NF-3: new BRAN must be placed first"
    );

    let bran_el = ctx_final.db_set.element(new_bran);
    assert_eq!(bran_el.attribute("PSPE").unwrap(), Some(DescriptorValue::RefNo(expected_pspe)));
    assert_eq!(bran_el.attribute("BUIL").unwrap(), Some(DescriptorValue::Bool(true)));
    assert_eq!(bran_el.attribute("SHOP").unwrap(), Some(DescriptorValue::Bool(true)));
    let pipe_el = ctx_final.db_set.element(pipe_refno);
    let deldsg = bran_el.attribute("DELDSG").unwrap();
    assert!(deldsg.is_some());
    assert_eq!(deldsg, pipe_el.attribute("DELDSG").unwrap());
    assert_eq!(bran_el.attribute("DUTY").unwrap(), Some(DescriptorValue::Text("STEAM".to_string())));
    assert_eq!(bran_el.attribute("INSC").unwrap(), Some(DescriptorValue::Text("INS1".to_string())));
    assert_eq!(bran_el.attribute("DSCO").unwrap(), Some(DescriptorValue::Text("DSC1".to_string())));
    assert_eq!(bran_el.attribute("PTSP").unwrap(), Some(DescriptorValue::Text("PTS1".to_string())));
    assert_eq!(bran_el.attribute("CCEN").unwrap(), Some(DescriptorValue::Int(7)));
    assert_eq!(bran_el.attribute("CCLA").unwrap(), Some(DescriptorValue::Int(8)));
    assert_eq!(bran_el.attribute("TEMP").unwrap(), pipe_el.attribute("TEMP").unwrap());
    assert_eq!(bran_el.attribute("PRES").unwrap(), pipe_el.attribute("PRES").unwrap());
    assert_eq!(bran_el.attribute("LNTP").unwrap(), pipe_el.attribute("LNTP").unwrap());
    assert_ne!(bran_el.attribute("TEMP").unwrap(), Some(DescriptorValue::Real(0.0)));
    assert_ne!(bran_el.attribute("PRES").unwrap(), Some(DescriptorValue::Real(0.0)));
    assert_ne!(bran_el.attribute("LNTP").unwrap(), None);
    assert_eq!(bran_el.attribute("TPRESS").unwrap(), None, "TPRESS must not be copied from PIPE");
    assert_eq!(bran_el.attribute("PLANU").unwrap(), None, "PLANU must not be copied from PIPE");

    let view = engine
        .find_element(new_bran)
        .expect("find new BRAN")
        .expect("new BRAN present");
    let parsed = e3d_io::record::element::ParsedElement::parse_as(
        &view.raw_bytes,
        engine.text_format(),
    )
    .expect("parse new BRAN record");
    let explicit_hashes: Vec<u32> = parsed
        .explicit_attributes
        .iter()
        .map(|attr| attr.hash)
        .collect();
    let name_pos = explicit_hashes
        .iter()
        .position(|h| *h == e3d_attlib::db1_hash("NAME"))
        .expect("NAME in explicit stream");
    let expected_order = ["DELDSG", "DUTY", "INSC", "DSCO", "PTSP"];
    let mut prev_pos = None;
    for attr_name in expected_order {
        let pos = explicit_hashes
            .iter()
            .position(|h| *h == e3d_attlib::db1_hash(attr_name))
            .unwrap_or_else(|| panic!("{attr_name} missing from BRAN explicit stream"));
        assert!(pos < name_pos, "{attr_name} must appear before NAME in explicit stream");
        if let Some(p) = prev_pos {
            assert!(p < pos, "{attr_name} explicit order drifted");
        }
        prev_pos = Some(pos);
    }
}

#[test]
fn create_branch_copies_deldsg_to_created_members() {
    let Some((_dir, config)) = setup_sandbox() else {
        return;
    };
    let ctx = ProjectContext::open(&config).expect("open AMS /ALL");
    let mut elbo = BranchMemberSpec::new("ELBO", [10800.0, 9341.29, -4004.8]);
    elbo.spec_query = Some(SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA"));
    elbo.ori_deg = Some([0.0, 0.0, 0.0]);
    elbo.arrive = Some(1);
    elbo.leave = Some(2);

    let spec = BranchCreateSpec {
        name: Some("/E3DIO-MEMBER-DELDSG".to_string()),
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
        members: vec![elbo],
        ..Default::default()
    };
    let req = SessionRequest {
        user: "e3dio",
        comment: "member-deldsg",
        clock: None,
    };
    let report = ctx
        .create_branch(
            &DesignTarget::RefNo(RefNo::new(24383, 66458)),
            &spec,
            &config,
            &req,
            false,
        )
        .expect("create_branch with ELBO succeeds");
    assert_eq!(report.members.len(), 1);
    let elbo_refno = report.members[0].0;

    let ctx_after = ProjectContext::open(&config).expect("reopen AMS");
    let pipe_deldsg = ctx_after
        .db_set
        .element(RefNo::new(24383, 66458))
        .attribute("DELDSG")
        .unwrap()
        .expect("PIPE DELDSG present");
    let elbo_deldsg = ctx_after
        .db_set
        .element(elbo_refno)
        .attribute("DELDSG")
        .unwrap()
        .expect("ELBO DELDSG present");
    assert_eq!(elbo_deldsg, pipe_deldsg);
}
