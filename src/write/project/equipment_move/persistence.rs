use super::*;
use snapshot::schema_hashes;
use std::{collections::BTreeSet, io};

pub(super) fn decode_order(plan: &Value) -> Result<Vec<u32>> {
    let rows = plan["databases"]
        .as_array()
        .ok_or_else(|| bad("missing planned databases"))?;
    let numbers = rows
        .iter()
        .map(|row| number(row, "dbno"))
        .collect::<Result<Vec<_>>>()?;
    ensure(
        numbers.first() == Some(&refno(plan, "equipment")?.dbno())
            && numbers.iter().copied().collect::<BTreeSet<_>>().len() == numbers.len()
            && numbers
                .iter()
                .skip(1)
                .zip(numbers.iter().skip(2))
                .all(|(a, b)| a < b)
            && plan["in_place"] == (numbers.len() == 1),
        "invalid database set or publication order",
    )?;
    Ok(numbers)
}

pub(super) fn compare_rows(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(l, r)| compare_rows(l, r))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|r| compare_rows(v, r)))
        }
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => a
            .as_f64()
            .zip(b.as_f64())
            .is_some_and(|(x, y)| (x - y).abs() < 1e-8),
        _ => actual == expected,
    }
}

fn release(stages: Vec<StagedSession>, cause: ProjectWriteError) -> ProjectWriteError {
    let failures: Vec<_> = stages
        .into_iter()
        .filter_map(|s| s.rollback().err().map(|e| e.to_string()))
        .collect();
    if failures.is_empty() {
        cause
    } else {
        ProjectWriteError::Journal(format!("{cause}; rollback errors: {failures:?}"))
    }
}

enum Publication {
    Move(Box<Impact>, [f64; 3]),
    Change(change::ChangeSet),
}

fn guarded_publish(
    cfg: &ProjectOpenConfig,
    snap: &mut Snapshot,
    plan: &Value,
    dir: &Path,
    destination: Option<&Path>,
    plan_digest: &str,
) -> Result<(Value, storage::Journal)> {
    let copy = destination.is_some();
    let ctx = ProjectContext::open(cfg)?;
    let is_change = plan["format"] == "project/4";
    if !is_change && copy {
        let mut actual = snap.catalogue_inputs(&ctx, &cfg.roots[0])?;
        let mut expected = plan["catalogue_inputs"].clone();
        for rows in [&mut actual, &mut expected] {
            for item in rows
                .as_array_mut()
                .ok_or_else(|| bad("missing catalogue inputs"))?
            {
                item.as_object_mut()
                    .ok_or_else(|| bad("invalid catalogue input"))?
                    .remove("file_id");
            }
        }
        ensure(
            actual == expected,
            "copied catalogue binding differs from preview",
        )?;
    }
    let id = refno(plan, if is_change { "target" } else { "equipment" })?;
    let (operation, order) = if is_change {
        let action = change::ChangeSet::inspect(&ctx, plan)?;
        let order = change::order(plan)?;
        (Publication::Change(action), order)
    } else {
        let impact = discover(&ctx, &DesignTarget::RefNo(id), &Published::new())?;
        let order = decode_order(plan)?;
        ensure(impact.order() == order, "connection set changed")?;
        let delta = vector(plan, "delta_mm")?;
        validate_shift(delta)?;
        (Publication::Move(Box::new(impact), delta), order)
    };
    let op = string(plan, "operation_id")?;
    let journal = dir.join("journal.jsonl");
    let mut originals = Vec::new();
    let mut needed = 0u64;
    let mut participants = Vec::new();
    for (i, &dbno) in order.iter().enumerate() {
        let input = snap.design(dbno)?;
        let original = storage::fingerprint(&input.path, input.handle()).map_err(bad)?;
        ensure(
            original == input.fingerprint()?,
            "database changed before backup",
        )?;
        let size = original["bytes"]
            .as_u64()
            .ok_or_else(|| bad("missing original size"))?;
        let pages = plan["databases"][i]["append_pages"]
            .as_u64()
            .ok_or_else(|| bad("missing append size"))?;
        let grow = pages
            .checked_mul(
                original["page_size"]
                    .as_u64()
                    .ok_or_else(|| bad("missing page size"))?,
            )
            .ok_or_else(|| bad("size overflow"))?;
        needed = needed.saturating_add(size).saturating_add(grow);
        storage::space(&input.path, grow.saturating_add(1024 * 1024)).map_err(bad)?;
        let marker = storage::pending(&input.path).map_err(bad)?;
        ensure(!marker.try_exists()?, "unresolved pending operation")?;
        participants.push(input.path.clone());
        originals.push(json!({"dbno":dbno,"relative":snap.relative(dbno)?,"source":original}));
    }
    storage::space(dir, needed.saturating_add(1024 * 1024)).map_err(bad)?;
    snap.check_tree(&cfg.roots[0])?;
    let mut log = storage::Journal::create(&journal).map_err(bad)?;
    let uncertain = |e: crate::write::equipment::Error| ProjectWriteError::MoveUncertain {
        journal: journal.clone(),
        reason: e.to_string(),
    };
    let mut begin = json!({"format":plan["format"],"operation_id":op,"copy":copy,
        "project":plan["project"],"mdb":plan["mdb"],"destination":destination,"root":cfg.roots[0],
        "session":plan["session"],"plan_sha256":plan_digest,
        "dependencies_sha256":storage::hex(&serde_json::to_vec(&plan["dependencies"]).map_err(bad)?),
        "schema":plan["dependencies"]["schema"],"databases":originals,"changes":plan["databases"]});
    if is_change {
        begin["target"] = plan["target"].clone();
        begin["impact"] = plan["impact"].clone();
    } else {
        begin["equipment"] = plan["equipment"].clone();
        begin["delta_mm"] = plan["delta_mm"].clone();
        if !copy && order.len() > 1 {
            begin["cross_database_in_place"] = json!(true);
        }
    }
    log.record(
        if is_change {
            "project_prepared"
        } else {
            "move_prepared"
        },
        begin,
    )
    .map_err(uncertain)?;
    let mut backups = Vec::new();
    for (i, &n) in order.iter().enumerate() {
        let input = snap.design(n)?;
        let dest = dir.join(format!("backup-{n}.db"));
        storage::publish_copy(
            &input.path,
            input.handle(),
            &dest,
            &originals[i]["source"],
            false,
        )
        .map_err(uncertain)?;
        backups.push(storage::reader(&dest).map_err(uncertain)?);
        #[cfg(all(test, windows))]
        storage::synced_for_test("backup", Some(n));
    }
    log.record(
        if is_change {
            "project_backed_up"
        } else {
            "move_backed_up"
        },
        json!({"count":order.len()}),
    )
    .map_err(uncertain)?;
    let body = serde_json::to_vec(&json!({"operation_id":op,"journal":journal})).map_err(bad)?;
    let work = (|| -> Result<Value> {
        let markers = participants
            .iter()
            .map(|db| storage::PendingMarker::create(db, &body).map_err(bad))
            .collect::<Result<Vec<_>>>()?;
        #[cfg(all(test, windows))]
        storage::synced_for_test("marked", None);
        let mut stages = Vec::new();
        let mut expected = Vec::new();
        let ready = (|| -> Result<()> {
            for (i, &n) in order.iter().enumerate() {
                let file = snap.writer(n)?;
                #[cfg(all(test, windows))]
                let file = super::interruption::inject(file, n, false);
                let (pending, row) = match &operation {
                    Publication::Move(impact, delta) => {
                        stage(&ctx, cfg, impact, *delta, file, &plan["session"])?
                    }
                    Publication::Change(change) => {
                        change::stage_change(&ctx, cfg, change, file, &plan["session"])?
                    }
                };
                stages.push(pending);
                #[cfg(all(test, windows))]
                storage::synced_for_test("appended", Some(n));
                ensure(
                    compare_rows(&row, &plan["databases"][i]),
                    format!("staged changes differ from preview in {n}"),
                )?;
                let result = storage::projected(&stages[i]).map_err(bad)?;
                ensure(result["session"] == row["written"], "unexpected session")?;
                expected.push(result);
            }
            ensure(
                schema_hashes(&ctx)? == plan["dependencies"]["schema"],
                "schema changed while staging",
            )?;
            for (i, n) in order.iter().enumerate() {
                ensure(
                    hash(&dir.join(format!("backup-{n}.db")))? == originals[i]["source"]["sha256"],
                    "backup changed",
                )?;
            }
            log.record(
                if is_change {
                    "project_staged"
                } else {
                    "move_staged"
                },
                json!({"expected":expected}),
            )
            .map_err(bad)?;
            Ok(())
        })();
        if let Err(e) = ready {
            return Err(release(stages, e));
        }
        let mut guards = Vec::new();
        let mut sessions = Vec::new();
        let mut pending = stages.into_iter();
        for (i, &dbno) in order.iter().enumerate() {
            if let Err(e) = log.record("publishing", json!({"dbno":dbno})) {
                return Err(release(pending.collect(), bad(e)));
            }
            let current = pending.next().ok_or_else(|| bad("missing stage"))?;
            #[cfg(all(test, windows))]
            let current = {
                let mut stage = current;
                stage.file = super::interruption::inject(stage.file, dbno, true);
                stage
            };
            let published = (|| -> Result<()> {
                let (result, guard) = current.publish_locked(Some(&markers[i]))?;
                #[cfg(all(test, windows))]
                storage::synced_for_test("committed", Some(dbno));
                guards.push(guard);
                let actual = storage::fingerprint(&result.path, guards[i].handle()).map_err(bad)?;
                storage::matches_published(&originals[i]["source"], &expected[i], &actual)
                    .map_err(bad)?;
                sessions.push(json!({"dbno":dbno,"session":result.written.sesno,"sha256":actual["sha256"],"appended_sha256":result.appended_sha256}));
                log.record("published", json!({"dbno":dbno})).map_err(bad)?;
                Ok(())
            })();
            if let Err(e) = published {
                return Err(release(pending.collect(), e));
            }
        }
        let readback = ProjectContext::open(cfg)?;
        match &operation {
            Publication::Move(_, _) => {
                let published = order
                    .iter()
                    .copied()
                    .zip(guards.iter().map(|guard| guard.handle()).zip(&markers))
                    .collect();
                geometry::validate_published(&readback, plan, &published)?;
            }
            Publication::Change(change) => change.validate(&readback)?,
        }
        log.record(
            if is_change {
                "project_verified"
            } else {
                "move_verified"
            },
            json!({"count":order.len()}),
        )
        .map_err(bad)?;
        for (marker, _dbno) in markers.into_iter().zip(&order) {
            marker.finish().map_err(bad)?;
            #[cfg(all(test, windows))]
            storage::synced_for_test("cleared", Some(*_dbno));
        }
        let mut result = json!({"status":"verified","operation_id":op,"journal":journal,"copy":copy,
            "databases":sessions,"replay_allowed":false});
        if is_change {
            result["impact"] = plan["impact"].clone();
            result["target"] = json!(id.to_string());
            result["journal_format"] = json!("project/4");
        } else {
            result["equipment"] = json!(id.to_string());
        }
        Ok(result)
    })();
    drop(backups);
    work.map(|report| (report, log))
        .map_err(|err| ProjectWriteError::MoveUncertain {
            journal,
            reason: err.to_string(),
        })
}

pub(super) fn publish_directory(src: &Path, dst: &Path) -> Result<()> {
    ensure(!dst.try_exists()?, "output exists")?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let a: Vec<_> = src.as_os_str().encode_wide().chain(Some(0)).collect();
        let b: Vec<_> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: both names are terminated. No REPLACE_EXISTING or cross-volume move.
        if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 8) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (src, dst);
        Err(bad("no-replace directory publication requires Windows"))
    }
    #[cfg(windows)]
    Ok(())
}

pub(super) fn execute(root: &Path, plan_path: &Path, output: Option<&Path>) -> Result<Value> {
    execute_plan(root, plan_path, output, false, false)
}

pub(super) fn execute_change(
    root: &Path,
    plan_path: &Path,
    output: Option<&Path>,
) -> Result<Value> {
    execute_plan(root, plan_path, output, true, false)
}

pub(super) fn execute_multi_move(root: &Path, plan: &Path) -> Result<Value> {
    execute_plan(root, plan, None, false, true)
}

fn execute_plan(
    root: &Path,
    plan_path: &Path,
    output: Option<&Path>,
    is_change: bool,
    multi_move: bool,
) -> Result<Value> {
    let path = checked(plan_path)?;
    let _plan_lock = storage::reader(&path).map_err(bad)?;
    let plan = if is_change {
        change::load(&path)?
    } else {
        load_plan(&path)?
    };
    let plan_digest = hash(&path)?;
    if !is_change {
        validate_shift(vector(&plan, "delta_mm")?)?;
    }
    let dir = path.parent().ok_or_else(|| bad("invalid plan parent"))?;
    let cfg = new_config(root, &plan)?;
    let src = &cfg.roots[0];
    ensure(
        plan["root"] == json!(src) && !dir.starts_with(src) && !dir.starts_with(&cfg.schema),
        "plan belongs to another project root",
    )?;
    let order = if is_change {
        change::order(&plan)?
    } else {
        let order = decode_order(&plan)?;
        recovery::verify_intent(&plan, &plan, &order)?;
        ensure(
            output.is_some() || order.len() == 1 || multi_move,
            "cross-database moves require project-move-copy",
        )?;
        order
    };
    if multi_move {
        ensure(
            !is_change && output.is_none() && order.len() > 1,
            "explicit multi-database move needs at least two participants",
        )?;
    }
    let journal = dir.join("journal.jsonl");
    if journal.try_exists()? {
        return Err(ProjectWriteError::MoveUncertain {
            journal,
            reason: "operation already attempted".into(),
        });
    }
    let writes = order.iter().copied().collect();
    let mut snapshot = Snapshot::open(
        &cfg,
        if output.is_none() {
            Some(&writes)
        } else {
            None
        },
    )?;
    ensure(
        snapshot.manifest == plan["dependencies"],
        "project, schema or session changed since preview",
    )?;
    ensure(
        snapshot.identities()? == plan["identities"],
        "database identity changed since preview",
    )?;
    if !is_change {
        let current = ProjectContext::open(&cfg)?;
        ensure(
            snapshot.catalogue_inputs(&current, src)? == plan["catalogue_inputs"],
            "catalogue identity, session or mount order changed since preview; create a new plan",
        )?;
    }
    let backup = order.iter().try_fold(0u64, |sum, n| -> Result<u64> {
        sum.checked_add(snapshot.design(*n)?.handle().metadata()?.len())
            .ok_or_else(|| bad("backup length overflow"))
    })?;
    ensure(
        plan["backup_bytes"] == backup && plan["copy_bytes"] == snapshot.bytes,
        "plan size changed",
    )?;
    let Some(out) = output else {
        return guarded_publish(&cfg, &mut snapshot, &plan, dir, None, &plan_digest)
            .map(|(r, _)| r);
    };
    ensure(cfg!(windows), "project copy publication requires Windows")?;
    let dest = storage::destination(out).map_err(bad)?;
    ensure(
        !dest.starts_with(src) && !dest.starts_with(dir) && !dest.starts_with(&cfg.schema),
        "invalid output location",
    )?;
    let temp = dest.with_file_name(format!(".{}.partial", storage::operation_id()));
    if let Err(err) = snapshot.copy_to(&temp) {
        return Err(bad(format!(
            "copy preparation failed: {err}; staging path {}",
            temp.display()
        )));
    }
    let mut clone = cfg.clone();
    clone.roots = vec![checked(&temp)?];
    let result = (|| -> Result<_> {
        let mut work = Snapshot::open(&clone, Some(&writes))?;
        ensure(
            work.manifest == snapshot.manifest,
            "copy differs from source project",
        )?;
        // Remember the very files under the staging locks. Holding their
        // names across the directory rename is not portable on Windows.
        let original_files = order
            .iter()
            .map(|&n| {
                let fp = work.design(n)?.fingerprint()?;
                Ok(json!({"dbno":n,"file_id":fp["file_id"]}))
            })
            .collect::<Result<Vec<_>>>()?;
        let (report, log) =
            guarded_publish(&clone, &mut work, &plan, dir, Some(&dest), &plan_digest)?;
        Ok((report, log, original_files))
    })();
    let (mut result, mut log, original_files) = result.map_err(|e| {
        if dir.join("journal.jsonl").exists() {
            ProjectWriteError::MoveUncertain {
                journal: dir.join("journal.jsonl"),
                reason: format!("{e}; isolated copy {}", temp.display()),
            }
        } else {
            bad(format!("{e}; incomplete copy {}", temp.display()))
        }
    })?;
    snapshot
        .recheck(src)
        .and_then(|_| publish_directory(&temp, &dest))
        .map_err(|e| ProjectWriteError::MoveUncertain {
            journal: dir.join("journal.jsonl"),
            reason: format!("{e}; isolated copy {}", temp.display()),
        })?;
    // The source locks stay held while the public name and every output
    // file are checked. A failed final check leaves the attempted copy visible
    // as indeterminate, never as a reusable plan.
    clone.roots = vec![dest.clone()];
    let final_copy = Snapshot::open(&clone, None)
        .and_then(|copy| {
            let mut expected = snapshot.manifest.clone();
            for (i, &n) in order.iter().enumerate() {
                let rel = snapshot
                    .relative(n)?
                    .to_str()
                    .ok_or_else(|| bad("invalid path"))?;
                let fp = copy.design(n)?.fingerprint()?;
                recovery::confirm_identity(n, &original_files[i], &fp)?;
                ensure(
                    copy.relative(n)? == snapshot.relative(n)?
                        && result["databases"][i]["dbno"] == n
                        && fp["session"] == result["databases"][i]["session"]
                        && fp["sha256"] == result["databases"][i]["sha256"],
                    "published copy changed",
                )?;
                expected["files"][rel] = json!({"bytes":fp["bytes"],"sha256":fp["sha256"]});
            }
            ensure(copy.manifest == expected, "output dependencies changed")?;
            Ok(copy)
        })
        .map_err(|e| ProjectWriteError::MoveUncertain {
            journal: dir.join("journal.jsonl"),
            reason: format!("output {} could not be verified: {e}", dest.display()),
        })?;
    log.record("copy_published", json!({"output":dest}))
        .map_err(|e| ProjectWriteError::MoveUncertain {
            journal: dir.join("journal.jsonl"),
            reason: format!(
                "copy placed at {}, final journal sync failed: {e}",
                dest.display()
            ),
        })?;
    drop(final_copy);
    result["output"] = json!(dest);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::stage_empty_session;

    #[test]
    fn an_empty_or_repeated_participant_cannot_be_a_move() {
        let mut data = json!({"equipment":"24381/57737","databases":[],"in_place":false});
        for ns in [
            vec![],
            vec![8000, 7997],
            vec![7997, 7997],
            vec![7997, 8000, 7998],
        ] {
            data["databases"] = json!(ns.iter().map(|n| json!({"dbno":n})).collect::<Vec<_>>());
            assert!(decode_order(&data).is_err());
        }
        data["databases"] = json!([{"dbno":7997},{"dbno":7900},{"dbno":8000}]);
        assert_eq!(decode_order(&data).unwrap(), [7997, 7900, 8000]);
        data["in_place"] = json!(true);
        assert!(decode_order(&data).is_err());
    }

    #[test]
    fn invalid_final_identity_rejects_a_byte_identical_replacement() {
        use super::recovery::confirm_identity;
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("source");
        let b = tmp.path().join("other");
        std::fs::write(&a, b"identical participant").unwrap();
        std::fs::copy(&a, &b).unwrap();
        let identity = |path: &Path| {
            let f = std::fs::File::open(path).unwrap();
            json!({"dbno":7997, "file_id":storage::file_id(&f).unwrap()})
        };
        let old = identity(&a);
        assert!(confirm_identity(7997, &old, &identity(&a)).is_ok());
        assert!(confirm_identity(7997, &old, &identity(&b)).is_err());
        assert!(confirm_identity(8000, &old, &identity(&a)).is_err());
    }

    #[test]
    fn guarded_publication_never_replaces_existing_directory() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("partial");
        let out = temp.path().join("final");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&out).unwrap();
        fs::write(src.join("data"), b"preserve").unwrap();
        assert!(publish_directory(&src, &out).is_err());
        assert!(out.read_dir().unwrap().next().is_none());
        assert_eq!(fs::read(src.join("data")).unwrap(), b"preserve");
    }

    #[cfg(windows)]
    #[test]
    fn interrupted_descriptor_publication() {
        const CHILD: &str = "E3DIO_TEST_PAGE_BARRIER";
        if let Some(phase) = std::env::var_os(CHILD) {
            let db = checked(&std::env::current_dir().unwrap())
                .unwrap()
                .join("aps0101_0001");
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/create/aps0101_0001"),
                &db,
            )
            .unwrap();
            let source = storage::fingerprint(&db, &File::open(&db).unwrap()).unwrap();
            let n = number(&source, "dbno").unwrap();
            fs::copy(&db, db.with_file_name(format!("backup-{n}.db"))).unwrap();
            let schema =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries/desvir.dat");
            let mut templates =
                crate::record::template::TemplateProvider::open(schema, None).unwrap();
            let mut tx = crate::write::Transaction::open(&db, &mut templates).unwrap();
            let world = tx.world().unwrap().unwrap();
            tx.insert(
                world,
                e3d_attlib::db1_hash("SITE"),
                Some("/CHECK-PUBLISH"),
                |_, _| Ok(()),
            )
            .unwrap();
            let stage = tx
                .stage(&SessionRequest {
                    user: "test",
                    comment: "storage barrier",
                    clock: None,
                })
                .unwrap();
            assert!(
                stage.page1.is_some(),
                "an actual bucket allocation is required"
            );
            let expected = storage::projected(&stage).unwrap();
            let journal = db.with_file_name("barrier.json");
            let data = json!({"source":source, "expected":expected, "operation_id":"barrier",
                "format":"project/4", "session":{"user":"test","comment":"storage barrier"}});
            storage::write_new(&journal, &serde_json::to_vec(&data).unwrap()).unwrap();
            let body =
                serde_json::to_vec(&json!({"operation_id":"barrier","journal":journal})).unwrap();
            let marker = storage::PendingMarker::create(&db, &body).unwrap();
            storage::on_sync_for_test(move |name, _| {
                if phase == name {
                    std::process::exit(86);
                }
            });
            stage.publish_locked(Some(&marker)).unwrap();
            panic!("barrier was not reached");
        }
        let src = Path::new("tests/fixtures/create/aps0101_0001");
        let old = ReadOnlyEngine::open(src).unwrap();
        let size = old.descriptor().page_size as usize;
        let base = old.session().sesno;
        let orig = fs::read(src).unwrap();
        for phase in ["bucket_synced", "descriptor_synced"] {
            let home = tempfile::tempdir().unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .current_dir(home.path())
                .env(CHILD, phase)
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert_eq!(
                child.status.code(),
                Some(86),
                "{}",
                String::from_utf8_lossy(&child.stderr)
            );
            let db = home.path().join("aps0101_0001");
            let db = checked(&db).unwrap();
            let journal = db.with_file_name("barrier.json");
            let data: Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
            let guard = storage::reader(&db).unwrap();
            let actual = storage::fingerprint(&db, &guard).unwrap();
            let inspect = |attempted: bool, expected: &Value| -> Result<Value> {
                let mut publication = recovery::Publication::new(&journal, &data, true);
                publication.inspect(
                    &db,
                    &data["source"],
                    &actual,
                    Some(expected),
                    if attempted {
                        recovery::PerDatabase::Publishing
                    } else {
                        recovery::PerDatabase::NotAttempted
                    },
                    &mut Vec::new(),
                )?;
                Ok(publication.databases.remove(0))
            };
            let expected = &data["expected"];
            let report = inspect(true, expected).unwrap();
            let bytes = fs::read(&db).unwrap();
            let published = phase == "descriptor_synced";
            assert_eq!(
                report["state"],
                if published {
                    "published"
                } else {
                    "bucket_synced"
                }
            );
            assert_eq!(report["old_head_visible"], !published);
            for k in ["pending_marker", "page1_changed", "append_verified"] {
                assert_eq!(report[k], true, "{k}");
            }
            assert!(inspect(false, expected).is_err());
            for key in ["page1", "appended_sha256"] {
                let mut wrong = expected.clone();
                wrong[key] = json!("0".repeat(64));
                assert!(inspect(true, &wrong).is_err());
            }
            assert_eq!(bytes[..size] != orig[..size], published);
            assert!(bytes[size..2 * size] != orig[size..2 * size]);
            let mut current = ReadOnlyEngine::open(&db).unwrap();
            assert_eq!(current.session().sesno, base + u32::from(published));
            assert_eq!(
                current.find_by_name("/CHECK-PUBLISH").unwrap().is_some(),
                published
            );
            assert!(ReadOnlyEngine::open_at(&db, base)
                .unwrap()
                .find_by_name("/CHECK-PUBLISH")
                .unwrap()
                .is_none());
            eprintln!(
                "descriptor barrier {phase}: published={published}, old session {base} readable"
            );
        }
    }

    #[test]
    fn bucket_sync_failure_does_not_publish_but_page_zero_sync_is_uncertain() {
        for bucket in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let db = temp.path().join("aps0101_0001");
            fs::copy("tests/fixtures/create/aps0101_0001", &db).unwrap();
            let start = ReadOnlyEngine::open(&db).unwrap().session().sesno;
            let mut stage = stage_empty_session(
                &db,
                &SessionRequest {
                    user: "test",
                    comment: "move sync boundary",
                    clock: None,
                },
            )
            .unwrap();
            if bucket {
                stage.page1 = Some(stage.file.read_page(1).unwrap());
            }
            stage.file.fail_next_sync = true;
            let failure = stage.commit_locked().err().unwrap();
            assert_eq!(
                matches!(failure, WriteError::CommitUncertain { .. }),
                !bucket
            );
            assert_eq!(
                ReadOnlyEngine::open(&db).unwrap().session().sesno,
                start + u32::from(!bucket)
            );
        }
    }
}
