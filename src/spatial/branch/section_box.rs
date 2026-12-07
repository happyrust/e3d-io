//! Core3D `dbboxlib/MBXSTL` (`0x10368418`) for a SCTN whose SPRE reaches a
//! catalogue profile: the profile's `SPRO` outlines swept from POSS to POSE
//! and cut by the end planes DRNS and DRNE, boxed in the world.
//!
//! The chain, every step as Core3D does it (`docs/evidence/2026-12-06-a7-sctn-profile.md`):
//!
//! * `dbboxlib/GTSTDT` (`0x1036CEC4`): `CGOCAT` from SPRE to the profile,
//!   its GSTR, and the section's local system — rotation by `pllib/PICAOR`
//!   (`GSCORI` then `ROTNAX`), origin by `pllib/PICOPS` (`GCORG3`) — with
//!   POSS / POSE (`TRAVCI`) and DRNS / DRNE (`MVMLTI`) taken into it.
//! * `MBXSTL` n = 264–269: `CONCAT(element frame, local system)` and
//!   `dbboxlib/MBXGST` (`0x1036D98C`) over the GSTR.
//! * `MBXGST`: per `SPRO`, `pplib/QSPROF` (`0x103B8410`) gives its own
//!   system; both end points and end directions go into it, each end is the
//!   plane `n · p = n · end`, and `dbboxlib/MBXSPR` (`0x10375A70`) projects
//!   every `SPVE` onto both planes (`mathlib/ZPRJPL`) and boxes the points.
//!
//! Matrices are kept the way Core3D keeps them, 3 × 3 column-major followed
//! by the origin, and every product is summed in Core3D's order, so the
//! doubles come out as Core3D's do.

use std::f64::consts::{FRAC_PI_2, PI};

use e3d_attlib::db1_hash;

use crate::db_element::DbElement;
use crate::db_param_env::DesignHostParamEnv;
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::spatial::aabb::{AabbOutcome, BuiltInAabb, WorldFrame};
use crate::spatial::SpatialState;

use super::cat_box::yparam;
use super::geometry::BranchGeometry;
use super::BranchGeometryError;

/// A Core3D transform: `m[i + 3 j]` is row i of column j, `m[9..12]` the origin.
pub(crate) type Transform = [f64; 12];

/// `5729.577951308232`: hundredths of a degree per radian, as `GSCORI` and
/// `GTPLAX` divide an integer angle by it.
const HUNDREDTHS_PER_RADIAN: f64 = 5729.577951308232;

/// The p-line keys `pllib/GTNAID` takes for the neutral axis.
const NAXIS_KEYS: [&str; 3] = ["NA", "NAXI", "ZAXI"];

/// What `MBXSTL` gives a SCTN with a SPRE.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SectionProfileBox {
    /// `MDBTYP` of the geometry set is not 2 — `CGOCAT` or the GSTR read
    /// failed — and `MBXSTL` n = 224–235 boxes the two ends instead.
    TwoEnds,
    /// The swept profile: the world box, `None` when no SPRO boxed anything
    /// (`MBXGST` returns −1), and the logicals bits the GSTR members' OBST
    /// set (`MBXGST` n = 72–78).
    Swept { aabb_mm: Option<[f64; 6]>, bits: u32 },
}

/// `pplib/GTPLAX` (`0x103C5FB8`) on a two-word PLAX.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Plax {
    /// The axis angle in radians, within ±π.
    Angle(f64),
    /// Error 212: a PLAX `pplib` does not recognise.
    Error,
    /// Error 213: the PLAX names another p-line by its key.
    PlineReference,
    /// A code `GTPLAX` evaluates its second word for (`sub_103C12B8`).
    Expression,
}

/// The direction codes `sub_103C42A0` recognises (`dword_10DAA180`).
const PLAX_CODES: [i32; 18] = [1, 2, 12, -12, 15, -15, 21, -21, 24, -24, 42, -42, 45, -45, 51, -51, 54, -54];

/// `pplib/GTPLAX` with `sub_103C42A0`'s decoding.
pub(crate) fn gtplax(plax: [i32; 2]) -> Plax {
    let [code, second] = plax;
    if code == 0 {
        return Plax::Error;
    }
    let angle = if PLAX_CODES.contains(&code) {
        if code > 0 && code <= 2 {
            match (code, second) {
                (2, 1) => PI,
                (2, 2) => -FRAC_PI_2,
                (1, 1) => 0.0,
                (1, 2) => FRAC_PI_2,
                _ => return Plax::Error,
            }
        } else if code > 0 {
            return Plax::Expression;
        } else {
            let theta = f64::from(second) / HUNDREDTHS_PER_RADIAN;
            let code = code.unsigned_abs();
            let units = code % 10;
            match code / 10 {
                2 if units == 1 => FRAC_PI_2 - theta,
                2 => theta + FRAC_PI_2,
                3 => 0.0,
                4 if units == 2 => PI - theta,
                4 => theta + PI,
                5 if units == 1 => theta - FRAC_PI_2,
                5 => -theta - FRAC_PI_2,
                _ if units == 2 => theta,
                _ => -theta,
            }
        }
    } else if (second.wrapping_add(1000_i32.wrapping_mul(code.wrapping_abs())).wrapping_sub(531_442) as u32) <= 0x1717_9147 {
        return Plax::PlineReference;
    } else {
        return Plax::Error;
    };
    let mut angle = angle;
    let turn = if angle < 0.0 { -2.0 } else { 2.0 } * PI;
    while angle.abs() > PI {
        angle -= turn;
    }
    Plax::Angle(angle)
}

// --- core mathlib, in Core3D's order -----------------------------------------------

pub(crate) fn from_world(frame: &WorldFrame) -> Transform {
    let mut m = [0.0; 12];
    for i in 0..3 {
        for j in 0..3 {
            m[i + 3 * j] = frame.rotation[i][j];
        }
        m[9 + i] = frame.origin_mm[i];
    }
    m
}

/// `mathlib/MVMULT`: the rotation times `v`.
pub(crate) fn mvmult(m: &Transform, v: [f64; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (i, at) in out.iter_mut().enumerate() {
        for (j, value) in v.iter().enumerate() {
            *at += m[i + 3 * j] * value;
        }
    }
    out
}

/// `mathlib/TRAVEC`: a point in the transform's coordinates, outside them.
pub(crate) fn travec(m: &Transform, v: [f64; 3]) -> [f64; 3] {
    let mut out = mvmult(m, v);
    for (i, at) in out.iter_mut().enumerate() {
        *at += m[9 + i];
    }
    out
}

/// `mathlib/MVMLTI`: the transposed rotation times `v`.
pub(crate) fn mvmlti(m: &Transform, v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

/// `mathlib/TRAVCI`: a point outside the transform, in its coordinates.
pub(crate) fn travci(m: &Transform, p: [f64; 3]) -> [f64; 3] {
    mvmlti(m, [p[0] - m[9], p[1] - m[10], p[2] - m[11]])
}

/// `mathlib/CONCAT`: `a ∘ b`.
pub(crate) fn concat(a: &Transform, b: &Transform) -> Transform {
    let mut out = [0.0; 12];
    for i in 0..3 {
        for j in 0..4 {
            let mut sum = 0.0;
            for k in 0..3 {
                sum += a[i + 3 * k] * b[k + 3 * j];
            }
            out[i + 3 * j] = sum;
        }
    }
    for i in 0..3 {
        out[9 + i] += a[9 + i];
    }
    out
}

/// `mathlib/ROTMAT`: the 2 × 2 turn by `angle`, column-major.
fn rotmat(angle: f64) -> [f64; 4] {
    let (cos, minus_sin) = (angle.cos(), -angle.sin());
    [cos, -minus_sin, minus_sin, cos]
}

/// `mathlib/MTMULT(out, m, turn, 3, 2, 2)` and the third column copied, as
/// `GSCORI`, `ROTNAX` and `GJLORI` turn a rotation's first two axes.
fn turn_first_two(m: &Transform, turn: [f64; 4]) -> Transform {
    let mut out = *m;
    for i in 0..3 {
        for j in 0..2 {
            let mut sum = 0.0;
            for k in 0..2 {
                sum += m[i + 3 * k] * turn[k + 2 * j];
            }
            out[i + 3 * j] = sum;
        }
    }
    out
}

fn vcross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn vlen(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn vdot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `mathlib/VNORM`: components below 1e-10 cleared, then divided by the
/// length; `None` where the square length is below 1e-10.
fn vnorm(mut v: [f64; 3]) -> Option<[f64; 3]> {
    for at in v.iter_mut() {
        if at.abs() < 1.0e-10 {
            *at = 0.0;
        }
    }
    let square = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if square < 1.0e-10 {
        return None;
    }
    let length = square.sqrt();
    Some(v.map(|at| at / length))
}

/// `mathlib/ORNMAT(z, b)`: z as the third axis, x = −norm(z × b), y =
/// norm(z × b) × z; `None` (error 204) where z × b is shorter than 5e-6.
fn ornmat(z: [f64; 3], b: [f64; 3]) -> Option<Transform> {
    let cross = vcross(z, b);
    let length = vlen(cross);
    if length.abs() <= 0.000005 {
        return None;
    }
    let side = cross.map(|at| at / length);
    let y = vcross(side, z);
    let mut m = [0.0; 12];
    for i in 0..3 {
        m[i] = -side[i];
        m[3 + i] = y[i];
        m[6 + i] = z[i];
    }
    Some(m)
}

/// `mathlib/ZPRJPL`: z on the plane `(a, b, c) · p = d` above `(x, y)`.
fn zprjpl(plane: [f64; 4], x: f64, y: f64) -> f64 {
    if plane[2] == 0.0 {
        plane[3]
    } else {
        (plane[3] - (plane[0] * x + plane[1] * y)) / plane[2]
    }
}

/// `boxlib/MBXPOI`: the point through `m` into the box.
fn mbxpoi(m: &Transform, local: [f64; 3], acc: &mut Option<[f64; 6]>) {
    let p = travec(m, local);
    match acc {
        None => *acc = Some([p[0], p[1], p[2], p[0], p[1], p[2]]),
        Some(aabb) => {
            for axis in 0..3 {
                if p[axis] < aabb[axis] {
                    aabb[axis] = p[axis];
                }
                if p[axis] > aabb[axis + 3] {
                    aabb[axis + 3] = p[axis];
                }
            }
        }
    }
}

/// `boxlib/MBXADD`.
fn mbxadd(acc: &mut Option<[f64; 6]>, aabb: [f64; 6]) {
    match acc {
        None => *acc = Some(aabb),
        Some(into) => {
            for axis in 0..3 {
                if aabb[axis] < into[axis] {
                    into[axis] = aabb[axis];
                }
                if aabb[axis + 3] > into[axis + 3] {
                    into[axis + 3] = aabb[axis + 3];
                }
            }
        }
    }
}

// --- the SCTN's own inputs --------------------------------------------------------

/// What `GTSTDT` and `GSCORI` read off the SCTN, in its owner's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SectionEnds {
    pub poss: [f64; 3],
    pub pose: [f64; 3],
    pub drns: [f64; 3],
    pub drne: [f64; 3],
    /// BANG as `GSCORI` reads it with `DGETI`: hundredths of a degree.
    pub bang_hundredths: i32,
}

/// `pllib/GSCORI` (`0x103A306C`) for a SCTN: `GTDIRS`' direction POSE −
/// POSS as z, its up vector world z (world y for a vertical SCTN), through
/// `ORNMAT`, then turned about z by BANG. `None` for a SCTN no longer than
/// 0.001 mm, where `GTDIRS` takes DRNS through `GATDR1` instead.
pub(crate) fn gscori(ends: &SectionEnds) -> Option<Transform> {
    let along = [ends.pose[0] - ends.poss[0], ends.pose[1] - ends.poss[1], ends.pose[2] - ends.poss[2]];
    if vlen(along).abs() <= 0.001 {
        return None;
    }
    let along = vnorm(along)?;
    let up = if (along[0] * along[0] + along[1] * along[1]).sqrt().abs() <= 0.000005 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let frame = ornmat(along, up)?;
    let theta = f64::from(ends.bang_hundredths) / HUNDREDTHS_PER_RADIAN;
    Some(turn_first_two(&frame, rotmat(theta)))
}

/// `pllib/ROTNAX` (`0x103A3398`): the neutral axis p-line's angle α turns
/// the first two axes by π/2 − α; without one the rotation stays.
pub(crate) fn rotnax(rotation: &Transform, naxis_angle: Option<f64>) -> Transform {
    match naxis_angle {
        None => *rotation,
        Some(alpha) => turn_first_two(rotation, rotmat(FRAC_PI_2 - alpha)),
    }
}

/// `pllib/GCORG3` (`0x103AA08C`) for a SCTN: POSS less the JUSL p-line's
/// offset turned by the ROTNAX rotation.
pub(crate) fn gcorg3(rotation: &Transform, poss: [f64; 3], jusl_offset: [f64; 2]) -> [f64; 3] {
    let offset = mvmult(rotation, [jusl_offset[0], jusl_offset[1], 0.0]);
    [poss[0] - offset[0], poss[1] - offset[1], poss[2] - offset[2]]
}

/// `GTSTDT` n = 174–197: the ends in the local system, DRNS held to +z and
/// DRNE to −z, a direction without 0.001 of z taken as world z first.
pub(crate) fn local_ends(local: &Transform, ends: &SectionEnds) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
    let start = travci(local, ends.poss);
    let end = travci(local, ends.pose);
    let mut start_dir = mvmlti(local, ends.drns);
    let mut end_dir = mvmlti(local, ends.drne);
    if start_dir[2].abs() < 0.001 {
        start_dir = [0.0, 0.0, 1.0];
    }
    if start_dir[2] < 0.0 {
        // VMULT by −1, which is negation.
        start_dir = start_dir.map(|at| -at);
    }
    if end_dir[2].abs() < 0.001 {
        end_dir = [0.0, 0.0, 1.0];
    }
    if end_dir[2] > 0.0 {
        end_dir = end_dir.map(|at| -at);
    }
    (start, start_dir, end, end_dir)
}

/// `MBXGST` n = 118–128 and `MBXSPR`: the end planes in a profile's own
/// system and the outline's points projected onto both. `None` where an end
/// plane is parallel to the profile's z, which `MBXGST` n = 150 does not box,
/// or the outline has no vertex.
pub(crate) fn swept_outline(
    section: &Transform,
    profile: &Transform,
    ends: ([f64; 3], [f64; 3], [f64; 3], [f64; 3]),
    outline: &[[f64; 2]],
) -> Option<[f64; 6]> {
    let world = concat(section, profile);
    let (start, start_dir, end, end_dir) = ends;
    let (start, start_dir) = (travci(profile, start), mvmlti(profile, start_dir));
    let (end, end_dir) = (travci(profile, end), mvmlti(profile, end_dir));
    let start_plane = [start_dir[0], start_dir[1], start_dir[2], vdot(start_dir, start)];
    let end_plane = [end_dir[0], end_dir[1], end_dir[2], vdot(end_dir, end)];
    if start_plane[2] == 0.0 || end_plane[2] == 0.0 {
        return None;
    }
    let mut acc = None;
    for &[x, y] in outline {
        mbxpoi(&world, [x, y, zprjpl(start_plane, x, y)], &mut acc);
        mbxpoi(&world, [x, y, zprjpl(end_plane, x, y)], &mut acc);
    }
    acc
}

/// `pplib/QSPROF`'s system for an SPRO at `(px, py)` whose PLAX gives `x`:
/// turned by x − π/2 about z.
pub(crate) fn qsprof(px: f64, py: f64, x: f64) -> Transform {
    let x = x - FRAC_PI_2;
    let (cos, sin) = (x.cos(), x.sin());
    [cos, sin, 0.0, -sin, cos, 0.0, 0.0, 0.0, 1.0, px, py, 0.0]
}

// --- the catalogue side ------------------------------------------------------------

/// A shape `MBXSTL` handles that e3d-io refuses for want of evidence (D7).
fn refused(at: RefNo, attr: &str, what: &str) -> BranchGeometryError {
    BranchGeometryError::Unevaluable { at, attr: attr.to_string(), text: format!("not boxed by e3d-io: {what}") }
}

fn catalogue_ref(element: &DbElement, attr: &str) -> Result<Option<Option<RefNo>>, BranchGeometryError> {
    // Ok(None): the noun has no such attribute; Ok(Some(None)): it is unset.
    match element.attribute(attr) {
        Err(_) => Ok(None),
        Ok(None) => Ok(Some(None)),
        Ok(Some(DescriptorValue::RefNo(at))) => Ok(Some(Some(at).filter(RefNo::is_valid))),
        Ok(Some(other)) => Err(BranchGeometryError::Unevaluable { at: element.refno(), attr: attr.to_string(), text: format!("{other:?}") }),
    }
}

fn word(element: &DbElement, attr: &str) -> Option<i32> {
    match element.attribute(attr).ok().flatten()? {
        DescriptorValue::Int(value) => Some(value),
        DescriptorValue::Word { raw, .. } => Some(raw as i32),
        _ => None,
    }
}

fn two_words(element: &DbElement, attr: &str) -> Option<[i32; 2]> {
    let words: Vec<i32> = match element.attribute(attr).ok().flatten()? {
        DescriptorValue::RawWords(words) | DescriptorValue::WordArray(words) => words.into_iter().map(|w| w as i32).collect(),
        DescriptorValue::IntArray(words) => words,
        _ => return None,
    };
    (words.len() >= 2).then(|| [words[0], words[1]])
}

impl<'r> BranchGeometry<'r> {
    /// One catalogue hop. A reference the mounted database does not hold is
    /// a break, not Core3D's failing `DGOTO`: E3D may have read another
    /// session of that catalogue (ams8000's SCTNs into ams5052 are boxed by
    /// their profiles although the installed copy lacks the elements).
    fn reach(&self, from: RefNo, attr: &'static str, target: RefNo) -> Result<Option<DbElement>, BranchGeometryError> {
        Ok(Some(self.catalogue.element(from, attr, target)?))
    }

    /// `catdblib/CGOCAT` from the SCTN's SPRE: a TABITE through PRTREF, then
    /// one CATR where the element has one. `Ok(None)` where Core3D's `DGOTO`
    /// fails on an unset reference, which leaves `GTSTDT` without a geometry set.
    fn cgocat(&self, sctn: RefNo, spre: RefNo) -> Result<Option<DbElement>, BranchGeometryError> {
        let Some(mut at) = self.reach(sctn, "SPRE", spre)? else { return Ok(None) };
        if at.element_type().ok().as_deref() == Some("TABITE") {
            let Some(target) = catalogue_ref(&at, "PRTREF")?.flatten() else { return Ok(None) };
            let Some(next) = self.reach(at.refno(), "PRTREF", target)? else { return Ok(None) };
            at = next;
        }
        match catalogue_ref(&at, "CATR")? {
            None => Ok(Some(at)),
            Some(None) => Ok(None),
            Some(Some(target)) => self.reach(at.refno(), "CATR", target),
        }
    }

    /// The PSTR a p-line lookup reads: `pllib/GTNAID` follows TABITE's
    /// PRTREF and SPCO's or GPART's CATR from the SPRE, `sub_103A89BC` only
    /// SPCO's CATR (`with_table`). `None` where a reference is unset.
    fn pline_set(&self, sctn: RefNo, spre: RefNo, with_table: bool) -> Result<Option<DbElement>, BranchGeometryError> {
        let Some(mut at) = self.reach(sctn, "SPRE", spre)? else { return Ok(None) };
        let noun = at.element_type().unwrap_or_default();
        if with_table && noun == "TABITE" {
            let Some(target) = catalogue_ref(&at, "PRTREF")?.flatten() else { return Ok(None) };
            let Some(next) = self.reach(at.refno(), "PRTREF", target)? else { return Ok(None) };
            at = next;
        }
        let noun = at.element_type().unwrap_or_default();
        if noun == "SPCO" || (with_table && noun == "GPART") {
            let Some(target) = catalogue_ref(&at, "CATR")?.flatten() else { return Ok(None) };
            let Some(next) = self.reach(at.refno(), "CATR", target)? else { return Ok(None) };
            at = next;
        }
        let Some(target) = catalogue_ref(&at, "PSTR")?.flatten() else { return Ok(None) };
        self.reach(at.refno(), "PSTR", target)
    }

    /// `pllib/GTNAID` (`sub_103AC154`): NARE when it is a member of the PSTR
    /// keyed NA, NAXI or ZAXI; without NARE, the first member so keyed.
    fn naxis_pline(&self, sctn: RefNo, spre: RefNo) -> Result<Option<DbElement>, BranchGeometryError> {
        let Some(set) = self.pline_set(sctn, spre, true)? else { return Ok(None) };
        let keyed = |pline: &DbElement| word(pline, "PKEY").is_some_and(|key| NAXIS_KEYS.iter().any(|name| db1_hash(name) as i32 == key));
        match catalogue_ref(&set, "NARE")?.flatten() {
            Some(target) => {
                let Some(pline) = self.reach(set.refno(), "NARE", target)? else { return Ok(None) };
                let owned = pline.owner().ok().flatten().is_some_and(|owner| owner.refno() == set.refno());
                Ok((owned && keyed(&pline)).then_some(pline))
            }
            None => {
                let members = set.members().map_err(|error| BranchGeometryError::Unevaluable {
                    at: set.refno(),
                    attr: "members".into(),
                    text: error.to_string(),
                })?;
                Ok(members.into_iter().find(|pline| keyed(pline)))
            }
        }
    }

    /// `pllib/GTJLID` (`sub_103AC744`): the PSTR member whose PKEY is the
    /// SCTN's JUSL (`sub_103A89BC`), else the neutral axis.
    fn jusl_pline(&self, state: &dyn SpatialState, sctn: RefNo, spre: RefNo) -> Result<Option<DbElement>, BranchGeometryError> {
        let jusl = match state.attr(sctn, db1_hash("JUSL"))? {
            Some(DescriptorValue::Word { raw, .. }) => Some(raw as i32),
            Some(DescriptorValue::Int(value)) => Some(value),
            _ => None,
        };
        if let Some(key) = jusl {
            if let Some(set) = self.pline_set(sctn, spre, false)? {
                let members = set.members().map_err(|error| BranchGeometryError::Unevaluable {
                    at: set.refno(),
                    attr: "members".into(),
                    text: error.to_string(),
                })?;
                if let Some(pline) = members.into_iter().find(|pline| word(pline, "PKEY") == Some(key)) {
                    return Ok(Some(pline));
                }
            }
        }
        self.naxis_pline(sctn, spre)
    }

    /// `pplib/GPLDET` (`0x103C2724`): a PLIN's (PX, PY) and its PLAX.
    fn gpldet(pline: &DbElement, env: &DesignHostParamEnv<'_>) -> Option<([f64; 2], Option<[i32; 2]>)> {
        if pline.element_type().ok().as_deref() != Some("PLIN") {
            return None;
        }
        Some(([yparam(pline, "PX", env), yparam(pline, "PY", env)], two_words(pline, "PLAX")))
    }

    /// `MBXSTL`'s catalogue branch for `sctn` in its world frame `world`.
    pub(crate) fn section_profile_box(
        &self,
        state: &dyn SpatialState,
        sctn: RefNo,
        world: &WorldFrame,
    ) -> Result<SectionProfileBox, BranchGeometryError> {
        let spre = match state.attr(sctn, db1_hash("SPRE"))? {
            Some(DescriptorValue::RefNo(at)) if at.is_valid() => at,
            _ => return Ok(SectionProfileBox::TwoEnds),
        };
        let Some(profile) = self.cgocat(sctn, spre)? else { return Ok(SectionProfileBox::TwoEnds) };
        let Some(gstr) = (match catalogue_ref(&profile, "GSTR")?.flatten() {
            Some(target) => self.reach(profile.refno(), "GSTR", target)?,
            None => None,
        }) else {
            return Ok(SectionProfileBox::TwoEnds);
        };
        if !self.catalogue.mounts().iter().any(|mount| mount.dbno == gstr.db_no()) {
            return Ok(SectionProfileBox::TwoEnds);
        }
        if matches!(state.attr(sctn, db1_hash("ISPE"))?, Some(DescriptorValue::RefNo(at)) if at.is_valid()) {
            return Err(refused(sctn, "ISPE", "insulation the profile parameters may use (GTSINS / GTGINS)"));
        }
        let env = self.param_env(state, sctn, &profile);
        let ends = section_ends(state, sctn)?;

        // GTSTDT's local system: PICAOR (GSCORI, ROTNAX) and PICOPS (GCORG3).
        let Some(scori) = gscori(&ends) else {
            return Err(refused(sctn, "POSE", "a SCTN no longer than 0.001 mm, whose direction GTDIRS takes from DRNS"));
        };
        let naxis = match self.naxis_pline(sctn, spre)? {
            None => None,
            Some(pline) => {
                let Some((_, plax)) = Self::gpldet(&pline, &env) else {
                    return Err(refused(pline.refno(), "TYPE", "a neutral axis p-line that is not a PLIN"));
                };
                match plax.map(gtplax) {
                    Some(Plax::Angle(alpha)) => Some(alpha),
                    _ => return Err(refused(pline.refno(), "PLAX", "a neutral axis PLAX GTPLAX does not give an angle for")),
                }
            }
        };
        let rotation = rotnax(&scori, naxis);
        let jusl_offset = match self.jusl_pline(state, sctn, spre)? {
            Some(pline) => Self::gpldet(&pline, &env).map_or([0.0; 2], |(offset, _)| offset),
            None => [0.0; 2],
        };
        let mut local = rotation;
        local[9..12].copy_from_slice(&gcorg3(&rotation, ends.poss, jusl_offset));
        let local_ends = local_ends(&local, &ends);
        let section = concat(&from_world(world), &local);

        // MBXGST over the GSTR.
        let members = gstr.members().map_err(|error| BranchGeometryError::Unevaluable {
            at: gstr.refno(),
            attr: "members".into(),
            text: error.to_string(),
        })?;
        let (mut bits, mut obst, mut acc) = (0_u32, None, None);
        for primitive in members {
            // GATIN1 leaves the last OBST in place where a member has none.
            obst = word(&primitive, "OBST").or(obst);
            let Some(value) = obst else { return Err(refused(primitive.refno(), "OBST", "a first GSTR member without OBST")) };
            if value == 1 {
                bits |= 1;
            } else if value == 2 {
                bits |= 2;
            }
            match primitive.element_type().unwrap_or_default().as_str() {
                "SPRO" => {
                    let Some(plax) = two_words(&primitive, "PLAX") else { continue };
                    let x = match gtplax(plax) {
                        Plax::Angle(x) => x,
                        Plax::Error => continue,
                        Plax::PlineReference | Plax::Expression => {
                            return Err(refused(primitive.refno(), "PLAX", "an SPRO PLAX that names a p-line or an expression"))
                        }
                    };
                    let own = qsprof(yparam(&primitive, "PX", &env), yparam(&primitive, "PY", &env), x);
                    let vertices = primitive.members().map_err(|error| BranchGeometryError::Unevaluable {
                        at: primitive.refno(),
                        attr: "members".into(),
                        text: error.to_string(),
                    })?;
                    let outline: Vec<[f64; 2]> = vertices
                        .into_iter()
                        .filter(|vertex| vertex.element_type().ok().as_deref() == Some("SPVE"))
                        .map(|vertex| [yparam(&vertex, "PX", &env), yparam(&vertex, "PY", &env)])
                        .collect();
                    if let Some(aabb) = swept_outline(&section, &own, local_ends, &outline) {
                        mbxadd(&mut acc, aabb);
                    }
                }
                noun @ ("SREC" | "SANN") => {
                    return Err(refused(primitive.refno(), "TYPE", &format!("an {noun} profile primitive (MBXSRE / MBXSAN)")))
                }
                _ => {}
            }
        }
        Ok(SectionProfileBox::Swept { aabb_mm: acc, bits })
    }
}

impl<'r> BranchGeometry<'r> {
    /// The World_AABB and k = 0 flags `BOXELE` box type 1 gives a SCTN with a
    /// SPRE: [`Self::section_profile_box`] in the SCTN's world frame (or its
    /// two ends where `GTSTDT` finds no geometry set), with the members
    /// `aabb.members` takes in merged by `built_in`. The flags are `None`
    /// where the owner chain or a member leaves them unsaid.
    #[doc(hidden)]
    pub fn design_section_box(
        &self,
        state: &dyn SpatialState,
        sctn: RefNo,
        built_in: &BuiltInAabb<'_>,
    ) -> Result<(AabbOutcome, Option<u32>), BranchGeometryError> {
        let world = self.member_frame(state, sctn)?;
        let (own, bits) = match self.section_profile_box(state, sctn, &world)? {
            SectionProfileBox::TwoEnds => {
                let ends = section_ends(state, sctn)?;
                (crate::spatial::rules::section_by_its_two_ends(&world, ends.poss, ends.pose), 0)
            }
            SectionProfileBox::Swept { aabb_mm: Some(aabb_mm), bits } => (aabb_mm, bits),
            SectionProfileBox::Swept { aabb_mm: None, .. } => {
                return Err(refused(sctn, "GSTR", "a geometry set MBXGST boxes nothing from, where BOXELE reports a failure"))
            }
        };
        let flags = crate::spatial::rules::flags_of_a_profiled_section(sctn, state, bits)?;
        Ok((built_in.compute_with_own_box(state, sctn, own)?, flags))
    }
}
fn section_ends(state: &dyn SpatialState, sctn: RefNo) -> Result<SectionEnds, BranchGeometryError> {
    let vector = |name: &str| -> Result<[f64; 3], BranchGeometryError> {
        match state.attr(sctn, db1_hash(name))? {
            Some(DescriptorValue::RealArray(v)) if v.len() == 3 && v.iter().all(|at| at.is_finite()) => Ok([v[0], v[1], v[2]]),
            other => Err(BranchGeometryError::Unevaluable { at: sctn, attr: name.to_string(), text: format!("{other:?}") }),
        }
    };
    let bang_hundredths = match state.attr(sctn, db1_hash("BANG"))? {
        None => 0,
        Some(DescriptorValue::Real(degrees)) if degrees.is_finite() => (degrees * 100.0).round() as i32,
        Some(DescriptorValue::Int(raw)) => raw,
        other => return Err(BranchGeometryError::Unevaluable { at: sctn, attr: "BANG".into(), text: format!("{other:?}") }),
    };
    Ok(SectionEnds { poss: vector("POSS")?, pose: vector("POSE")?, drns: vector("DRNS")?, drne: vector("DRNE")?, bang_hundredths })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(poss: [f64; 3], pose: [f64; 3], bang: i32) -> SectionEnds {
        SectionEnds { poss, pose, drns: [0.0; 3], drne: [0.0; 3], bang_hundredths: bang }
    }

    fn column(m: &Transform, j: usize) -> [f64; 3] {
        [m[3 * j], m[3 * j + 1], m[3 * j + 2]]
    }

    #[test]
    fn gscori_puts_z_along_the_section_and_y_up() {
        let m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        assert_eq!(column(&m, 0), [0.0, 1.0, 0.0]);
        assert_eq!(column(&m, 1), [0.0, 0.0, 1.0]);
        assert_eq!(column(&m, 2), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_vertical_section_takes_world_y_as_up() {
        let m = gscori(&ends([0.0; 3], [0.0, 0.0, 500.0], 0)).unwrap();
        assert_eq!(column(&m, 0), [1.0, 0.0, 0.0]);
        assert_eq!(column(&m, 1), [0.0, 1.0, 0.0]);
        assert_eq!(column(&m, 2), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn bang_turns_the_first_two_axes_about_z() {
        // BANG 90: x' = x cos + y sin = y, y' = −x sin + y cos = −x.
        let m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 9000)).unwrap();
        let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
        assert!(close(column(&m, 0), [0.0, 0.0, 1.0]), "{m:?}");
        assert!(close(column(&m, 1), [0.0, -1.0, 0.0]), "{m:?}");
    }

    #[test]
    fn a_too_short_section_has_no_gscori_frame() {
        assert!(gscori(&ends([0.0; 3], [0.0, 0.0005, 0.0], 0)).is_none());
    }

    #[test]
    fn gtplax_reads_the_axis_codes() {
        assert_eq!(gtplax([1, 1]), Plax::Angle(0.0));
        assert_eq!(gtplax([1, 2]), Plax::Angle(FRAC_PI_2));
        assert_eq!(gtplax([2, 1]), Plax::Angle(PI));
        assert_eq!(gtplax([2, 2]), Plax::Angle(-FRAC_PI_2));
        assert_eq!(gtplax([1, 3]), Plax::Error);
        assert_eq!(gtplax([0, 1]), Plax::Error);
        assert_eq!(gtplax([12, 3000]), Plax::Expression);
        // X 30 Y: 30°; −Y 30 −X: −30° − 90°.
        let Plax::Angle(a) = gtplax([-12, 3000]) else { panic!() };
        assert!((a - 30f64.to_radians()).abs() < 1e-12);
        let Plax::Angle(a) = gtplax([-54, 3000]) else { panic!() };
        assert!((a + 120f64.to_radians()).abs() < 1e-12);
        // −X 90 +Y wraps past π.
        let Plax::Angle(a) = gtplax([-45, 9000]) else { panic!() };
        assert!((a + FRAC_PI_2).abs() < 1e-12, "{a}");
        // The NA key split in two: a p-line reference.
        assert_eq!(gtplax([531, 482]), Plax::PlineReference);
    }

    #[test]
    fn the_neutral_axis_at_plus_y_leaves_the_rotation() {
        let m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        assert_eq!(rotnax(&m, Some(FRAC_PI_2)), m);
        assert_eq!(qsprof(0.0, 0.0, FRAC_PI_2)[..9], [1.0, 0.0, 0.0, -0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn gcorg3_takes_the_jusl_offset_off_poss() {
        let m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        // Local y is world z: a top-of-steel p-line 50 up puts the origin 50 down.
        assert_eq!(gcorg3(&m, [10.0, 20.0, 30.0], [0.0, 50.0]), [10.0, 20.0, -20.0]);
    }

    #[test]
    fn the_end_directions_point_away_from_each_other_along_z() {
        let mut m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        m[9..12].copy_from_slice(&[0.0; 3]);
        let e = SectionEnds { poss: [0.0; 3], pose: [1000.0, 0.0, 0.0], drns: [-1.0, 0.0, 0.0], drne: [1.0, 0.0, 0.0], bang_hundredths: 0 };
        let (start, start_dir, end, end_dir) = local_ends(&m, &e);
        assert_eq!((start, end), ([0.0; 3], [0.0, 0.0, 1000.0]));
        assert_eq!((start_dir, end_dir), ([0.0, 0.0, 1.0], [-0.0, -0.0, -1.0]));
        // Unset directions are square ends.
        let e = SectionEnds { drns: [0.0; 3], drne: [0.0; 3], ..e };
        let (_, start_dir, _, end_dir) = local_ends(&m, &e);
        assert_eq!((start_dir, end_dir), ([0.0, 0.0, 1.0], [-0.0, -0.0, -1.0]));
    }

    #[test]
    fn a_square_cut_profile_sweeps_to_its_outline_times_the_length() {
        let mut m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        m[9..12].copy_from_slice(&[0.0; 3]);
        let e = SectionEnds { poss: [0.0; 3], pose: [1000.0, 0.0, 0.0], drns: [-1.0, 0.0, 0.0], drne: [1.0, 0.0, 0.0], bang_hundredths: 0 };
        let section = concat(&from_world(&WorldFrame::WORLD), &m);
        let outline = [[-50.0, -100.0], [50.0, -100.0], [50.0, 100.0], [-50.0, 100.0]];
        let aabb = swept_outline(&section, &qsprof(0.0, 0.0, FRAC_PI_2), local_ends(&m, &e), &outline).unwrap();
        assert_eq!(aabb, [0.0, -50.0, -100.0, 1000.0, 50.0, 100.0]);
    }

    #[test]
    fn a_mitred_end_reaches_further_on_one_side() {
        // The end plane turned 45° about local y: z = 1000 − x along it.
        let mut m = gscori(&ends([0.0; 3], [1000.0, 0.0, 0.0], 0)).unwrap();
        m[9..12].copy_from_slice(&[0.0; 3]);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        // Local x is world y, local z world x: DRNE (s, s, 0) is local (s, 0, s).
        let e = SectionEnds { poss: [0.0; 3], pose: [1000.0, 0.0, 0.0], drns: [-1.0, 0.0, 0.0], drne: [s, s, 0.0], bang_hundredths: 0 };
        let section = concat(&from_world(&WorldFrame::WORLD), &m);
        let outline = [[-50.0, 0.0], [50.0, 0.0]];
        let aabb = swept_outline(&section, &qsprof(0.0, 0.0, FRAC_PI_2), local_ends(&m, &e), &outline).unwrap();
        assert!((aabb[3] - 1050.0).abs() < 1e-9 && aabb[0] == 0.0, "{aabb:?}");
    }
}
