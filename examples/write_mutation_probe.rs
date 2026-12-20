use e3d_attlib::db1_hash;
use e3d_io::record::template::TemplateProvider;
use e3d_io::session::SessionDate;
use e3d_io::spatial::SpatialPolicy;
use e3d_io::write::{MemberPosition, RecordDraft, SessionClock, SessionRequest, Transaction};
use e3d_io::{ReadOnlyEngine, RefNo};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{error::Error, fs, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// A fixed-clock transaction probe for comparing the same workload on two revisions.
// All committed databases are disposable copies of AMS 8000.
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source = args
        .next()
        .ok_or("usage: write_mutation_probe AMS8000 [count] [runs]")?;
    let n: usize = args.next().unwrap_or_else(|| "500".into()).parse()?;
    let runs: usize = args.next().unwrap_or_else(|| "3".into()).parse()?;
    if n < 20 || runs == 0 || args.next().is_some() {
        return Err("invalid probe arguments".into());
    }
    let before = fs::read(&source)?;
    let mut output = Vec::new();
    let date = SessionDate {
        year: 2026,
        month: 12,
        day: 20,
        hour: 10,
        minute: 0,
        second: 0,
        millisecond: 0,
    };
    let request = SessionRequest {
        user: "e3dio",
        comment: "fixed mutation probe",
        clock: Some(SessionClock::fixed(date, date)),
    };
    let zone = RefNo::new(24384, 47);
    for mode in ["leaves", "subtree", "cancel", "groups", "move"] {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path().join("before.db");
        fs::write(&base, &before)?;
        let mut schema = TemplateProvider::open(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/schema/e3d31/binaries/desvir.dat"
            ),
            Some(db1_hash("DESI")),
        )?;
        let mut setup = Transaction::open(&base, &mut schema)?.with_spatial(SpatialPolicy::Off);
        let parent = setup.insert(zone, db1_hash("EQUI"), None, |_, _| Ok(()))?;
        let other = setup.insert(zone, db1_hash("EQUI"), None, |_, _| Ok(()))?;
        let mut leaves = Vec::new();
        let mut group = None;
        if mode == "groups" {
            let world = setup.world()?.ok_or("missing WORLD")?;
            let gpwl = setup.insert_gpwl(world, "/MUTATION-GPWL")?;
            group = Some(setup.insert(
                gpwl,
                db1_hash("GROU"),
                Some("/MUTATION-GROU"),
                |_, _| Ok(()),
            )?);
        }
        if mode != "cancel" {
            for _ in 0..n {
                let id = setup.insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))?;
                leaves.push(id);
                if let Some(g) = group {
                    setup.add_reference_member(g, id, MemberPosition::Last)?;
                }
            }
        }
        setup.commit(&request)?;
        let mut digest = None;
        for _ in 0..runs {
            let copy = tmp.path().join("edit.db");
            fs::copy(&base, &copy)?;
            let mut tx = Transaction::open(&copy, &mut schema)?.with_spatial(SpatialPolicy::Off);
            let begin = Instant::now();
            let mut expected = leaves.clone();
            let mut moved = Vec::new();
            let mut absent = Vec::new();
            match mode {
                "subtree" => {
                    tx.delete(parent)?;
                    absent = leaves.clone();
                    expected.clear();
                }
                "cancel" => {
                    let child = tx.insert(parent, db1_hash("SUBE"), None, |_, _| Ok(()))?;
                    absent.push(child);
                    for _ in 0..n {
                        absent.push(tx.insert(child, db1_hash("BOX"), None, |_, _| Ok(()))?);
                    }
                    tx.delete(child)?;
                    expected.push(tx.insert(parent, db1_hash("BOX"), None, |_, _| Ok(()))?);
                }
                "move" => {
                    for &id in &leaves {
                        for owner in [other, parent, other] {
                            tx.move_to(id, owner, MemberPosition::Last)?;
                        }
                    }
                    moved = leaves.clone();
                    expected.clear();
                }
                _ => {
                    absent = leaves.iter().step_by(2).copied().collect();
                    for &id in &absent {
                        tx.delete(id)?;
                    }
                    expected = leaves.iter().skip(1).step_by(2).copied().collect();
                }
            }
            let build = begin.elapsed().as_secs_f64() * 1000.;
            let staged = tx.stage(&request)?;
            staged.commit()?;
            let total = begin.elapsed().as_secs_f64() * 1000.;
            let mut eng = ReadOnlyEngine::open(&copy)?;
            for id in &absent {
                assert!(eng.find_element(*id)?.is_none());
            }
            if mode == "subtree" {
                assert!(eng.find_element(parent)?.is_none());
            } else {
                assert_eq!(members(&mut eng, parent)?, expected);
            }
            assert_eq!(members(&mut eng, other)?, moved);
            if let Some(g) = group {
                assert_eq!(members(&mut eng, g)?, expected);
            }
            for (owner, ids) in [(parent, &expected), (other, &moved)] {
                for id in ids {
                    let e = eng.find_element(*id)?.ok_or("absent surviving member")?;
                    assert_eq!(RecordDraft::from_record_bytes(&e.raw_bytes)?.owner, owner);
                }
            }
            let hash = format!("{:x}", Sha256::digest(fs::read(&copy)?));
            assert_eq!(digest.get_or_insert_with(|| hash.clone()), &hash);
            output.push(json!({"mode":mode,"n":n,"build_ms":build,"total_ms":total,"sha256":hash}));
        }
    }
    assert!(fs::read(&source)? == before);
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn members(engine: &mut ReadOnlyEngine, id: RefNo) -> Result<Vec<RefNo>> {
    let e = engine.find_element(id)?.ok_or("missing owner")?;
    Ok(RecordDraft::from_record_bytes(&e.raw_bytes)?
        .members()
        .to_vec())
}
