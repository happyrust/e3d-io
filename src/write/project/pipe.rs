use super::{ProjectWriteError, ResolvedEndAttrs};
use crate::core_rules::RuleSet;
use crate::refno::RefNo;
use crate::spatial::aabb::{
    dot, normalize, rotate_vec, vec_len, vec_sub, ChainComposer, WorldFrame,
};
use crate::spatial::branch::catalogue::CatalogueSource;
use crate::spatial::branch::geometry::BranchGeometry;
use crate::spatial::SpatialState;

#[derive(Clone, Copy)]
pub(super) struct Tube {
    pub bore: f64,
    pub start: [f64; 3],
    pub end: [f64; 3],
}

pub(super) fn same_selection(a: &[Option<Tube>], b: &[Option<Tube>]) -> bool {
    let bore = |tube: &Option<Tube>| tube.map(|t| t.bore);
    a.iter().map(bore).eq(b.iter().map(bore))
}

/// Qualified from the UAC1 DN65 CHECK CE boundary, not a general pipe minimum.
pub(super) fn check_changed_span(
    index: usize,
    old: &Tube,
    new: &Tube,
    selection: impl FnOnce() -> Result<String, ProjectWriteError>,
) -> Result<(), ProjectWriteError> {
    let finite = |tube: &Tube| {
        tube.start.into_iter().chain(tube.end).all(f64::is_finite)
            && tube.bore.is_finite()
            && tube.bore > 0.
    };
    if !finite(old) || !finite(new) {
        return Err(invalid(format!(
            "span {index} has invalid endpoints or bore"
        )));
    }
    if super::reconnect::close(old.start, new.start, 1e-6)
        && super::reconnect::close(old.end, new.end, 1e-6)
    {
        return Ok(());
    }
    let name = selection()?;
    if name != "/UAC1/CPP00124:P,65" || (new.bore - 65.).abs() >= 0.001 {
        return Err(invalid(format!(
            "span {index} has no qualified length rule for {name}"
        )));
    }
    let length = vec_len(vec_sub(new.end, new.start));
    if !length.is_finite() || length <= 100. + 1e-6 {
        return Err(invalid(format!(
            "span {index} below tube minimum for {name} (requires > 100 mm)"
        )));
    }
    Ok(())
}

struct Port {
    pos: [f64; 3],
    axis: [f64; 3],
    bore: f64,
    code: Option<String>,
}

fn invalid(detail: impl Into<String>) -> ProjectWriteError {
    ProjectWriteError::InvalidPipe(detail.into())
}

impl Port {
    fn endpoint(end: &ResolvedEndAttrs, frame: &WorldFrame) -> Result<Self, ProjectWriteError> {
        let axis = normalize(rotate_vec(&frame.rotation, end.dir), 0.0)
            .ok_or_else(|| invalid("invalid branch direction"))?;
        Ok(Self {
            pos: frame.point(end.pos_mm),
            axis,
            bore: end.bore_mm,
            code: end
                .connection
                .as_ref()
                .map(|s| s.trim().to_ascii_uppercase()),
        })
    }

    // Both directions point out of the component and into the connecting span.
    fn joins(&self, next: &Port, index: usize) -> Result<Option<Tube>, ProjectWriteError> {
        let fail = |why: &str| invalid(format!("span {index}: {why}"));
        if !self.bore.is_finite()
            || !next.bore.is_finite()
            || self.bore <= 0.0
            || next.bore <= 0.0
            || (self.bore - next.bore).abs() > 0.001
        {
            return Err(fail("incompatible port bores"));
        }
        let delta = vec_sub(next.pos, self.pos);
        let distance = vec_len(delta);
        let facing = dot(self.axis, next.axis);
        if !distance.is_finite() || !facing.is_finite() || facing > -0.999999 {
            return Err(fail("ports do not face each other"));
        }
        let face = (self.code.as_deref(), next.code.as_deref());
        let flange_gasket = matches!(
            face,
            (Some("FBH"), Some("GBH")) | (Some("GBH"), Some("FBH"))
        );
        if distance < 0.01 {
            if !flange_gasket && matches!(face, (Some("FBH" | "GBH"), _) | (_, Some("FBH" | "GBH")))
            {
                return Err(fail("incompatible flange or gasket faces"));
            }
            return Ok(None);
        }
        if distance < 1.0 || flange_gasket {
            return Err(fail("joint gap cannot form a tube"));
        }
        for (axis, sign) in [(self.axis, 1.0), (next.axis, -1.0)] {
            if vec_len(vec_sub(delta, axis.map(|v| v * distance * sign))) >= 0.01 {
                return Err(fail("tube is not aligned with its ports"));
            }
        }
        Ok(Some(Tube {
            bore: self.bore,
            start: self.pos,
            end: next.pos,
        }))
    }
}

/// Resolve actual P points in the pending design. A span belongs to its
/// upstream element, including the head span on BRAN.
pub(super) fn route(
    state: &dyn SpatialState,
    catalogue: &CatalogueSource,
    frame: &WorldFrame,
    ends: (&ResolvedEndAttrs, &ResolvedEndAttrs),
    members: impl ExactSizeIterator<Item = (RefNo, Option<i32>, Option<i32>)>,
) -> Result<Vec<Option<Tube>>, ProjectWriteError> {
    let rules = RuleSet::confirmed();
    let composer = ChainComposer::new(rules);
    let geometry = BranchGeometry::new(rules, catalogue, &composer);
    let mut prev = Port::endpoint(ends.0, frame)?;
    let tail = Port::endpoint(ends.1, frame)?;
    let mut spans = Vec::with_capacity(members.len() + 1);
    let count = members.len();
    for (i, (id, arrive_no, leave_no)) in members.enumerate() {
        let point = |number: Option<i32>| -> Result<Port, ProjectWriteError> {
            let n = number
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid(format!("members[{i}]: expected positive ARRI and LEAV")))?;
            let p = geometry
                .element_p_point(state, id, n)
                .map_err(|e| invalid(format!("members[{i}].P{n}: {e}")))?;
            Ok(Port {
                pos: p.point.position_mm,
                axis: p.point.direction,
                bore: p.point.bore_mm,
                code: p.connection,
            })
        };
        if arrive_no == leave_no {
            return Err(invalid(format!(
                "members[{i}]: ARRI and LEAV must be distinct"
            )));
        }
        let arrive = point(arrive_no)?;
        let leave = point(leave_no)?;
        spans.push(prev.joins(&arrive, i)?);
        prev = leave;
    }
    let tube = prev.joins(&tail, count)?;
    if tube.is_none() && count == 0 {
        return Err(invalid("a straight pipe requires a nonempty tube"));
    }
    spans.push(tube);
    Ok(spans)
}
