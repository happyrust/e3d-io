//! Reorient the end elbow around its inward port. Keep the other bend
//! and all downstream port directions fixed.
use super::{close, invalid, pipe::Tube, ProjectWriteError};
use crate::spatial::aabb::{cross, dot, normalize, vec_add_scaled, vec_len, vec_sub};

type V = [f64; 3];

/// Directions in the PIPE frame and stored east/north/up angles of the terminal elbow.
#[derive(Clone, Copy, Debug)]
pub struct ElbowRotation {
    pub old_direction: V,
    pub new_direction: V,
    pub old_orientation_deg: V,
    pub orientation_deg: V,
}

fn unit(x: V) -> Result<V, ProjectWriteError> {
    normalize(x, 1e-10).ok_or_else(|| invalid("invalid elbow rotation axis"))
}

fn turn(v: V, k: V, s: f64, c: f64) -> V {
    let a = vec_add_scaled(v.map(|x| x * c), cross(k, v), s);
    vec_add_scaled(a, k, dot(k, v) * (1. - c))
}

// Inverse of the stored east, north, up rotation. At the pitch
// singularity the same basis is representable with zero roll.
fn degrees(y: V, z: V) -> V {
    let x = cross(y, z);
    let horizontal = x[0].hypot(x[1]);
    let pitch = (-x[2]).atan2(horizontal);
    let (roll, yaw) = if horizontal > 1e-10 {
        (y[2].atan2(z[2]), x[1].atan2(x[0]))
    } else {
        (0., (-y[0]).atan2(y[1]))
    };
    [roll, pitch, yaw].map(|a| {
        let d = a.to_degrees();
        let rounded = (d * 1e10).round() / 1e10;
        if rounded == 0.0 {
            0.0
        } else {
            rounded
        }
    })
}

impl ElbowRotation {
    pub(super) fn new(
        old_direction: V,
        new_direction: V,
        axis: V,
        old_orientation_deg: V,
    ) -> Result<Self, ProjectWriteError> {
        let axis = unit(axis)?;
        let a = unit(old_direction)?;
        let b = unit(new_direction)?;
        if (dot(a, axis) - dot(b, axis)).abs() > 1e-8 {
            return Err(invalid(
                "new direction is incompatible with the elbow angle",
            ));
        }
        let project = |v: V| unit(vec_add_scaled(v, axis, -dot(v, axis)));
        let (u, v) = (project(a)?, project(b)?);
        let s = dot(axis, cross(u, v));
        let c = dot(u, v);
        let (old_y, old_z) = crate::record::orientation::axes(old_orientation_deg);
        let y = turn(old_y, axis, s, c);
        let z = turn(old_z, axis, s, c);
        let orientation_deg = degrees(y, z);
        let (ry, rz) = crate::record::orientation::axes(orientation_deg);
        if !close(ry, y, 1e-9) || !close(rz, z, 1e-9) || !close(turn(a, axis, s, c), b, 1e-8) {
            return Err(invalid(
                "unable to represent the requested elbow orientation",
            ));
        }
        Ok(Self {
            old_direction,
            new_direction,
            old_orientation_deg,
            orientation_deg,
        })
    }
}

// The new elbow centre must be on the nozzle ray. Its offset from
// the old centre is parallel to the inner span, plus an optional
// translation of the next elbow along the third span.
pub(super) fn centres(
    nozzle: V,
    dir: V,
    inner: V,
    old: V,
    adjacent: Option<(V, V)>,
) -> Result<(V, Option<V>), ProjectWriteError> {
    let d = unit(dir)?;
    let v = unit(inner)?;
    let offset = vec_sub(old, nozzle);
    let normal = cross(d, v);
    let det = dot(normal, normal);
    if det < 1e-10 {
        return Err(invalid("parallel terminal rays"));
    }
    if dot(offset, normal).abs() < 1e-7 * det.sqrt() {
        let t = dot(cross(offset, v), normal) / det;
        if t <= 0.0 {
            return Err(invalid("nozzle points away from elbow"));
        }
        return Ok((vec_add_scaled(nozzle, d, t), None));
    }
    let (next, w) =
        adjacent.ok_or_else(|| invalid("direction change requires a second free elbow"))?;
    let w = unit(w)?;
    let perp = cross(v, w);
    let denom = dot(d, perp);
    if denom.abs() < 1e-6 {
        return Err(invalid("no stable intersection for the changed direction"));
    }
    let t = dot(offset, perp) / denom;
    if t <= 0.0 {
        return Err(invalid("nozzle points away from elbow"));
    }
    let first = vec_add_scaled(nozzle, d, t);
    let other = vec_sub(next, first);
    let length = dot(cross(other, w), perp) / dot(perp, perp);
    let second = vec_add_scaled(first, v, length);
    if !first.iter().chain(&second).all(|x| x.is_finite())
        || length <= 0.0
        || vec_len(cross(vec_sub(second, next), w)) > 1e-5
    {
        return Err(invalid("invalid intersection for the adjacent elbow"));
    }
    Ok((first, Some(second)))
}

/// CHECK CE reported D400 at 100 mm and passed at 101 mm for this
/// UAC1 tube. Compare the actual P points, since turning about a fixed
/// port can leave an existing short span completely untouched.
pub(super) fn check_tubes(
    before: &[Option<Tube>],
    after: &[Option<Tube>],
    tube_name: impl Fn(usize) -> Result<String, ProjectWriteError>,
) -> Result<(), ProjectWriteError> {
    const EPS_MM: f64 = 1e-6;
    for (i, pair) in before.iter().zip(after).enumerate() {
        let (Some(old), Some(new)) = pair else {
            continue;
        };
        if (new.bore - 65.).abs() > 0.001
            || vec_len(vec_sub(new.end, new.start)) > 100. + EPS_MM
            || (close(old.start, new.start, EPS_MM) && close(old.end, new.end, EPS_MM))
        {
            continue;
        }
        if tube_name(i)? == "/UAC1/CPP00124:P,65" {
            return Err(invalid(format!(
                "span {i}: below tube minimum for a rotated route (requires > 100 mm)"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_tube_guard_uses_moved_ports_and_the_confirmed_selection() {
        let tube = |x, y| {
            Some(Tube {
                bore: 65.,
                start: [x, 0., 0.],
                end: [y, 0., 0.],
            })
        };
        let old = [tube(0., 65.), None, tube(100., 400.)];
        let check = |span, name: &str| {
            check_tubes(&old, &[old[0], None, span], |i| {
                assert_eq!(i, 2);
                Ok(name.to_owned())
            })
        };
        let name = "/UAC1/CPP00124:P,65";
        assert!(check(tube(0., 100.), name).is_err());
        assert!(check(tube(3996.1, 4096.1), name).is_err());
        assert!(check(tube(3996.1, 4097.1), name).is_ok());
        assert!(check(tube(0., 69.30229), "/OTHER/P,65").is_ok());
        assert!(check_tubes(&old, &old, |_| panic!("unchanged span")).is_ok());
        let shifted = [tube(5., 70.), None, old[2]];
        assert!(check_tubes(&old, &shifted, |_| Ok(name.into())).is_err());
        assert!(!super::super::pipe::same_selection(
            &old,
            &[None, None, old[2]]
        ));
        assert!(super::super::pipe::same_selection(&old, &shifted));
    }

    #[test]
    fn rotations_preserve_the_inner_port_and_reject_a_different_bend_angle() {
        let old = [1., 0., 0.];
        let axis = [0., 0., 1.];
        let q = ElbowRotation::new(old, [0., 1., 0.], axis, [90., 0., 0.]).unwrap();
        assert_eq!(q.orientation_deg, [90., 0., 90.]);
        let q = ElbowRotation::new(old, [0., -1., 0.], axis, [90., 0., 0.]).unwrap();
        assert_eq!(q.orientation_deg, [90., 0., -90.]);
        assert!(ElbowRotation::new(old, axis, axis, [90., 0., 0.]).is_err());
        assert!(ElbowRotation::new(old, [0., 1., 1.], axis, [90., 0., 0.]).is_err());
    }
    #[test]
    fn intersection_refuses_reversed_or_coplanar_unsolvable_rays() {
        let x = [1., 0., 0.];
        let y = [0., 1., 0.];
        let z = [0., 0., 1.];
        assert!(centres([0.; 3], x, z, [-1., 0., 0.], None).is_err());
        assert!(centres([0.; 3], x, z, [1., 1., 0.], Some(([1., 1., 5.], x))).is_err());
        assert!(centres([0.; 3], x, z, [1., 1., 0.], None).is_err());
        assert_eq!(
            centres([0.; 3], x, z, [3., 0., 2.], None).unwrap(),
            ([3., 0., 0.], None)
        );
        assert_eq!(
            centres([0.; 3], x, z, [3., 1., 2.], Some(([3., 1., 8.], y))).unwrap(),
            ([3., 0., 0.], Some([3., 0., 8.]))
        );
    }
}
