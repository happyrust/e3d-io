//! Reconnect the AMS bridge fixture on a disposable project copy.
//! Arguments: <root> <schema> [--commit]. With no flag, both stages roll back.
//! The source is the native side of verify_equipment.ps1, sessions 1215/524.
use std::error::Error;
use std::path::PathBuf;

use e3d_io::mdb::DesignTarget;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::record::template::{StorageLayout, TemplateProvider};
use e3d_io::write::{
    ProjectContext, ProjectOpenConfig, SessionRequest, SpatialPolicy, Transaction,
};
use e3d_io::RefNo;
use serde_json::json;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn check(ok: bool, reason: &str) -> Result<()> {
    if !ok {
        return Err(reason.into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let publish = args.get(2).is_some_and(|s| s == "--commit");
    check(
        args.len() == 2 || (args.len() == 3 && publish),
        "usage: reconnect_equipment <isolated-projects-root> <schema> [--commit]",
    )?;
    let root = PathBuf::from(&args[0]).canonicalize()?;
    let config = ProjectOpenConfig::new(vec![root.clone()], "AMS", "/ALL", PathBuf::from(&args[1]));
    let ctx = ProjectContext::open(&config)?;
    let branch = RefNo::new(24384, 26732);
    let elbow = RefNo::new(24384, 26736);
    let head = RefNo::new(24381, 57710);
    let old = RefNo::new(24381, 57801);
    let new = RefNo::new(24381, 57803);
    let database = |id: RefNo, number| -> Result<PathBuf> {
        let target = ctx.resolve_target(&DesignTarget::RefNo(id))?;
        let db = target.db;
        check(
            db.declared.dbno == number && db.declared.access.writable(),
            "unexpected database or access",
        )?;
        let path = db.path.as_ref().ok_or("unbound DB")?.canonicalize()?;
        let expected = root.join(format!("AvevaMarineSample/ams000/ams{number}_0001"));
        check(path == expected, "database is outside this fixture")?;
        Ok(path)
    };
    let primary_path = database(branch, 8000)?;
    let peer_path = database(old, 7997)?;
    check(
        database(new, 7997)? == peer_path && database(head, 7997)? == peer_path,
        "unexpected peer",
    )?;
    let template = ctx.schema.template("DESI")?;
    let mut template_a = TemplateProvider::open(&template, None)?;
    let mut template_b = TemplateProvider::open(&template, None)?;
    let mut design = Transaction::open(&primary_path, &mut template_a)?;
    let mut peer = Transaction::open(&peer_path, &mut template_b)?.with_spatial(SpatialPolicy::Off);
    check(
        design.base_sesno() == 1215 && peer.base_sesno() == 524,
        "expected pristine sessions 1215/524",
    )?;
    for path in &ctx.catalogue_paths {
        design.mount_catalogue(path, &ctx.schema)?;
    }
    if let Some(dict) = &ctx.dictionary {
        design = design.with_dictionary(dict);
        peer = peer.with_dictionary(dict);
    }
    let element = ctx.db_set.element(branch);
    check(
        element.element_type()? == "BRAN"
            && element.stored_name()?.as_deref() == Some("/IO-EQUIP-065/B1")
            && ctx.db_set.element(elbow).element_type()? == "ELBO"
            && element.get_ref("TREF")? == Some(old)
            && element.get_ref("HREF")? == Some(head)
            && element.member_refnos()?
                == (26733..=26736)
                    .map(|n| RefNo::new(24384, n))
                    .collect::<Vec<_>>()
            && ctx.db_set.element(elbow).stored_name()?.as_deref() == Some("/IO-EQUIP-065/B1/E4"),
        "wrong branch, fitting or current connection",
    )?;
    for (id, expected) in [(old, Some(branch)), (head, Some(branch)), (new, None)] {
        let nozzle = ctx.db_set.element(id);
        check(
            nozzle.element_type()? == "NOZZ"
                && nozzle.has_attribute("CREF")?
                && nozzle.get_ref("CREF")? == expected,
            "unexpected nozzle owner or occupied target",
        )?;
    }
    for id in [branch, elbow] {
        check(
            design.layout_of(id)? != StorageLayout::Compact,
            "compact design record",
        )?;
    }
    for id in [old, new] {
        check(
            peer.layout_of(id)? != StorageLayout::Compact,
            "compact nozzle",
        )?;
    }
    let point = |id| ctx.evaluate_connection_point(&DesignTarget::RefNo(id), Some(1));
    let from = point(old)?;
    let to = point(new)?;
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (*x - y).abs() < 1e-6);
    check(
        from.bore_mm == 65.0
            && to.bore_mm == from.bore_mm
            && to.connection == from.connection
            && to.connection.as_deref() == Some("FBD")
            && near(from.world_dir, to.world_dir)
            && near(
                to.world_pos_mm,
                [3114.392535356683, -13150.270902140908, -5246.8],
            )
            && near(
                from.world_pos_mm,
                element.get_position("TPOS")?.ok_or("missing TPOS")?,
            )
            && near(
                to.world_dir,
                element.get_direction("TDIR")?.ok_or("missing TDIR")?,
            ),
        "expected matching DN65 ports and a world-aligned design",
    )?;
    let delta = std::array::from_fn(|i| to.world_pos_mm[i] - from.world_pos_mm[i]);
    check(near(delta, [0., 0., -1280.]), "unexpected nozzle offset")?;
    let mut pos = ctx
        .db_set
        .element(elbow)
        .get_position("POS")?
        .ok_or("missing elbow position")?;
    check(
        near(pos, [7528.578337, -12872.553871, -3966.8]),
        "unexpected elbow location",
    )?;
    for (v, d) in pos.iter_mut().zip(delta) {
        *v += d;
    }
    design.set_value(branch, "TREF", &DescriptorValue::RefNo(new))?;
    design.set_value(
        branch,
        "TPOS",
        &DescriptorValue::RealArray(to.world_pos_mm.to_vec()),
    )?;
    design.set_value(elbow, "POS", &DescriptorValue::RealArray(pos.to_vec()))?;
    peer.set_value(old, "CREF", &DescriptorValue::RefNo(RefNo::new(0, 0)))?;
    peer.set_value(new, "CREF", &DescriptorValue::RefNo(branch))?;
    let req = SessionRequest {
        user: "e3dio",
        comment: "Reconnect AMS equipment fixture",
        clock: None,
    };
    let a = design.stage(&req)?;
    let b = match peer.stage(&req) {
        Ok(b) => b,
        Err(e) => {
            let undo = a.rollback();
            return Err(format!("peer staging failed: {e}, primary rollback: {undo:?}").into());
        }
    };
    // Staging holds both write locks. Reject an intervening commit even if
    // the generic merge engine could have rebased some of these changes.
    let stale = a.previous().sesno != 1215 || b.previous().sesno != 524;
    let mut report = json!({
        "branch": branch.to_string(),
        "head": head.to_string(),
        "old": old.to_string(),
        "new": new.to_string(),
        "dry_run": !publish,
        "tail_mm": to.world_pos_mm,
        "elbow_mm": pos,
        "design_session": a.staged().sesno,
        "peer_session": b.staged().sesno
    });
    if stale || !publish {
        let undo_b = b.rollback();
        let undo_a = a.rollback();
        if stale || undo_a.is_err() || undo_b.is_err() {
            return Err(format!("refused, stale={stale}, rollback: {undo_a:?}, {undo_b:?}").into());
        }
    } else {
        let main = match a.commit() {
            Ok(r) => r,
            Err(e) => {
                let undo = b.rollback();
                return Err(
                    format!("verify primary before retry: {e}, peer rollback: {undo:?}").into(),
                );
            }
        };
        let other = b.commit().map_err(|e| {
            format!(
                "primary session {} published, verify peer before repair: {e}",
                main.written.sesno
            )
        })?;
        report["primary_appended_sha256"] = json!(main.appended_sha256);
        report["peer_appended_sha256"] = json!(other.appended_sha256);
        let current = ProjectContext::open(&config)?;
        let owner = |id| current.db_set.element(id).get_ref("CREF");
        check(
            current.db_set.element(branch).get_ref("TREF")? == Some(new)
                && current.db_set.element(branch).get_ref("HREF")? == Some(head)
                && owner(head)? == Some(branch)
                && owner(new)? == Some(branch)
                && owner(old)?.is_none()
                && current
                    .db_set
                    .element(branch)
                    .get_position("TPOS")?
                    .is_some_and(|p| near(p, to.world_pos_mm))
                && current
                    .db_set
                    .element(elbow)
                    .get_position("POS")?
                    .is_some_and(|p| near(p, pos)),
            "read-back failed, inspect both databases",
        )?;
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
