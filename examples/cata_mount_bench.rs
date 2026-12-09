//! Prototype C benchmark: compare eager all-CATA mounting vs lazy on-demand CATA mounting
//! on AvevaMarineSample (`/ALL`). Read-only probe, produces JSON metrics to stdout.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use e3d_attlib::AttlibData;
use e3d_io::mdb::{
    find_sys_file, locate_code, locate_project_folder, scan_roots, DesignTarget, MdbBinding,
    MdbDeclaration, DEFAULT_ROOT_SCAN_TIMEOUT,
};
use e3d_io::record::descriptor::DescriptorValue;
use e3d_io::spatial::branch::catalogue::CatalogueSource;
use e3d_io::write::{
    select_head_tube, select_spco, ProjectContext, ProjectOpenConfig, SpecQuery,
};
use e3d_io::{DbFilePin, DbSet, ReadOnlyEngine, RefNo, SchemaPack};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Eager,
    Lazy,
    ProbeUnmounted,
}

struct BenchArgs {
    mode: Mode,
    root: PathBuf,
    project: String,
    mdb: String,
    schema: PathBuf,
}

fn parse_args() -> Result<BenchArgs, String> {
    let mut mode = None;
    let mut root = PathBuf::from(r"D:\work\plant-code\e3d-io-samples");
    let mut project = "AMS".to_string();
    let mut mdb = "/ALL".to_string();
    let mut schema = PathBuf::from("schema/e3d31");

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--mode" => {
                let val = args.next().ok_or("--mode requires eager|lazy|probe-unmounted")?;
                mode = Some(match val.as_str() {
                    "eager" => Mode::Eager,
                    "lazy" => Mode::Lazy,
                    "probe-unmounted" => Mode::ProbeUnmounted,
                    other => return Err(format!("unknown mode: {other}")),
                });
            }
            "--root" => root = PathBuf::from(args.next().ok_or("--root requires path")?),
            "--project" => project = args.next().ok_or("--project requires code")?,
            "--mdb" => mdb = args.next().ok_or("--mdb requires name")?,
            "--schema" => schema = PathBuf::from(args.next().ok_or("--schema requires path")?),
            other => return Err(format!("unknown arg: {other}")),
        }
    }

    Ok(BenchArgs {
        mode: mode.ok_or("usage: cata_mount_bench --mode eager|lazy|probe-unmounted")?,
        root,
        project,
        mdb,
        schema,
    })
}

fn bind_project(
    args: &BenchArgs,
) -> Result<(SchemaPack, MdbBinding), String> {
    let schema = SchemaPack::open(&args.schema).map_err(|e| format!("open schema: {e}"))?;
    let scans = scan_roots(std::slice::from_ref(&args.root), DEFAULT_ROOT_SCAN_TIMEOUT);
    let location = locate_code(&scans, &args.project)
        .or_else(|_| locate_project_folder(&scans, &args.project))
        .map_err(|e| format!("locate project: {e}"))?;
    let sys = find_sys_file(&location.db_dirs, &location.code)
        .ok_or_else(|| format!("missing sys file for {}", location.code))?;
    let decl = MdbDeclaration::read(&schema, &sys, &args.mdb)
        .map_err(|e| format!("read mdb: {e}"))?
        .ok_or_else(|| format!("mdb {} not found", args.mdb))?;
    let binding = MdbBinding::bind(&decl, &location.code, &location.db_dirs, &scans)
        .map_err(|e| format!("bind mdb: {e}"))?;
    Ok((schema, binding))
}

fn pin_from_path(schema: &SchemaPack, path: &Path) -> Result<DbFilePin, String> {
    let engine = ReadOnlyEngine::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let db_type = engine
        .descriptor()
        .db_type_name()
        .unwrap_or_else(|| "CATA".to_string());
    let template = schema
        .template(&db_type)
        .map_err(|e| format!("template {db_type}: {e}"))?;
    Ok(DbFilePin {
        file: path.to_path_buf(),
        template,
        db_type: Some(db_type),
        sesno: None,
    })
}

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct ProcessMemoryCounters {
    cb: u32,
    PageFaultCount: u32,
    PeakWorkingSetSize: usize,
    WorkingSetSize: usize,
    QuotaPeakPagedPoolUsage: usize,
    QuotaPagedPoolUsage: usize,
    QuotaPeakNonPagedPoolUsage: usize,
    QuotaNonPagedPoolUsage: usize,
    PagefileUsage: usize,
    PeakPagefileUsage: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn K32GetProcessMemoryInfo(
        process: *mut std::ffi::c_void,
        ppsmem_counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

#[cfg(windows)]
fn process_memory_mib() -> (f64, f64) {
    let mut pmc = std::mem::MaybeUninit::<ProcessMemoryCounters>::zeroed();
    let cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    unsafe {
        (*pmc.as_mut_ptr()).cb = cb;
        let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), pmc.as_mut_ptr(), cb);
        if ok == 0 {
            return (0.0, 0.0);
        }
        let pmc = pmc.assume_init();
        let mib = 1024.0 * 1024.0;
        (
            pmc.PeakWorkingSetSize as f64 / mib,
            pmc.WorkingSetSize as f64 / mib,
        )
    }
}

#[cfg(not(windows))]
fn process_memory_mib() -> (f64, f64) {
    (0.0, 0.0)
}

fn para_len(el: &e3d_io::DbElement) -> Result<usize, String> {
    match el.attribute("PARA").map_err(|e| format!("PARA: {e}"))? {
        Some(DescriptorValue::RealArray(v)) => Ok(v.len()),
        Some(DescriptorValue::IntArray(v)) => Ok(v.len()),
        _ => Ok(0),
    }
}

fn run_eager(args: &BenchArgs) -> Result<(), String> {
    let t_total = Instant::now();
    let mut config = ProjectOpenConfig::new(
        vec![args.root.clone()],
        &args.project,
        &args.mdb,
        &args.schema,
    );
    config.load_dictionary = false;

    let t_open = Instant::now();
    let ctx = ProjectContext::open(&config).map_err(|e| format!("ProjectContext::open: {e}"))?;
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;

    let t_sel = Instant::now();
    let uac1 = ctx
        .resolve_spec(&DesignTarget::Name("/UAC1".to_string()))
        .map_err(|e| format!("resolve_spec /UAC1: {e}"))?;
    let hstu = select_head_tube(&ctx.db_set, uac1, 65.0)
        .map_err(|e| format!("select_head_tube: {e}"))?;
    let elbo_query = SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA");
    let elbo = select_spco(&ctx.db_set, uac1, &elbo_query)
        .map_err(|e| format!("select_spco ELBO: {e}"))?;
    let select_ms = t_sel.elapsed().as_secs_f64() * 1000.0;

    let t_spatial = Instant::now();
    let mut write_cat =
        CatalogueSource::new(&ctx.schema).map_err(|e| format!("CatalogueSource::new: {e}"))?;
    for p in &ctx.catalogue_paths {
        write_cat
            .mount(p)
            .map_err(|e| format!("mount {}: {e}", p.display()))?;
    }
    let hstu_catr = hstu.catr.ok_or("hstu missing catr")?;
    let elbo_catr = elbo.catr.ok_or("elbo missing catr")?;
    let hstu_scom = write_cat
        .element(uac1, "CATR", hstu_catr)
        .map_err(|e| format!("hstu CATR lookup: {e}"))?;
    let elbo_scom = write_cat
        .element(uac1, "CATR", elbo_catr)
        .map_err(|e| format!("elbo CATR lookup: {e}"))?;
    let hstu_para_len = para_len(&hstu_scom)?;
    let elbo_para_len = para_len(&elbo_scom)?;
    let spatial_ms = t_spatial.elapsed().as_secs_f64() * 1000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
    let (peak_ws_mib, current_ws_mib) = process_memory_mib();

    println!(
        "{}",
        json!({
            "mode": "eager",
            "open_ms": open_ms,
            "select_ms": select_ms,
            "spatial_mount_and_read_ms": spatial_ms,
            "total_ms": total_ms,
            "peak_ws_mib": peak_ws_mib,
            "current_ws_mib": current_ws_mib,
            "mdb_cata_declared": ctx.catalogue_paths.len(),
            "cata_mounts_open_phase": ctx.catalogue.mounts().len(),
            "cata_mounts_spatial_phase": write_cat.mounts().len(),
            "db_set_count": ctx.db_set.db_numbers().len(),
            "uac1": uac1.to_string(),
            "hstu_spco": hstu.spco.to_string(),
            "hstu_catr": hstu_catr.to_string(),
            "hstu_para_len": hstu_para_len,
            "elbo_spco": elbo.spco.to_string(),
            "elbo_catr": elbo_catr.to_string(),
            "elbo_para_len": elbo_para_len,
            "errors": 0
        })
    );
    Ok(())
}

fn ensure_cat_mounted(
    cat: &mut CatalogueSource,
    binding: &MdbBinding,
    already_probed: &mut HashSet<PathBuf>,
    target: RefNo,
) -> Result<(), String> {
    let from = RefNo::new(24383, 66458);
    if cat.element(from, "CATR", target).is_ok() {
        return Ok(());
    }
    for (_dbno, path) in binding.catalogue_databases() {
        let p = path.to_path_buf();
        if already_probed.contains(&p) {
            continue;
        }
        already_probed.insert(p.clone());
        let mut engine = ReadOnlyEngine::open(&p).map_err(|e| format!("probe {}: {e}", p.display()))?;
        let has_target = engine
            .find_element(target)
            .map_err(|e| format!("find_element {}: {e}", p.display()))?
            .is_some();
        drop(engine);
        if has_target {
            cat.mount(&p)
                .map_err(|e| format!("lazy mount {}: {e}", p.display()))?;
            if cat.element(from, "CATR", target).is_ok() {
                return Ok(());
            }
        }
    }
    Err(format!("target {target} not found in any MDB CATA"))
}

fn run_lazy(args: &BenchArgs) -> Result<(), String> {
    let t_total = Instant::now();
    let t_bind = Instant::now();
    let (schema, binding) = bind_project(args)?;
    let attlib_path = schema.attlib().map_err(|e| format!("attlib: {e}"))?;
    let attlib = Arc::new(
        AttlibData::parse_file(&attlib_path).map_err(|e| format!("parse attlib: {e}"))?,
    );
    let db_set = Arc::new(DbSet::new(Arc::clone(&attlib)).with_element_cache_limit(65_536));
    let bind_ms = t_bind.elapsed().as_secs_f64() * 1000.0;

    let t_sel = Instant::now();
    let cata_dbs = binding.catalogue_databases();
    let mut uac1 = None;
    let mut mounted_spec_paths: HashSet<PathBuf> = HashSet::new();
    for (_dbno, path) in &cata_dbs {
        let mut engine =
            ReadOnlyEngine::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        if let Some(refno) = engine
            .find_by_name("/UAC1")
            .map_err(|e| format!("find_by_name: {e}"))?
        {
            drop(engine);
            let pin = pin_from_path(&schema, path)?;
            db_set
                .add_db(pin)
                .map_err(|e| format!("add_db {}: {e}", path.display()))?;
            mounted_spec_paths.insert(path.to_path_buf());
            let el = db_set.element(refno);
            if el.element_type().is_ok_and(|t| t == "SPEC") {
                uac1 = Some(refno);
                break;
            }
        }
    }
    let uac1 = uac1.ok_or("lazy resolve_spec /UAC1 failed")?;
    let hstu = select_head_tube(&db_set, uac1, 65.0)
        .map_err(|e| format!("select_head_tube: {e}"))?;
    let elbo_query = SpecQuery::new("ELBO", 65.0).with_text("STYP", "ELA");
    let elbo =
        select_spco(&db_set, uac1, &elbo_query).map_err(|e| format!("select_spco ELBO: {e}"))?;
    let select_ms = t_sel.elapsed().as_secs_f64() * 1000.0;

    let t_spatial = Instant::now();
    let mut write_cat = CatalogueSource::new_with_attlib(&schema, attlib)
        .map_err(|e| format!("CatalogueSource::new_with_attlib: {e}"))?;
    let mut probed: HashSet<PathBuf> = HashSet::new();
    let hstu_catr = hstu.catr.ok_or("hstu missing catr")?;
    let elbo_catr = elbo.catr.ok_or("elbo missing catr")?;
    ensure_cat_mounted(&mut write_cat, &binding, &mut probed, hstu_catr)?;
    ensure_cat_mounted(&mut write_cat, &binding, &mut probed, elbo_catr)?;

    let hstu_scom = write_cat
        .element(uac1, "CATR", hstu_catr)
        .map_err(|e| format!("hstu CATR lookup: {e}"))?;
    let elbo_scom = write_cat
        .element(uac1, "CATR", elbo_catr)
        .map_err(|e| format!("elbo CATR lookup: {e}"))?;
    let hstu_para_len = para_len(&hstu_scom)?;
    let elbo_para_len = para_len(&elbo_scom)?;
    let spatial_ms = t_spatial.elapsed().as_secs_f64() * 1000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
    let (peak_ws_mib, current_ws_mib) = process_memory_mib();

    println!(
        "{}",
        json!({
            "mode": "lazy",
            "bind_ms": bind_ms,
            "select_ms": select_ms,
            "spatial_mount_and_read_ms": spatial_ms,
            "total_ms": total_ms,
            "peak_ws_mib": peak_ws_mib,
            "current_ws_mib": current_ws_mib,
            "mdb_cata_declared": cata_dbs.len(),
            "spec_dbs_mounted": mounted_spec_paths.len(),
            "cata_mounts_spatial_phase": write_cat.mounts().len(),
            "spatial_dbs_probed": probed.len(),
            "db_set_count": db_set.db_numbers().len(),
            "uac1": uac1.to_string(),
            "hstu_spco": hstu.spco.to_string(),
            "hstu_catr": hstu_catr.to_string(),
            "hstu_para_len": hstu_para_len,
            "elbo_spco": elbo.spco.to_string(),
            "elbo_catr": elbo_catr.to_string(),
            "elbo_para_len": elbo_para_len,
            "errors": 0
        })
    );
    Ok(())
}

fn run_probe_unmounted(args: &BenchArgs) -> Result<(), String> {
    let schema = SchemaPack::open(&args.schema).map_err(|e| format!("open schema: {e}"))?;
    let mut cat =
        CatalogueSource::new(&schema).map_err(|e| format!("CatalogueSource::new: {e}"))?;
    // Mount only ams6890_0001 (which owns /UAC1) and intentionally leave ams7000_0001 unmounted.
    let ams6890 = args.root.join("AvevaMarineSample/ams000/ams6890_0001");
    if ams6890.exists() {
        cat.mount(&ams6890)
            .map_err(|e| format!("mount ams6890: {e}"))?;
    }
    let from = RefNo::new(13245, 838807);
    let external_catr = RefNo::new(15192, 336437);
    let err_external = cat.element(from, "CATR", external_catr).unwrap_err();
    let unknown_db_ref = RefNo::new(9999, 1);
    let err_unknown = cat.element(from, "SPRE", unknown_db_ref).unwrap_err();
    println!(
        "{}",
        json!({
            "mode": "probe-unmounted",
            "mounted_dbnos": cat.mounts().iter().map(|m| m.dbno).collect::<Vec<_>>(),
            "unmounted_ams7000_debug": format!("{err_external:?}"),
            "unmounted_ams7000_display": err_external.to_string(),
            "unmounted_unknown_debug": format!("{err_unknown:?}"),
            "unmounted_unknown_display": err_unknown.to_string(),
        })
    );
    Ok(())
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let res = match args.mode {
        Mode::Eager => run_eager(&args),
        Mode::Lazy => run_lazy(&args),
        Mode::ProbeUnmounted => run_probe_unmounted(&args),
    };
    if let Err(e) = res {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
