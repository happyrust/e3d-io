//! Core3D `dbboxlib/MBXCAT` (`0x1036CC5C`) and `dbboxlib/MBXCPR` (`0x10370AF4`):
//! analytical world-space bounding boxes for catalogue geometry sets
//! (`SCOM -> GMRE -> GMSE` primitives) matching Core3D / Core.dll word for word.

use crate::db_element::DbElement;
use crate::db_param_env::DesignHostParamEnv;
use crate::record::catalogue_eval::AttributeNumber;
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::spatial::aabb::{
    self, cross, dot, merge_aabb, merge_point, snout_aabb as mbxsno, vec_add_scaled as add_scaled,
    vec_len, WorldFrame, IDENTITY,
};
use crate::spatial::rules::{box_by_mbxbox, pyramid_by_corners};
use crate::spatial::SpatialState;

use super::geometry::BranchGeometry;
use super::BranchGeometryError;

/// `180 / pi` as Core3D stores it (`0x404CA5DC1A63C1F8`).
const RAD_TO_DEG: f64 = f64::from_bits(0x404C_A5DC_1A63_C1F8);

/// Result of running Core3D `dbboxlib/MBXCAT` (`0x1036CC5C`) on one member's
/// `GMSE` geometry set (and `BEND` fallback).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CatalogueBoxResult {
    /// Whether `MBXCOM` produced a valid catalogue / cached GML geometry box.
    pub has_catalogue_box: bool,
    /// World AABB in millimetres when at least one primitive produced a box;
    /// `None` when the geometry set produced no valid box (triggers `MBXPOI`
    /// fallback in `MPBXBR`).
    pub aabb_mm: Option<[f64; 6]>,
    /// Three-bit `Spatial_Flags` (`bit0`: `OBST == 1`, `bit1`: `OBST == 2`,
    /// `bit2`: `GTGINS` insulation active and `(bit0 || bit1)`).
    pub flags: u32,
}

impl<'r> BranchGeometry<'r> {
    /// Evaluate `dbboxlib/MBXCAT` (`0x1036CC5C`) for `member` against its
    /// resolved `scom` and `gmse` primitives in `member_frame`.
    pub(crate) fn mbxcat_box(
        &self,
        state: &dyn SpatialState,
        member: RefNo,
        scom: &DbElement,
        primitives: &[DbElement],
        member_frame: &WorldFrame,
        has_ispe: bool,
    ) -> Result<CatalogueBoxResult, BranchGeometryError> {
        let env = self.param_env(state, member, scom);
        let env_bare = has_ispe.then(|| self.param_env(state, member, scom).without_insulation());

        let mut bit0 = false;
        let mut bit1 = false;
        let mut ins_used = false;
        let mut acc: Option<[f64; 6]> = None;

        // Pass 1 (`var_28 == 1`): read `OBST` on every primitive for flags, and
        // box only `OBST != 0` primitives (`0x1036CD7B..0x1036CDB8`).
        for prim in primitives {
            let obst = read_obst(prim);
            if obst == 1 {
                bit0 = true;
            } else if obst == 2 {
                bit1 = true;
            }
            if obst == 0 {
                continue;
            }
            if let Some(bx) = self.mbxcpr_primitive(member, scom, prim, member_frame, &env)? {
                if has_ispe && !ins_used {
                    if let Some(bare) = env_bare.as_ref() {
                        ins_used = primitive_uses_insulation(prim, &env, bare);
                    }
                }
                merge_aabb(&mut acc, bx);
            }
        }

        // Pass 2 (`var_28 == 2`): if pass 1 left the box empty (`var_24 & 1`),
        // rewind (`DBEFOR`) and include `OBST == 0` primitives (`0x1036CDD1..0x1036CDEC`).
        if acc.is_none() {
            for prim in primitives {
                if let Some(bx) = self.mbxcpr_primitive(member, scom, prim, member_frame, &env)? {
                    if has_ispe && !ins_used {
                        if let Some(bare) = env_bare.as_ref() {
                            ins_used = primitive_uses_insulation(prim, &env, bare);
                        }
                    }
                    merge_aabb(&mut acc, bx);
                }
            }
        }

        let bit2 = ins_used && (bit0 || bit1);
        let flags = u32::from(bit0) | (u32::from(bit1) << 1) | (u32::from(bit2) << 2);
        Ok(CatalogueBoxResult {
            has_catalogue_box: acc.is_some(),
            aabb_mm: acc,
            flags,
        })
    }

    /// `dbboxlib/MBXCPR` (`0x10370AF4`): box a single `GMSE` primitive into
    /// world coordinates, returning `None` if the primitive noun is non-boxable
    /// (e.g. `LINE`, `SDIS`) or its query routine returns an error (`v6 != 0`).
    fn mbxcpr_primitive(
        &self,
        member: RefNo,
        scom: &DbElement,
        prim: &DbElement,
        member_frame: &WorldFrame,
        env: &DesignHostParamEnv<'_>,
    ) -> Result<Option<[f64; 6]>, BranchGeometryError> {
        let Ok(noun) = prim.element_type() else {
            return Ok(None);
        };
        match noun.as_str() {
            // QLCYLI (0x103C0374) -> ORIMAT -> MBXSNO
            "LCYL" | "NLCY" => {
                let pbdi = yparam(prim, "PBDI", env);
                let ptdi = yparam(prim, "PTDI", env);
                let heig = (ptdi - pbdi).abs();
                let diam = yparam(prim, "PDIA", env).abs();
                let Some((org, dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let shift = (ptdi + pbdi) * 0.5;
                let centre = add_scaled(org, dir, shift);
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxsno(&world, heig, [0.0, 0.0], diam, diam)))
            }
            // QSCYLI (0x103BF3FC) -> ORIMAT -> MBXSNO
            "SCYL" | "NSCY" => {
                let mut pdis = yparam(prim, "PDIS", env);
                let mut heig = yparam(prim, "PHEI", env);
                let diam = yparam(prim, "PDIA", env).abs();
                let Some((org, mut dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                if heig <= 0.0 {
                    hcheck(&mut heig, &mut dir);
                    pdis = -pdis;
                }
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let shift = pdis + heig * 0.5;
                let centre = add_scaled(org, dir, shift);
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxsno(&world, heig, [0.0, 0.0], diam, diam)))
            }
            // QSBOX (0x103BFCEC) -> clamp 0.5 -> MBXBOX
            "SBOX" | "NSBO" => {
                let x = yparam(prim, "PXLE", env).abs().max(0.5);
                let y = yparam(prim, "PYLE", env).abs().max(0.5);
                let z = yparam(prim, "PZLE", env).abs().max(0.5);
                let org = [
                    yparam(prim, "PX", env),
                    yparam(prim, "PY", env),
                    yparam(prim, "PZ", env),
                ];
                let world = member_frame.then(org, IDENTITY);
                Ok(Some(box_by_mbxbox(&world, [x, y, z])))
            }
            // QSDISH (0x103C0CBC) -> clamp 0.5 -> ORIMAT -> MBXDSH
            "SDSH" | "NSDS" => {
                let mut pdis = yparam(prim, "PDIS", env);
                let mut heig = yparam(prim, "PHEI", env);
                let diam = yparam(prim, "PDIA", env).abs();
                let prad = yparam(prim, "PRAD", env).abs();
                let Some((org, mut dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                if heig <= 0.0 {
                    hcheck(&mut heig, &mut dir);
                    pdis = -pdis;
                }
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let base = add_scaled(org, dir, pdis);
                let heig = heig.max(0.5);
                let diam = diam.max(0.5);
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(base, rot);
                Ok(Some(mbxdsh(&world, heig, diam, prad)))
            }
            // QSCONE (0x103BFE40) -> clamp heig 0.5 -> ORIMAT -> MBXSNO(heig, 0, 0, diam, 0)
            "SCON" | "NSCO" => {
                let mut pdis = yparam(prim, "PDIS", env);
                let diam = yparam(prim, "PDIA", env).abs();
                let Some((org, mut dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                hcheck(&mut pdis, &mut dir);
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let centre = add_scaled(org, dir, pdis * 0.5);
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let heig = pdis.max(0.5);
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxsno(&world, heig, [0.0, 0.0], diam, 0.0)))
            }
            // QLSNOU (0x103BFFC4) -> clamp heig 0.5, d >= 0 -> MBXSNO
            "LSNO" | "NLSN" => {
                let ptdi = yparam(prim, "PTDI", env);
                let pbdi = yparam(prim, "PBDI", env);
                let mut heig = ptdi - pbdi;
                let mut ptdm = yparam(prim, "PTDM", env).abs();
                let mut pbdm = yparam(prim, "PBDM", env).abs();
                let poff = yparam(prim, "POFF", env);
                let Some((a_org, a_dir)) = self.try_naxis(member, scom, prim, "PAAX", env) else {
                    return Ok(None);
                };
                let Some((_, mut b_dir)) = self.try_naxis(member, scom, prim, "PBAX", env) else {
                    return Ok(None);
                };
                if heig < 0.0 {
                    hcheck(&mut heig, &mut b_dir);
                    std::mem::swap(&mut ptdm, &mut pbdm);
                }
                let (v13, v14, v15, ok) = orthog(a_dir, b_dir);
                if !ok {
                    return Ok(None);
                }
                // QLSNOU copies col0 = v14, col1 = v15, col2 = v13.
                let rot = columns_to_matrix(v14, v15, v13);
                let local_frame = WorldFrame {
                    rotation: rot,
                    origin_mm: a_org,
                };
                let centre = local_frame.point([poff * 0.5, 0.0, (ptdi + pbdi) * 0.5]);
                let heig = heig.max(0.5);
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxsno(
                    &world,
                    heig,
                    [poff, 0.0],
                    ptdm.max(0.0),
                    pbdm.max(0.0),
                )))
            }
            // QLPYRA (0x103C07B4) -> clamp heig 0.5 -> MBXPYR
            "LPYR" | "NLPY" => {
                let mut pbtp = yparam(prim, "PBTP", env).abs();
                let mut pctp = yparam(prim, "PCTP", env).abs();
                let mut pbbt = yparam(prim, "PBBT", env).abs();
                let mut pcbt = yparam(prim, "PCBT", env).abs();
                let ptdi = yparam(prim, "PTDI", env);
                let pbdi = yparam(prim, "PBDI", env);
                let mut heig = ptdi - pbdi;
                let pbof = yparam(prim, "PBOF", env);
                let mut pcof = yparam(prim, "PCOF", env);
                let Some((a_org, a_dir)) = self.try_naxis(member, scom, prim, "PAAX", env) else {
                    return Ok(None);
                };
                let Some((_, mut b_dir)) = self.try_naxis(member, scom, prim, "PBAX", env) else {
                    return Ok(None);
                };
                if heig <= 0.0 {
                    hcheck(&mut heig, &mut b_dir);
                    std::mem::swap(&mut pbtp, &mut pbbt);
                    std::mem::swap(&mut pctp, &mut pcbt);
                }
                let (v16, v17, v18, _orthog_ok) = orthog(a_dir, b_dir);
                // Core3D `pplib/QLPYRA` (`0x103C07B4` n = 57–59) calls `ORTHOG`
                // and immediately overwrites `*a11` with `NAXIS(PCAX)`, so a
                // fallback frame from parallel `PAAX`/`PBAX` still boxes the
                // pyramid when `PCAX` resolves (e.g. `ams7999` HELE 24383/72901).
                let Some((_, c_dir)) = self.try_naxis(member, scom, prim, "PCAX", env) else {
                    return Ok(None);
                };
                if dot(c_dir, v18) < 0.0 {
                    pcof = -pcof;
                }
                let rot = columns_to_matrix(v17, v18, v16);
                let local_frame = WorldFrame {
                    rotation: rot,
                    origin_mm: a_org,
                };
                let centre = local_frame.point([pbof * 0.5, pcof * 0.5, (ptdi + pbdi) * 0.5]);
                let heig = heig.max(0.5);
                let world = member_frame.then(centre, rot);
                Ok(Some(pyramid_by_corners(
                    &world,
                    [pbtp, pctp],
                    [pbbt, pcbt],
                    heig,
                    [pbof, pcof],
                )))
            }
            // QCTORU (0x103C0E84) -> MBXTOR
            "SCTO" | "NSCT" => {
                let Some(t) = self.qtorus(member, scom, prim, env) else {
                    return Ok(None);
                };
                let pdia = yparam(prim, "PDIA", env).abs();
                let r_in = t.radius - pdia * 0.5;
                let r_out = t.radius + pdia * 0.5;
                let heig = (r_out - r_in).max(0.5);
                let angle_deg = (t.sweep_rad * RAD_TO_DEG).abs();
                let world = member_frame.then(t.origin, t.rotation);
                Ok(Some(mbxtor(&world, r_in, r_out, angle_deg, heig)))
            }
            // QRTORU (0x103C0FA0) -> MBXTOR
            "SRTO" | "NSRT" => {
                let Some(t) = self.qtorus(member, scom, prim, env) else {
                    return Ok(None);
                };
                let pdia = yparam(prim, "PDIA", env).abs();
                let heig = yparam(prim, "PHEI", env).abs().max(0.5);
                let r_in = (t.radius - pdia * 0.5).max(0.0);
                let r_out = t.radius + pdia * 0.5;
                let angle_deg = (t.sweep_rad * RAD_TO_DEG).abs();
                let world = member_frame.then(t.origin, t.rotation);
                Ok(Some(mbxtor(&world, r_in, r_out, angle_deg, heig)))
            }
            // SSLC (599770) / NSSL (782015): QSSLCY (0x103C0514) -> CSRTAX(3)
            // (0x560AD30) -> PHEI, PDIA at least 0.5 -> MBXSLC (0x55FC5D4)
            "SSLC" | "NSSL" => {
                let mut pdis = yparam(prim, "PDIS", env);
                let mut heig = yparam(prim, "PHEI", env);
                let diam = yparam(prim, "PDIA", env).abs();
                let mut slopes = ["PXTS", "PYTS", "PXBS", "PYBS"].map(|name| yparam(prim, name, env) * APARAM_RAD_PER_DEG);
                let Some((org, mut dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                if heig <= 0.0 {
                    hcheck(&mut heig, &mut dir);
                    pdis = -pdis;
                    slopes = slopes.map(|slope| -slope);
                }
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let centre = add_scaled(org, dir, pdis + heig * 0.5);
                let Some(rot) = csrtax_z(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxslc(&world, diam.max(0.5), heig.max(0.5), slopes)))
            }
            // QSSPHE (0x103C2480) -> ORIMAT -> MBXSPH
            "SSPH" | "NSSP" => {
                let diam = yparam(prim, "PDIA", env).abs();
                let pdis = yparam(prim, "PDIS", env);
                let Some((org, dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                let Some(dir) = normalize(dir) else {
                    return Ok(None);
                };
                let centre = add_scaled(org, dir, pdis);
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(centre, rot);
                Ok(Some(mbxsph(&world, diam)))
            }
            // QSSEXT (0x103B7FCC) -> MBXSXT(EXTR) -> MBXVER
            "SEXT" | "NSEX" => {
                let phei = yparam(prim, "PHEI", env).abs();
                let Some((a_org, a_dir)) = self.try_naxis(member, scom, prim, "PAAX", env) else {
                    return Ok(None);
                };
                let Some((_, b_dir)) = self.try_naxis(member, scom, prim, "PBAX", env) else {
                    return Ok(None);
                };
                let (x_ax, y_ax, z_ax, ok) = orthog(a_dir, b_dir);
                if !ok {
                    return Ok(None);
                }
                let rot = columns_to_matrix(x_ax, y_ax, z_ax);
                let local_frame = WorldFrame {
                    rotation: rot,
                    origin_mm: a_org,
                };
                let org = local_frame.point([
                    yparam(prim, "PX", env),
                    yparam(prim, "PY", env),
                    yparam(prim, "PZ", env),
                ]);
                let world = member_frame.then(org, rot);
                Ok(mbxsxt_extr(prim, &world, phei, env))
            }
            // QSSREV (0x103B81CC) -> MBXSXT(REVO) -> MBXVER
            "SREV" | "NSRE" => {
                let mut pang = yparam(prim, "PANG", env);
                if pang.abs() < 0.001 {
                    pang = 360.0;
                }
                pang = pang.clamp(-360.0, 360.0);
                let Some((a_org, a_dir)) = self.try_naxis(member, scom, prim, "PAAX", env) else {
                    return Ok(None);
                };
                let Some((_, b_dir)) = self.try_naxis(member, scom, prim, "PBAX", env) else {
                    return Ok(None);
                };
                let (x_ax, y_ax, z_ax, ok) = orthog(a_dir, b_dir);
                if !ok {
                    return Ok(None);
                }
                let rot = columns_to_matrix(x_ax, y_ax, z_ax);
                // QSSREV adds (PX, PY, PZ) directly in component coordinates
                // without rotating through `rot` (`0x103B81CC` n = 30–32).
                let org = [
                    a_org[0] + yparam(prim, "PX", env),
                    a_org[1] + yparam(prim, "PY", env),
                    a_org[2] + yparam(prim, "PZ", env),
                ];
                let world = member_frame.then(org, rot);
                Ok(mbxsxt_revo(prim, &world, pang, env))
            }
            // BOXI (726491): QBOXI -> ORIMAT -> MBXBOX(xlen, 1.0, zlen)
            "BOXI" => {
                let x = yparam(prim, "PXLE", env).abs();
                let z = yparam(prim, "PZLE", env).abs();
                let Some((org, dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                let Some(rot) = orimat(dir) else {
                    return Ok(None);
                };
                let world = member_frame.then(org, rot);
                Ok(Some(box_by_mbxbox(&world, [x, 1.0, z])))
            }
            // TUBE (631901): QTUBE -> ORIMAT -> MBXSNO(member_frame, 1.0, 0, 0, diam, diam)
            "TUBE" => {
                let diam = yparam(prim, "PDIA", env).abs();
                let Some((_, dir)) = self.try_naxis(member, scom, prim, "PAXI", env) else {
                    return Ok(None);
                };
                if orimat(dir).is_none() {
                    return Ok(None);
                }
                Ok(Some(mbxsno(member_frame, 1.0, [0.0, 0.0], diam, diam)))
            }
            _ => Ok(None),
        }
    }

    fn try_naxis(
        &self,
        member: RefNo,
        scom: &DbElement,
        prim: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
    ) -> Option<([f64; 3], [f64; 3])> {
        self.mbxcat_naxis(member, scom, prim, attr, env, 0)
    }

    /// Core3D `pplib/NAXIS` (`0x103BB4F4`) -> `pplib/QPPOS` (`0x103BADAC`) +
    /// `pplib/QPDIR` (`0x103BAC30`) -> `pplib/DPARAM` (`0x103BF9C0`):
    /// unlike strict P-point geometry queries, `QPPOS` falls back to `0.0` on
    /// unevaluable `PX`/`PY`/`PZ` (`YPARUN`) and `DPARAM` falls back to `+Y`
    /// (`VUNIT(2)`, `0x10B6F3FC`) when a `PTCD` expression fails or `+Z`
    /// (`VUNIT(3)`, `0x10B6F3F0`) when both `PTCD` and `DIR` are absent.
    fn mbxcat_naxis(
        &self,
        member: RefNo,
        scom: &DbElement,
        el: &DbElement,
        attr: &'static str,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Option<([f64; 3], [f64; 3])> {
        if depth > 8 {
            return None;
        }
        let words = read_words(el, attr)?;
        if let Some((target_num, negated)) = crate::record::axis_spec::point_reference(&words) {
            let target_pt = self.point_element(member, scom, target_num).ok()?;
            let pos = self.mbxcat_qppos(member, scom, &target_pt, env, depth + 1)?;
            let dir_raw = self.mbxcat_qpdir(member, scom, &target_pt, env, depth + 1)?;
            let dir = if negated {
                [-dir_raw[0], -dir_raw[1], -dir_raw[2]]
            } else {
                dir_raw
            };
            return Some((pos, dir));
        }
        let dir = crate::record::axis_spec::direction(&words, env)?;
        Some(([0.0, 0.0, 0.0], dir))
    }

    /// Core3D `pplib/QPPOS` (`0x103BADAC`).
    fn mbxcat_qppos(
        &self,
        member: RefNo,
        scom: &DbElement,
        pt: &DbElement,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Option<[f64; 3]> {
        match pt.element_type().ok()?.as_str() {
            "PTCA" | "PTMI" => Some([
                yparam(pt, "PX", env),
                yparam(pt, "PY", env),
                yparam(pt, "PZ", env),
            ]),
            "PTAX" => {
                let (org, dir) = self.mbxcat_naxis(member, scom, pt, "PAXI", env, depth)?;
                let pdis = yparam(pt, "PDIS", env);
                Some(add_scaled(org, dir, pdis))
            }
            "PTPOS" => Some([0.0, 0.0, 0.0]),
            _ => Some([0.0, 0.0, 0.0]),
        }
    }

    /// Core3D `pplib/QPDIR` (`0x103BAC30`) -> `pplib/DPARAM` (`0x103BF9C0`).
    fn mbxcat_qpdir(
        &self,
        member: RefNo,
        scom: &DbElement,
        pt: &DbElement,
        env: &DesignHostParamEnv<'_>,
        depth: usize,
    ) -> Option<[f64; 3]> {
        match pt.element_type().ok()?.as_str() {
            "PTCA" | "PTPOS" => {
                if let Some(words) = read_words(pt, "PTCD") {
                    if !words.is_empty() {
                        return Some(
                            crate::record::direction_spec::direction(&words, env)
                                .unwrap_or([0.0, 1.0, 0.0]),
                        );
                    }
                }
                match pt.attribute("DIR").ok().flatten() {
                    Some(DescriptorValue::RealArray(v)) if v.len() >= 3 => {
                        Some([v[0], v[1], v[2]])
                    }
                    Some(DescriptorValue::IntArray(v)) if v.len() >= 3 => {
                        Some([f64::from(v[0]), f64::from(v[1]), f64::from(v[2])])
                    }
                    _ => Some([0.0, 0.0, 1.0]),
                }
            }
            "PTAX" | "PTMI" => {
                let (_, dir) = self.mbxcat_naxis(member, scom, pt, "PAXI", env, depth)?;
                Some(dir)
            }
            _ => Some([0.0, 0.0, 1.0]),
        }
    }

    /// `pplib/QTORUS` (`0x103C5960`): compute torus local frame, major radius,
    /// and sweep angle from `PAAX` (`1004605`) and `PBAX` (`1004632`).
    fn qtorus(
        &self,
        member: RefNo,
        scom: &DbElement,
        prim: &DbElement,
        env: &DesignHostParamEnv<'_>,
    ) -> Option<TorusFrame> {
        let (a_org, a_dir) = self.try_naxis(member, scom, prim, "PAAX", env)?;
        let (b_org, b_dir) = self.try_naxis(member, scom, prim, "PBAX", env)?;
        let a_dir = normalize(a_dir)?;
        let b_dir = normalize(b_dir)?;
        let y_ax = [-b_dir[0], -b_dir[1], -b_dir[2]];
        let cos_a = dot(a_dir, y_ax);
        if cos_a.abs() > 0.99999 {
            let origin = [
                (a_org[0] + b_org[0]) * 0.5,
                (a_org[1] + b_org[1]) * 0.5,
                (a_org[2] + b_org[2]) * 0.5,
            ];
            let diff = [
                b_org[0] - a_org[0],
                b_org[1] - a_org[1],
                b_org[2] - a_org[2],
            ];
            let x_ax = normalize(diff)?;
            if dot(x_ax, y_ax).abs() > 0.00001 {
                return None;
            }
            let z_ax = cross(x_ax, y_ax);
            let radius = vec_len(diff) * 0.5;
            let sweep_rad = if cos_a > 0.0 {
                0.0
            } else {
                std::f64::consts::PI
            };
            Some(TorusFrame {
                rotation: columns_to_matrix(x_ax, y_ax, z_ax),
                origin,
                radius,
                sweep_rad,
            })
        } else {
            let z_ax = normalize(cross(a_dir, b_dir))?;
            let x_ax = cross(y_ax, z_ax);
            let sin_a = (1.0 - cos_a * cos_a).sqrt();
            let sweep_rad = sin_a.atan2(cos_a);
            let diff = [
                a_org[0] - b_org[0],
                a_org[1] - b_org[1],
                a_org[2] - b_org[2],
            ];
            let radius = (dot(diff, y_ax) / sin_a).abs();
            let origin = [
                b_org[0] - radius * x_ax[0],
                b_org[1] - radius * x_ax[1],
                b_org[2] - radius * x_ax[2],
            ];
            Some(TorusFrame {
                rotation: columns_to_matrix(x_ax, y_ax, z_ax),
                origin,
                radius,
                sweep_rad,
            })
        }
    }
}

struct TorusFrame {
    rotation: [[f64; 3]; 3],
    origin: [f64; 3],
    radius: f64,
    sweep_rad: f64,
}

/// Read `OBST` as Core3D `GATIN1` does: integer or word raw code, defaulting to 0.
fn read_obst(prim: &DbElement) -> i32 {
    match prim.attribute("OBST").ok().flatten() {
        Some(DescriptorValue::Int(v)) => v,
        Some(DescriptorValue::Word { raw, .. }) => raw as i32,
        _ => 0,
    }
}

fn read_words(el: &DbElement, attr: &str) -> Option<Vec<u32>> {
    match el.attribute(attr).ok().flatten()? {
        DescriptorValue::RawWords(w) | DescriptorValue::WordArray(w) => Some(w),
        DescriptorValue::IntArray(w) => Some(w.into_iter().map(|x| x as u32).collect()),
        DescriptorValue::Word { raw, .. } => Some(vec![raw]),
        _ => None,
    }
}

/// Core3D `pplib/YPARAM` (`0x103B8834`) -> `pplib/YPARUN` (`0x103C453C`):
/// returns the stored or evaluated number, or `0.0` when absent or unevaluable.
pub(crate) fn yparam(el: &DbElement, attr: &str, env: &DesignHostParamEnv<'_>) -> f64 {
    match el.get_number(attr, env) {
        Ok(AttributeNumber::Stored(v) | AttributeNumber::Evaluated { value: v, .. }) => v,
        _ => 0.0,
    }
}

fn primitive_uses_insulation(
    prim: &DbElement,
    env: &DesignHostParamEnv<'_>,
    env_bare: &DesignHostParamEnv<'_>,
) -> bool {
    const INS_ATTRS: &[&str] = &[
        "PDIA", "PBDI", "PTDI", "PBDM", "PTDM", "PRAD", "ORAD", "PXLE", "PYLE", "PZLE", "PHEI",
        "PDIS", "PCON", "PBTP", "PCTP", "PBBT", "PCBT", "PTOF", "PBOF", "PCOF", "POFF", "PWID",
        "PTOP", "PBOT",
    ];
    for attr in INS_ATTRS {
        let v_ins = match prim.get_number(attr, env) {
            Ok(AttributeNumber::Stored(v) | AttributeNumber::Evaluated { value: v, .. }) => Some(v),
            _ => None,
        };
        let v_bare = match prim.get_number(attr, env_bare) {
            Ok(AttributeNumber::Stored(v) | AttributeNumber::Evaluated { value: v, .. }) => Some(v),
            _ => None,
        };
        if let (Some(a), Some(b)) = (v_ins, v_bare) {
            if (a - b).abs() > 1e-9 {
                return true;
            }
        }
    }
    false
}

/// `dbboxlib/MBXSXT` (`0x10376088`) + `dbboxlib/MBXVER` (`0x10375CB8`) for `EXTR`.
fn mbxsxt_extr(
    prim: &DbElement,
    frame: &WorldFrame,
    phei: f64,
    env: &DesignHostParamEnv<'_>,
) -> Option<[f64; 6]> {
    let sloo = first_sloo(prim)?;
    let mut acc = None;
    if let Ok(verts) = sloo.members() {
        for v in verts {
            if matches!(v.element_type().as_deref(), Ok("SVER" | "SPVE")) {
                let px = yparam(&v, "PX", env);
                let py = yparam(&v, "PY", env);
                merge_point(&mut acc, frame, [px, py, 0.0]);
                merge_point(&mut acc, frame, [px, py, phei]);
            }
        }
    }
    acc
}

/// `dbboxlib/MBXSXT` (`0x10376088`) + `dbboxlib/MBXVER` (`0x10375CB8`) for `REVO`.
fn mbxsxt_revo(
    prim: &DbElement,
    frame: &WorldFrame,
    pang: f64,
    env: &DesignHostParamEnv<'_>,
) -> Option<[f64; 6]> {
    let sloo = first_sloo(prim)?;
    let mut acc = None;
    let rad = pang / RAD_TO_DEG;
    let c = rad.cos();
    let s = rad.sin();
    if let Ok(verts) = sloo.members() {
        for v in verts {
            if matches!(v.element_type().as_deref(), Ok("SVER" | "SPVE")) {
                let px = yparam(&v, "PX", env);
                let py = yparam(&v, "PY", env);
                merge_point(&mut acc, frame, [px, py, 0.0]);
                merge_point(&mut acc, frame, [px, py * c, py * s]);
                if pang > 90.0 || pang < -270.0 {
                    merge_point(&mut acc, frame, [px, 0.0, py]);
                }
                if pang > 180.0 || pang < -180.0 {
                    merge_point(&mut acc, frame, [px, -py, 0.0]);
                }
                if pang > 270.0 || pang < -90.0 {
                    merge_point(&mut acc, frame, [px, 0.0, -py]);
                }
            }
        }
    }
    acc
}

fn first_sloo(prim: &DbElement) -> Option<DbElement> {
    let members = prim.members().ok()?;
    for child in members {
        if matches!(child.element_type().as_deref(), Ok("SLOO")) {
            return Some(child);
        }
    }
    None
}

fn normalize(v: [f64; 3]) -> Option<[f64; 3]> {
    aabb::normalize(v, 1e-12)
}

/// `boxlib/MBXSPH` (`0x55FCC40`).
fn mbxsph(frame: &WorldFrame, diam_mm: f64) -> [f64; 6] {
    let r = (diam_mm * 0.5).abs();
    [
        frame.origin_mm[0] - r,
        frame.origin_mm[1] - r,
        frame.origin_mm[2] - r,
        frame.origin_mm[0] + r,
        frame.origin_mm[1] + r,
        frame.origin_mm[2] + r,
    ]
}

/// `boxlib/MBXDSH` (`0x55FB1F8`).
pub(crate) fn mbxdsh(frame: &WorldFrame, heig_mm: f64, diam_mm: f64, prad_mm: f64) -> [f64; 6] {
    let base_r = diam_mm * 0.5;
    let mut aabb = [0.0; 6];
    for axis in 0..3 {
        let row = frame.rotation[axis];
        let sq = 1.0 - row[2] * row[2];
        let reach = if sq >= 0.0 { base_r * sq.sqrt() } else { 0.0 };
        aabb[axis] = frame.origin_mm[axis] - reach;
        aabb[axis + 3] = frame.origin_mm[axis] + reach;
    }
    if heig_mm > 0.0 && diam_mm > 0.0 {
        let r2 = 0.25 * (diam_mm * diam_mm);
        let h2 = heig_mm * heig_mm;
        if prad_mm <= 0.0 {
            let rad = (r2 + h2) * 0.5 / heig_mm;
            let mut acc = Some(aabb);
            for axis in 0..3 {
                let [vx, vy, vz] = frame.rotation[axis];
                if heig_mm > rad * (1.0 - vz) {
                    merge_point(&mut acc, frame, [rad * vx, rad * vy, rad * vz + heig_mm - rad]);
                }
                if heig_mm > rad * (vz + 1.0) {
                    merge_point(
                        &mut acc,
                        frame,
                        [-(rad * vx), -(rad * vy), heig_mm - rad * vz - rad],
                    );
                }
            }
            aabb = acc.expect("initialized");
        } else {
            for axis in 0..3 {
                let [r0, r1, r2_row] = frame.rotation[axis];
                let reach = ((r0 * r0 + r1 * r1) * r2 + r2_row * r2_row * h2).sqrt();
                if r2_row < 0.0 {
                    aabb[axis] = frame.origin_mm[axis] - reach;
                } else {
                    aabb[axis + 3] = frame.origin_mm[axis] + reach;
                }
            }
        }
    }
    aabb
}

/// `boxlib/MBXTOR` (`0x55FD2D8`) + `boxlib/MBXSEC` (`0x55FE03C`).
pub(crate) fn mbxtor(
    frame: &WorldFrame,
    r_in: f64,
    r_out: f64,
    angle_deg: f64,
    heig_mm: f64,
) -> [f64; 6] {
    let angle = angle_deg.abs();
    let hz = heig_mm * 0.5;
    let mut acc = None;
    let mut mbxsec = |ang_deg: f64| {
        let rad = ang_deg / RAD_TO_DEG;
        let c = rad.cos();
        let s = rad.sin();
        merge_point(&mut acc, frame, [r_out * c, r_out * s, hz]);
        merge_point(&mut acc, frame, [r_out * c, r_out * s, -hz]);
        merge_point(&mut acc, frame, [r_in * c, r_in * s, hz]);
        merge_point(&mut acc, frame, [r_in * c, r_in * s, -hz]);
    };
    mbxsec(0.0);
    mbxsec(angle);
    for &[x, y, _] in &frame.rotation {
        if x.abs() >= 0.001 || y.abs() >= 0.001 {
            let mut a = y.atan2(x) * RAD_TO_DEG;
            if a < 0.0 {
                a += 360.0;
            }
            if a > 180.0 {
                a -= 180.0;
            }
            if angle > a + 0.5 && a > 0.5 {
                mbxsec(a);
            }
        }
    }
    acc.expect("mbxsec ran at least twice")
}

/// `pi / 180` as `pplib/APARAM` (`0x103C577C`) turns degrees into radians.
const APARAM_RAD_PER_DEG: f64 = 0.017_453_292_519_943_3;

/// The `85°` limit `boxlib/MBXSLC` (`0x55FC5D4`) holds each end slope to.
const MBXSLC_MAX_SLOPE_RAD: f64 = 1.483_529_864_195_18;

/// `boxlib/MBXSLC` (`0x55FC5D4`): a cylinder with sloped ends, each end the
/// ellipse `MBXELL` boxes, its slopes held within ±85°.
fn mbxslc(frame: &WorldFrame, diam_mm: f64, heig_mm: f64, slopes_rad: [f64; 4]) -> [f64; 6] {
    let (half, radius) = (0.5 * heig_mm, 0.5 * diam_mm);
    let held = |slope: f64| slope.clamp(-MBXSLC_MAX_SLOPE_RAD, MBXSLC_MAX_SLOPE_RAD);
    let mut acc = None;
    for (z, x_slope, y_slope) in [(half, slopes_rad[0], slopes_rad[1]), (-half, slopes_rad[2], slopes_rad[3])] {
        let u = [radius, 0.0, radius * held(x_slope).tan()];
        let v = [0.0, radius, radius * held(y_slope).tan()];
        mbxell(frame, [0.0, 0.0, z], u, v, &mut acc);
    }
    acc.expect("both ends boxed")
}

/// `boxlib/MBXELL` (`0x55FDD68`): the ellipse `centre + u cos t + v sin t`
/// in `frame`, per world axis its centre ± √(u_i² + v_i²).
fn mbxell(frame: &WorldFrame, centre: [f64; 3], u: [f64; 3], v: [f64; 3], acc: &mut Option<[f64; 6]>) {
    let at = frame.point(centre);
    let mut aabb = [0.0; 6];
    for axis in 0..3 {
        let row = frame.rotation[axis];
        let u_i = row[0] * u[0] + row[1] * u[1] + row[2] * u[2];
        let v_i = row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
        let reach = (u_i * u_i + v_i * v_i).sqrt();
        aabb[axis] = at[axis] - reach;
        aabb[axis + 3] = at[axis] + reach;
    }
    merge_aabb(acc, aabb);
}

/// `mathlib/CSRTAX` (`0x560AD30`) with its axis argument 3: `dir` as the z
/// column, x = norm(z × world z) and y = norm(z × x), or, for a `dir` within
/// 1e-5 of world ±z, the identity with x turned for −z.
fn csrtax_z(dir: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let z = normalize(dir)?;
    if (z[2].abs() - 1.0).abs() >= 1.0e-5 {
        let x = normalize(cross(z, [0.0, 0.0, 1.0]))?;
        let y = normalize(cross(z, x))?;
        Some(columns_to_matrix(x, y, z))
    } else if z[2] < 0.0 {
        Some(columns_to_matrix([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], z))
    } else {
        Some(columns_to_matrix([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], z))
    }
}

/// `pplib/HCHECK` (`0x103C56B4`).
fn hcheck(h: &mut f64, dir: &mut [f64; 3]) {
    if *h <= 0.0 {
        *h = -*h;
        dir[0] = -dir[0];
        dir[1] = -dir[1];
        dir[2] = -dir[2];
    }
}

/// `mathlib/ORIMAT` (`0x526D674`): build an orthonormal frame whose local Z
/// axis is `dir`.
fn orimat(dir: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let z = normalize(dir)?;
    let bases = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut x = None;
    for b in bases {
        if let Some(u) = normalize(cross(z, b)) {
            x = Some(u);
            break;
        }
    }
    let x = x?;
    let y = cross(z, x);
    Some(columns_to_matrix(x, y, z))
}

/// `mathlib/ORTHOG` (`0x526B878`): orthonormalize `(a, b)` into `(x, y, z)`
/// where `x = norm(a)`, `z = norm(x × norm(b))`, `y = z × x`.
fn orthog(a: [f64; 3], b: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3], bool) {
    let mut ok = true;
    let x = match normalize(a) {
        Some(u) => u,
        None => {
            ok = false;
            [1.0, 0.0, 0.0]
        }
    };
    let y0 = match normalize(b) {
        Some(u) => u,
        None => {
            ok = false;
            [0.0, 1.0, 0.0]
        }
    };
    let z = match normalize(cross(x, y0)) {
        Some(u) => u,
        None => {
            ok = false;
            normalize(cross(x, [0.0, 1.0, 0.0]))
                .or_else(|| normalize(cross(x, [1.0, 0.0, 0.0])))
                .unwrap_or([0.0, 0.0, 1.0])
        }
    };
    let y = cross(z, x);
    (x, y, z, ok)
}

fn columns_to_matrix(x: [f64; 3], y: [f64; 3], z: [f64; 3]) -> [[f64; 3]; 3] {
    [
        [x[0], y[0], z[0]],
        [x[1], y[1], z[1]],
        [x[2], y[2], z[2]],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diameter 200, height 400, the top end sloped 45° about y: that end's
    /// ellipse reaches 100 mm higher, the rest is the plain cylinder.
    #[test]
    fn mbxslc_lifts_a_sloped_end_by_the_tangent_of_its_slope() {
        let frame = WorldFrame { rotation: csrtax_z([0.0, 0.0, 1.0]).unwrap(), origin_mm: [0.0; 3] };
        let aabb = mbxslc(&frame, 200.0, 400.0, [45.0 * APARAM_RAD_PER_DEG, 0.0, 0.0, 0.0]);
        let expected = [-100.0, -100.0, -200.0, 100.0, 100.0, 300.0];
        assert!(aabb.iter().zip(expected).all(|(got, want)| (got - want).abs() < 1e-9), "{aabb:?}");
    }

    #[test]
    fn csrtax_turns_x_for_a_downward_axis_and_crosses_with_world_z_otherwise() {
        let down = csrtax_z([0.0, 0.0, -1.0]).unwrap();
        assert_eq!([down[0][0], down[1][0], down[2][0]], [-1.0, 0.0, 0.0]);
        let along_x = csrtax_z([1.0, 0.0, 0.0]).unwrap();
        // x = (1, 0, 0) × (0, 0, 1) = (0, −1, 0); y = z × x = (0, 0, −1).
        assert_eq!([along_x[0][0], along_x[1][0], along_x[2][0]], [0.0, -1.0, 0.0]);
        assert_eq!([along_x[0][1], along_x[1][1], along_x[2][1]], [0.0, 0.0, -1.0]);
    }
}
