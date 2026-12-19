//! Avoid rounding a previously stored position twice on an immediate inverse turn.
use super::{close, ElbowRotation, NozzleEnd, ReconnectChange};
use crate::record::descriptor::DescriptorValue;
use crate::refno::RefNo;
use crate::spatial::SpatialState;
use e3d_attlib::db1_hash;

type Point = [f64; 3];

pub(super) fn restore_precision(
    prior: &dyn SpatialState,
    branch: RefNo,
    members: &[RefNo],
    change: &ReconnectChange,
    rotation: &mut ElbowRotation,
    positions: &mut (Point, Option<Point>),
) {
    let head = change.end == NozzleEnd::Head;
    let (reference, pos, dir) = if head {
        ("HREF", "HPOS", "HDIR")
    } else {
        ("TREF", "TPOS", "TDIR")
    };
    let vector = |id, key: &str| -> Option<Point> {
        match prior.attr(id, db1_hash(key)).ok()?? {
            DescriptorValue::RealArray(v) => v.try_into().ok(),
            _ => None,
        }
    };
    if !matches!(prior.attr(branch, db1_hash(reference)), Ok(Some(DescriptorValue::RefNo(id))) if id == change.new_nozzle)
        || prior.members(branch).as_deref() != Some(members)
        || !vector(branch, pos).is_some_and(|p| close(p, change.new_position_mm, 1e-6))
        || !vector(branch, dir).is_some_and(|d| close(d, rotation.new_direction, 1e-10))
    {
        return;
    }
    // Accept the stored coordinates only as a sub-micron correction to a
    // fresh solution. The normal route and tube checks still run afterwards.
    let at = |i| {
        if head {
            members.get(i)
        } else {
            members.iter().rev().nth(i)
        }
        .copied()
    };
    let original = |i, proposed| {
        let id = at(i)?;
        if prior.owner(id) != Some(branch) || prior.noun(id) != Some(db1_hash("ELBO")) {
            return None;
        }
        vector(id, "POS").filter(|&p| close(p, proposed, 1e-6))
    };
    let Some(first) = original(0, positions.0) else {
        return;
    };
    let Some(terminal) = at(0) else { return };
    let Some(ori) = vector(terminal, "ORI").filter(|&v| close(v, rotation.orientation_deg, 1e-9))
    else {
        return;
    };
    if let Some(second) = positions.1 {
        let Some(v) = original(1, second) else { return };
        positions.1 = Some(v);
    }
    rotation.orientation_deg = ori;
    positions.0 = first;
}
