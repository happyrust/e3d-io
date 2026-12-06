//! Read-only probe: SCTNs with a SPRE, their profile chain as MBXSTL reads
//! it — SPRE (-> CATR) -> GSTR members, PSTR p-lines, JUSL, PLAX — counted.
//!
//! `cargo run --example sctn_profile_probe -- <design db> <catalogue dir> [detail count]`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use e3d_io::index::IndexCursor;
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::session::DbView;
use e3d_io::{DbElement, DbFilePin, DbSet, ReadOnlyEngine, RefNo};

fn refno_attr(element: &DbElement, name: &str) -> Option<RefNo> {
    match element.attribute(name).ok().flatten() {
        Some(DescriptorValue::RefNo(at)) if at.word0 != 0 || at.word1 != 0 => Some(at),
        _ => None,
    }
}

fn show(element: &DbElement, name: &str) -> String {
    match element.attribute(name) {
        Ok(Some(value)) => format!("{value:?}"),
        Ok(None) => "-".into(),
        Err(error) => format!("ERR {error}"),
    }
}

fn noun(element: &DbElement) -> String {
    element.element_type().unwrap_or_else(|e| format!("?{e}"))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [design, dir, rest @ ..] = args.as_slice() else { return Err("usage: sctn_profile_probe <design db> <catalogue dir> [detail]".into()) };
    let detail: usize = rest.first().and_then(|s| s.parse().ok()).unwrap_or(3);
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/e3d31/binaries");
    let set = DbSet::with_attlib_file(pack.join("attlib.dat")).map_err(|e| e.to_string())?;
    set.add_db(DbFilePin { file: PathBuf::from(design), template: pack.join("desvir.dat"), db_type: Some("DESI".into()), sesno: None }).map_err(|e| e.to_string())?;
    let mut mounted = BTreeMap::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.ends_with("_0001") || path == Path::new(design) {
            continue;
        }
        let Ok(engine) = ReadOnlyEngine::open(&path) else { continue };
        let kind = engine.descriptor().db_type_name().unwrap_or_default();
        let dbno = engine.descriptor().db_mark;
        drop(engine);
        if kind != "CATA" {
            continue;
        }
        if set.add_db(DbFilePin { file: path.clone(), template: pack.join("catvir.dat"), db_type: Some("CATA".into()), sesno: None }).is_ok() {
            mounted.insert(dbno, name.to_string());
        }
    }
    println!("mounted CATA: {mounted:?}");
    let set = Arc::new(set);
    let mut view = DbView::open(design).map_err(|e| e.to_string())?;
    let refnos: Vec<RefNo> = IndexCursor::new(&mut view).walk().filter_map(Result::ok).map(|r| r.refno).collect();
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    let mut shown: BTreeMap<String, usize> = BTreeMap::new();
    for refno in refnos {
        let sctn = set.element(refno);
        if sctn.element_type().unwrap_or_default() != "SCTN" {
            continue;
        }
        let Some(spre) = refno_attr(&sctn, "SPRE") else { continue };
        *tally.entry(format!("SPRE db {}", mounted.get(&spre.dbno()).cloned().unwrap_or(format!("{} unmounted", spre.dbno())))).or_default() += 1;
        if !mounted.contains_key(&spre.dbno()) {
            continue;
        }
        *tally.entry(format!("JUSL {}", show(&sctn, "JUSL"))).or_default() += 1;
        *tally.entry(format!("BANG {}", show(&sctn, "BANG"))).or_default() += 1;
        *tally.entry(format!("DRNS {}", show(&sctn, "DRNS"))).or_default() += 1;
        let members: Vec<String> = sctn.member_refnos().unwrap_or_default().into_iter().map(|m| noun(&set.element(m))).collect();
        *tally.entry(format!("SCTN members {members:?}")).or_default() += 1;
        let spco = set.element(spre);
        let spco_noun = noun(&spco);
        let prof = match refno_attr(&spco, "CATR") { Some(catr) => set.element(catr), None => spco.clone() };
        let key_chain = format!("chain {} -> {}", spco_noun, noun(&prof));
        *tally.entry(key_chain).or_default() += 1;
        let gstr = refno_attr(&prof, "GSTR").map(|g| set.element(g));
        let prims: Vec<DbElement> = gstr.as_ref().map(|g| g.member_refnos().unwrap_or_default().into_iter().map(|m| set.element(m)).collect()).unwrap_or_default();
        let shape = format!("GSTR [{}]", prims.iter().map(noun).collect::<Vec<_>>().join(" "));
        *tally.entry(shape.clone()).or_default() += 1;
        for prim in &prims {
            *tally.entry(format!("{} PLAX {}", noun(prim), show(prim, "PLAX"))).or_default() += 1;
            *tally.entry(format!("{} OBST {}", noun(prim), show(prim, "OBST"))).or_default() += 1;
        }
        let pstr = refno_attr(&prof, "PSTR").map(|p| set.element(p));
        let nare = pstr.as_ref().map(|p| show(p, "NARE")).unwrap_or("no PSTR".into());
        *tally.entry(format!("NARE set {}", nare != "-" && !nare.contains("0, word1: 0"))).or_default() += 1;
        let plines: Vec<DbElement> = pstr.as_ref().map(|p| p.member_refnos().unwrap_or_default().into_iter().map(|m| set.element(m)).collect()).unwrap_or_default();
        for pl in &plines {
            *tally.entry(format!("PLIN PLAX {}", show(pl, "PLAX"))).or_default() += 1;
        }
        let n = shown.entry(shape.clone()).or_default();
        if *n < detail {
            *n += 1;
            println!("== SCTN {refno} POSS {} POSE {} DRNS {} DRNE {} BANG {} JUSL {} OBST {} members {members:?}", show(&sctn, "POSS"), show(&sctn, "POSE"), show(&sctn, "DRNS"), show(&sctn, "DRNE"), show(&sctn, "BANG"), show(&sctn, "JUSL"), show(&sctn, "OBST"));
            let mut chain = Vec::new();
            let mut at = sctn.owner().ok().flatten();
            while let Some(owner) = at {
                chain.push(format!("{} {}", noun(&owner), owner.refno()));
                at = owner.owner().ok().flatten();
            }
            println!("   owners {}", chain.join(" < "));
            println!("   SPRE {spre} {spco_noun} -> {} {} PARA {} PSTR {:?} NARE {nare}", prof.refno(), noun(&prof), show(&prof, "PARA"), pstr.as_ref().map(|p| p.refno()));
            for prim in &prims {
                println!("   {} {} PX {} PY {} PLAX {} OBST {}", noun(prim), prim.refno(), show(prim, "PX"), show(prim, "PY"), show(prim, "PLAX"), show(prim, "OBST"));
                for v in prim.member_refnos().unwrap_or_default().into_iter().map(|m| set.element(m)) {
                    println!("      {} PX {} PY {}", noun(&v), show(&v, "PX"), show(&v, "PY"));
                }
            }
            for pl in &plines {
                println!("   PLIN {} PKEY {} PX {} PY {} PLAX {}", pl.refno(), show(pl, "PKEY"), show(pl, "PX"), show(pl, "PY"), show(pl, "PLAX"));
            }
        }
    }
    for (key, count) in &tally {
        println!("{count:6}  {key}");
    }
    Ok(())
}
