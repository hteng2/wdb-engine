use super::step::JointHandle;
use super::*;

pub(super) fn h1_gear_ref(h: JointHandle) -> GearRef {
    match h {
        JointHandle::Revolute(i) => GearRef::Revolute(i),
        JointHandle::Prismatic(i) => GearRef::Prismatic(i),
        JointHandle::Gear | JointHandle::Distance(_) => GearRef::Revolute(0),
    }
}

pub(super) fn local_shape_verts(shape: &LocalShape) -> Vec<V2> {
    match shape {
        LocalShape::Box { c, half, a, .. } => {
            let raw = [
                V2::new(-half.x, -half.y),
                V2::new(half.x, -half.y),
                V2::new(half.x, half.y),
                V2::new(-half.x, half.y),
            ];
            raw.iter().map(|p| *c + p.rotated(*a)).collect()
        }
        LocalShape::Poly { pts, .. } => pts.clone(),
        LocalShape::Circle { .. } => Vec::new(),
    }
}

pub(super) fn closest_on_segment(p: V2, a: V2, b: V2) -> V2 {
    let ab = b - a;
    let t = (p - a).dot(ab) / ab.dot(ab);
    let t = t.clamp(0.0, 1.0);
    a + ab * t
}

pub(super) fn ray_circle_fraction(p0: V2, p1: V2, c: V2, r: f64) -> Option<f64> {
    let d = p1 - p0;
    let f = p0 - c;
    let a = d.dot(d);
    if a <= 0.0 {
        return None;
    }
    let b = f.dot(d);
    let cc = f.dot(f) - r * r;
    let disc = b * b - a * cc;
    if disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    if (0.0..=1.0).contains(&t) {
        Some(t)
    } else {
        let t2 = (-b + disc.sqrt()) / a;
        if (0.0..=1.0).contains(&t2) {
            Some(t2)
        } else {
            None
        }
    }
}

pub(super) fn ray_poly_fraction(local_p0: V2, local_p1: V2, verts: &[V2]) -> Option<f64> {
    if verts.len() < 3 {
        return None;
    }
    let d = local_p1 - local_p0;
    let mut t_enter = 0.0f64;
    let mut t_exit = 1.0f64;
    for i in 0..verts.len() {
        let v0 = verts[i];
        let v1 = verts[(i + 1) % verts.len()];
        let e = v1 - v0;
        let n = V2::new(e.y, -e.x).normalized();
        let f0 = (local_p0 - v0).dot(n);
        let denom = d.dot(n);
        if denom.abs() < 1e-12 {
            if f0 > 0.0 {
                return None;
            }
            continue;
        }
        let t = -f0 / denom;
        if f0 > 0.0 {
            // Outside this plane at start: the ray must be moving inward
            // (denom < 0) to enter it.
            if denom >= 0.0 {
                return None;
            }
            if t > t_enter {
                t_enter = t;
            }
        } else if denom > 0.0 && t < t_exit {
            // Inside this half-space and moving outward: candidate exit.
            t_exit = t;
        }
        if t_enter > t_exit {
            return None;
        }
    }
    if t_enter <= t_exit && t_enter <= 1.0 && t_exit >= 0.0 {
        Some(t_enter.max(0.0))
    } else {
        None
    }
}

pub(super) fn ray_fixture_fraction(
    f: &Fixture,
    pos: V2,
    angle: f64,
    p0: V2,
    p1: V2,
) -> Option<f64> {
    let lp0 = (p0 - pos).rotated(-angle);
    let lp1 = (p1 - pos).rotated(-angle);
    match f.shape.as_ref() {
        LocalShape::Circle { c, r } => ray_circle_fraction(lp0, lp1, *c, *r),
        _ => ray_poly_fraction(lp0, lp1, &local_shape_verts(&f.shape)),
    }
}
