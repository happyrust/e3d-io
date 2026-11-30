//! `dbboxlib/MBXCAT` (`0x1036CC5C`) and `cachegml/MBXGML` (`0x10342683`):
//! built-in `k = 0` world AABBs for `Branch_Member`s from catalogue `GMRE` /
//! `GMSE` primitives and `BEND` fallback geometry
//! (`docs/evidence/2026-11-30-spamap-branch-gmse-aabb.md`).
//!
//! Every primitive box routine mirrors `core.dll` `boxlib/MBX*`
//! (`0x55FAB78..0x55FE03C`) and `Core3D.dll` `dbboxlib/MBXCPR` (`0x10370AF4`) /
//! `MBXSXT` (`0x10376088`) / `MBXVER` (`0x10375CB8`) in `f64` arithmetic:
//!
//! - `MBXCAT` runs up to two passes over direct children of `GMSE`: pass 1
//!   visits only children with `OBST != 0`; if no child produces a box
//!   (`v9 == -1`), pass 2 rewinds (`DBEFOR`) and visits every child. If `v9`
//!   remains `-1` after pass 2, `MBXCAT` sets `*a5 = -1`, `MBXCOM` sets
//!   `*a12 = 0`, and `MPBXBR` falls back to `MBXPOI` at the member's world
//!   origin.
//! - Negative primitives (`NLCY`, `NSCY`, `NSBO`, `NSDS`, `NSCO`, `NLSN`,
//!   `NLPY`, `NSCT`, `NSRT`, `NSSL`, `NSSP`, `NSEX`, `NSRE`) that appear as
//!   direct children of `GMSE` take the same `MBXCPR` arms as their positive
//!   twins and union into the box via `MBXADD`; owned negative children beneath
//!   a positive primitive are never visited by `MBXCAT`.

use std::collections::HashMap;

use e3d_attlib::db1_hash;

use super::geometry::BranchGeometry;
use super::BranchGeometryError;
use crate::db_element::DbElement;
use crate::db_param_env::DesignHostParamEnv;
use crate::record::catalogue_eval::AttributeNumber;
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::spatial::aabb::{multiply, WorldFrame};
use crate::spatial::rules::{box_by_mbxbox, pyramid_by_corners, snout_by_end_circles};
use crate::spatial::SpatialState;

pub(crate) type AxisPose = ([f64; 3], [f64; 3]);
pub(crate) type PointPoseMap = HashMap<i32, AxisPose>;

struct TorusSolved {
    rot: [[f64; 3]; 3],
    centre: [f64; 3],
    radius: f64,
    sweep_rad: f64,
}
const RAD_PER_DEG_APARAM: f64 = 0.017_453_292_519_943_3;
const DEG_PER_RAD: f64 = f64::from_bits(0x404C_A5DC_1A63_C1F8);
const MAX_SLOPE_RAD: f64 = 1.483_529_864_195_18;
const VNORM_MIN_LEN: f64 = 1.0e-5;

/// Outcome of `dbboxlib/MBXCAT` (`0x1036CC5C`) on a `GMSE` child list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum MbxcatOutcome {
    /// At least one primitive produced a box (`*a5 = 0`, `*a12 = -1`).
    Box([f64; 6]),
    /// Both passes completed without any primitive producing a box (`*a5 = -1`,
    /// `*a12 = 0` → `MPBXBR` falls back to `MBXPOI` point box).
    Empty,
    /// A 2D structural profile primitive (`SREC` / `SANN` / `SPRO`) requires a
    /// caller-supplied box.
    NeedsCaller,
}

/// Outcome of `cachegml/MBXGML` (`0x10342683`) on a `BEND` whose `SCOM` has no
/// `GMRE`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum MbxgmlOutcome {
    /// Smooth `BEND` circular torus limits (`*a6 = 0`, `*a12 = -1`).
    Box([f64; 6]),
    /// `MBXGML` requires caller input (e.g. mitred `NCUTS > 0` or degenerate
    /// `RADI <= 0` / missing `LSTU`).
    NeedsCaller,
}

/// Evaluate `dbboxlib/MBXCAT` (`0x1036CC5C`) over `primitives` (the direct
/// children of `GMSE`) in `member_frame`.
pub(crate) fn evaluate_mbxcat(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    component: &DbElement,
    primitives: &[DbElement],
    env: &DesignHostParamEnv<'_>,
    member_frame: &WorldFrame,
) -> Result<MbxcatOutcome, BranchGeometryError> {
    if primitives.is_empty() {
        return Ok(MbxcatOutcome::Empty);
    }
    let mut acc: Option<[f64; 6]> = None;
    let mut saw_needs_caller = false;
    let mut pt_cache: Option<PointPoseMap> = None;

    for pass in [1u8, 2u8] {
        for prim in primitives {
            let obst = obst_value(prim);
            if pass == 1 && obst == 0 {
                continue;
            }
            match evaluate_mbxcpr(
                geo,
                state,
                member,
                component,
                prim,
                env,
                member_frame,
                &mut pt_cache,
            )? {
                PrimOutcome::Box(b) => mbxadd(&mut acc, b),
                PrimOutcome::Skip => {}
                PrimOutcome::NeedsCaller => saw_needs_caller = true,
            }
        }
        if acc.is_some() {
            break;
    }
    }

    if saw_needs_caller && acc.is_none() {
        return Ok(MbxcatOutcome::NeedsCaller);
    }
    Ok(match acc {
        Some(aabb) => MbxcatOutcome::Box(aabb),
        None => MbxcatOutcome::Empty,
    })
}

/// Evaluate `cachegml/MBXGML` (`0x10342683` → `GTGEOM` → `sub_107223D0` →
/// `sub_1072D8F0` → `GMQLIM`) for a `BEND` (`620516`) whose `SCOM` carries no
/// valid `GMRE`.
pub(crate) fn evaluate_mbxgml_bend(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    component: &DbElement,
    member_frame: &WorldFrame,
) -> Result<MbxgmlOutcome, BranchGeometryError> {
    let ncuts = match state.attr(member, db1_hash("NCUTS"))? {
        Some(DescriptorValue::Int(v)) => v,
        Some(DescriptorValue::Word { raw, .. }) => raw as i32,
        _ => 0,
    };
    if ncuts > 0 {
        return Ok(MbxgmlOutcome::NeedsCaller);
    }
    let radi = match state.attr(member, db1_hash("RADI"))? {
        Some(DescriptorValue::Real(v)) => v,
        _ => 0.0,
    };
    let angl = match state.attr(member, db1_hash("ANGL"))? {
        Some(DescriptorValue::Real(v)) => v,
        _ => 0.0,
    };
    if !radi.is_finite() || radi <= 0.0 || !angl.is_finite() || angl.abs() <= 1.0e-6 {
        return Ok(MbxgmlOutcome::NeedsCaller);
    }

    let Some(pa) = geo.local_end_point(state, member, component, "ARRI")? else {
        return Ok(MbxgmlOutcome::NeedsCaller);
    };
    let Some(pb) = geo.local_end_point(state, member, component, "LEAV")? else {
        return Ok(MbxgmlOutcome::NeedsCaller);
    };
    let Some(torus) = qtorus(pa, pb) else {
        return Ok(MbxgmlOutcome::NeedsCaller);
    };
    let Some(od_mm) = geo.member_tube_od(state, member)? else {
        return Ok(MbxgmlOutcome::NeedsCaller);
    };
    let pipe_radius = od_mm.abs() * 0.5;
    let r_in = (torus.radius - pipe_radius).max(0.01);
    let r_out = torus.radius + pipe_radius;
    let world = concat_frame(member_frame, torus.rot, torus.centre);
    let height = (r_out - r_in).max(0.5);
    Ok(MbxgmlOutcome::Box(mbxtor(
        &world,
        r_in,
        r_out,
        torus.sweep_rad * DEG_PER_RAD,
        height,
    )))
}

enum PrimOutcome {
    Box([f64; 6]),
    Skip,
    NeedsCaller,
}

fn obst_value(prim: &DbElement) -> i32 {
    match prim.attribute("OBST").ok().flatten() {
        Some(DescriptorValue::Int(v)) => v,
        Some(DescriptorValue::Word { raw, .. }) => raw as i32,
        _ => 0,
    }
}

/// `dbboxlib/MBXCPR` @ `0x10370AF4` (`pseudocode.n` = 55–287).
#[allow(clippy::too_many_arguments)]
fn evaluate_mbxcpr(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    component: &DbElement,
    prim: &DbElement,
    env: &DesignHostParamEnv<'_>,
    member_frame: &WorldFrame,
    pt_cache: &mut Option<PointPoseMap>,
) -> Result<PrimOutcome, BranchGeometryError> {
    let Ok(noun) = prim.element_type() else {
        return Ok(PrimOutcome::Skip);
    };
    match noun.as_str() {
        // LCYL (785955) / NLCY (1026041): pplib/QLCYLI (0x103C0374) -> ORIMAT -> MBXSNO (no 0.5 clamp)
        "LCYL" | "NLCY" => {
            let pbdi = yparam(geo, state, member, prim, "PBDI", env)?;
            let ptdi = yparam(geo, state, member, prim, "PTDI", env)?;
            let heig = (ptdi - pbdi).abs();
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let Some((origin, dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let mid = (ptdi + pbdi) * 0.5;
            let local_origin = [
                origin[0] + mid * u[0],
                origin[1] + mid * u[1],
                origin[2] + mid * u[2],
            ];
            let Some(local_rot) = orimat(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(snout_by_end_circles(
                &world,
                heig,
                [0.0, 0.0],
                pdia,
                pdia,
            )))
        }
        // SCYL (785962) / NSCY (1026230): pplib/QSCYLI (0x103BF3FC) -> ORIMAT -> MBXSNO (no 0.5 clamp)
        "SCYL" | "NSCY" => {
            let mut pdis = yparam(geo, state, member, prim, "PDIS", env)?;
            let mut phei = yparam(geo, state, member, prim, "PHEI", env)?;
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let Some((origin, mut dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            if phei <= 0.0 {
                hcheck(&mut phei, &mut dir);
                pdis = -pdis;
            }
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let shift = pdis + phei * 0.5;
            let local_origin = [
                origin[0] + shift * u[0],
                origin[1] + shift * u[1],
                origin[2] + shift * u[2],
            ];
            let Some(local_rot) = orimat(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(snout_by_end_circles(
                &world,
                phei,
                [0.0, 0.0],
                pdia,
                pdia,
            )))
        }
        // SBOX (1014841) / NSBO (828671): pplib/QSBOX (0x103BFCEC) -> clamp 0.5 -> MBXBOX
        "SBOX" | "NSBO" => {
            let pxle = clamp_half(yparam(geo, state, member, prim, "PXLE", env)?.abs());
            let pyle = clamp_half(yparam(geo, state, member, prim, "PYLE", env)?.abs());
            let pzle = clamp_half(yparam(geo, state, member, prim, "PZLE", env)?.abs());
            let px = yparam(geo, state, member, prim, "PX", env)?;
            let py = yparam(geo, state, member, prim, "PY", env)?;
            let pz = yparam(geo, state, member, prim, "PZ", env)?;
            let world = concat_frame(member_frame, IDENTITY_ROT, [px, py, pz]);
            Ok(PrimOutcome::Box(box_by_mbxbox(&world, [pxle, pyle, pzle])))
        }
        // SDSH (702883) / NSDS (908861): pplib/QSDISH (0x103C0CBC) -> clamp 0.5 -> ORIMAT -> MBXDSH
        "SDSH" | "NSDS" => {
            let mut pdis = yparam(geo, state, member, prim, "PDIS", env)?;
            let mut phei = yparam(geo, state, member, prim, "PHEI", env)?;
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let prad = yparam(geo, state, member, prim, "PRAD", env)?.abs();
            let Some((origin, mut dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            if phei <= 0.0 {
                hcheck(&mut phei, &mut dir);
                pdis = -pdis;
            }
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let local_origin = [
                origin[0] + pdis * u[0],
                origin[1] + pdis * u[1],
                origin[2] + pdis * u[2],
            ];
            let heig = clamp_half(phei);
            let diam = clamp_half(pdia);
            let Some(local_rot) = orimat(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(mbxdsh(&world, heig, diam, prad)))
        }
        // SCON (818038) / NSCO (829400): pplib/QSCONE (0x103BFE40) -> ORIMAT -> clamp 0.5 -> MBXSNO
        "SCON" | "NSCO" => {
            let mut pdis = yparam(geo, state, member, prim, "PDIS", env)?;
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let Some((origin, mut dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            hcheck(&mut pdis, &mut dir);
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let half = pdis * 0.5;
            let local_origin = [
                origin[0] + half * u[0],
                origin[1] + half * u[1],
                origin[2] + half * u[2],
            ];
            let Some(local_rot) = orimat(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let heig = clamp_half(pdis);
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(snout_by_end_circles(
                &world,
                heig,
                [0.0, 0.0],
                pdia,
                0.0,
            )))
        }
        // LSNO (837417) / NLSN (821192): pplib/QLSNOU (0x103BFFC4) -> clamp -> MBXSNO
        "LSNO" | "NLSN" => {
            let ptdi = yparam(geo, state, member, prim, "PTDI", env)?;
            let pbdi = yparam(geo, state, member, prim, "PBDI", env)?;
            let mut heig = ptdi - pbdi;
            let mut dtop = yparam(geo, state, member, prim, "PTDM", env)?.abs();
            let mut dbot = yparam(geo, state, member, prim, "PBDM", env)?.abs();
            let poff = yparam(geo, state, member, prim, "POFF", env)?;
            let Some((pa_origin, pa_dir)) =
                naxis(geo, state, member, component, prim, "PAAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some((_, mut pb_dir)) = naxis(geo, state, member, component, prim, "PBAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            if heig < 0.0 {
                hcheck(&mut heig, &mut pb_dir);
                std::mem::swap(&mut dtop, &mut dbot);
            }
            let (u0, u1, u2, deg) = orthog(pa_dir, pb_dir);
            if deg {
                return Ok(PrimOutcome::Skip);
            }
            let local_rot = cols_to_rot(u1, u2, u0);
            let shift = [poff * 0.5, 0.0, (ptdi + pbdi) * 0.5];
            let local_origin = travec(local_rot, pa_origin, shift);
            let heig = clamp_half(heig);
            let dtop = dtop.max(0.0);
            let dbot = dbot.max(0.0);
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(snout_by_end_circles(
                &world,
                heig,
                [poff, 0.0],
                dtop,
                dbot,
            )))
        }
        // LPYR (904404) / NLPY (1035518): pplib/QLPYRA (0x103C07B4) -> clamp 0.5 -> MBXPYR
        "LPYR" | "NLPY" => {
            let mut xtop = yparam(geo, state, member, prim, "PBTP", env)?.abs();
            let mut ytop = yparam(geo, state, member, prim, "PCTP", env)?.abs();
            let mut xbot = yparam(geo, state, member, prim, "PBBT", env)?.abs();
            let mut ybot = yparam(geo, state, member, prim, "PCBT", env)?.abs();
            let ptdi = yparam(geo, state, member, prim, "PTDI", env)?;
            let pbdi = yparam(geo, state, member, prim, "PBDI", env)?;
            let mut heig = ptdi - pbdi;
            let xoff = yparam(geo, state, member, prim, "PBOF", env)?;
            let mut yoff = yparam(geo, state, member, prim, "PCOF", env)?;
            let Some((pa_origin, pa_dir)) =
                naxis(geo, state, member, component, prim, "PAAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some((_, mut pb_dir)) = naxis(geo, state, member, component, prim, "PBAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            if heig <= 0.0 {
                hcheck(&mut heig, &mut pb_dir);
                std::mem::swap(&mut xtop, &mut xbot);
                std::mem::swap(&mut ytop, &mut ybot);
            }
            // QLPYRA calls NAXIS(PCAX, ..., a11) right after ORTHOG(&v16, a11),
            // overwriting ORTHOG's degenerate flag with PCAX's status (`0x103C07B4` n=57-59).
            let (u0, u1, u2, _) = orthog(pa_dir, pb_dir);
            let Some((_, pc_dir)) = naxis(geo, state, member, component, prim, "PCAX", env, pt_cache)? else {
                return Ok(PrimOutcome::Skip);
            };
            if dot(pc_dir, u2) < 0.0 {
                yoff = -yoff;
            }
            let local_rot = cols_to_rot(u1, u2, u0);
            let shift = [xoff * 0.5, yoff * 0.5, (ptdi + pbdi) * 0.5];
            let local_origin = travec(local_rot, pa_origin, shift);
            let heig = clamp_half(heig);
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(pyramid_by_corners(
                &world,
                [xtop, ytop],
                [xbot, ybot],
                heig,
                [xoff, yoff],
            )))
        }
        // SCTO (841366) / NSCT (927815) / SRTO (841771) / NSRT (938750):
        // pplib/QCTORU (0x103C0E84) / QRTORU (0x103C0FA0) -> MBXTOR (0x55FD2D8)
        "SCTO" | "NSCT" | "SRTO" | "NSRT" => {
            let Some(pa) = naxis(geo, state, member, component, prim, "PAAX", env, pt_cache)? else {
                return Ok(PrimOutcome::Skip);
            };
            let Some(pb) = naxis(geo, state, member, component, prim, "PBAX", env, pt_cache)? else {
                return Ok(PrimOutcome::Skip);
            };
            let Some(torus) = qtorus(pa, pb) else {
                return Ok(PrimOutcome::Skip);
            };
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs().max(0.0);
            let (r_in, r_out, heig) = if matches!(noun.as_str(), "SCTO" | "NSCT") {
                let r_in = torus.radius - pdia * 0.5;
                let r_out = torus.radius + pdia * 0.5;
                (r_in, r_out, clamp_half(r_out - r_in))
            } else {
                let phei = yparam(geo, state, member, prim, "PHEI", env)?.abs();
                let r_in = (torus.radius - pdia * 0.5).max(0.0);
                let r_out = torus.radius + pdia * 0.5;
                (r_in, r_out, clamp_half(phei))
            };
            let sweep_deg = torus.sweep_rad * DEG_PER_RAD;
            let world = concat_frame(member_frame, torus.rot, torus.centre);
            Ok(PrimOutcome::Box(mbxtor(&world, r_in, r_out, sweep_deg, heig)))
        }
        // SSLC (599770) / NSSL (782015): pplib/QSSLCY (0x103C0514) -> CSRTAX -> MBXSLC
        "SSLC" | "NSSL" => {
            let mut pdis = yparam(geo, state, member, prim, "PDIS", env)?;
            let mut phei = yparam(geo, state, member, prim, "PHEI", env)?;
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let mut angles = [
                aparam_rad(geo, state, member, prim, "PXTS", env)?,
                aparam_rad(geo, state, member, prim, "PYTS", env)?,
                aparam_rad(geo, state, member, prim, "PXBS", env)?,
                aparam_rad(geo, state, member, prim, "PYBS", env)?,
            ];
            let Some((origin, mut dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            if phei <= 0.0 {
                hcheck(&mut phei, &mut dir);
                pdis = -pdis;
                angles = angles.map(|a| -a);
            }
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let shift = pdis + phei * 0.5;
            let local_origin = [
                origin[0] + shift * u[0],
                origin[1] + shift * u[1],
                origin[2] + shift * u[2],
            ];
            let Some(local_rot) = csrtax_z(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let heig = clamp_half(phei);
            let diam = clamp_half(pdia);
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(mbxslc(&world, diam, heig, angles)))
        }
        // SSPH (701101) / NSSP (860747): pplib/QSSPHE (0x103C2480) -> ORIMAT -> MBXSPH (no 0.5 clamp)
        "SSPH" | "NSSP" => {
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs().max(0.0);
            let pdis = yparam(geo, state, member, prim, "PDIS", env)?;
            let Some((origin, dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some(u) = vnorm(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let local_origin = [
                origin[0] + pdis * u[0],
                origin[1] + pdis * u[1],
                origin[2] + pdis * u[2],
            ];
            let Some(local_rot) = orimat(u) else {
                return Ok(PrimOutcome::Skip);
            };
            let world = concat_frame(member_frame, local_rot, local_origin);
            Ok(PrimOutcome::Box(mbxsph(&world, pdia)))
        }
        // SEXT (942751) / NSEX (1008005): pplib/QSSEXT (0x103B7FCC) -> dbboxlib/MBXSXT (0x10376088)
        "SEXT" | "NSEX" => {
            let phei = yparam(geo, state, member, prim, "PHEI", env)?.abs();
            let Some((pa_origin, pa_dir)) =
                naxis(geo, state, member, component, prim, "PAAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some((_, pb_dir)) = naxis(geo, state, member, component, prim, "PBAX", env, pt_cache)? else {
                return Ok(PrimOutcome::Skip);
            };
            let (u0, u1, u2, deg) = orthog(pa_dir, pb_dir);
            if deg {
                return Ok(PrimOutcome::Skip);
            }
            let local_rot = cols_to_rot(u0, u1, u2);
            let raw = [
                yparam(geo, state, member, prim, "PX", env)?,
                yparam(geo, state, member, prim, "PY", env)?,
                yparam(geo, state, member, prim, "PZ", env)?,
            ];
            let local_origin = travec(local_rot, pa_origin, raw);
            let world = concat_frame(member_frame, local_rot, local_origin);
            mbxsxt_extrude(geo, state, member, prim, env, &world, phei)
        }
        // SREV (968617) / NSRE (643505): pplib/QSSREV (0x103B81CC) -> dbboxlib/MBXSXT (0x10376088)
        "SREV" | "NSRE" => {
            let raw_ang = yparam(geo, state, member, prim, "PANG", env)?;
            let pang = if raw_ang.abs() < 0.001 {
                360.0
            } else {
                raw_ang.clamp(-360.0, 360.0)
            };
            let Some((pa_origin, pa_dir)) =
                naxis(geo, state, member, component, prim, "PAAX", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some((_, pb_dir)) = naxis(geo, state, member, component, prim, "PBAX", env, pt_cache)? else {
                return Ok(PrimOutcome::Skip);
            };
            let (u0, u1, u2, deg) = orthog(pa_dir, pb_dir);
            if deg {
                return Ok(PrimOutcome::Skip);
            }
            let local_rot = cols_to_rot(u0, u1, u2);
            // QSSREV (`0x103B81CC` n=30-32): adds PX/PY/PZ directly to PAAX origin without rotating.
            let local_origin = [
                pa_origin[0] + yparam(geo, state, member, prim, "PX", env)?,
                pa_origin[1] + yparam(geo, state, member, prim, "PY", env)?,
                pa_origin[2] + yparam(geo, state, member, prim, "PZ", env)?,
            ];
            let world = concat_frame(member_frame, local_rot, local_origin);
            mbxsxt_revolve(geo, state, member, prim, env, &world, pang)
        }
        // BOXI (726491): pplib/QBOXI (0x103BF6D8) -> ORIMAT -> MBXBOX(PXLE, 1.0, PZLE)
        "BOXI" => {
            let pxle = yparam(geo, state, member, prim, "PXLE", env)?.abs();
            let pzle = yparam(geo, state, member, prim, "PZLE", env)?.abs();
            let Some((origin, dir)) = naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)?
            else {
                return Ok(PrimOutcome::Skip);
            };
            let Some(local_rot) = orimat(dir) else {
                return Ok(PrimOutcome::Skip);
            };
            let world = concat_frame(member_frame, local_rot, origin);
            Ok(PrimOutcome::Box(box_by_mbxbox(&world, [pxle, 1.0, pzle])))
        }
        // TUBE (631901): pplib/QTUBE (0x103BF5C0) -> ORIMAT -> MBXSNO(a2, 1.0, 0, 0, PDIA, PDIA)
        // Note: `MBXCPR` @ `0x10371BEF` passes `a2` (`member_frame` directly) to `MBXSNO`.
        "TUBE" => {
            let pdia = yparam(geo, state, member, prim, "PDIA", env)?.abs();
            let dir = match naxis(geo, state, member, component, prim, "PAXI", env, pt_cache)? {
                Some((_, d)) => d,
                None => [0.0, 0.0, 1.0],
            };
            if orimat(dir).is_none() {
                return Ok(PrimOutcome::Skip);
            }
            Ok(PrimOutcome::Box(snout_by_end_circles(
                member_frame,
                1.0,
                [0.0, 0.0],
                pdia,
                pdia,
            )))
        }
        // 2D structural profile primitives (`SREC` 594640, `SANN` 817255, `SPRO` 840259)
        "SREC" | "SANN" | "SPRO" => Ok(PrimOutcome::NeedsCaller),
        // Non-volumetric / curve-only primitives (`LINE`, `SLINE`, etc.) fall out at `LABEL_114`.
        _ => Ok(PrimOutcome::Skip),
    }
}

/// `dbboxlib/MBXSXT` (`0x10376088`) + `MBXVER` (`0x10375CB8`, mode `EXTR` = `900968`).
fn mbxsxt_extrude(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    prim: &DbElement,
    env: &DesignHostParamEnv<'_>,
    world: &WorldFrame,
    phei: f64,
) -> Result<PrimOutcome, BranchGeometryError> {
    let mut acc: Option<[f64; 6]> = None;
    for [px, py] in sloo_vertices(geo, state, member, prim, env)? {
        mbxpoi(world, [px, py, 0.0], &mut acc);
        mbxpoi(world, [px, py, phei], &mut acc);
    }
    Ok(match acc {
        Some(b) => PrimOutcome::Box(b),
        None => PrimOutcome::Skip,
    })
}

/// `dbboxlib/MBXSXT` (`0x10376088`) + `MBXVER` (`0x10375CB8`, mode `REVO` = `842877`).
fn mbxsxt_revolve(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    prim: &DbElement,
    env: &DesignHostParamEnv<'_>,
    world: &WorldFrame,
    pang_deg: f64,
) -> Result<PrimOutcome, BranchGeometryError> {
    let mut acc: Option<[f64; 6]> = None;
    let rad = pang_deg / DEG_PER_RAD;
    let (s, c) = (rad.sin(), rad.cos());
    for [px, py] in sloo_vertices(geo, state, member, prim, env)? {
        mbxpoi(world, [px, py, 0.0], &mut acc);
        mbxpoi(world, [px, py * c, py * s], &mut acc);
        if pang_deg > 90.0 || pang_deg < -270.0 {
            mbxpoi(world, [px, 0.0, py], &mut acc);
        }
        if pang_deg > 180.0 || pang_deg < -180.0 {
            mbxpoi(world, [px, -py, 0.0], &mut acc);
        }
        if pang_deg > 270.0 || pang_deg < -90.0 {
            mbxpoi(world, [px, 0.0, -py], &mut acc);
        }
    }
    Ok(match acc {
        Some(b) => PrimOutcome::Box(b),
        None => PrimOutcome::Skip,
    })
}

fn sloo_vertices(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    prim: &DbElement,
    env: &DesignHostParamEnv<'_>,
) -> Result<Vec<[f64; 2]>, BranchGeometryError> {
    let mut out = Vec::new();
    let loops = prim.members().map_err(|e| BranchGeometryError::Unevaluable {
        at: prim.refno(),
        attr: "members".to_string(),
        text: e.to_string(),
    })?;
    for lp in loops {
        let Ok(lp_noun) = lp.element_type() else { continue };
        if lp_noun != "SLOO" {
            continue;
        }
        let verts = lp.members().map_err(|e| BranchGeometryError::Unevaluable {
            at: lp.refno(),
            attr: "members".to_string(),
            text: e.to_string(),
        })?;
        for v in verts {
            let Ok(v_noun) = v.element_type() else { continue };
            if v_noun == "SVER" || v_noun == "SPVE" {
                let px = yparam(geo, state, member, &v, "PX", env)?;
                let py = yparam(geo, state, member, &v, "PY", env)?;
                out.push([px, py]);
            }
        }
    }
    Ok(out)
}

// --- Attribute & Axis Readers --------------------------------------------------------

fn yparam(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    el: &DbElement,
    attr: &'static str,
    env: &DesignHostParamEnv<'_>,
) -> Result<f64, BranchGeometryError> {
    let val = match el.get_number(attr, env) {
        Ok(AttributeNumber::Stored(v)) | Ok(AttributeNumber::Evaluated { value: v, .. }) => v,
        Ok(AttributeNumber::Unset) => 0.0,
        Ok(AttributeNumber::NotNumeric) => {
            let is_zero = matches!(
                el.attribute(attr),
                Ok(Some(DescriptorValue::RawWords(w))) if !w.is_empty() && w.iter().all(|&x| x == 0)
            );
            if is_zero {
                0.0
            } else {
                return Err(BranchGeometryError::Unevaluable {
                    at: el.refno(),
                    attr: attr.to_string(),
                    text: "not a number".to_string(),
                });
            }
        }
        // `pplib/YPARUN` (`0x103C453C` n=85-91, 109-119): an expression that
        // fails `EXFAST` and `EXEVRD` (e.g. `SIN(ATTRIB DESP[1])` when `DESP` is
        // unset on the design element) logs a warning and returns `0.0`.
        Ok(AttributeNumber::Unresolved { .. }) => 0.0,
        Err(e) => {
            return Err(BranchGeometryError::Unevaluable {
                at: el.refno(),
                attr: attr.to_string(),
                text: e.to_string(),
            });
        }
    };
    geo.check_pod_catalogue_reach(state, member, env)?;
    Ok(val)
}

fn aparam_rad(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    el: &DbElement,
    attr: &'static str,
    env: &DesignHostParamEnv<'_>,
) -> Result<f64, BranchGeometryError> {
    Ok(yparam(geo, state, member, el, attr, env)? * RAD_PER_DEG_APARAM)
}

#[allow(clippy::too_many_arguments)]
fn naxis(
    geo: &BranchGeometry<'_>,
    state: &dyn SpatialState,
    member: RefNo,
    component: &DbElement,
    el: &DbElement,
    attr: &'static str,
    env: &DesignHostParamEnv<'_>,
    pt_cache: &mut Option<PointPoseMap>,
) -> Result<Option<AxisPose>, BranchGeometryError> {
    let res = geo.gmse_axis_cached(member, component, el, attr, env, pt_cache);
    geo.check_pod_catalogue_reach(state, member, env)?;
    match res {
        Ok(pair) => Ok(Some(pair)),
        Err(err @ BranchGeometryError::Catalogue(_)) => Err(err),
        Err(_) => Ok(None),
    }
}

// --- `core.dll` `mathlib` & `boxlib` -------------------------------------------------

const IDENTITY_ROT: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

#[inline]
fn clamp_half(v: f64) -> f64 {
    if v < 0.5 { 0.5 } else { v }
}

/// `pplib/HCHECK` @ `0x103C56B4`.
#[inline]
fn hcheck(val: &mut f64, dir: &mut [f64; 3]) {
    if *val <= 0.0 {
        *val = -*val;
        dir[0] = -dir[0];
        dir[1] = -dir[1];
        dir[2] = -dir[2];
    }
}

#[inline]
fn vnorm(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < VNORM_MIN_LEN {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

#[inline]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cols_to_rot(c0: [f64; 3], c1: [f64; 3], c2: [f64; 3]) -> [[f64; 3]; 3] {
    [
        [c0[0], c1[0], c2[0]],
        [c0[1], c1[1], c2[1]],
        [c0[2], c1[2], c2[2]],
    ]
}

#[inline]
fn travec(rot: [[f64; 3]; 3], origin: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    [
        rot[0][0] * v[0] + rot[0][1] * v[1] + rot[0][2] * v[2] + origin[0],
        rot[1][0] * v[0] + rot[1][1] * v[1] + rot[1][2] * v[2] + origin[1],
        rot[2][0] * v[0] + rot[2][1] * v[1] + rot[2][2] * v[2] + origin[2],
    ]
}

#[inline]
fn concat_frame(parent: &WorldFrame, local_rot: [[f64; 3]; 3], local_origin: [f64; 3]) -> WorldFrame {
    WorldFrame {
        rotation: multiply(&parent.rotation, &local_rot),
        origin_mm: parent.point(local_origin),
    }
}

/// `mathlib/ORIMAT` @ `0x526D674`.
fn orimat(dir: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let z = vnorm(dir)?;
    let units = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let x = units.into_iter().find_map(|e| vnorm(cross(z, e)))?;
    let y = cross(z, x);
    Some(cols_to_rot(x, y, z))
}

/// `mathlib/CSRTAX` @ `0x560AD30` with `*a4 = 3`.
fn csrtax_z(dir: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let z = vnorm(dir)?;
    let d = z[2];
    if (d.abs() - 1.0).abs() >= 1.0e-5 {
        let x = vnorm(cross(z, [0.0, 0.0, 1.0]))?;
        let y = vnorm(cross(z, x))?;
        Some(cols_to_rot(x, y, z))
    } else if d < 0.0 {
        Some(cols_to_rot([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], z))
    } else {
        Some(cols_to_rot([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], z))
    }
}

/// `mathlib/ORTHOG` @ `0x526B878`: returns `(u0, u1, u2, had_fallback)` where
/// `u0` is normalized `first`, `u2` is `norm(u0 × second)`, and `u1 = u2 × u0`.
fn orthog(first: [f64; 3], second: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3], bool) {
    let mut fallback = false;
    let u0 = match vnorm(first) {
        Some(u) => u,
        None => {
            fallback = true;
            [1.0, 0.0, 0.0]
        }
    };
    let u1_in = match vnorm(second) {
        Some(u) => u,
        None => {
            fallback = true;
            [0.0, 1.0, 0.0]
        }
    };
    let u2 = match vnorm(cross(u0, u1_in)) {
        Some(u) => u,
        None => {
            fallback = true;
            vnorm(cross(u0, [0.0, 1.0, 0.0]))
                .or_else(|| vnorm(cross(u0, [1.0, 0.0, 0.0])))
                .unwrap_or([0.0, 1.0, 0.0])
        }
    };
    let u1 = cross(u2, u0);
    (u0, u1, u2, fallback)
}

/// `pplib/QTORUS` @ `0x103C5960`.
fn qtorus(pa: AxisPose, pb: AxisPose) -> Option<TorusSolved> {
    let (pa_pos, pa_dir_in) = pa;
    let (pb_pos, pb_dir_in) = pb;
    let pa_dir = vnorm(pa_dir_in)?;
    let pb_dir = vnorm(pb_dir_in)?;
    let col_y = [-pb_dir[0], -pb_dir[1], -pb_dir[2]];
    let c = dot(pa_dir, col_y);
    if c.abs() > 0.999_99 {
        let delta = [
            pb_pos[0] - pa_pos[0],
            pb_pos[1] - pa_pos[1],
            pb_pos[2] - pa_pos[2],
        ];
        // `QTORUS` (`0x103C5960` n=46-57): calls `VNORM(a2, &local_err)` without
        // propagating `local_err` to `*a6`; a zero `delta` leaves `col_x = 0`,
        // passes `|VDOT| <= 1e-5`, and yields a zero-radius torus at `pa_pos`.
        let col_x = vnorm(delta).unwrap_or(delta);
        if dot(col_x, col_y).abs() > 1.0e-5 {
            return None;
        }
        let col_z = cross(col_x, col_y);
        let centre = [
            (pa_pos[0] + pb_pos[0]) * 0.5,
            (pa_pos[1] + pb_pos[1]) * 0.5,
            (pa_pos[2] + pb_pos[2]) * 0.5,
        ];
        let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        let sweep_rad = if c > 0.0 {
            0.0
        } else {
            std::f64::consts::PI
        };
        Some(TorusSolved {
            rot: cols_to_rot(col_x, col_y, col_z),
            centre,
            radius: len * 0.5,
            sweep_rad,
        })
    } else {
        let col_z = vnorm(cross(pa_dir, pb_dir))?;
        let col_x = cross(col_y, col_z);
        let s = (1.0 - c * c).max(0.0).sqrt();
        let sweep_rad = s.atan2(c);
        let diff = [
            pa_pos[0] - pb_pos[0],
            pa_pos[1] - pb_pos[1],
            pa_pos[2] - pb_pos[2],
        ];
        let radius = (dot(diff, col_y) / s).abs();
        let centre = [
            pb_pos[0] - radius * col_x[0],
            pb_pos[1] - radius * col_x[1],
            pb_pos[2] - radius * col_x[2],
        ];
        Some(TorusSolved {
            rot: cols_to_rot(col_x, col_y, col_z),
            centre,
            radius,
            sweep_rad,
        })
    }
}

/// `boxlib/MBXADD` @ `0x55FAB78`.
#[inline]
fn mbxadd(acc: &mut Option<[f64; 6]>, b: [f64; 6]) {
    match acc {
        None => *acc = Some(b),
        Some(a) => {
            for i in 0..3 {
                if b[i] < a[i] {
                    a[i] = b[i];
                }
                if b[i + 3] > a[i + 3] {
                    a[i + 3] = b[i + 3];
                }
            }
        }
    }
}

/// `boxlib/MBXPOI` @ `0x55FB7B4`.
#[inline]
fn mbxpoi(frame: &WorldFrame, local: [f64; 3], acc: &mut Option<[f64; 6]>) {
    let p = frame.point(local);
    mbxadd(acc, [p[0], p[1], p[2], p[0], p[1], p[2]]);
}

/// `boxlib/MBXCIR` @ `0x55FB004`.
fn mbxcir(frame: &WorldFrame, radius: f64, acc: &mut Option<[f64; 6]>) {
    let mut b = [0.0; 6];
    for i in 0..3 {
        let z_i = frame.rotation[i][2];
        let sq = 1.0 - z_i * z_i;
        let reach = if sq >= 0.0 { radius * sq.sqrt() } else { 0.0 };
        b[i] = frame.origin_mm[i] - reach;
        b[i + 3] = frame.origin_mm[i] + reach;
    }
    mbxadd(acc, b);
}

/// `boxlib/MBXDSH` @ `0x55FB1F8`.
fn mbxdsh(frame: &WorldFrame, heig: f64, diam: f64, prad: f64) -> [f64; 6] {
    let mut acc: Option<[f64; 6]> = None;
    mbxcir(frame, diam * 0.5, &mut acc);
    if heig > 0.0 && diam > 0.0 {
        let r2 = 0.25 * (diam * diam);
        let h2 = heig * heig;
        if prad <= 0.0 {
            let big_r = (r2 + h2) * 0.5 / heig;
            for i in 0..3 {
                let [vx, vy, vz] = frame.rotation[i];
                if heig > big_r * (1.0 - vz) {
                    mbxpoi(
                        frame,
                        [big_r * vx, big_r * vy, big_r * vz + heig - big_r],
                        &mut acc,
                    );
                }
                if heig > big_r * (vz + 1.0) {
                    mbxpoi(
                        frame,
                        [-(big_r * vx), -(big_r * vy), heig - big_r * vz - big_r],
                        &mut acc,
                    );
                }
            }
        } else if let Some(aabb) = acc.as_mut() {
            for i in 0..3 {
                let [rx, ry, rz] = frame.rotation[i];
                let reach = ((rx * rx + ry * ry) * r2 + rz * rz * h2).sqrt();
                if rz < 0.0 {
                    aabb[i] = frame.origin_mm[i] - reach;
                } else {
                    aabb[i + 3] = frame.origin_mm[i] + reach;
                }
            }
        }
    }
    acc.expect("mbxcir seeds acc")
}

/// `boxlib/MBXSEC` @ `0x55FE03C`.
fn mbxsec(
    frame: &WorldFrame,
    deg: f64,
    r_in: f64,
    r_out: f64,
    heig: f64,
    acc: &mut Option<[f64; 6]>,
) {
    let rad = deg / DEG_PER_RAD;
    let (s, c) = (rad.sin(), rad.cos());
    let h = heig * 0.5;
    mbxpoi(frame, [r_out * c, r_out * s, h], acc);
    mbxpoi(frame, [r_out * c, r_out * s, -h], acc);
    mbxpoi(frame, [r_in * c, r_in * s, h], acc);
    mbxpoi(frame, [r_in * c, r_in * s, -h], acc);
}

/// `boxlib/MBXTOR` @ `0x55FD2D8`.
fn mbxtor(frame: &WorldFrame, r_in: f64, r_out: f64, angle_deg: f64, heig: f64) -> [f64; 6] {
    let mut acc: Option<[f64; 6]> = None;
    let sweep = angle_deg.abs();
    mbxsec(frame, 0.0, r_in, r_out, heig, &mut acc);
    mbxsec(frame, sweep, r_in, r_out, heig, &mut acc);
    for i in 0..3 {
        let [x, y, _] = frame.rotation[i];
        if x.abs() >= 0.001 || y.abs() >= 0.001 {
            let mut deg = y.atan2(x) * DEG_PER_RAD;
            if deg < 0.0 {
                deg += 360.0;
            }
            if deg > 180.0 {
                deg -= 180.0;
            }
            if sweep > deg + 0.5 && deg > 0.5 {
                mbxsec(frame, deg, r_in, r_out, heig, &mut acc);
            }
        }
    }
    acc.expect("mbxsec at 0 seeds acc")
}

/// `boxlib/MBXELL` @ `0x55FDD68`.
fn mbxell(
    frame: &WorldFrame,
    centre: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    acc: &mut Option<[f64; 6]>,
) {
    let c_w = frame.point(centre);
    let mut b = [0.0; 6];
    for i in 0..3 {
        let row = frame.rotation[i];
        let u_i = row[0] * u[0] + row[1] * u[1] + row[2] * u[2];
        let v_i = row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
        let reach = (u_i * u_i + v_i * v_i).sqrt();
        b[i] = c_w[i] - reach;
        b[i + 3] = c_w[i] + reach;
    }
    mbxadd(acc, b);
}

/// `boxlib/MBXSLC` @ `0x55FC5D4`.
fn mbxslc(frame: &WorldFrame, diam: f64, heig: f64, angles_rad: [f64; 4]) -> [f64; 6] {
    let half_h = 0.5 * heig;
    let radius = 0.5 * diam;
    let mut acc: Option<[f64; 6]> = None;

    let px_t = angles_rad[0].clamp(-MAX_SLOPE_RAD, MAX_SLOPE_RAD);
    let py_t = angles_rad[1].clamp(-MAX_SLOPE_RAD, MAX_SLOPE_RAD);
    mbxell(
        frame,
        [0.0, 0.0, half_h],
        [radius, 0.0, radius * px_t.tan()],
        [0.0, radius, radius * py_t.tan()],
        &mut acc,
    );

    let px_b = angles_rad[2].clamp(-MAX_SLOPE_RAD, MAX_SLOPE_RAD);
    let py_b = angles_rad[3].clamp(-MAX_SLOPE_RAD, MAX_SLOPE_RAD);
    mbxell(
        frame,
        [0.0, 0.0, -half_h],
        [radius, 0.0, radius * px_b.tan()],
        [0.0, radius, radius * py_b.tan()],
        &mut acc,
    );

    acc.expect("top mbxell seeds acc")
}

/// `boxlib/MBXSPH` @ `0x55FCC40`.
fn mbxsph(frame: &WorldFrame, diam: f64) -> [f64; 6] {
    let r = (diam * 0.5).abs();
    [
        frame.origin_mm[0] - r,
        frame.origin_mm[1] - r,
        frame.origin_mm[2] - r,
        frame.origin_mm[0] + r,
        frame.origin_mm[1] + r,
        frame.origin_mm[2] + r,
    ]
}
