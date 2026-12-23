use super::*;
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::sync::mpsc;

pub(in crate::write) mod interruption;

type Pause = (&'static str, mpsc::Sender<()>, mpsc::Receiver<()>);

thread_local! {
    static PAUSE: RefCell<Option<Pause>> = const { RefCell::new(None) };
}

pub(super) fn pause(phase: &str) {
    PAUSE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(at, _, _)| *at == phase) {
            let (_, arrive, resume) = slot.take().unwrap();
            arrive.send(()).unwrap();
            resume
                .recv_timeout(std::time::Duration::from_secs(120))
                .unwrap();
        }
    });
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let source = PathBuf::from(std::env::var_os("E3DIO_EQUIPMENT_MOVE_ROOT").unwrap())
        .join("AvevaMarineSample/ams000");
    let dest = dir.path().join("AvevaMarineSample/ams000");
    fs::create_dir_all(&dest).unwrap();
    for file in [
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
    ] {
        fs::copy(source.join(file), dest.join(file)).unwrap();
    }
    dir
}

fn config(root: &Path) -> ProjectOpenConfig {
    ProjectOpenConfig::new(
        vec![root.to_owned()],
        "AMS",
        "/ALL",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31"),
    )
}

fn db(root: &Path, n: u32) -> PathBuf {
    root.join(format!("AvevaMarineSample/ams000/ams{n}_0001"))
}

fn head(root: &Path, n: u32) -> (u32, String) {
    let path = db(root, n);
    (
        ReadOnlyEngine::open(&path).unwrap().session().sesno,
        crate::write::equipment::storage::hash(&path).unwrap(),
    )
}

fn incoming(root: &Path, nozzle: RefNo) -> Result<(), ProjectWriteError> {
    let cfg = config(root);
    let ctx = ProjectContext::open(&cfg)?;
    let spec = BranchCreateSpec {
        name: Some("/CONNECTION-LATE-INBOUND".to_string()),
        head: BranchEndSpec::ConnectTo {
            target: DesignTarget::RefNo(nozzle),
            ppoint: Some(1),
            write_peer_cref: false,
        },
        tail: BranchEndSpec::Explicit {
            pos_mm: [12000.0, 9341.29, -4004.8],
            dir: [-1., 0., 0.],
            bore_mm: 65.,
            connection: Some("FBD".into()),
        },
        ..Default::default()
    };
    ctx.create_branch(
        &DesignTarget::RefNo(RefNo::new(24383, 66458)),
        &spec,
        &cfg,
        &SessionRequest {
            user: "test",
            comment: "competing branch",
            clock: None,
        },
        false,
    )
    .map(|_| ())
}

#[derive(Debug, Clone, Copy)]
enum Operation {
    Branch,
    Pipe,
    Reconnect,
}

fn attempt(root: &Path, operation: Operation, dry: bool) -> Result<(), ProjectWriteError> {
    apply(root, operation, dry, None)
}

fn apply(
    root: &Path,
    operation: Operation,
    dry: bool,
    journal: Option<&Path>,
) -> Result<(), ProjectWriteError> {
    let cfg = config(root);
    let mut ctx = ProjectContext::open(&cfg)?;
    if let Some(path) = journal {
        ctx = ctx.with_journal(path);
    }
    let req = SessionRequest {
        user: "test",
        comment: "protected branch",
        clock: None,
    };
    if matches!(operation, Operation::Reconnect) {
        let spec = ReconnectSpec {
            end: NozzleEnd::Tail,
            expected_old: DesignTarget::RefNo(RefNo::new(24381, 57801)),
            new: DesignTarget::RefNo(RefNo::new(24381, 57802)),
        };
        ctx.reconnect_nozzle(
            &DesignTarget::Name("/IO-EQUIP-065/B1".into()),
            &spec,
            &cfg,
            &req,
            dry,
        )?;
    } else {
        let id = DesignTarget::RefNo(RefNo::new(24381, 57802));
        let point = ctx.evaluate_connection_point(&id, Some(1))?;
        let spec = BranchCreateSpec {
            name: Some("/PROTECTED-BRANCH".into()),
            head: BranchEndSpec::ConnectTo {
                target: id,
                ppoint: Some(1),
                write_peer_cref: true,
            },
            tail: BranchEndSpec::Explicit {
                pos_mm: std::array::from_fn(|i| point.world_pos_mm[i] + point.world_dir[i] * 2000.),
                dir: point.world_dir.map(|v| -v),
                bore_mm: point.bore_mm,
                connection: point.connection,
            },
            ..Default::default()
        };
        let pspe = DesignTarget::Name("/UAC1".into());
        if matches!(operation, Operation::Pipe) {
            ctx.create_pipe(
                &DesignTarget::RefNo(RefNo::new(24384, 47)),
                &PipeCreateSpec {
                    name: "/GUARDED-PIPE".into(),
                    pspe,
                    branch: spec,
                },
                &cfg,
                &req,
                dry,
            )?;
        } else {
            ctx.create_branch(
                &DesignTarget::RefNo(RefNo::new(24384, 26731)),
                &BranchCreateSpec {
                    pspe: Some(pspe),
                    ..spec
                },
                &cfg,
                &req,
                dry,
            )?;
        }
    }
    Ok(())
}

fn can_write(path: &Path) -> bool {
    crate::write::PageFile::open(path)
        .and_then(|mut f| f.lock_for_write())
        .is_ok()
}

fn race(phase: &'static str, dry: bool, operation: Operation) {
    let dir = fixture();
    let root = dir.path();
    let before = [8000, 7997, 7999].map(|n| head(root, n));
    let (arrive, at) = mpsc::channel();
    let (resume, go) = mpsc::channel();
    let (result, changed, locked) = std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            PAUSE.with(|slot| *slot.borrow_mut() = Some((phase, arrive, go)));
            attempt(root, operation, dry).map_err(|e| e.to_string())
        });
        if at
            .recv_timeout(std::time::Duration::from_secs(100))
            .is_err()
        {
            panic!("writer did not reach {phase}: {:?}", worker.join().unwrap());
        }
        let locked = [8000, 7997, 7999].map(|n| !can_write(&db(root, n)));
        let changed = if phase == "before_lock" {
            incoming(root, RefNo::new(24381, 57802)).unwrap();
            Some(head(root, 7999))
        } else {
            None
        };
        resume.send(()).unwrap();
        (worker.join().unwrap(), changed, locked)
    });
    let after = [8000, 7997, 7999].map(|n| head(root, n));
    eprintln!(
        "phase={phase} dry={dry} operation={operation:?} blocked={locked:?} result={result:?}"
    );
    if let Some(third) = changed {
        assert_eq!(third.0, before[2].0 + 1);
        assert_eq!(after[2], third);
        let err = result.expect_err("competing HREF committed after the first scan was accepted");
        assert!(err.contains("HREF") && err.contains("24381/57802"), "{err}");
        assert_eq!(after[..2], before[..2]);
    } else {
        result.unwrap();
        assert_eq!(
            locked,
            [true, true, true],
            "a validated file was writable during {phase}"
        );
        if dry {
            assert_eq!(before, after);
        } else {
            for i in [0, 1] {
                assert_eq!(after[i].0, before[i].0 + 1);
            }
            assert_eq!(before[2], after[2]);
        }
    }
    for n in [8000, 7997, 7999] {
        assert!(can_write(&db(root, n)));
    }
}

const OPERATIONS: [Operation; 3] = [Operation::Branch, Operation::Pipe, Operation::Reconnect];

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn third_database_must_be_rechecked_before_publish() {
    for op in OPERATIONS {
        race("before_lock", false, op);
        race("before_lock", true, op);
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn third_database_is_protected_after_validation() {
    for op in OPERATIONS {
        race("checked", true, op);
        race("checked", false, op);
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn primary_and_readers_stay_locked_until_peer_publication() {
    for op in OPERATIONS {
        race("primary", false, op);
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn replaced_third_database_invalidates_the_open_project() {
    let dir = fixture();
    let root = dir.path();
    let cfg = config(root);
    let ctx = ProjectContext::open(&cfg).unwrap();
    let path = db(root, 7999);
    let retained = path.with_extension("old");
    fs::rename(&path, &retained).unwrap();
    fs::copy(&retained, &path).unwrap();
    let before = [8000, 7997, 7999].map(|n| head(root, n));
    let request = SessionRequest {
        user: "test",
        comment: "replaced input",
        clock: None,
    };
    let spec = ReconnectSpec {
        end: NozzleEnd::Tail,
        expected_old: DesignTarget::RefNo(RefNo::new(24381, 57801)),
        new: DesignTarget::RefNo(RefNo::new(24381, 57802)),
    };
    let target = DesignTarget::Name("/IO-EQUIP-065/B1".into());
    for dry in [true, false] {
        let result = ctx.reconnect_nozzle(&target, &spec, &cfg, &request, dry);
        let err = result
            .expect_err("replacement with identical session was accepted")
            .to_string();
        assert!(err.contains("identity") && err.contains("7999"), "{err}");
        assert_eq!([8000, 7997, 7999].map(|n| head(root, n)), before);
    }
    drop(ctx);
    attempt(root, Operation::Reconnect, true).unwrap();
    assert_eq!([8000, 7997, 7999].map(|n| head(root, n)), before);
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn rollback_keeps_peer_locked_until_primary_is_restored() {
    for op in OPERATIONS {
        race("rollback", true, op);
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn moved_nozzle_invalidates_precomputed_geometry() {
    for operation in [Operation::Branch, Operation::Pipe] {
        for dry in [true, false] {
            let dir = fixture();
            let root = dir.path();
            let (arrive, at) = mpsc::channel();
            let (resume, go) = mpsc::channel();
            let (result, before) = std::thread::scope(|scope| {
                let worker = scope.spawn(move || {
                    PAUSE.with(|slot| *slot.borrow_mut() = Some(("before_lock", arrive, go)));
                    attempt(root, operation, dry).map_err(|e| e.to_string())
                });
                at.recv_timeout(std::time::Duration::from_secs(100))
                    .unwrap();
                let cfg = config(root);
                let ctx = ProjectContext::open(&cfg).unwrap();
                let nozzle = RefNo::new(24381, 57802);
                let id = DesignTarget::RefNo(nozzle);
                let initial = ctx.evaluate_connection_point(&id, Some(1)).unwrap();
                let mut position = ctx
                    .db_set
                    .element(nozzle)
                    .get_position("POS")
                    .unwrap()
                    .unwrap();
                position[0] += 250.;
                let mut templates =
                    TemplateProvider::open(ctx.schema.template("DESI").unwrap(), None).unwrap();
                let mut tx = Transaction::open(db(root, 7997), &mut templates)
                    .unwrap()
                    .with_spatial(SpatialPolicy::Off);
                tx.set_value(
                    nozzle,
                    "POS",
                    &DescriptorValue::RealArray(position.to_vec()),
                )
                .unwrap();
                tx.commit(&SessionRequest {
                    user: "test",
                    comment: "independent nozzle move",
                    clock: None,
                })
                .unwrap();
                let current = ProjectContext::open(&cfg)
                    .unwrap()
                    .evaluate_connection_point(&id, Some(1))
                    .unwrap();
                assert_ne!(initial.world_pos_mm, current.world_pos_mm);
                let before = [8000, 7997, 7999].map(|n| head(root, n));
                resume.send(()).unwrap();
                (worker.join().unwrap(), before)
            });
            let err = result.expect_err("accepted coordinates calculated before the nozzle moved");
            assert!(
                err.contains("24381/57802") && err.contains("changed"),
                "{err}"
            );
            assert_eq!([8000, 7997, 7999].map(|n| head(root, n)), before);
        }
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn unrelated_reverse_claim_on_the_branch_is_rejected() {
    let dir = fixture();
    let root = dir.path();
    let cfg = config(root);
    let ctx = ProjectContext::open(&cfg).unwrap();
    let mut templates = TemplateProvider::open(ctx.schema.template("DESI").unwrap(), None).unwrap();
    let mut tx = Transaction::open(db(root, 7997), &mut templates)
        .unwrap()
        .with_spatial(SpatialPolicy::Off);
    let other = RefNo::new(24381, 57803);
    tx.set_value(
        other,
        "CREF",
        &DescriptorValue::RefNo(RefNo::new(24384, 26732)),
    )
    .unwrap();
    tx.commit(&SessionRequest {
        user: "test",
        comment: "foreign reciprocal claim",
        clock: None,
    })
    .unwrap();
    let before = [8000, 7997, 7999].map(|n| head(root, n));
    for dry in [true, false] {
        let e = attempt(root, Operation::Reconnect, dry)
            .expect_err("unrelated CREF was accepted")
            .to_string();
        assert!(e.contains("CREF") && e.contains("24381/57803"), "{e}");
        assert_eq!([8000, 7997, 7999].map(|n| head(root, n)), before);
    }
}

#[test]
#[ignore = "requires isolated AMS and prepared equipment"]
fn two_writers_share_only_one_nozzle_reservation() {
    for operation in OPERATIONS {
        let dir = fixture();
        let root = dir.path();
        let before = [8000, 7997, 7999].map(|n| head(root, n));
        let (arrive, at) = mpsc::channel();
        let (resume, go) = mpsc::channel();
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                PAUSE.with(|slot| *slot.borrow_mut() = Some(("checked", arrive, go)));
                attempt(root, operation, false).map_err(|e| e.to_string())
            });
            at.recv_timeout(std::time::Duration::from_secs(120))
                .unwrap();
            let contested = incoming(root, RefNo::new(24381, 57802));
            resume.send(()).unwrap();
            worker.join().unwrap().unwrap();
            assert!(
                contested.is_err(),
                "a second writer entered the protected third database"
            );
        });
        let after = [8000, 7997, 7999].map(|n| head(root, n));
        assert_eq!(after[0].0, before[0].0 + 1);
        assert_eq!(after[1].0, before[1].0 + 1);
        assert_eq!(after[2], before[2]);
        let ctx = ProjectContext::open(&config(root)).unwrap();
        let nozzle = RefNo::new(24381, 57802);
        let branch = ctx.db_set.element(nozzle).get_ref("CREF").unwrap().unwrap();
        let end = if matches!(operation, Operation::Reconnect) {
            "TREF"
        } else {
            "HREF"
        };
        assert_eq!(
            ctx.db_set.element(branch).get_ref(end).unwrap(),
            Some(nozzle)
        );
    }
}
