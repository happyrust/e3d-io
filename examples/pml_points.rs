//! Read catalogue P points from a freshly opened AMS MDB. No write transaction.
use e3d_io::mdb::DesignTarget;
use e3d_io::write::{ProjectContext, ProjectOpenConfig};
use serde_json::json;
use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().ok_or("expected project parent")?);
    let schema = PathBuf::from(args.next().ok_or("expected schema")?);
    let ctx = ProjectContext::open(&ProjectOpenConfig::new(vec![root], "AMS", "/ALL", schema))?;
    let mut rows = Vec::new();
    for id in args {
        let target = DesignTarget::parse(&id)?;
        let DesignTarget::RefNo(reference) = target else {
            return Err("expected numeric RefNo".into());
        };
        let item = ctx.db_set.element(reference);
        let noun = item.element_type()?;
        let count = match noun.as_str() {
            "ELBO" => 2,
            "NOZZ" => 1,
            _ => return Err("expected NOZZ or ELBO".into()),
        };
        let session = ctx
            .db_set
            .pinned_sesno(reference.dbno())
            .ok_or("unbound DESI")?;
        for n in 1..=count {
            let p = ctx.evaluate_connection_point(&target, Some(n))?;
            if p.target != reference || p.ppoint_number != n || p.noun != noun {
                return Err("resolved the wrong port".into());
            }
            rows.push(
                json!({"refno": id, "noun":noun, "session":session, "number":n,
                "position_mm":p.world_pos_mm, "direction":p.world_dir, "bore_mm":p.bore_mm,
                "connection":p.connection}),
            );
        }
    }
    if rows.is_empty() {
        return Err("supply at least one port owner".into());
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}
