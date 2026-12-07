//! Confirmed rules of the SPAMAP codec (`.kiro/specs/write-path-phase-3`,
//! group 7): each function does what the E3D_Core routine its Evidence_Doc
//! names does, and reaches the codec only as a confirmed slot of
//! `RuleSet::confirmed` in `src/core_rules.rs`.
//!
//! Evidence: `docs/evidence/2026-10-03-spamap-encoding.md` — Core3D.dll's
//! `maplib/MAPINS`, `MAPKEY` and `MAPKY2`, core.dll's table code;
//! `docs/evidence/2026-10-03-spamap-coverage.md` — Core3D.dll's
//! `mapboxlib/MPBOX`, `maplist/MLSADD`, `dbboxlib/BOXELE` and the `IMAP` of
//! the noun dictionary; `docs/evidence/2026-10-03-spamap-branch-entries.md`
//! — Core3D.dll's `mapboxlib/MPBXBR` and the callers of `MBXGO`;
//! `docs/evidence/2026-10-03-spamap-aabb.md` and
//! `docs/evidence/2026-10-03-spamap-aabb-members.md` — the boxes
//! `mapboxlib/MPBOX2` and `dbboxlib/BOXELE` give an element.

use std::collections::HashMap;
use std::sync::OnceLock;

use e3d_attlib::db1_hash;

use super::aabb::{multiply, Link, WorldFrame, IDENTITY};
use super::{Axis, EntryBoxes, SpatialState, UndecodableAttr};
use crate::core_rules::{candidate, RuleId};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::spatial::branch::codec::BranchCodec;
use crate::spatial::branch::CatalogueUnreachable;
use crate::spatial::codec::CodecError;

// --- spamap.rounding ---------------------------------------------------------------

/// Each of min and max to the nearest 0.1 mm, halves away from zero. Core3D
/// `maplib/MAPINS` takes `f_ldnint_val(10 × (coordinate − datum × 10^8))`,
/// Fortran DNINT, and the datum is 0 on every axis while [`SIGNED_WORDS`]
/// holds the coordinates.
pub fn round_half_away_from_zero(min_mm: f64, max_mm: f64) -> (i64, i64) {
    ((min_mm * 10.0).round() as i64, (max_mm * 10.0).round() as i64)
}

// --- spamap.word_sign --------------------------------------------------------------

/// The largest coordinate magnitude, in 0.1 mm, an entry holds with a datum of
/// 0. `MAPINS` gives an axis a datum once its bound of larger magnitude reaches
/// 10^8 mm; this side of 10^9 (0.1 mm) that cannot have happened.
pub const WITHIN_DATUM: i64 = 999_999_999;

/// Signed 32-bit words: `MAPINS` stores INTEGER*4 coordinates, `MAPKY2` keeps
/// Key0 within [5 × 10^7, 1.85 × 10^9], and core.dll compares key words
/// signed. A coordinate past [`WITHIN_DATUM`] would take a datum, which the
/// entry does not hold, so it is out of reach.
pub const SIGNED_WORDS: candidate::WordSign =
    candidate::WordSign { encode: encode_signed, decode: decode_signed, range: (-WITHIN_DATUM, WITHIN_DATUM) };

fn encode_signed(value: i64) -> Option<u32> {
    (-WITHIN_DATUM..=WITHIN_DATUM).contains(&value).then_some(value as i32 as u32)
}

fn decode_signed(word: u32) -> i64 {
    i64::from(word as i32)
}

// --- spamap.short_axis and spamap.bucket ---------------------------------------------

/// The short-axis extent, in 0.1 mm, below which buckets 1 to 5 end.
const BUCKET_CEILINGS: [i64; 5] = [600, 2_000, 6_000, 20_000, 200_000];

/// The least extent, in 0.1 mm, from which `MAPKEY` takes bucket 6 on x.
const BUCKET_6_FLOOR: i64 = 200_000;

/// `MAPKEY` on the rounded box: z when its extent is at or below both others,
/// else y when at or below both others, else x — the last of tied axes; and x
/// whenever that extent is 20 m or more.
pub fn least_axis_last_of_ties(extents: [i64; 3]) -> Axis {
    let [x, y, z] = extents;
    let axis = if z <= x && z <= y {
        Axis::Z
    } else if y <= x && y <= z {
        Axis::Y
    } else {
        Axis::X
    };
    if extents[axis as usize] >= BUCKET_6_FLOOR {
        Axis::X
    } else {
        axis
    }
}

/// An extent of 0 is nothing apart: `MAPKEY` buckets it like any under 600.
pub fn leave_zero_extent_to_the_bucket(_axis: Axis) -> Option<u8> {
    None
}

/// `MAPKEY`: below 600, 2 000, 6 000, 20 000 and 200 000 (0.1 mm) buckets 1 to
/// 5, a boundary in the upper bucket; from 200 000 bucket 6.
pub fn bucket_by_mapkey(extent: i64) -> Option<u8> {
    if extent < 0 {
        return None;
    }
    let below = BUCKET_CEILINGS.iter().position(|&ceiling| extent < ceiling);
    Some(below.map_or(6, |index| index as u8 + 1))
}

// --- spamap.key0 -------------------------------------------------------------------

/// `MAPKEY` / `MAPKY2`: the short axis' min, remainder by 5 × 10^7 (truncated,
/// as Fortran MOD), held within ±5 × 10^7, plus 10^8 × (6 × axis + bucket).
/// Every min is represented; only a bucket no rule gives could overflow.
pub fn key0_by_mapky2(axis: Axis, bucket: u8, min: i64) -> Result<u32, (i64, i64)> {
    const STEP: i64 = 100_000_000;
    const WRAP: i64 = 50_000_000;
    let key0 = (min % WRAP).clamp(-WRAP, WRAP) + STEP * (6 * axis as i64 + i64::from(bucket));
    match i32::try_from(key0) {
        Ok(key0) if key0 >= 0 => Ok(key0 as u32),
        _ => Err((1, 0)),
    }
}

// --- spamap.entries_k --------------------------------------------------------------

/// Whether `mapboxlib/MPBOX` hands an element of the noun to
/// `mapboxlib/MPBXBR` — BRAN, and the nouns whose `HNGT` is set
/// (`HTCOMP`) — which records each of its members and the tube leaving it,
/// and the element itself by its head tube alone.
pub fn records_its_members(noun: u32) -> bool {
    noun == db1_hash("BRAN") || noun_in(&HNGT_SET, HNGT, noun)
}

/// The entries Core3D gives an element: one, k = 0, with its own box, from
/// `mapboxlib/MPBOX2` — `MBXGO`'s one other caller, `mapboxlib/MPBXBR`,
/// maps only the elements [`records_its_members`] names and their members.
/// There a member's k = 1 entry is the tube leaving it, and the element's
/// own entry its head tube, both boxed from catalogue P-points and the tube
/// spec's bore, which e3d-io does not read: missing input (requirement 6.15).
pub fn entries_by_mpbox(refno: RefNo, state: &dyn SpatialState, aabb: [i64; 6]) -> Result<EntryBoxes, UndecodableAttr> {
    if state.noun(refno).is_some_and(records_its_members) {
        return Ok(EntryBoxes::MissingInput("the head tube, boxed by MPBXBR from catalogue P-points and the tube spec"));
    }
    if state.owner(refno).and_then(|owner| state.noun(owner)).is_some_and(records_its_members) {
        return Ok(EntryBoxes::MissingInput("the tube leaving it, boxed by MPBXBR from catalogue P-points and the tube spec"));
    }
    Ok(EntryBoxes::Entries(vec![(0, aabb)]))
}

// --- spamap.flags ------------------------------------------------------------------

/// The flags of the k = 0 entry `mapboxlib/MPBOX2` gives an element:
/// `maplib/MAPINS` adds 1, 2, 4 for three logicals, which `mapboxlib/MBXGO`
/// clears unless `MPBOX` found flags enabled up the owner chain.
///
/// - With a `WBOX`, `MPBOX2` sets logical OBST for an `OBST` of 1 to 3.
/// - Without, `dbboxlib/BOXELE` sets it for an `OBST` of 1 or 2 before it
///   boxes the element by its box type; for an `IMAP` 5 element `MPBOX2`
///   then runs `BOXELE` on each `IMAP` 3 member with the same logicals.
/// - Unsaid where `BOXELE`'s box type passes the logicals on or sets one
///   (the nouns outside [`FLAGS_BY_OBST_ALONE`]), for a UDET, and in branch
///   and hanger trees, whose flags `MPBXBR` takes from catalogue geometry
///   and the tube spec.
pub fn flags_by_mpbox(refno: RefNo, state: &dyn SpatialState, _k: u32) -> Result<Option<u32>, UndecodableAttr> {
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    let owner_records_members = state.owner(refno).and_then(|owner| state.noun(owner)).is_some_and(records_its_members);
    if records_its_members(noun) || owner_records_members {
        return Ok(None);
    }
    let Some(enabled) = flags_enabled(refno, state)? else { return Ok(None) };
    if !enabled {
        return Ok(Some(0));
    }
    if state.attr(refno, db1_hash("WBOX"))?.is_some() {
        return Ok(Some(obst_bit(refno, state, 3)?));
    }
    if UNCATALOGUED_POINT_NOUNS.iter().any(|name| db1_hash(name) == noun) {
        // Box type 24: BOXELE sets the OBST bit before the switch, and with no
        // catalogue MBXCMP fails before MBXCAT could touch the logicals.
        return Ok(match mbxcmp_finds_no_catalogue(refno, state)? {
            Some(true) => Some(obst_bit(refno, state, 2)?),
            _ => None,
        });
    }
    // MBXSTL's two-end box of a SCTN without a catalogue leaves the logicals alone.
    let uncatalogued_section = noun == db1_hash("SCTN") && spre_is_unset(refno, state)?;
    if !uncatalogued_section && !noun_in(&OBST_ALONE_SET, FLAGS_BY_OBST_ALONE, noun) {
        return Ok(None);
    }
    obst_and_imap3_members(refno, state, noun)
}

/// The k = 0 flags of a SCTN `MBXSTL` sweeps a catalogue profile along:
/// [`flags_by_mpbox`]'s OBST bits of the element and its `IMAP` 3 members,
/// with `profile_bits`, the logicals `dbboxlib/MBXGST` sets from the OBST
/// of the geometry set's members. Unsaid with a `WBOX`, where `MPBOX2`
/// does not call `BOXELE`.
pub(crate) fn flags_of_a_profiled_section(refno: RefNo, state: &dyn SpatialState, profile_bits: u32) -> Result<Option<u32>, UndecodableAttr> {
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    let Some(enabled) = flags_enabled(refno, state)? else { return Ok(None) };
    if !enabled {
        return Ok(Some(0));
    }
    if state.attr(refno, db1_hash("WBOX"))?.is_some() {
        return Ok(None);
    }
    Ok(obst_and_imap3_members(refno, state, noun)?.map(|flags| flags | profile_bits))
}

/// `BOXELE`'s OBST bit of the element and, for an `IMAP` 5 element, of
/// each `IMAP` 3 member `MPBOX2` runs `BOXELE` on.
fn obst_and_imap3_members(refno: RefNo, state: &dyn SpatialState, noun: u32) -> Result<Option<u32>, UndecodableAttr> {
    let mut flags = obst_bit(refno, state, 2)?;
    let Some(imap) = soft_imap(refno, noun, state)? else { return Ok(None) };
    if imap == 5 {
        let Some(members) = state.members(refno) else { return Ok(None) };
        for member in members {
            let Some(member_noun) = state.noun(member) else { continue };
            match soft_imap(member, member_noun, state)? {
                Some(3) if noun_in(&OBST_ALONE_SET, FLAGS_BY_OBST_ALONE, member_noun) => flags |= obst_bit(member, state, 2)?,
                Some(3) | None => return Ok(None),
                Some(_) => {}
            }
        }
    }
    Ok(Some(flags))
}

/// `mapboxlib/MPBOX` up the owner chain from the element itself: enabled at
/// a `DDEP` of 1 but on [`DDEP_DOES_NOT_ENABLE`], or at one of
/// [`ENABLE_FLAGS`]; not at the WORL or where an owner cannot be found.
pub(crate) fn flags_enabled(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr> {
    let mut at = refno;
    for _ in 0..OWNER_CHAIN_DEPTH {
        let Some(noun) = state.noun(at) else { return Ok(Some(false)) };
        let ddep = matches!(
            state.attr(at, db1_hash("DDEP"))?,
            Some(DescriptorValue::Int(1)) | Some(DescriptorValue::Word { raw: 1, .. })
        );
        if (ddep && !DDEP_DOES_NOT_ENABLE.iter().any(|name| db1_hash(name) == noun))
            || ENABLE_FLAGS.iter().any(|name| db1_hash(name) == noun)
        {
            return Ok(Some(true));
        }
        if noun == db1_hash("WORL") {
            return Ok(Some(false));
        }
        let Some(owner) = state.owner(at) else { return Ok(Some(false)) };
        at = owner;
    }
    Ok(None)
}

/// The logical `GATIN1` of `OBST` sets: bit `OBST − 1` for an `OBST` of 1 to
/// `highest`.
pub(crate) fn obst_bit(refno: RefNo, state: &dyn SpatialState, highest: i64) -> Result<u32, UndecodableAttr> {
    let obst = match state.attr(refno, db1_hash("OBST"))? {
        Some(DescriptorValue::Int(value)) => i64::from(value),
        Some(DescriptorValue::Word { raw, .. }) => i64::from(raw as i32),
        _ => 0,
    };
    Ok(if (1..=highest).contains(&obst) { 1 << (obst - 1) } else { 0 })
}

static OBST_ALONE_SET: OnceLock<Vec<u32>> = OnceLock::new();

/// Owner levels `flags_enabled` climbs before it gives up, against a cycle.
const OWNER_CHAIN_DEPTH: usize = 64;

/// The nouns at which `MPBOX` enables flags whatever their `DDEP`.
pub(crate) const ENABLE_FLAGS: &[&str] = &["SITE", "BLOCK", "SSOWLD", "HBLWLD"];

/// The nouns whose `DDEP` of 1 does not enable flags.
pub(crate) const DDEP_DOES_NOT_ENABLE: &[&str] = &["TPWL", "APPLDW", "TRNWLD", "FEMWLD"];

/// The nouns of the box types `dbboxlib/BOXELE` computes without touching
/// the logicals — `DB_Model::getBoxType` 2 to 17 and 20 to 22; types 1, 18,
/// 19 and 23 hand them on to catalogue geometry or set one.
pub(crate) const FLAGS_BY_OBST_ALONE: &[&str] = &[
    "CYLI", "NCYL", "BOX", "PVOL", "RPLA", "XCELL", "NBOX", "DISH", "NDIS", "CONE", "NCON", "SNOU", "NSNO", "PYRA",
    "NPYR", "CTOR", "RTOR", "NCTO", "NRTO", "EXTR", "REVO", "NREV", "NXTR", "LOOP", "PANE", "PLOO", "PALJ", "SLCY",
    "NSLC", "POHE", "GRDM", "POGO", "DRAW", "BOUN", "POLYHE", "NPOLYH", "POIN", "IPOI", "TPOI", "PAVE", "VERT",
    "LOAP", "DATU", "POINTR", "SELJ", "SEVE", "PNOD", "SNOD", "CABLE", "POINSP", "CURVE", "PLDATU",
];

// --- aabb.degenerate ---------------------------------------------------------------

/// Core3D's `dbboxlib/BOXELE` before it boxes a BOX or CYLI: a size below
/// 0.5 mm, zero and negative included, measures as 0.5 mm.
pub fn degenerate_below_half(size_mm: f64) -> Option<f64> {
    Some(if size_mm < 0.5 { 0.5 } else { size_mm })
}

// --- aabb.ori_form -----------------------------------------------------------------

/// Core's `mathlib/GTORI1`, which `desdblib/GETORI` and `getattlib/GTDORI`
/// both hand ORI to: R = Rz · Ry · Rx, each turn's sine and cosine from
/// `mathlib/SINCOS`, which gives 0, ±90 and ±180 degrees exact values and
/// divides any other angle by 57.29577951308232.
pub fn ori_by_gtori1(ori: &DescriptorValue) -> Option<[[f64; 3]; 3]> {
    let DescriptorValue::RealArray(degrees) = ori else { return None };
    let [x, y, z] = <[f64; 3]>::try_from(degrees.as_slice()).ok()?;
    let (sx, cx) = sincos(x);
    let (sy, cy) = sincos(y);
    let (sz, cz) = sincos(z);
    let about_x = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    let about_y = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let about_z = [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]];
    Some(multiply(&about_z, &multiply(&about_y, &about_x)))
}

/// `mathlib/SINCOS`: `(sin, cos)` of an angle in degrees, exact where
/// `LREQ` (tolerance 0.0001) finds it 0, ±90 or ±180.
pub(crate) fn sincos(degrees: f64) -> (f64, f64) {
    let near = |a: f64, b: f64| (a - b).abs() < 0.0001f64.max(0.00001 * (a.abs() + b.abs()));
    if near(degrees, 0.0) {
        (0.0, 1.0)
    } else if near(degrees.abs(), 90.0) {
        (if degrees < 0.0 { -1.0 } else { 1.0 }, 0.0)
    } else if near(degrees.abs(), 180.0) {
        (0.0, -1.0)
    } else {
        let radians = degrees / 57.29577951308232;
        (core3d_sin(radians), radians.cos())
    }
}

/// Correctly-rounded `sin(radians)` at `±45°` (`0x3fe921fb54442d18`): 64-bit
/// Windows UCRT rounds `sin(0x3fe921fb54442d18)` 1 ULP high to equal `cos`,
/// making `sin² + cos² > 1` (`1 + 1 ULP`), whereas 32-bit Core3D (`msvcrt`/x87)
/// and exact IEEE-754 both yield `0x3fe6a09e667f3bcc`.
fn core3d_sin(radians: f64) -> f64 {
    const RAD_45_BITS: u64 = 0x3FE9_21FB_5444_2D18;
    const SIN_45_EXACT: f64 = f64::from_bits(0x3FE6_A09E_667F_3BCC);
    if radians.abs().to_bits() == RAD_45_BITS {
        SIN_45_EXACT.copysign(radians)
    } else {
        radians.sin()
    }
}

// --- aabb.compose ------------------------------------------------------------------

/// Core3D's `desdblib/WSTRAM`: from the element up to the WORL, each level's
/// pose (`desdblib/GETRAM`: ORI and POS, a missing one leaving the owner's
/// axes or origin) put in front of what is gathered so far,
/// `T_owner ∘ (… ∘ T_element)`, with core's `mathlib/CONCAT` arithmetic.
pub fn every_pose_from_the_element_up(chain: &[Link]) -> Option<WorldFrame> {
    Some(chain.iter().fold(WorldFrame::WORLD, |gathered, link| {
        let (rotation, origin) = (link.rotation.unwrap_or(IDENTITY), link.pos_mm.unwrap_or([0.0; 3]));
        let mut frame = WorldFrame { rotation: multiply(&rotation, &gathered.rotation), origin_mm: [0.0; 3] };
        for (axis, row) in rotation.iter().enumerate() {
            let turned = row[0] * gathered.origin_mm[0] + row[1] * gathered.origin_mm[1] + row[2] * gathered.origin_mm[2];
            frame.origin_mm[axis] = turned + origin[axis];
        }
        frame
    }))
}

// --- aabb.box ----------------------------------------------------------------------

pub(crate) fn box_from_half_extents(frame: &WorldFrame, half_mm: [f64; 3]) -> [f64; 6] {
    let mut aabb = [0.0; 6];
    for axis in 0..3 {
        let reach: f64 = (0..3).map(|own| frame.rotation[axis][own].abs() * half_mm[own]).sum();
        aabb[axis] = frame.origin_mm[axis] - reach;
        aabb[axis + 3] = frame.origin_mm[axis] + reach;
    }
    aabb
}

/// Core's `boxlib/MBXBOX`, `BOXELE`'s box type 3 (BOX and NBOX): centred on
/// the frame's origin, per world axis the sum of each half-length times how
/// far its own axis leans into that world axis.
pub fn box_by_mbxbox(frame: &WorldFrame, size_mm: [f64; 3]) -> [f64; 6] {
    box_from_half_extents(frame, size_mm.map(|size| size.abs() / 2.0))
}

// --- aabb.cyli, aabb.cone ----------------------------------------------------------

/// `BOXELE`'s box type 2 (CYLI and NCYL): core's `boxlib/MBXSNO` with no
/// offset and DIAM at both ends.
pub fn cylinder_by_end_circles(frame: &WorldFrame, diam_mm: f64, heig_mm: f64) -> [f64; 6] {
    super::aabb::snout_aabb(frame, heig_mm, [0.0, 0.0], diam_mm, diam_mm)
}

/// `BOXELE`'s box type 5 (CONE and NCON): a DTOP or DBOT below 0 as 0, then
/// `MBXSNO` with no offset, DTOP at the top end and DBOT at the bottom.
pub fn cone_by_end_circles(frame: &WorldFrame, heig_mm: f64, dtop_mm: f64, dbot_mm: f64) -> [f64; 6] {
    let at_least_0 = |diam_mm: f64| if diam_mm < 0.0 { 0.0 } else { diam_mm };
    super::aabb::snout_aabb(frame, heig_mm, [0.0, 0.0], at_least_0(dtop_mm), at_least_0(dbot_mm))
}

// --- aabb.dish, aabb.snout, aabb.torus ------------------------------------------------

/// `BOXELE`'s box type 4 (DISH and NDIS): core's `boxlib/MBXDSH` with HEIG,
/// DIAM and RADI as `BOXELE` reads them; HEIG and DIAM reach it through
/// `aabb.degenerate`, RADI as stored.
pub fn dish_by_mbxdsh(frame: &WorldFrame, heig_mm: f64, diam_mm: f64, radi_mm: f64) -> [f64; 6] {
    super::branch::cat_box::mbxdsh(frame, heig_mm, diam_mm, radi_mm)
}

/// `BOXELE`'s box type 6 (SNOU and NSNO): a DTOP or DBOT below 0 as 0, then
/// `MBXSNO` with XOFF and YOFF, DTOP at the top end and DBOT at the bottom.
pub fn snout_by_end_circles(frame: &WorldFrame, heig_mm: f64, offset_mm: [f64; 2], dtop_mm: f64, dbot_mm: f64) -> [f64; 6] {
    let at_least_0 = |diam_mm: f64| if diam_mm < 0.0 { 0.0 } else { diam_mm };
    super::aabb::snout_aabb(frame, heig_mm, offset_mm, at_least_0(dtop_mm), at_least_0(dbot_mm))
}

/// `BOXELE`'s box type 8 (CTOR, RTOR, NCTO and NRTO): core's
/// `boxlib/MBXTOR` with RINS, ROUT and ANGL as stored and the height
/// `BOXELE` measures — HEIG, or ROUT − RINS for a noun without one.
pub fn torus_by_mbxtor(frame: &WorldFrame, rins_mm: f64, rout_mm: f64, angl_deg: f64, heig_mm: f64) -> [f64; 6] {
    super::branch::cat_box::mbxtor(frame, rins_mm, rout_mm, angl_deg, heig_mm)
}

// --- aabb.uncatalogued ------------------------------------------------------------

/// `BOXELE`'s box type 24 (`DB_Model::getBoxType` for an element that
/// `desgetattlib/ISCATA` finds a CATR or SPRE on, NOZZ among them) when
/// `dbboxlib/MBXCMP` finds no catalogue: `MBXPOI` at the element's own
/// origin, a box of one point.
pub fn point_at_the_origin(frame: &WorldFrame) -> [f64; 6] {
    let [x, y, z] = frame.point([0.0; 3]);
    [x, y, z, x, y, z]
}

/// Whether `dbboxlib/MBXCMP` finds no catalogue for the element: `Some(true)`
/// when neither SPRE nor CATR holds a reference, so `CGOCAT` has nothing to
/// go to; `None` when one does, since only the catalogue can say whether its
/// `GMRE` resolves.
pub(crate) fn mbxcmp_finds_no_catalogue(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr> {
    for name in ["SPRE", "CATR"] {
        match state.attr(refno, db1_hash(name))? {
            None => {}
            Some(DescriptorValue::RefNo(at)) if at.word0 == 0 && at.word1 == 0 => {}
            Some(_) => return Ok(None),
        }
    }
    Ok(Some(true))
}

/// The box type 24 nouns the built-in AABB boxes, for an element
/// [`mbxcmp_finds_no_catalogue`] answers for.
pub const UNCATALOGUED_POINT_NOUNS: &[&str] = &["NOZZ"];

// --- aabb.section, aabb.node ----------------------------------------------------------

/// `dbboxlib/MBXSTL` for a SCTN whose SPRE gives no geometry set (box type
/// 1): `MBXPOI` of POSS, then of POSE, both through the element's frame.
pub fn section_by_its_two_ends(frame: &WorldFrame, poss_mm: [f64; 3], pose_mm: [f64; 3]) -> [f64; 6] {
    let [a, b] = [frame.point(poss_mm), frame.point(pose_mm)];
    let mut aabb = [a[0], a[1], a[2], a[0], a[1], a[2]];
    for axis in 0..3 {
        if b[axis] < aabb[axis] {
            aabb[axis] = b[axis];
        }
        if b[axis] > aabb[axis + 3] {
            aabb[axis + 3] = b[axis];
        }
    }
    aabb
}

/// `BOXELE`'s box types 15 (PNOD, its NPOS) and 16 (SNOD, the point
/// `pllib/GSNPOS` gives): `MBXPOI` of that one point through the frame.
pub fn node_at_its_point(frame: &WorldFrame, at_mm: [f64; 3]) -> [f64; 6] {
    let [x, y, z] = frame.point(at_mm);
    [x, y, z, x, y, z]
}

/// `pllib/GSNPOS` for an SNOD on a SCTN: `mathlib/PTONLN` from the SCTN's
/// POSS along `pllib/GTDIRS`' direction, POSE − POSS normalized, by ZDIS.
/// `None` for a SCTN no longer than 0.001 mm, where `GTDIRS` falls back to
/// its DRNS.
pub fn snod_on_its_section(poss_mm: [f64; 3], pose_mm: [f64; 3], zdis_mm: f64) -> Option<[f64; 3]> {
    let along = [pose_mm[0] - poss_mm[0], pose_mm[1] - poss_mm[1], pose_mm[2] - poss_mm[2]];
    let length = (along[0] * along[0] + along[1] * along[1] + along[2] * along[2]).sqrt();
    if length <= 0.001 {
        return None;
    }
    let unit = along.map(|value| value / length);
    Some([poss_mm[0] + zdis_mm * unit[0], poss_mm[1] + zdis_mm * unit[1], poss_mm[2] + zdis_mm * unit[2]])
}

/// Whether `dbboxlib/GTSTDT` finds no geometry set for the element: its
/// SPRE is absent or 0/0. `MBXSTL` then boxes a SCTN by its two ends.
pub(crate) fn spre_is_unset(refno: RefNo, state: &dyn SpatialState) -> Result<bool, UndecodableAttr> {
    Ok(match state.attr(refno, db1_hash("SPRE"))? {
        None => true,
        Some(DescriptorValue::RefNo(at)) => at.word0 == 0 && at.word1 == 0,
        Some(_) => false,
    })
}

// --- aabb.pyramid ------------------------------------------------------------------

/// Core's `boxlib/MBXPYR`, `BOXELE`'s box type 7 (PYRA and NPYR): the top
/// face's four corners at `z = h/2`, `xoff/2 ± xtop/2`, `yoff/2 ± ytop/2`, the
/// bottom face's at `z = −h/2`, `−xoff/2 ± xbot/2`, `−yoff/2 ± ybot/2`, in
/// `MBXPYR`'s order, each through `MBXPOI` (`TRAVEC`: `MVMULT`, then the
/// origin) and the box of the eight.
pub fn pyramid_by_corners(frame: &WorldFrame, top_mm: [f64; 2], bottom_mm: [f64; 2], heig_mm: f64, offset_mm: [f64; 2]) -> [f64; 6] {
    let [xt, yt] = top_mm.map(|size| size * 0.5);
    let [xb, yb] = bottom_mm.map(|size| size * 0.5);
    let [xo, yo] = offset_mm.map(|offset| offset * 0.5);
    let h = heig_mm * 0.5;
    let corners = [
        [xt + xo, yt + yo, h],
        [xo - xt, yt + yo, h],
        [xo - xt, yo - yt, h],
        [xt + xo, yo - yt, h],
        [xb - xo, yb - yo, -h],
        [-xb - xo, yb - yo, -h],
        [-xb - xo, -yb - yo, -h],
        [xb - xo, -yb - yo, -h],
    ];
    let first = frame.point(corners[0]);
    let mut aabb = [first[0], first[1], first[2], first[0], first[1], first[2]];
    for corner in &corners[1..] {
        let point = frame.point(*corner);
        for axis in 0..3 {
            if point[axis] < aabb[axis] {
                aabb[axis] = point[axis];
            }
            if point[axis] > aabb[axis + 3] {
                aabb[axis + 3] = point[axis];
            }
        }
    }
    aabb
}

// --- aabb.members ------------------------------------------------------------------

/// Core3D's `mapboxlib/MPBOX2` n 37–79: an element whose noun's `IMAP` is 5
/// takes into its box the box `BOXELE` gives each member whose `IMAP` is 3,
/// in the element's frame followed by the member's own pose (`GETRAM` and
/// `CONCAT`: the member nouns' FRMC is 0), axis by axis the lower min and
/// the higher max.
pub fn imap_3_into_imap_5(owner_imap: u8, member_imap: u8) -> bool {
    owner_imap == 5 && member_imap == 3
}

// --- aabb.arithmetic ---------------------------------------------------------------

/// Every value held as an `f64`, as the Fortran of Core3D's `dbboxlib` and
/// core's `boxlib` and `mathlib` holds it (`DOUBLE PRECISION` throughout).
pub fn double_precision(value: f64) -> f64 {
    value
}

// --- spamap.coverage ---------------------------------------------------------------

/// Whether Core3D gives the element entries: `Some(true)` when
/// `mapboxlib/MPBOX` records it through `MPBOX2`, which writes its entries
/// whenever E3D has a box for it; `Some(false)` when E3D never writes it any;
/// `None` where the evidence does not say.
///
/// - Its noun's `IMAP` (noun field 847458, read by `ATNINT` after `UDSOFT`):
///   1 and 5 record it, 7 records it under an owner whose `IMAP` is 2 and
///   merges it into the owner otherwise, 0, 2, 3 — and a noun the dictionary
///   lacks, which `ATNINT` reads as 0 — never record it (`MPBOX`, and
///   `maplist/MLSADD`, which queues a changed element for it).
/// - BRAN and the nouns whose `HNGT` is set go to `mapboxlib/MPBXBR`
///   instead, which gives them an entry only for a head tube of at least
///   1 mm between catalogue P-points: unsaid. Their members it records
///   whatever their `IMAP`.
/// - An element whose noun is a UDET, or whose `UDTYPE` names one, takes the
///   UDET's `IMAP` from the project's dictionary: unsaid.
/// - `maplib/MAPINS` writes only where `BTSELE(SPAMAP)` passes, and
///   [`NO_SPAMAP_IN_TEMPLATE`] lack SPAMAP in the design template: unsaid.
/// - The nouns `DB_Model::getBoxType` gives box type 1, but for SCTN, GENSEC
///   and WLJOIN, have no box without a catalogue: `dbboxlib/GTSTDT` finds no
///   geometry for an unset `SPRE`, `MBXSTL` fails, and `MBXGO` removes the
///   element's entries. Whether any other box E3D computes exists is the
///   World_AABB's to say.
/// - A PANE without members has no box: `dbboxlib/MBXXTR` finds no PLOO or
///   LOOP to box it by (measured: a new PANE gets no entry).
pub fn coverage_by_imap(refno: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr> {
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    if records_its_members(noun) || noun_in(&NO_SPAMAP_SET, NO_SPAMAP_IN_TEMPLATE, noun) {
        return Ok(None);
    }
    if state.owner(refno).and_then(|owner| state.noun(owner)).is_some_and(records_its_members) {
        return Ok(Some(true));
    }
    let Some(imap) = soft_imap(refno, noun, state)? else { return Ok(None) };
    let recorded = match imap {
        1 | 5 => true,
        7 => {
            let Some(owner) = state.owner(refno) else { return Ok(None) };
            let Some(owner_noun) = state.noun(owner) else { return Ok(None) };
            match soft_imap(owner, owner_noun, state)? {
                Some(owner_imap) => owner_imap == 2,
                None => return Ok(None),
            }
        }
        _ => false,
    };
    if recorded && noun_in(&CATALOGUE_BOXED_SET, CATALOGUE_BOXED, noun) && !has_catalogue(refno, state)? {
        return Ok(Some(false));
    }
    if recorded && noun == db1_hash("PANE") && state.members(refno).is_some_and(|members| members.is_empty()) {
        // `dbboxlib/MBXXTR` (box type 9) boxes a PANE by its PLOO or LOOP; with
        // no member it finds none, and E3D 3.1 writes the new PANE no entry.
        return Ok(Some(false));
    }
    Ok(Some(recorded))
}

/// [`coverage_by_imap`] with the Branch_Owners answered by their trees
/// (`.kiro/specs/write-path-phase-4-branch-spamap`, requirement 3.7's second
/// half, requirement 4.5).
///
/// A Branch_Owner is the one element the phase-3 rule leaves unsaid: BRAN and
/// the nouns whose `HNGT` is set go to `mapboxlib/MPBXBR`, which writes the
/// element's entry only for a head tube that holds — the same conjunction
/// `spamap.branch.tube_condition` states, so the answer is "the Head_Entry
/// holds" rather than "E3D gives it entries". Every other element, including
/// a Branch_Owner's members, is [`coverage_by_imap`]'s to answer.
///
/// `None` is the third value: the branch rules that decide the head are still
/// pending, or the tree's inputs are missing. That is D7's fallback, and it is
/// why the corpus's waiting count stays at the Branch_Owner count until task
/// 7.8 confirms the condition.
pub fn coverage_with_branches(
    refno: RefNo,
    state: &dyn SpatialState,
    branch: &BranchCodec<'_>,
) -> Result<Option<bool>, CodecError> {
    let Some(noun) = state.noun(refno) else { return Ok(None) };
    if !records_its_members(noun) {
        return coverage_by_imap(refno, state).map_err(CodecError::Undecodable);
    }
    Ok(match branch_owner_coverage(refno, state, branch)? {
        BranchCoverage::Gives(gives) => Some(gives),
        BranchCoverage::Unreachable(_) | BranchCoverage::Waiting(_) | BranchCoverage::Missing(_) => None,
    })
}

/// What [`coverage_with_branches`] answered for a Branch_Owner, and why when
/// the answer is `None`.
///
/// [`coverage_with_branches`] has one value for "not said"; Codec_Check needs
/// to tell the three reasons apart, because a miss that waits on a pending
/// rule is D7's fallback and a miss on a reachable element is a
/// counterexample. One implementation, two doors.
#[doc(hidden)]
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BranchCoverage {
    /// The head tube holds, or it does not: E3D writes the owner an entry
    /// exactly when it does.
    Gives(bool),
    /// A catalogue reference in the tree does not resolve (requirement 3.9):
    /// neither answer is E3D's, so the element is not counted at all.
    Unreachable(CatalogueUnreachable),
    /// The rules that decide the head are still pending, in [`RuleId`] order.
    Waiting(Vec<RuleId>),
    /// An input that is neither a catalogue break nor a pending rule.
    Missing(&'static str),
}

pub(crate) fn branch_owner_coverage(
    refno: RefNo,
    state: &dyn SpatialState,
    branch: &BranchCodec<'_>,
) -> Result<BranchCoverage, CodecError> {
    branch.head_coverage(state, refno)
}

/// The `IMAP` `UDSOFT` and `ATNINT` read for the element, or `None` when its
/// soft type is a UDET.
pub(crate) fn soft_imap(refno: RefNo, noun: u32, state: &dyn SpatialState) -> Result<Option<u8>, UndecodableAttr> {
    if noun > LAST_SYSTEM_NOUN {
        return Ok(None);
    }
    let udet = match state.attr(refno, db1_hash("UDTYPE"))? {
        Some(DescriptorValue::Word { raw, .. }) => raw != 0,
        Some(DescriptorValue::Int(value)) => value != 0,
        _ => false,
    };
    Ok((!udet).then(|| imap_of(noun)))
}

/// The dictionary `IMAP` of a system noun: 0 for one that is in no list.
pub fn imap_of(noun: u32) -> u8 {
    static IMAP: OnceLock<HashMap<u32, u8>> = OnceLock::new();
    let table = IMAP.get_or_init(|| {
        [(1, IMAP_1), (2, IMAP_2), (3, IMAP_3), (5, IMAP_5), (7, IMAP_7)]
            .into_iter()
            .flat_map(|(imap, nouns)| nouns.iter().map(move |noun| (db1_hash(noun), imap)))
            .collect()
    });
    table.get(&noun).copied().unwrap_or(0)
}

fn has_catalogue(refno: RefNo, state: &dyn SpatialState) -> Result<bool, UndecodableAttr> {
    Ok(matches!(state.attr(refno, db1_hash("SPRE"))?, Some(DescriptorValue::RefNo(spre)) if spre.word0 != 0 || spre.word1 != 0))
}

fn noun_in(set: &'static OnceLock<Vec<u32>>, names: &[&str], noun: u32) -> bool {
    set.get_or_init(|| names.iter().map(|name| db1_hash(name)).collect()).contains(&noun)
}

static HNGT_SET: OnceLock<Vec<u32>> = OnceLock::new();
static NO_SPAMAP_SET: OnceLock<Vec<u32>> = OnceLock::new();
static CATALOGUE_BOXED_SET: OnceLock<Vec<u32>> = OnceLock::new();

/// The last hash of the base-27 system names; a UDET's is past it.
const LAST_SYSTEM_NOUN: u32 = 387_951_929;

/// The nouns whose `HNGT` is set: `HTCOMP` is true, and `MPBOX` hands them to
/// `MPBXBR` as it does BRAN.
pub const HNGT: &[&str] = &["HANG", "LUG", "SUPC", "TRUNNI"];

/// The recorded nouns whose design template (`desvir.dat`) has no SPAMAP.
pub const NO_SPAMAP_IN_TEMPLATE: &[&str] = &["DTPNCH", "DTSTEL", "DTSUBM", "FSPINS", "ICRPNT", "LADDER", "RSFINS", "TUBI"];

/// Box type 1 in `DB_Model::getBoxType` but for SCTN, GENSEC and WLJOIN.
pub const CATALOGUE_BOXED: &[&str] =
    &["CMFI", "CMPF", "COFI", "FITT", "FIXING", "PCOJ", "PFIT", "PJOI", "SBFI", "SCOJ", "SJOI", "SUBJ"];

/// `IMAP` 1 in the E3D 3.1 dictionary (`tests/spamap_coverage_real.rs`
/// rereads every list from `schema/e3d31/binaries/attlib.dat`).
pub const IMAP_1: &[&str] = &[
    "AHU", "AIDARC", "AIDCIR", "AIDLIN", "ANCI", "ATTA", "BATT", "BBLT", "BEND", "BNDLIN", "BOUN", "BRCO", "BWLD",
    "CABLE", "CAP", "CBSEG", "CCURVE", "CLEV", "CLOS", "CMFI", "CMPF", "CNODE", "CNVCOM", "COUP", "COWL", "CPLANE",
    "CPLATE", "CPOINT", "CPROTR", "CROS", "CSEAM", "CSTIFF", "CSURF", "CTJOIN", "CTRAY", "CTSUPP", "DAMP", "DATU",
    "DOOR", "DRAW", "DTPNCH", "DTSTEL", "DTSUBM", "DUCT", "ELBO", "ELCONN", "ELFITT", "EQUCOM", "EYNT", "EYRD",
    "FBLI", "FEBEAM", "FEFRED", "FEMIMG", "FESHEL", "FETRUS", "FILT", "FIXTUR", "FLAN", "FLEX", "FLOOR", "FLRCOV",
    "FNCARE", "FNCBRN", "FPFITT", "FSPINS", "FTUB", "FURNIT", "GASK", "GENNC", "GENNG", "GENPRI", "GRDM", "GRIDCY",
    "GRIDPL", "GRIL", "GWALL", "HACC", "HANCI", "HBEAD", "HBRCKT", "HBRFLA", "HBRSTI", "HCLIP", "HCOMPT", "HCURVE",
    "HDOPLA", "HELE", "HFAN", "HFLANG", "HIBEA", "HIBRA", "HICPLA", "HICSTI", "HICUR", "HIDOU", "HIFLA", "HIPIL",
    "HIPLA", "HISTI", "HMARK", "HNUT", "HPILLR", "HPIN", "HPLATE", "HRGATE", "HROD", "HRPANE", "HRPOST", "HRSOF",
    "HRTERM", "HSAD", "HSTIFF", "HULCON", "HVACFI", "HVBRCO", "HVFLAN", "HVHACC", "HVIDAM", "HVSADD", "HVSKIR",
    "HVSPLR", "HVSTIF", "HVTPPO", "IBNDRY", "ICLIP", "ICRCUR", "ICRPNT", "ICTOUT", "IDAM", "IEDGE", "IENDFR",
    "IENDTO", "IFCPLA", "IHOLE", "ILIM", "INFITT", "INODE", "INOTCH", "INST", "IPANE", "IPILLR", "IPLATE", "ISEAM",
    "ISECT", "ISTIFF", "JNODE", "KICKPL", "LDRRUN", "LJSE", "LOAP", "LUANCI", "MESH", "MNOZ", "MPLATE", "MPROF",
    "NOZZ", "OFST", "OLET", "PANE", "PCLA", "PCLI", "PCOJ", "PCOM", "PEXSP", "PGBOX", "PIACT", "PIBLK", "PIGEN",
    "PLAT", "PLEN", "PLUG", "PNOD", "POHE", "POST", "PTAP", "PULLN", "PVOL", "PWCHA", "PWMAN", "RAIL", "RCPL",
    "REDU", "RNODE", "ROD", "RPLA", "RSEG", "RSFINS", "SBFI", "SCLA", "SCOJ", "SCREED", "SHOE", "SHU", "SILE",
    "SKIR", "SLUG", "SNUB", "SOST", "SPAC", "SPLR", "SPMSPC", "SRFCUR", "SRFSUR", "STIF", "STLS", "STRT", "SUBCOM",
    "SWBR", "TAPE", "TCOM", "TEE", "THRE", "TP", "TRANCI", "TRAP", "TREAD", "TRNB", "TRNCUR", "TRNN", "TRNS",
    "TRREDU", "TUBI", "UBOL", "UNIO", "VALV", "VENT", "VFWA", "VSPR", "VTWA", "WASH", "WELD", "WINDOW", "WKSUR",
    "WLJOIN", "WLPANE", "WLPROF", "WPAD", "XGEOM",
];

/// `IMAP` 2: containers, recorded only through their members.
pub const IMAP_2: &[&str] = &[
    "AIDGRO", "APPDAR", "APPLDA", "APPLDW", "AREADE", "AREASE", "AREAWL", "ASWL", "BBLOCK", "BLEVEL", "BLOCK",
    "BOTEXT", "BPFEAT", "BRAN", "BUNDLE", "CAGSEG", "CEILIN", "CFLOOR", "CGRDCP", "CGRDLP", "CLNCGR", "CLNLAT",
    "CLNPNG", "COMWLD", "CONGRP", "CONVEY", "CONWLD", "CPANEL", "CPLANS", "CPOINS", "CPROF", "CRMCUR", "CRMPNT",
    "CSCREE", "CSURPX", "CTBEND", "CTCOUP", "CTCROS", "CTFEAT", "CTMTRL", "CTREDU", "CTRISE", "CTSTRA", "CTTEE",
    "CURWLD", "CWALL", "CWAREA", "CWAY", "DEMOPA", "DEMOSE", "DEMOWL", "DETGRP", "DIMGRO", "DTGRID", "DTJOB",
    "DTMAIN", "DTPHSE", "DTSTRU", "DTWRLD", "ENVLOP", "EQUI", "EXTFRM", "FAWLD", "FEMODL", "FEMWLD", "FEMZON",
    "FMGRP", "FMWL", "FNCAAR", "FNCAW", "FNCCAR", "FNCCW", "FRMW", "GENPI", "GENPKG", "GPKGFL", "GPSET", "GPWL",
    "GRIDEL", "GRIDFA", "GRIDWL", "GROU", "HANG", "HBLWLD", "HCMWLD", "HIBLO", "HICPAN", "HIPAN", "HMKWLD",
    "HOOPSE", "HPANEL", "HRFEAT", "HRKPSE", "HRPNSE", "HRSO", "HSLIST", "HSPOOL", "HSUBPN", "HVAC", "IBRCKT",
    "IDLWLD", "INTFRM", "INTLNG", "ISTRU", "ISTRUR", "JNTBOX", "KSUEDS", "KSUFAS", "KSUNDS", "LDREXT", "LDRSTR",
    "LUG", "MANPKG", "MPKGFL", "OPENSP", "ORDWLD", "PIPE", "PLTGRD", "PNTWLD", "POSTSE", "PPIECE", "PPLIST",
    "PSLIST", "PSPOOL", "PTRA", "PULLP", "RAILSE", "REFDAT", "REFGRD", "REST", "RLCAGE", "RLGATE", "ROOM", "RPLG",
    "RSOWLD", "RSTARE", "RTFEAT", "RUNGSE", "RUTVOL", "SBFR", "SEGSEQ", "SITE", "SLRAIL", "SPMSA", "SPMSW",
    "SSOWLD", "STRSET", "STRSTR", "STRTWR", "STRU", "STRWEL", "SUBCNV", "SUBE", "SUBS", "SUPC", "SUPPO", "SVOLM",
    "TMAR", "TMPL", "TOPEXT", "TPWL", "TREADS", "TRNCC", "TRNCEL", "TRNCUC", "TRNCUS", "TRNDEF", "TRNMOD", "TRNPRI",
    "TRNSLD", "TRNWLD", "TRUNNI", "TWRSTL", "UPANEL", "VOLM", "WKPACK", "WKPKWL", "WKSWLD", "WLCOMP", "WLFEAT",
    "WLFITT", "WLJNTS", "WLOPEN", "WLPRSE", "WORL", "XCELS", "XCLTN", "ZONE",
];

/// `IMAP` 3: merged into the owner's box (`MPBOX2` of an `IMAP` 5 owner).
pub const IMAP_3: &[&str] = &[
    "COFI", "COMFIX", "CURVE", "DTGEOM", "ENDATU", "FCUTPL", "FLRLAY", "HCTOUT", "HNODE", "HTFEAT", "IPOI",
    "JLDATU", "KSUSVE", "LOOP", "NBOX", "NCON", "NCTO", "NCYL", "NDIS", "NPOLYH", "NPYR", "NREV", "NRTO", "NSLC",
    "NSNO", "NXTR", "PAVE", "PLDATU", "PLOO", "POGO", "POIN", "POINSP", "POINTR", "POLPTL", "RPATH", "SNOD",
    "SPINE", "TANP", "VERT",
];

/// `IMAP` 5: recorded, with the boxes of its `IMAP` 3 members merged in.
pub const IMAP_5: &[&str] = &[
    "ABOX", "ACONE", "ACTOR", "ACYLI", "ADISH", "AEXTR", "APOLYH", "APYRA", "AREVO", "ARTOR", "ASLCY", "ASNOU",
    "BOX", "BPANEL", "BPFITT", "CLNTIL", "CONE", "CTOR", "CTWALL", "CWBRAN", "CYLI", "DISH", "DTBOLT", "DTHOLE",
    "DTPLAT", "DTPROF", "DTWELD", "EXTR", "FITT", "FIXING", "GENCUR", "GENPC", "GENPG", "GENSEC", "HANDRA",
    "INSURQ", "LADDER", "LDRCAG", "MFIX", "PFIT", "PJOI", "PLTFRM", "POLYHE", "PYRA", "RBRAN", "REVO", "RLADDR",
    "RTOR", "SCTN", "SDAFIX", "SJOI", "SLADDR", "SLCY", "SNOU", "STRFLT", "STRLNG", "STWALL", "SUBJ", "WALL",
    "XCELL",
];

/// `IMAP` 7: recorded or merged as the owner's `IMAP` says.
pub const IMAP_7: &[&str] = &["PALJ"];

// --- spamap.recompute.<NOUN>, spamap.descendants.* -------------------------------------

/// Whether writing `attr` on an element of `noun` makes Core3D recompute its
/// entries. `descases/VDESPT` queues the element (`maplist/MLSADD`) when the
/// attribute's dictionary `DCHC` is not 0, and core.dll's
/// `DB_ElementChangesPlugger::PostSetAttribute` sends no change event at all
/// for a `WNOEVT` attribute; none of the seven is in a Geometric_Noun template.
/// The static tables cover geometric and ancestor noun templates. DCHC is
/// dictionary-wide; an attribute outside the system names (a UDA) is unconfirmed.
pub fn recompute_by_dchc(noun: u32, attr: u32) -> crate::core_rules::Trigger {
    use crate::core_rules::Trigger;
    static SET: OnceLock<Vec<u32>> = OnceLock::new();
    let _ = noun;
    if SET.get_or_init(|| RECOMPUTING.iter().map(|&(_, hash)| hash).collect()).contains(&attr)
        || ANCESTOR_RECOMPUTING.binary_search(&attr).is_ok() {
        Trigger::Triggers
    } else if e3d_attlib::is_system_hash(attr) {
        Trigger::DoesNotTrigger
    } else {
        Trigger::Unconfirmed
    }
}

/// Whether `mapboxlib/MPBOX`, walking the subtree of a queued element, goes on
/// below an element of `noun`: not below one of `IMAP` 0, nor below a BRAN or
/// an [`HNGT`] noun, whose members `MPBXBR` maps (MPBOX n 99–119).
pub fn mpbox_walks_below(noun: u32) -> bool {
    imap_of(noun) != 0 && !records_its_members(noun)
}

/// The attributes of the Geometric_Noun templates whose `DCHC` is not 0, with
/// their hashes (a long name's hash is not its base-27 name);
/// `tests/spamap_recompute_real.rs` rereads them from
/// `schema/e3d31/binaries/attlib.dat` and `schema/e3d31/catalog/noun_layout.json`.
pub const RECOMPUTING: &[(&str, u32)] = &[
    ("AHEIGHT", 4432537), ("ANGL", 773119), ("ARRI", 722197), ("ATTY", 1038637), ("BANG", 679457),
    ("BENDCORNERS", 217448444), ("BFORI", 5679803), ("BOTCUT", 298743878), ("BOTSTR", 269829551),
    ("CAGOFF", 90113907), ("CAGSIZ", 378765102), ("CATR", 900345), ("CBSTA", 1470450), ("CELLID", 62955120),
    ("CFRA", 564411), ("CHNGD", 2805411), ("CLOSEFLAG", 89667327), ("CREF", 653673), ("CRFA", 555987),
    ("CTYE", 648624), ("CTYS", 924186), ("CUTB", 585957), ("CUTP", 861519), ("CWJUSL", 183236961), ("DBOT", 936094),
    ("DELP", 855256), ("DESP", 860359), ("DIAM", 788296), ("DRNE", 640552), ("DRNS", 916114), ("DTMODD", 60358099),
    ("DTOP", 857848), ("EDISTA", 25889819), ("ENDREF", 89639681), ("EPKDI", 5401598), ("EPOSTO", 226779215),
    ("EXDIST", 297787676), ("EXEXTE", 83381486), ("EXHEIG", 105861659), ("EXTDIR", 263688701), ("EXTOFF", 90124007),
    ("EXTVOLUME", 181138199), ("EXWIDTH", 289829912), ("EZDI", 712211), ("FOOTRO", 225735990), ("FRAD", 611394),
    ("FTHICKNESS", 160147266), ("GRADE", 611395), ("HEADCL", 174392252), ("HEADRO", 225410588), ("HEID", 616877),
    ("HEIG", 675926), ("HGSIDE", 74592935), ("HRCLE", 3427523), ("HRJUSL", 183236831), ("HROBS", 10679615),
    ("HROFF", 3849614), ("HRSTAR", 259751213), ("IDLRFA", 18432153), ("INRE", 643365), ("ISOHIDDEN", 700362),
    ("ISPE", 642042), ("JLIN", 813898), ("JLNE", 640396), ("JLNS", 915958), ("JOIE", 636832), ("JOIS", 912394),
    ("JUSL", 782065), ("LAXE", 647391), ("LCUTDI", 132206430), ("LEAV", 965343), ("LENG", 679575), ("LEVE", 646041),
    ("LEXTNS", 281012151), ("LMIRR", 10458597), ("LOFF", 654330), ("LOWGAP", 230800359), ("LPITCH", 117317685),
    ("LRISE", 3569682), ("LSRO", 840333), ("LSTU", 959889), ("LVIS", 912585), ("MEML", 777262), ("MODID", 2837686),
    ("NCUTS", 11037884), ("NOMDIR", 263683364), ("NPOS", 916799), ("NUMB", 580865), ("OBSDEP", 232863810),
    ("OBST", 939021), ("OBSWID", 63176667), ("OGOING", 108602250), ("OPDI", 711951), ("OPNSIZE", 378770622),
    ("ORI", 538503), ("ORIF", 774699), ("ORISE", 3569685), ("OTRUNG", 108840984), ("PKDI", 711817), ("POS", 545713),
    ("POSE", 644128), ("POSF", 722860), ("POSL", 781909), ("POSREF", 89650654), ("POSS", 919690),
    ("POSTEX", 347970346), ("POSTOF", 95004430), ("POSTSP", 240619264), ("RADI", 711549), ("RADIPLANE", 181401489),
    ("RADS", 908379), ("RAILHE", 76770306), ("RAILTR", 269683389), ("RESVOLUME", 181136970), ("RINS", 915885),
    ("RISE", 643968), ("RNTYPE", 81286083), ("ROUT", 940833), ("RUNGSP", 240359904), ("RWIDTH", 126037449),
    ("SDISTA", 25889833), ("SHOWKP", 236423683), ("SJUS", 921016), ("SLODIR", 263684746), ("SPKBRK", 167983192),
    ("SPKDI", 5401612), ("SPRE", 643429), ("STAN", 808291), ("STAREF", 89637670), ("STEX", 1008037),
    ("STILEX", 347805730), ("STMF", 659575), ("STRJUS", 284531446), ("STRSN", 8359273), ("SWEEP", 9137197),
    ("SZDI", 712225), ("TANGLE", 78801302), ("TANGOF", 94744532), ("TEMP", 856001), ("THICKNESS", 207327836),
    ("TOPCUT", 298740980), ("TOPOLOGY", 222449672), ("TOPSTR", 269826653), ("TPOSTO", 226779230),
    ("TREADD", 60076667), ("TREADO", 217914644), ("TWIDTH", 126037451), ("UCUTDI", 132206439),
    ("UEXTNS", 281012160), ("VANGLE", 78801304), ("VDISTA", 25889836), ("VERTDI", 132204307), ("VHEIGHT", 4432558),
    ("VSHAPE", 80805082), ("VWIDT", 11246197), ("WIDT", 928283), ("WJUSL", 7298312), ("WLDRND", 65724800),
    ("WTHICK", 160147283), ("XBOT", 936114), ("XBSH", 702834), ("XLEN", 810996), ("XOFF", 654342), ("XTOP", 857868),
    ("XTSH", 703320), ("YBOT", 936115), ("YBSH", 702835), ("YDIR", 892429), ("YLEN", 810997), ("YOFF", 654343),
    ("YTOP", 857869), ("YTSH", 703321), ("ZDIR", 892430), ("ZDIS", 912113), ("ZLEN", 810998), ("ZOFF", 654344),
];

/// Additional DCHC != 0, non-WNOEVT attributes from all noun templates.
/// Re-derived by spamap_recompute_real::ancestor_trigger_table_matches_the_dictionary.
pub const ANCESTOR_RECOMPUTING: &[u32] = &[
    532093, 532105, 532120, 532132, 532159, 540841, 540868, 545848,
    554997, 557809, 564289, 564420, 569892, 604023, 604762, 611392,
    611404, 612916, 617359, 617371, 639268, 639295, 639322, 639751,
    643156, 643336, 643385, 643522, 643534, 644292, 654334, 658453,
    658467, 660544, 660571, 678539, 679471, 709869, 711574, 712060,
    712452, 712465, 726127, 772338, 772598, 790306, 790792, 818035,
    840244, 840256, 840329, 845454, 847299, 847312, 860467, 860779,
    861019, 861046, 865137, 892412, 892424, 896732, 896740, 896744,
    900835, 900844, 907540, 907567, 912103, 912575, 912593, 916788,
    916793, 916805, 920662, 920689, 926629, 926656, 959885, 1004605,
    1004632, 1004659, 1004902, 3832064, 3832076, 4531060, 4531071, 4531074,
    4531078, 4862573, 5025773, 5188432, 5276279, 5788241, 5788249, 5788253,
    7466538, 9541695, 12834188, 12997388, 13247894, 45284352, 46673272, 62949643,
    65553204, 76885706, 78801289, 78801296, 82239046, 89608294, 89640140, 89647224,
    89650346, 89651464, 90112070, 90112073, 90115166, 90122226, 90127654, 108442720,
    108521659, 131865750, 132496806, 132499725, 133571854, 163023684, 179124226, 181088151,
    202373416, 204321238, 212521413, 220090462, 230816833, 240391440, 240453010, 240537608,
    240687133, 240706816, 243807330, 263676877, 276479052, 281449960, 281450626, 281451418,
    281459059, 281461624, 288449096, 288478022, 295269562, 339021227, 340615550, 341146991,
    370145882,
];

// --- spamap.branch.* (write-path-phase-4) -------------------------------------------

/// `mapboxlib/MPBXBR` @ `0x102FC293` (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
/// `spamap.branch.walk`): `DAFTER(0)` then `DFIND(PREV, 1)` walks the members
/// from the last to the first, each producing its `Tube_Entry` segment, and
/// `DRETUR` returns to the owner to evaluate its `Head_Entry` segment last.
pub(crate) fn walk_tail_first_then_the_head(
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

/// BRAN, TRUNNI and LUG read a member's spec from `LSTU` and the head's from
/// `HSTU`; HANG and SUPC read `LSRO` and `HSRO`. Nothing else branches on the
/// owner noun (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
/// `spamap.branch.hngt_variants`).
pub(crate) fn hngt_attributes_by_owner_noun(noun: u32) -> Option<super::branch::BranchAttrs> {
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

/// `dbgenlib/SPKBRK` @ `0x53A0DB8` (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
/// `spamap.branch.atta_break`): under the default session break mode (`-1` or
/// `0`), an `ATTA` is a break point iff its own `SPKBRK` (167983192) is truthy.
pub(crate) fn atta_breaks_by_its_spkbrk(
    atta: RefNo,
    state: &dyn SpatialState,
) -> Result<Option<bool>, UndecodableAttr> {
    if state.noun(atta) != Some(db1_hash("ATTA")) {
        return Ok(None);
    }
    Ok(match state.attr(atta, db1_hash("SPKBRK"))? {
        Some(DescriptorValue::Bool(flag)) => Some(flag),
        Some(DescriptorValue::Word { raw, .. }) => Some(raw != 0),
        Some(DescriptorValue::Int(value)) => Some(value != 0),
        _ => Some(false),
    })
}

/// `build/LIMPOK` @ `0x1025B49F` (`docs/evidence/2026-11-04-spamap-branch-tube.md`,
/// `spamap.branch.connect`): four position/orientation flags, bore match within
/// 0.005 mm (or `HVAC` duct shape/dimension match via `sub_108C7410` +
/// `sub_108C5EE0`), non-degenerate segment, two direction sines below 0.001,
/// two perpendicular offsets below 1.0 mm, and facing directions.
pub(crate) fn connects_by_limpoks_quantities(inputs: &super::branch::ConnectInputs) -> Option<bool> {
    if !(inputs.this_pos_ok
        && inputs.previous_pos_ok
        && inputs.this_ori_ok
        && inputs.previous_ori_ok)
    {
        return Some(false);
    }
    let bore_ok = (inputs.this.bore_mm - inputs.previous.bore_mm).abs() < 0.005;
    if !(bore_ok || inputs.hvac_duct_shapes_match) {
        return Some(false);
    }
    let previous = &inputs.previous;
    let this = &inputs.this;
    let segment = super::aabb::vec_sub(previous.position_mm, this.position_mm);
    let length = super::aabb::vec_len(segment);
    let Some(unit) = super::aabb::normalize(segment, 0.0) else {
        return Some(false);
    };
    let cross_length = |direction: [f64; 3]| super::aabb::vec_len(super::aabb::cross(unit, direction));
    let dot = |direction: [f64; 3]| super::aabb::dot(unit, direction);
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

/// `dbboxlib/MBXCAT` (`0x1036CC5C`) and `boxlib/MBXPOI` (`0x55FB7B4`)
/// (`docs/evidence/2026-11-04-spamap-branch-member.md`,
/// `spamap.branch.member_box`): returns the world AABB computed over the
/// member's `SCOM -> GMRE -> GMSE` primitives when `MBXCAT` produced one;
/// returns `None` (caller-supplied) when `MBXCOM` needs cached GML geometry
/// (`BEND` without `GMRE`); and otherwise falls back to `MBXPOI`'s zero-extent
/// world-origin point box.
pub(crate) fn member_box_from_catalogue(
    inputs: &super::branch::MemberInputs<'_>,
) -> Option<super::branch::MemberGeometry> {
    if let Some(aabb_mm) = inputs.catalogue_box_mm {
        Some(super::branch::MemberGeometry::Box(aabb_mm))
    } else if inputs.has_catalogue_box {
        None
    } else {
        inputs.origin_mm.map(super::branch::MemberGeometry::Point)
    }
}

/// `mapboxlib/MGTUBE` @ `0x102FD9D7` (`docs/evidence/2026-11-04-spamap-branch-member.md`,
/// `spamap.branch.tube_spec`, and `spamap.branch.flags` for the three flag bits):
///
/// 1. Navigate `CGOCAT` (`SPCO` / `GPART` / `PRTELE` → `CATR`, `TABITE` →
///    `PRTREF`) to the component `SCOM`. If navigation fails, `*a8 = 0` (`None`).
/// 2. Enter `GMRE` when present and walk primitives (`TUBE` 631901 reads max
///    `PDIA` under insulation vs bare to detect `GTGINS`, `BOXI` 726491 /
///    `ASBO` 828658 reads section width; `OBST` 1 / 2 sets flag bits 0 / 1,
///    `GTGINS` sets bit 2).
/// 3. Fallback `LABEL_53` when `GMRE` is absent or holds no `TUBE` / `BOXI`
///    primitive: `type_word = 631901`, `OD2 = IPARAM(1) * 0.5`,
///    `OD1 = PARA[2] + OD2 * 2.0`, bit 1 set, bit 2 set when `OD2 != 0`.
pub(crate) fn tube_spec_from_the_catalogue(
    inputs: &super::branch::SpecInputs<'_>,
) -> Option<super::branch::TubeSpec> {
    use crate::db_param_env::DesignHostParamEnv;
    use crate::record::catalogue_eval::{AttributeNumber, ParamEnv};
    use super::branch::design_host::state_param_env;

    let spec = inputs.spec;
    if let Some(catalogue) = inputs.catalogue {
        let scom_owned;
        let scom = match inputs.resolved_scom {
            Some(resolved) => resolved,
            None if spec.is_valid() => {
                scom_owned = catalogue.resolve_component(spec, "SPRE", spec).ok()?;
                &scom_owned
            }
            None => return None,
        };
        let make_env = |insulated: bool| {
            let env = state_param_env(
                inputs.state,
                inputs.design_element,
                catalogue,
                inputs.templates,
                scom,
            );
            if insulated { env } else { env.without_insulation() }
        };
        let has_ispe = matches!(
            inputs.state.attr(inputs.design_element, db1_hash("ISPE")),
            Ok(Some(DescriptorValue::RefNo(r))) if r.is_valid()
        );
        let env = make_env(has_ispe);
        let env_bare = has_ispe.then(|| make_env(false));

        if let Ok(Some(gmre)) = scom.get_ref("GMRE") {
            if gmre.is_valid() {
                if let Some(gmse) = catalogue.get(gmre) {
                    if let Ok(primitives) = gmse.members() {
                        let mut count = 0usize;
                        let mut type_word = 0u32;
                        let mut max_od1 = 0.0f64;
                        let mut bit0 = false;
                        let mut bit1 = false;
                        let mut bit2 = false;
                        let eval_num = |el: &crate::db_element::DbElement,
                                        attr: &str,
                                        e: &DesignHostParamEnv<'_>|
                         -> Option<f64> {
                            match el.get_number(attr, e).ok()? {
                                AttributeNumber::Stored(v) | AttributeNumber::Evaluated { value: v, .. } => Some(v),
                                _ => None,
                            }
                        };
                        for prim in primitives {
                            match prim.attribute("OBST").ok().flatten() {
                                Some(DescriptorValue::Int(1)) | Some(DescriptorValue::Word { raw: 1, .. }) => bit0 = true,
                                Some(DescriptorValue::Int(2)) | Some(DescriptorValue::Word { raw: 2, .. }) => bit1 = true,
                                _ => {}
                            }
                            let Ok(noun) = prim.element_type() else { continue };
                            match noun.as_str() {
                                "TUBE" => {
                                    let Some(od_ins) = eval_num(&prim, "PDIA", &env) else { continue };
                                    if let Some(bare) = env_bare.as_ref() {
                                        let od_bare = eval_num(&prim, "PDIA", bare).unwrap_or(od_ins);
                                        if (od_ins - od_bare).abs() > 0.0 {
                                            bit2 = true;
                                        }
                                    }
                                    type_word = 631_901;
                                    if count == 0 || od_ins > max_od1 {
                                        max_od1 = od_ins;
                                    }
                                    count += 1;
                                }
                                "BOXI" | "BOXING" => {
                                    let Some(width) = eval_num(&prim, "PXLE", &env)
                                        .or_else(|| eval_num(&prim, "XLEN", &env))
                                    else {
                                        continue;
                                    };
                                    if let Some(bare) = env_bare.as_ref() {
                                        let width_bare = eval_num(&prim, "PXLE", bare)
                                            .or_else(|| eval_num(&prim, "XLEN", bare))
                                            .unwrap_or(width);
                                        if (width - width_bare).abs() > 0.0 {
                                            bit2 = true;
                                        }
                                    }
                                    type_word = if count == 0 { 726_491 } else { 828_658 };
                                    if count == 0 || width > max_od1 {
                                        max_od1 = width;
                                    }
                                    count += 1;
                                }
                                _ => {}
                            }
                        }
                        if count > 0 {
                            let flags = u32::from(bit0)
                                | (u32::from(bit1) << 1)
                                | (u32::from(bit2) << 2);
                            return Some(super::branch::TubeSpec {
                                spec,
                                type_word,
                                diameter_mm: max_od1,
                                flags,
                            });
                        }
                    }
                }
            }
        }

        // LABEL_53 fallback: no TUBE / BOXI primitive in GMRE.
        let ipar1 = env.iparam(1).unwrap_or(0.0);
        let od2 = ipar1 * 0.5;
        let para2 = env.param(2)?;
        let od1 = para2 + od2 * 2.0;
        let flags = 2 | (u32::from(od2 != 0.0) << 2);
        return Some(super::branch::TubeSpec {
            spec,
            type_word: 631_901,
            diameter_mm: od1,
            flags,
        });
    }

    // State-only fallback for unit tests without a mounted CatalogueSource.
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
    let flags = match obst {
        1 => 1,
        2 => 2,
        _ => 0,
    };
    Some(super::branch::TubeSpec { spec, type_word, diameter_mm, flags })
}

/// The two box routines (`docs/evidence/2026-11-04-spamap-branch-tube.md`,
/// `spamap.branch.tube_box`): a TUBE's box (`MBXCY2` → `MBXCIR`) is the union
/// of its two end circles' projections, half-extent `radius · √(1 − u_i²)` per
/// world axis; a non-TUBE segment with duct section data (`MBXDUC` → `MBXBOX`)
/// is the oriented box about the shifted midpoint with half-lengths
/// `(diameter, length, section2) / 2`.
pub(crate) fn tube_box_by_the_two_routines(
    segment: &super::branch::SegmentEnds,
    spec: &super::branch::TubeSpec,
) -> Option<[f64; 6]> {
    if spec.type_word != 631_901 {
        return None;
    }
    let [first, second] = segment.ends_mm;
    let delta = super::aabb::vec_sub(second, first);
    let axis = super::aabb::normalize(delta, 0.0)?;
    let radius = spec.diameter_mm.abs() * 0.5;
    let mut aabb = [0.0; 6];
    for i in 0..3 {
        let sq = 1.0 - axis[i] * axis[i];
        let reach = if sq >= 0.0 { radius * sq.sqrt() } else { 0.0 };
        let (low, high) = if first[i] <= second[i] {
            (first[i], second[i])
        } else {
            (second[i], first[i])
        };
        aabb[i] = low - reach;
        aabb[i + 3] = high + reach;
    }
    Some(aabb)
}

/// `MPBXBR` segment conjunctions (`docs/evidence/2026-11-04-spamap-branch-walk.md`,
/// `spamap.branch.tube_condition`):
/// member `Tube` requires tube-component ∧ both ends ∧ distance² ≥ 1 mm² ∧
/// connected ∧ spec; owner `Head` requires both ends ∧ connected ∧
/// distance² ≥ 1 mm² ∧ spec.
pub(crate) fn segment_holds_by_the_conjunction(
    facts: &super::branch::SegmentFacts,
) -> Option<Result<(), super::branch::SegmentFailure>> {
    if facts.kind == super::branch::EntryKind::Tube && !facts.tube_component {
        return Some(Err(super::branch::SegmentFailure::NotTubeComponent));
    }
    let Some(ends) = facts.ends_mm else {
        return Some(Err(super::branch::SegmentFailure::EndMissing));
    };
    let distance2 = super::aabb::vec_len_sq(super::aabb::vec_sub(ends[1], ends[0]));
    match facts.kind {
        super::branch::EntryKind::Tube => {
            if distance2 < 1.0 {
                return Some(Err(super::branch::SegmentFailure::TooShort { distance2_mm2: distance2 }));
            }
            if !facts.connected {
                return Some(Err(super::branch::SegmentFailure::NotConnected));
            }
            if !facts.has_spec {
                return Some(Err(super::branch::SegmentFailure::NoSpec));
            }
        }
        super::branch::EntryKind::Head => {
            if !facts.connected {
                return Some(Err(super::branch::SegmentFailure::NotConnected));
            }
            if distance2 < 1.0 {
                return Some(Err(super::branch::SegmentFailure::TooShort { distance2_mm2: distance2 }));
            }
            if !facts.has_spec {
                return Some(Err(super::branch::SegmentFailure::NoSpec));
            }
        }
        super::branch::EntryKind::Member => return None,
    }
    Some(Ok(()))
}

/// `maplib/MAPINS` + `mapboxlib/MBXGO` (`docs/evidence/2026-11-04-spamap-branch-member.md`,
/// `spamap.branch.flags`): cleared to 0 when the owner chain does not enable
/// flags; otherwise 0 for an `MBXPOI` point box, the catalogue `OBST` +
/// insulation bits for a member box, and `TubeSpec::flags` for a `Tube` /
/// `Head` segment.
pub(crate) fn flags_by_the_three_bits(inputs: &super::branch::FlagInputs) -> Option<u32> {
    if !inputs.enabled {
        return Some(0);
    }
    match inputs.kind {
        super::branch::EntryKind::Member => {
            if inputs.member_point_box {
                Some(inputs.member_raw_flags.unwrap_or(0))
            } else {
                inputs.member_raw_flags
            }
        }
        super::branch::EntryKind::Tube | super::branch::EntryKind::Head => {
            inputs.spec.map(|spec| spec.flags)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_go_to_the_last_axis_and_20_m_goes_to_x() {
        assert_eq!(least_axis_last_of_ties([5, 3, 9]), Axis::Y);
        assert_eq!(least_axis_last_of_ties([3, 3, 9]), Axis::Y);
        assert_eq!(least_axis_last_of_ties([3, 9, 3]), Axis::Z);
        assert_eq!(least_axis_last_of_ties([3, 3, 3]), Axis::Z);
        assert_eq!(least_axis_last_of_ties([199_999, 300_000, 400_000]), Axis::X);
        assert_eq!(least_axis_last_of_ties([300_000, 250_000, 200_000]), Axis::X);
    }

    #[test]
    fn buckets_end_where_mapkey_ends_them() {
        let buckets: Vec<Option<u8>> = [-1, 0, 599, 600, 1_999, 2_000, 5_999, 6_000, 19_999, 20_000, 199_999, 200_000]
            .into_iter()
            .map(bucket_by_mapkey)
            .collect();
        assert_eq!(
            buckets,
            [None, Some(1), Some(1), Some(2), Some(2), Some(3), Some(3), Some(4), Some(4), Some(5), Some(5), Some(6)]
        );
    }

    /// Requirement 4.20's entry, the native BOX's negative min, the 2026-09-22
    /// evidence's `24384/2869` (N 16), and a min past 5 km.
    #[test]
    fn key0_is_mapky2s() {
        assert_eq!(key0_by_mapky2(Axis::X, 3, 8_495), Ok(300_008_495));
        assert_eq!(key0_by_mapky2(Axis::X, 3, -30_014), Ok(299_969_986));
        assert_eq!(key0_by_mapky2(Axis::Z, 4, 20_129), Ok(1_600_020_129));
        assert_eq!(key0_by_mapky2(Axis::Z, 5, 50_000_123), Ok(1_700_000_123));
        assert_eq!(key0_by_mapky2(Axis::Z, 5, -50_000_123), Ok(1_699_999_877));
        assert_eq!(key0_by_mapky2(Axis::X, 6, -49_999_999), Ok(550_000_001));
    }

    #[test]
    fn halves_round_away_from_zero() {
        assert_eq!(round_half_away_from_zero(849.5, 1150.5), (8_495, 11_505));
        assert_eq!(round_half_away_from_zero(-0.05, 0.05), (-1, 1));
        assert_eq!(round_half_away_from_zero(-0.04, 0.04), (0, 0));
    }

    #[test]
    fn words_hold_what_a_datum_of_0_holds() {
        assert_eq!((SIGNED_WORDS.encode)(-30_014), Some(4_294_937_282));
        assert_eq!((SIGNED_WORDS.decode)(4_294_937_282), -30_014);
        assert_eq!((SIGNED_WORDS.encode)(WITHIN_DATUM), Some(999_999_999));
        assert_eq!((SIGNED_WORDS.encode)(WITHIN_DATUM + 1), None);
        assert_eq!((SIGNED_WORDS.encode)(-WITHIN_DATUM - 1), None);
    }

    struct Element {
        noun: u32,
        owner: Option<RefNo>,
        attrs: HashMap<u32, DescriptorValue>,
    }

    /// Elements in memory.
    #[derive(Default)]
    struct Tree {
        elements: HashMap<RefNo, Element>,
    }

    impl Tree {
        fn with(mut self, refno: RefNo, noun: u32, owner: Option<RefNo>, attrs: &[(&str, DescriptorValue)]) -> Self {
            let attrs = attrs.iter().map(|(name, value)| (db1_hash(name), value.clone())).collect();
            self.elements.insert(refno, Element { noun, owner, attrs });
            self
        }
    }

    impl SpatialState for Tree {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            self.elements.get(&refno).map(|element| element.noun)
        }
        fn owner(&self, refno: RefNo) -> Option<RefNo> {
            self.elements.get(&refno).and_then(|element| element.owner)
        }
        fn attr(&self, refno: RefNo, hash: u32) -> Result<Option<DescriptorValue>, UndecodableAttr> {
            Ok(self.elements.get(&refno).and_then(|element| element.attrs.get(&hash).cloned()))
        }
        fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
            let mut members: Vec<RefNo> =
                self.elements.iter().filter(|(_, element)| element.owner == Some(refno)).map(|(member, _)| *member).collect();
            members.sort_by_key(|member| (member.word0, member.word1));
            Some(members)
        }
    }

    const OWNER: RefNo = RefNo { word0: 24_384, word1: 1 };
    const ELEMENT: RefNo = RefNo { word0: 24_384, word1: 2 };
    const A_UDET: u32 = LAST_SYSTEM_NOUN + 1;

    /// What the rule makes of an element of `noun` under an owner of `owner`.
    fn covered_under(owner: u32, noun: u32, attrs: &[(&str, DescriptorValue)]) -> Option<bool> {
        let tree = Tree::default().with(OWNER, owner, None, &[]).with(ELEMENT, noun, Some(OWNER), attrs);
        coverage_by_imap(ELEMENT, &tree).expect("every attribute decodes")
    }

    fn covered(noun: &str, attrs: &[(&str, DescriptorValue)]) -> Option<bool> {
        covered_under(db1_hash("EQUI"), db1_hash(noun), attrs)
    }

    #[test]
    fn the_nouns_imap_decides_and_imap_7_asks_the_owner() {
        assert_eq!(covered("BOX", &[]), Some(true));
        assert_eq!(covered("FTUB", &[]), Some(true));
        assert_eq!(covered("EQUI", &[]), Some(false));
        assert_eq!(covered("NBOX", &[]), Some(false));
        assert_eq!(covered("TEXT", &[]), Some(false));
        assert_eq!(covered("DBMETA", &[]), Some(false), "a noun the dictionary lacks reads as IMAP 0");
        assert_eq!(covered("PALJ", &[]), Some(true), "under an IMAP 2 owner");
        assert_eq!(covered_under(db1_hash("BOX"), db1_hash("PALJ"), &[]), Some(false));
        assert_eq!(coverage_by_imap(OWNER, &Tree::default()).unwrap(), None, "no element");
    }

    #[test]
    fn mpbxbr_udets_and_nouns_without_spamap_are_unsaid() {
        assert_eq!(covered("BRAN", &[]), None);
        assert_eq!(covered("HANG", &[]), None);
        assert_eq!(covered("TUBI", &[]), None);
        let udtype = DescriptorValue::Word { raw: A_UDET, text: None };
        assert_eq!(covered("BOX", &[("UDTYPE", udtype)]), None);
        assert_eq!(covered("BOX", &[("UDTYPE", DescriptorValue::Int(0))]), Some(true));
        assert_eq!(covered_under(db1_hash("EQUI"), A_UDET, &[]), None);
        assert_eq!(covered_under(A_UDET, db1_hash("PALJ"), &[]), None);
    }

    #[test]
    fn box_type_1_nouns_but_the_profiles_need_a_catalogue() {
        let spre = |word0, word1| ("SPRE", DescriptorValue::RefNo(RefNo { word0, word1 }));
        assert_eq!(covered("PJOI", &[]), Some(false));
        assert_eq!(covered("PJOI", &[spre(0, 0)]), Some(false));
        assert_eq!(covered("PJOI", &[spre(24_384, 100)]), Some(true));
        assert_eq!(covered("SCOJ", &[spre(24_384, 100)]), Some(true));
        assert_eq!(covered("SCTN", &[]), Some(true), "MBXSTL boxes it by its ends");
        assert_eq!(covered("COFI", &[spre(24_384, 100)]), Some(false), "IMAP 3");
    }

    #[test]
    fn mpbxbr_records_the_members_of_bran_and_hngt_nouns_whatever_their_imap() {
        assert_eq!(covered_under(db1_hash("BRAN"), db1_hash("ELBO"), &[]), Some(true));
        assert_eq!(covered_under(db1_hash("HANG"), db1_hash("TEXT"), &[]), Some(true));
        assert_eq!(covered_under(db1_hash("BRAN"), db1_hash("TUBI"), &[]), None, "no SPAMAP in its template");
    }

    #[test]
    fn one_k_0_entry_but_in_branch_and_hanger_trees() {
        let aabb = [1, 2, 3, 4, 5, 6];
        let entries = |owner: &str, noun: &str| {
            let tree = Tree::default()
                .with(OWNER, db1_hash(owner), None, &[])
                .with(ELEMENT, db1_hash(noun), Some(OWNER), &[]);
            entries_by_mpbox(ELEMENT, &tree, aabb).expect("reads no attribute")
        };
        assert_eq!(entries("EQUI", "BOX"), EntryBoxes::Entries(vec![(0, aabb)]));
        assert_eq!(entries("SBFR", "SCTN"), EntryBoxes::Entries(vec![(0, aabb)]));
        assert!(matches!(entries("BRAN", "ELBO"), EntryBoxes::MissingInput(_)));
        assert!(matches!(entries("HANG", "PCLA"), EntryBoxes::MissingInput(_)));
        assert!(matches!(entries("PIPE", "BRAN"), EntryBoxes::MissingInput(_)));
    }

    #[test]
    fn the_flag_nouns_hash_to_what_mpbox_compares() {
        let sorted = |names: &[&str]| {
            let mut hashes: Vec<u32> = names.iter().map(|name| db1_hash(name)).collect();
            hashes.sort_unstable();
            hashes
        };
        assert_eq!(sorted(ENABLE_FLAGS), [644_698, 6_447_602, 64_765_880, 64_768_537]);
        assert_eq!(sorted(DDEP_DOES_NOT_ENABLE), [784_856, 64_766_688, 64_767_782, 332_930_359]);
    }

    #[test]
    fn flags_are_the_obst_bits_once_an_owner_enables_them() {
        const SITE: RefNo = RefNo { word0: 24_384, word1: 10 };
        const MEMBER: RefNo = RefNo { word0: 24_384, word1: 3 };
        let obst = |value: i32| ("OBST", DescriptorValue::Int(value));
        let under = |site: bool, noun: &str, attrs: &[(&str, DescriptorValue)]| {
            let zone_owner = site.then_some(SITE);
            Tree::default()
                .with(SITE, db1_hash("SITE"), None, &[])
                .with(OWNER, db1_hash("ZONE"), zone_owner, &[])
                .with(ELEMENT, db1_hash(noun), Some(OWNER), attrs)
        };
        let flags = |tree: &Tree, k| flags_by_mpbox(ELEMENT, tree, k).expect("every attribute decodes");
        assert_eq!(flags(&under(true, "BOX", &[obst(2)]), 0), Some(2));
        assert_eq!(flags(&under(false, "BOX", &[obst(2)]), 0), Some(0), "no SITE above it");
        assert_eq!(flags(&under(true, "BOX", &[obst(3)]), 0), Some(0), "BOXELE sets OBST 1 and 2 alone");
        let wbox = ("WBOX", DescriptorValue::RealArray(vec![0.0; 6]));
        assert_eq!(flags(&under(true, "BOX", &[obst(3), wbox]), 0), Some(4));
        let with_member = under(true, "BOX", &[obst(2)]).with(MEMBER, db1_hash("NBOX"), Some(ELEMENT), &[obst(1)]);
        assert_eq!(flags(&with_member, 0), Some(3), "an IMAP 3 member's OBST joins in");
        assert_eq!(flags(&under(true, "PJOI", &[obst(2)]), 0), None, "box type 1 hands the logicals on");
        assert_eq!(flags(&under(true, "BOX", &[obst(2)]), 1), Some(2), "MPBOX2 writes k = 0 alone; k does not enter");
        let in_a_branch = Tree::default()
            .with(OWNER, db1_hash("BRAN"), None, &[])
            .with(ELEMENT, db1_hash("ELBO"), Some(OWNER), &[]);
        assert_eq!(flags(&in_a_branch, 0), None);
    }

    /// An empty catalogue, shared: `coverage_with_branches` reads it only for a
    /// Branch_Owner's tree, and opening a schema pack per case is what the
    /// codec's own property tests had to hoist.
    fn empty_source() -> &'static crate::spatial::branch::catalogue::CatalogueSource {
        static SOURCE: OnceLock<crate::spatial::branch::catalogue::CatalogueSource> = OnceLock::new();
        SOURCE.get_or_init(|| {
            let schema = crate::schema::SchemaPack::open_version(crate::schema::bundled_schema_root(), "e3d31")
                .expect("the shipped schema pack opens");
            crate::spatial::branch::catalogue::CatalogueSource::new(&schema).expect("an empty source opens")
        })
    }

    /// Requirement 3.7's two halves and requirement 4.5: the branch-aware rule
    /// answers a non-owner exactly as `spamap.coverage` does, leaves a
    /// Branch_Owner unsaid while `spamap.branch.tube_condition` is pending, and
    /// never turns a member of a Branch_Owner into an owner.
    #[test]
    fn the_branch_aware_coverage_answers_only_the_owners() {
        let rules = crate::core_rules::RuleSet::confirmed();
        let composer = crate::spatial::aabb::ChainComposer::new(rules);
        let branch = crate::spatial::branch::codec::BranchCodec::new(rules, empty_source(), &composer);

        // A plain element: the phase-3 word, unchanged.
        let tree = Tree::default().with(ELEMENT, db1_hash("BOX"), None, &[]);
        assert_eq!(coverage_with_branches(ELEMENT, &tree, &branch).unwrap(), Some(true));
        assert_eq!(coverage_with_branches(ELEMENT, &tree, &branch).unwrap(), coverage_by_imap(ELEMENT, &tree).unwrap());

        // A member of a Branch_Owner is recorded by its owner's tree, which is
        // the phase-3 rule's answer too, not the branch rule's.
        let member = RefNo { word0: 24_384, word1: 3 };
        let in_a_tree =
            Tree::default().with(OWNER, db1_hash("BRAN"), None, &[]).with(member, db1_hash("ELBO"), Some(OWNER), &[]);
        assert_eq!(coverage_with_branches(member, &in_a_tree, &branch).unwrap(), Some(true));

        // The owner itself: unsaid by `spamap.coverage`, and unsaid by the
        // branch rule until the condition that decides the head is confirmed.
        assert_eq!(coverage_by_imap(OWNER, &in_a_tree).unwrap(), None);
        assert_eq!(coverage_with_branches(OWNER, &in_a_tree, &branch).unwrap(), None);

        // An element no state holds: the same third value.
        assert_eq!(coverage_with_branches(ELEMENT, &Tree::default(), &branch).unwrap(), None);
    }

    /// The reason a Branch_Owner's answer is `None` is the pending condition,
    /// not a missing input: Codec_Check counts the two differently.
    #[test]
    fn a_pending_condition_is_what_leaves_an_owner_unsaid() {
        let mut pick = crate::spatial::candidates::pick();
        pick.branch_tube_condition = None;
        let pending_rules = crate::core_rules::RuleSet::candidates_alone(&pick);
        let composer = crate::spatial::aabb::ChainComposer::new(crate::core_rules::RuleSet::confirmed());
        let branch = crate::spatial::branch::codec::BranchCodec::new(&pending_rules, empty_source(), &composer);
        let world = RefNo { word0: 24_384, word1: 99 };
        let tree = Tree::default()
            .with(world, db1_hash("WORL"), None, &[])
            .with(OWNER, db1_hash("BRAN"), Some(world), &[]);
        match branch_owner_coverage(OWNER, &tree, &branch).expect("no codec error") {
            BranchCoverage::Waiting(ids) => {
                assert!(ids.contains(&RuleId::SpamapBranchTubeCondition), "{ids:?}");
                let mut sorted = ids.clone();
                sorted.sort();
                assert_eq!(ids, sorted, "pending rules in RuleId order");
            }
            other => panic!("{other:?}"),
        }

        // Under the confirmed rules, an empty BRAN without HPOS / TPOS does not
        // hold a head tube (`Gives(false)`).
        let confirmed = crate::core_rules::RuleSet::confirmed();
        let confirmed_branch = crate::spatial::branch::codec::BranchCodec::new(confirmed, empty_source(), &composer);
        assert_eq!(
            branch_owner_coverage(OWNER, &tree, &confirmed_branch).expect("no codec error"),
            BranchCoverage::Gives(false)
        );
        assert_eq!(
            coverage_with_branches(OWNER, &tree, &confirmed_branch).unwrap(),
            Some(false)
        );
    }

    #[test]
    fn limpok_rejects_bore_mismatch_unless_hvac_duct_shapes_match() {
        use super::super::branch::{ConnectInputs, PPoint};

        let make = |hvac_duct_shapes_match: bool| ConnectInputs {
            previous: PPoint {
                number: 1,
                catalogue: RefNo::new(1, 1),
                position_mm: [1000.0, 0.0, 0.0],
                direction: [-1.0, 0.0, 0.0],
                bore_mm: 200.0,
            },
            previous_pos_ok: true,
            previous_ori_ok: true,
            this: PPoint {
                number: 2,
                catalogue: RefNo::new(1, 2),
                position_mm: [0.0, 0.0, 0.0],
                direction: [1.0, 0.0, 0.0],
                bore_mm: 100.0,
            },
            this_pos_ok: true,
            this_ori_ok: true,
            hvac_duct_shapes_match,
        };
        assert_eq!(connects_by_limpoks_quantities(&make(false)), Some(false));
        assert_eq!(connects_by_limpoks_quantities(&make(true)), Some(true));
    }
}
