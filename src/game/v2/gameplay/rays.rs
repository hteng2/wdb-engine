use super::runtime::JointHandle;
use crate::game::v2::physics::*;

pub(super) fn h1_gear_ref(h: JointHandle) -> GearRef {
    match h {
        JointHandle::Revolute(i) => GearRef::Revolute(i),
        JointHandle::Prismatic(i) => GearRef::Prismatic(i),
        JointHandle::Gear | JointHandle::Distance(_) => GearRef::Revolute(0),
    }
}

pub(super) fn closest_on_segment(p: V2, a: V2, b: V2) -> V2 {
    let ab = b - a;
    let t = (p - a).dot(ab) / ab.dot(ab);
    let t = t.clamp(0.0, 1.0);
    a + ab * t
}

#[cfg(test)]
mod tests {
    use super::ray_fixture_fraction;
    use crate::game::v2::physics::{Fixture, LocalShape, Trig, V2};

    #[test]
    fn ray_fixture_fraction_hits_rotated_box() {
        // Numeric regression from WDB: the dynamic floor box drifts a tiny
        // angle; the down-ray from a resting disc must still hit its top face.
        let f = Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(
                V2::new(15.625, 19.791666666666668),
                V2::new(15.625, 1.0416666666666667),
                0.0,
            )),
            ..Fixture::default()
        };
        let pos = V2::new(30.416666668594782, 20.83333333332951);
        let ang = 0.0000667821542560417;
        let p0 = V2::new(38.750003159992765, 38.5877890972345);
        let p1 = V2::new(38.750003159992765, 39.7377890972345);
        let hit = ray_fixture_fraction(&f, pos, Trig::from_angle(ang), p0, p1);
        assert!(hit.is_some(), "ray missed slightly rotated floor");
        assert!((hit.unwrap() - 0.86617).abs() < 1e-3, "t={:?}", hit);

        // Rotated diamond hit from above.
        let diamond = Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(
                V2::default(),
                V2::new(1.0, 1.0),
                std::f64::consts::FRAC_PI_4,
            )),
            ..Fixture::default()
        };
        let t = ray_fixture_fraction(
            &diamond,
            V2::default(),
            Trig::from_angle(0.0),
            V2::new(0.0, -3.0),
            V2::new(0.0, 3.0),
        );
        assert!(t.is_some(), "ray missed rotated diamond");
        assert!((t.unwrap() - 0.2643).abs() < 1e-3, "t={:?}", t);
    }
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

pub(super) fn ray_poly_fraction(
    local_p0: V2,
    local_p1: V2,
    verts: &[V2],
    normals: &[V2],
) -> Option<f64> {
    if verts.len() < 3 {
        return None;
    }
    let d = local_p1 - local_p0;
    let mut t_enter = 0.0f64;
    let mut t_exit = 1.0f64;
    for i in 0..verts.len() {
        let v0 = verts[i];
        let n = normals[i];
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
    trig: Trig,
    p0: V2,
    p1: V2,
) -> Option<f64> {
    let lp0 = trig.rot_neg(p0 - pos);
    let lp1 = trig.rot_neg(p1 - pos);
    match f.shape.as_ref() {
        LocalShape::Circle { c, r } => ray_circle_fraction(lp0, lp1, *c, *r),
        LocalShape::Box { poly, .. } => {
            let v = &poly.verts;
            let n = &poly.normals;
            let verts = [v[3], v[0], v[1], v[2]];
            let normals = [n[3], n[0], n[1], n[2]];
            ray_poly_fraction(lp0, lp1, &verts, &normals)
        }
        LocalShape::Poly { poly, .. } => ray_poly_fraction(lp0, lp1, &poly.verts, &poly.normals),
    }
}
