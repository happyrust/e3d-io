//! Candidate rules for the SPAMAP codec and the built-in AABB
//! (`.kiro/specs/write-path-phase-3`, tasks 5.2 and 6.1): assumptions about
//! E3D_Core, each with what it rests on, for Codec_Check to hold against the
//! corpus. They reach a rule set only through `RuleSet::candidates`; nothing
//! that writes a database names this module.
//!
//! What they rest on: the SPAMAP census
//! (`docs/evidence/2026-10-03-spamap-census.md`), the 28 269 entries of the
//! four corpus databases with a table, and the native BOX `24384/24777`
//! (`docs/plans/2026-10-03-write-path-phase-3-milestone-b-plan.md` §2, §6).

use std::collections::HashMap;
use std::sync::OnceLock;

use e3d_attlib::db1_hash;

use super::aabb::{multiply, Link, WorldFrame, IDENTITY};
use super::{Axis, EntryBoxes, SpatialState, UndecodableAttr};
use crate::core_rules::{candidate, CandidatePick};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;

/// One candidate per rule: what Codec_Check runs by default.
pub fn pick() -> CandidatePick {
    CandidatePick {
        rounding: Some(round_to_nearest),
        word_sign: Some(SIGNED_WORDS),
        short_axis: Some(last_shortest_axis),
        zero_extent: Some(zero_extent_by_bucket_rule),
        bucket: Some(bucket_by_extent),
        key0: Some(key0_in_signed_word),
        entries_k: Some(one_entry),
        flags: Some(flags_from_obst),
        coverage: Some(coverage_seen_in_corpus),
        ori_form: Some(super::rules::ori_by_gtori1),
        compose: Some(super::rules::every_pose_from_the_element_up),
        box_aabb: Some(super::rules::box_by_mbxbox),
        cyli_aabb: Some(super::rules::cylinder_by_end_circles),
        cone_aabb: Some(super::rules::cone_by_end_circles),
        pyramid_aabb: Some(super::rules::pyramid_by_corners),
        members: Some(super::rules::imap_3_into_imap_5),
        degenerate: Some(super::rules::degenerate_below_half),
        arithmetic: Some(super::rules::double_precision),
        branch_walk: Some(walk_tail_first_then_the_head),
        branch_member_box: Some(member_box_from_catalogue),
        branch_tube_spec: Some(tube_spec_from_the_catalogue),
        branch_tube_box: Some(tube_box_by_the_two_routines),
        branch_tube_condition: Some(segment_holds_by_the_conjunction),
        branch_connect: Some(connects_by_limpoks_quantities),
        branch_atta_break: Some(atta_breaks_by_its_spkbrk),
        branch_flags: Some(flags_by_the_three_bits),
        branch_hngt_variants: Some(hngt_attributes_by_owner_noun),
    }
}

// --- spamap.rounding ---------------------------------------------------------------

/// Each of min and max to the nearest 0.1 mm, halves away from zero. Nothing
/// rests on it yet: every corpus entry is already in 0.1 mm, and the native
/// BOX `24384/24777` (milestone B plan §3.3) is the first sample that can tell.
pub fn round_to_nearest(min_mm: f64, max_mm: f64) -> (i64, i64) {
    ((min_mm * 10.0).round() as i64, (max_mm * 10.0).round() as i64)
}

/// Min down and max up to the 0.1 mm grid, so the box never shrinks. A hair
/// of tolerance keeps a value already on the grid (8495.000000000001) on it.
pub fn round_outward(min_mm: f64, max_mm: f64) -> (i64, i64) {
    const ON_GRID: f64 = 1e-6;
    ((min_mm * 10.0 + ON_GRID).floor() as i64, (max_mm * 10.0 - ON_GRID).ceil() as i64)
}

// --- spamap.word_sign --------------------------------------------------------------

/// Coordinates are signed 32-bit words: negative mins are stored in two's
/// complement (the native BOX's minx `4294937282` is −30014), and Key0 =
/// N × 10^8 + signed min reads 28 269 of 28 269 entries that way.
pub const SIGNED_WORDS: candidate::WordSign =
    candidate::WordSign { encode: encode_signed, decode: decode_signed, range: (i32::MIN as i64, i32::MAX as i64) };

fn encode_signed(value: i64) -> Option<u32> {
    i32::try_from(value).ok().map(|value| value as u32)
}

fn decode_signed(word: u32) -> i64 {
    i64::from(word as i32)
}

// --- spamap.short_axis -------------------------------------------------------------

/// The axis of least extent in 0.1 mm; among equal ones the last, z before y
/// before x. Key0's axis is a shortest one in 28 269 of 28 269 entries, and
/// the last of the tied ones in all 6 236 ties.
pub fn last_shortest_axis(extents: [i64; 3]) -> Axis {
    let least = extents.iter().copied().min().expect("three extents");
    let last = extents.iter().rposition(|&extent| extent == least).expect("the least is among them");
    Axis::ALL[last]
}

// --- spamap.zero_extent ------------------------------------------------------------

/// Nothing special: an extent of 0 is below the first bucket boundary like
/// any small one. `ams251142_0001`'s 138 flat entries and `ams7999_0001`'s
/// point entries all sit in bucket 1.
pub fn zero_extent_by_bucket_rule(_axis: Axis) -> Option<u8> {
    None
}

// --- spamap.bucket -----------------------------------------------------------------

/// The short-axis extent in 0.1 mm against 600 / 2 000 / 6 000 / 20 000, each
/// boundary in the upper bucket. The first three have corpus samples on the
/// boundary landing above it; the fourth is only known to lie in
/// (19 800, 21 200].
pub fn bucket_by_extent(extent: i64) -> Option<u8> {
    match extent {
        ..0 => None,
        0..600 => Some(1),
        600..2_000 => Some(2),
        2_000..6_000 => Some(3),
        6_000..20_000 => Some(4),
        _ => Some(5),
    }
}

// --- spamap.key0 -------------------------------------------------------------------

/// `N × 10^8 + min` with `N = 6 × axis + bucket`, held in a non-negative
/// signed 32-bit word.
pub fn key0_in_signed_word(axis: Axis, bucket: u8, min: i64) -> Result<u32, (i64, i64)> {
    const STEP: i64 = 100_000_000;
    let base = (6 * axis as i64 + i64::from(bucket)) * STEP;
    let key0 = base + min;
    if (0..=i64::from(i32::MAX)).contains(&key0) {
        Ok(key0 as u32)
    } else {
        Err((-base, i64::from(i32::MAX) - base))
    }
}

// --- spamap.entries_k --------------------------------------------------------------

/// One entry, k = 0, with the element's own box. Wrong for the elements with
/// two entries — 118 in `ams8000_0001`, 2 634 in `ams7999_0001` — whose k = 1
/// entry has a box of its own; Codec_Check counts them.
pub fn one_entry(_refno: RefNo, _state: &dyn SpatialState, aabb: [i64; 6]) -> Result<EntryBoxes, UndecodableAttr> {
    Ok(EntryBoxes::Entries(vec![(0, aabb)]))
}

// --- spamap.flags ------------------------------------------------------------------

/// A BOX's or CYLI's flags are its `OBST`: every BOX and CYLI entry in the
/// corpus has flags 2, and the native BOX's `OBST` is 2. Other nouns are not
/// covered — pipe components have no `OBST` and flags 0, 2, 3, 6.
pub fn flags_from_obst(refno: RefNo, state: &dyn SpatialState, _k: u32) -> Result<Option<u32>, UndecodableAttr> {
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    if noun != db1_hash("BOX") && noun != db1_hash("CYLI") {
        return Ok(None);
    }
    Ok(match state.attr(refno, db1_hash("OBST"))? {
        Some(DescriptorValue::Word { raw, .. }) => Some(raw),
        Some(DescriptorValue::Int(value)) => Some(value as u32),
        _ => None,
    })
}

// --- spamap.coverage ---------------------------------------------------------------

/// Geometric where every corpus element of the noun has an entry, not where
/// none has, unsaid where some have (BRAN, PJOI, SCOJ: something besides the
/// noun decides) or the corpus has no element of the noun.
pub fn coverage_seen_in_corpus(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr> {
    static SEEN: OnceLock<HashMap<u32, bool>> = OnceLock::new();
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    Ok(SEEN
        .get_or_init(|| {
            let geometric = GEOMETRIC_IN_CORPUS.iter().map(|noun| (db1_hash(noun), true));
            let not = NOT_GEOMETRIC_IN_CORPUS.iter().map(|noun| (db1_hash(noun), false));
            geometric.chain(not).collect()
        })
        .get(&noun)
        .copied())
}

/// Nouns every corpus element of which has an entry (census, 2026-10-03).
const GEOMETRIC_IN_CORPUS: &[&str] = &[
    "ATTA", "BEND", "BOX", "CAP", "CONE", "COUP", "CTOR", "CTRAY", "CWBRAN", "CYLI", "DATU", "DISH", "ELBO", "ELCONN",
    "EXTR", "FBLI", "FITT", "FLAN", "FTUB", "GASK", "HELE", "HROD", "INST", "NOZZ", "OLET", "PANE", "PCLA", "PCOM",
    "PFIT", "PNOD", "PYRA", "REDU", "RNODE", "RTOR", "SCLA", "SCTN", "SLCY", "SNOU", "STRT", "TEE", "VALV", "VTWA",
    "WELD",
];

/// Nouns no corpus element of which has an entry (census, 2026-10-03).
const NOT_GEOMETRIC_IN_CORPUS: &[&str] = &[
    "CATA", "CATE", "CONSEQ", "CTBEND", "CTMTRL", "CTRISE", "CTSTRA", "CTTEE", "CWAY", "DATA", "DBMDAT", "DBMETA",
    "DTSE", "EQUI", "FRMW", "HANG", "HATTA", "HVAC", "LNKI", "LNKS", "LOOP", "MNUM", "NBOX", "NCON", "NCYL", "NPYR",
    "NXTR", "PAVE", "PIPE", "PLOO", "POINTR", "RATTA", "REST", "RPATH", "RTFEAT", "SBFR", "SECT", "SITE", "SNOD",
    "SPEC", "SPWL", "STRU", "SUBE", "SUBJ", "SUBS", "TATTA", "TEXT", "TMPL", "VERT", "WORL", "ZONE",
];

// --- aabb.ori_form -----------------------------------------------------------------

/// Three angles in degrees about x, y and z, turned in that order about the
/// owner's fixed axes: R = Rz · Ry · Rx. The native BOX's EQUI `24384/24776`
/// stores `[180, 0, −175]` for "Y is N 5 W and Z is D" (2026-09-22 evidence
/// §1 step 3), which this reads exactly; with the middle angle 0 it cannot
/// tell where y turns.
pub fn ori_degrees_x_then_y_then_z(ori: &DescriptorValue) -> Option<[[f64; 3]; 3]> {
    let [x, y, z] = three_angles(ori)?;
    Some(multiply(&about_z(z), &multiply(&about_y(y), &about_x(x))))
}

/// The same angles with y turned first: R = Rz · Rx · Ry. Reads that EQUI
/// the same; differs wherever the middle angle is not 0.
pub fn ori_degrees_y_then_x_then_z(ori: &DescriptorValue) -> Option<[[f64; 3]; 3]> {
    let [x, y, z] = three_angles(ori)?;
    Some(multiply(&about_z(z), &multiply(&about_x(x), &about_y(y))))
}

fn three_angles(ori: &DescriptorValue) -> Option<[f64; 3]> {
    match ori {
        DescriptorValue::RealArray(degrees) if degrees.len() == 3 => Some([degrees[0], degrees[1], degrees[2]]),
        _ => None,
    }
}

fn about_x(degrees: f64) -> [[f64; 3]; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]]
}

fn about_y(degrees: f64) -> [[f64; 3]; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]]
}

fn about_z(degrees: f64) -> [[f64; 3]; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]]
}

// --- aabb.compose ------------------------------------------------------------------

/// Every link's pose counts, each in its owner's frame: the world frame is
/// the top link's pose, the next link's within it, and so on down to the
/// element's own. A link without POS sits on its owner's origin, one without
/// ORI on its owner's axes. The native BOX's own POS and ORI are 0, its pose
/// is its EQUI's, and its ZONE and SITE sit on the origin (milestone B plan
/// §2).
pub fn every_pose_in_its_owners_frame(chain: &[Link]) -> Option<WorldFrame> {
    Some(chain.iter().rev().fold(WorldFrame::WORLD, |frame, link| {
        frame.then(link.pos_mm.unwrap_or([0.0; 3]), link.rotation.unwrap_or(IDENTITY))
    }))
}

// --- aabb.cyli ---------------------------------------------------------------------

/// The world bound of the box of these half-lengths along the frame's own
/// axes, centred on its origin.
fn bound_own_box(frame: &WorldFrame, half_mm: [f64; 3]) -> [f64; 6] {
    let mut aabb = [0.0; 6];
    for axis in 0..3 {
        let reach: f64 = (0..3).map(|own| frame.rotation[axis][own].abs() * half_mm[own]).sum();
        aabb[axis] = frame.origin_mm[axis] - reach;
        aabb[axis + 3] = frame.origin_mm[axis] + reach;
    }
    aabb
}

/// A CYLI centred on its origin with its axis along its own z, bounded
/// exactly: per world axis, half the height times the axis' lean into it,
/// plus the radius times the reach of an end disc, √(1 − lean²).
pub fn cylinder_about_its_centre(frame: &WorldFrame, diam_mm: f64, heig_mm: f64) -> [f64; 6] {
    let (radius, half_height) = (diam_mm.abs() / 2.0, heig_mm.abs() / 2.0);
    let mut aabb = [0.0; 6];
    for axis in 0..3 {
        let lean = frame.rotation[axis][2];
        let reach = lean.abs() * half_height + radius * (1.0 - lean * lean).max(0.0).sqrt();
        aabb[axis] = frame.origin_mm[axis] - reach;
        aabb[axis + 3] = frame.origin_mm[axis] + reach;
    }
    aabb
}

/// The same cylinder bounded by its own box `[±r, ±r, ±h/2]` turned into the
/// world: as tight as the exact bound while no world axis has two of its own
/// axes leaning into it, looser otherwise.
pub fn cylinder_by_its_own_box(frame: &WorldFrame, diam_mm: f64, heig_mm: f64) -> [f64; 6] {
    let radius = diam_mm.abs() / 2.0;
    bound_own_box(frame, [radius, radius, heig_mm.abs() / 2.0])
}

// --- aabb.degenerate ---------------------------------------------------------------

/// A size of zero measures as 0.5 mm, one below zero as its magnitude. The
/// two CYLI of DIAM 0 and HEIG 0 in TES023 (`17419/184`, `17419/284`) are
/// stored as boxes 0.5 mm on every axis about their origin; that cannot tell
/// a size of 0.5 from a least extent of 0.5 laid on the box afterwards.
pub fn zero_as_half_a_millimetre(size_mm: f64) -> Option<f64> {
    Some(if size_mm == 0.0 { 0.5 } else { size_mm.abs() })
}

/// A size below zero measures as its magnitude and zero as zero: a flat box,
/// a cylinder of no height. Misses the two TES023 CYLI above.
pub fn size_as_its_magnitude(size_mm: f64) -> Option<f64> {
    Some(size_mm.abs())
}

// --- spamap.branch.walk -------------------------------------------------------------

/// The members from the last to the first, then the owner; an owner with no
/// members leaves exactly its own head (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
/// `spamap.branch.walk`, points 6 and 7). The order is structure, not a rule,
/// so this candidate reads only the member list.
pub fn walk_tail_first_then_the_head(
    owner: RefNo,
    state: &dyn SpatialState,
) -> Result<Option<super::branch::WalkPlan>, UndecodableAttr> {
    let Some(members) = state.members(owner) else { return Ok(None) };
    let mut order: Vec<(RefNo, super::branch::EntryKind)> = members
        .into_iter()
        .rev()
        .map(|member| (member, super::branch::EntryKind::Tube))
        .collect();
    order.push((owner, super::branch::EntryKind::Head));
    Ok(Some(super::branch::WalkPlan { order }))
}

// --- spamap.branch.member_box -------------------------------------------------------

/// `MBXPOI`'s point box: the member's world origin with no extension. The
/// catalogue box (`MBXCOM`'s `GMRE` / `GMSE` primitives through `MBXCAT`) needs
/// catalogue geometry and is not closed form, so this candidate covers only the
/// invalid-box case (`spamap.branch.member_box`, "闭式可算与须目录几何集（D1）").
pub fn member_box_from_catalogue(inputs: &super::branch::MemberInputs<'_>) -> Option<super::branch::MemberGeometry> {
    inputs.origin_mm.map(super::branch::MemberGeometry::Point)
}

// --- spamap.branch.tube_spec --------------------------------------------------------

/// The type, diameter and flags `MGTUBE` reads: `GTYP` off the geometry
/// primitive for the type, the largest `PDIA` for the diameter, and the three
/// logicals `OBST` / insulation pack into the flags
/// (`spamap.branch.tube_spec`, and `spamap.branch.flags` for the bits).
///
/// The catalogue walk this needs is `MBXCOM`'s, which the reader already owns;
/// this candidate reads the spec element's own `GTYP` and `PDIA` when the
/// spec's geometry set holds them, and answers `None` otherwise.
pub fn tube_spec_from_the_catalogue(inputs: &super::branch::SpecInputs<'_>) -> Option<super::branch::TubeSpec> {
    let spec = inputs.spec;
    let type_word = match inputs.state.attr(spec, db1_hash("GTYP")).ok().flatten()? {
        DescriptorValue::Word { raw, .. } => raw,
        DescriptorValue::Int(value) => value as u32,
        _ => return None,
    };
    let diameter_mm = match inputs.state.attr(spec, db1_hash("PDIA")).ok().flatten()? {
        DescriptorValue::Real(value) => value,
        DescriptorValue::RealArray(values) => *values.first()?,
        _ => return None,
    };
    let obst = match inputs.state.attr(spec, db1_hash("OBST")).ok().flatten() {
        Some(DescriptorValue::Word { raw, .. }) => raw,
        Some(DescriptorValue::Int(value)) => value as u32,
        _ => 0,
    };
    // Bits 0 and 1 are OBST's two values; bit 2 needs the insulation context,
    // which this candidate does not read.
    let flags = match obst {
        1 => 1,
        2 => 2,
        _ => 0,
    };
    Some(super::branch::TubeSpec { spec, type_word, diameter_mm, flags })
}

// --- spamap.branch.tube_box ---------------------------------------------------------

/// The two box routines (`spamap.branch.tube_box`): a TUBE's box is the union
/// of its two end circles' projections, half-extent `radius · √(1 − u_i²)` per
/// world axis; anything else is the oriented box about the segment's midpoint
/// with half-lengths `(diameter, length, second section) / 2`.
pub fn tube_box_by_the_two_routines(
    segment: &super::branch::SegmentEnds,
    spec: &super::branch::TubeSpec,
) -> Option<[f64; 6]> {
    let [first, second] = segment.ends_mm;
    let delta = [second[0] - first[0], second[1] - first[1], second[2] - first[2]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if length <= 0.0 || !length.is_finite() {
        return None;
    }
    if spec.type_word == 631_901 {
        // MBXCIR: per world axis, the circle's projection about each centre.
        let axis = [delta[0] / length, delta[1] / length, delta[2] / length];
        let radius = spec.diameter_mm.abs() / 2.0;
        let mut aabb = [0.0; 6];
        for i in 0..3 {
            let reach = radius * (1.0 - axis[i] * axis[i]).max(0.0).sqrt();
            let (low, high) = if first[i] <= second[i] { (first[i], second[i]) } else { (second[i], first[i]) };
            aabb[i] = low - reach;
            aabb[i + 3] = high + reach;
        }
        Some(aabb)
    } else {
        // MBXDUC: an oriented box about the midpoint. Without the second
        // section size this candidate cannot size it, so it does not cover
        // the case.
        None
    }
}

// --- spamap.branch.tube_condition ---------------------------------------------------

/// The member conjunction: a tube component, both ends read, at least 1 mm²
/// apart, connected, and a spec; the head conjunction is the same without the
/// tube-component term (`spamap.branch.tube_condition`). Connectivity is the
/// `spamap.branch.connect` candidate's, so this one judges only what the facts
/// carry.
pub fn segment_holds_by_the_conjunction(
    facts: &super::branch::SegmentFacts,
) -> Option<Result<(), super::branch::SegmentFailure>> {
    let Some(ends) = facts.ends_mm else {
        return Some(Err(super::branch::SegmentFailure::EndMissing));
    };
    if facts.kind == super::branch::EntryKind::Tube && !facts.tube_component {
        return Some(Err(super::branch::SegmentFailure::NotTubeComponent));
    }
    let delta = [ends[1][0] - ends[0][0], ends[1][1] - ends[0][1], ends[1][2] - ends[0][2]];
    let distance2 = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
    if distance2 < 1.0 {
        return Some(Err(super::branch::SegmentFailure::TooShort { distance2_mm2: distance2 }));
    }
    if !facts.has_spec {
        return Some(Err(super::branch::SegmentFailure::NoSpec));
    }
    Some(Ok(()))
}

// --- spamap.branch.connect ----------------------------------------------------------

/// `LIMPOK`'s six quantities: a nominal-bore match, a normalisable segment,
/// two direction sines below 0.001, two perpendicular offsets below 1 mm, the
/// two ends facing each other, and a valid spec
/// (`docs/evidence/2026-11-04-spamap-branch-tube.md`, `spamap.branch.connect`).
///
/// The spec and the run-time tolerances are not in a `PPoint`, so this
/// candidate covers only the geometric half: a segment of non-zero length whose
/// two directions are within the default tolerance of it and face each other.
pub fn connects_by_limpoks_quantities(previous: &super::branch::PPoint, this: &super::branch::PPoint) -> Option<bool> {
    let segment = [
        previous.position_mm[0] - this.position_mm[0],
        previous.position_mm[1] - this.position_mm[1],
        previous.position_mm[2] - this.position_mm[2],
    ];
    let length = (segment[0] * segment[0] + segment[1] * segment[1] + segment[2] * segment[2]).sqrt();
    if length <= 0.0 || !length.is_finite() {
        return Some(false);
    }
    let unit = [segment[0] / length, segment[1] / length, segment[2] / length];
    let cross_length = |direction: [f64; 3]| {
        let cross = [
            unit[1] * direction[2] - unit[2] * direction[1],
            unit[2] * direction[0] - unit[0] * direction[2],
            unit[0] * direction[1] - unit[1] * direction[0],
        ];
        (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt()
    };
    let dot = |direction: [f64; 3]| unit[0] * direction[0] + unit[1] * direction[1] + unit[2] * direction[2];
    const ANGLE_TOLERANCE: f64 = 0.001;
    const DISTANCE_TOLERANCE_MM: f64 = 1.0;
    let s1 = cross_length(this.direction);
    let s2 = cross_length(previous.direction);
    let p1 = dot(this.direction);
    let p2 = dot(previous.direction);
    Some(
        s1 < ANGLE_TOLERANCE
            && s2 < ANGLE_TOLERANCE
            && s1 * length < DISTANCE_TOLERANCE_MM
            && s2 * length < DISTANCE_TOLERANCE_MM
            && p1 >= 0.0
            && p2 <= 0.0,
    )
}

// --- spamap.branch.atta_break -------------------------------------------------------

/// An ATTA is a break point when its own `SPKBRK` is set, given the session's
/// break mode is the default (`spamap.branch.atta_break`). The mode is a
/// Core_IDB global no database holds, so this candidate reads the attribute.
pub fn atta_breaks_by_its_spkbrk(atta: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr> {
    if state.noun(atta) != Some(db1_hash("ATTA")) {
        return Ok(None);
    }
    Ok(match state.attr(atta, db1_hash("SPKBRK"))? {
        Some(DescriptorValue::Word { raw, .. }) => Some(raw != 0),
        Some(DescriptorValue::Int(value)) => Some(value != 0),
        _ => Some(false),
    })
}

// --- spamap.branch.flags ------------------------------------------------------------

/// Bits 0 and 1 from the geometry primitive's `OBST`, bit 2 from the insulation
/// context (`spamap.branch.flags`, points five and six); `MGTUBE` packs all
/// three into the flags word it hands on, which is `TubeSpec::flags`. For a
/// member's k = 0 the one covered sub-case is the invalid-box one, where the
/// flags array stays zero (point five). A member's catalogue-box flags need the
/// geometry primitive's `OBST`, which a `MemberGeometry` does not carry, so that
/// case is `None` — not covered, which counts as the rule pending.
pub fn flags_by_the_three_bits(
    kind: super::branch::EntryKind,
    member: Option<&super::branch::MemberGeometry>,
    spec: Option<&super::branch::TubeSpec>,
) -> Option<u32> {
    match (kind, member) {
        (super::branch::EntryKind::Member, Some(super::branch::MemberGeometry::Point(_))) => Some(0),
        (super::branch::EntryKind::Member, _) => None,
        _ => spec.map(|spec| spec.flags),
    }
}

// --- spamap.branch.hngt_variants ----------------------------------------------------

/// BRAN, TRUNNI and LUG read a member's spec from `LSTU` and the head's from
/// `HSTU`; HANG and SUPC read `LSRO` and `HSRO`. Nothing else branches on the
/// owner noun (`spamap.branch.hngt_variants`).
pub fn hngt_attributes_by_owner_noun(noun: u32) -> Option<super::branch::BranchAttrs> {
    let branch_like = ["BRAN", "TRUNNI", "LUG"];
    let rod_like = ["HANG", "SUPC"];
    if branch_like.iter().any(|name| db1_hash(name) == noun) {
        Some(super::branch::BranchAttrs { member_spec: "LSTU", head_spec: "HSTU" })
    } else if rod_like.iter().any(|name| db1_hash(name) == noun) {
        Some(super::branch::BranchAttrs { member_spec: "LSRO", head_spec: "HSRO" })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortest_axis_takes_the_last_of_a_tie() {
        assert_eq!(last_shortest_axis([5, 3, 9]), Axis::Y);
        assert_eq!(last_shortest_axis([3, 3, 9]), Axis::Y);
        assert_eq!(last_shortest_axis([3, 3, 3]), Axis::Z);
    }

    #[test]
    fn bucket_boundaries_belong_to_the_upper_bucket() {
        let buckets: Vec<Option<u8>> =
            [-1, 0, 599, 600, 1_999, 2_000, 5_999, 6_000, 19_999, 20_000].into_iter().map(bucket_by_extent).collect();
        assert_eq!(buckets, [None, Some(1), Some(1), Some(2), Some(2), Some(3), Some(3), Some(4), Some(4), Some(5)]);
    }

    /// Requirement 4.20's entry (x short, bucket 3, minx 8495), the native
    /// BOX's negative min, the evidence's `24384/2869` (N 16), and
    /// requirement 4.12's limit for N = 17.
    #[test]
    fn key0_matches_the_entries_e3d_wrote() {
        assert_eq!(key0_in_signed_word(Axis::X, 3, 8_495), Ok(300_008_495));
        assert_eq!(key0_in_signed_word(Axis::X, 3, -30_014), Ok(299_969_986));
        assert_eq!(key0_in_signed_word(Axis::Z, 4, 20_129), Ok(1_600_020_129));
        assert_eq!(key0_in_signed_word(Axis::Z, 5, 500_000_000), Err((-1_700_000_000, 447_483_647)));
    }

    #[test]
    fn rounding_keeps_grid_values_and_the_outward_candidate_never_shrinks() {
        assert_eq!(round_to_nearest(849.5, 1150.5), (8_495, 11_505));
        assert_eq!(round_outward(849.5, 1150.5), (8_495, 11_505));
        assert_eq!(round_outward(1800.1, 2200.1), (18_001, 22_001));
        assert_eq!(round_outward(-0.04, 0.04), (-1, 1));
    }

    /// "Y is N 5 W and Z is D": x points W 5 S, y N 5 W, z down.
    #[test]
    fn the_native_boxs_equi_orientation_reads_as_its_tty_line() {
        let (sin, cos) = 5f64.to_radians().sin_cos();
        let expected = [[-cos, -sin, 0.0], [-sin, cos, 0.0], [0.0, 0.0, -1.0]];
        let ori = DescriptorValue::RealArray(vec![180.0, 0.0, -175.0]);
        for read in [ori_degrees_x_then_y_then_z, ori_degrees_y_then_x_then_z] {
            let rotation = read(&ori).expect("three angles");
            for (row, expected) in rotation.iter().zip(&expected) {
                for (cell, expected) in row.iter().zip(expected) {
                    assert!((cell - expected).abs() < 1e-12, "{rotation:?}");
                }
            }
        }
        let tilted = DescriptorValue::RealArray(vec![30.0, 20.0, 10.0]);
        assert_ne!(ori_degrees_x_then_y_then_z(&tilted), ori_degrees_y_then_x_then_z(&tilted));
        assert_eq!(ori_degrees_x_then_y_then_z(&DescriptorValue::Real(1.0)), None);
    }

    #[test]
    fn signed_words_round_trip() {
        assert_eq!((SIGNED_WORDS.encode)(-30_014), Some(4_294_937_282));
        assert_eq!((SIGNED_WORDS.decode)(4_294_937_282), -30_014);
        assert_eq!((SIGNED_WORDS.encode)(i64::from(i32::MAX) + 1), None);
    }
}
