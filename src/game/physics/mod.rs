//! Rigid-body physics engine for the native bonk rewrite.
//!
//! Supports static/dynamic/kinematic bodies with arbitrary transforms, circle /
//! box / convex-polygon fixtures, densities, damping, fixed rotation, continuous
//! force (`cf`), collision masks (`f_p`, `f_1..f_4`, `f_c`), death fixtures,
//! distance and revolute joints, restitution + friction and positional
//! correction. Units are simulation units (map units / ppm), y down.

use super::map::{MapFile, Point};
use smallvec::SmallVec;
use std::collections::VecDeque;
use std::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

mod geometry;
mod map_build;
mod world;

pub use geometry::{
    closest_point_on_fixture, fixture_test_point, mix_friction, mix_restitution, world_poly,
};
pub use map_build::{body_draw_order, build_physics, point_to_v2, MapPhysics};

#[cfg(test)]
mod tests;

pub const TICK_DT: f64 = 1.0 / 30.0;
const VELOCITY_ITERATIONS: usize = 2;
const POSITION_ITERATIONS: usize = 6;
const LINEAR_SLOP: f64 = 0.005;
const ANGULAR_SLOP: f64 = 2.0 / 180.0 * std::f64::consts::PI;
const MAX_ANGULAR_CORRECTION: f64 = 8.0 / 180.0 * std::f64::consts::PI;
const POLY_RADIUS: f64 = LINEAR_SLOP; // b2Shape default radius (linearSlop)
const PENETRATION_PERCENT: f64 = 0.2; // b2_contactBaumgarte
const MAX_LINEAR_CORRECTION: f64 = 0.2;
const RESTITUTION_THRESHOLD: f64 = 0.0001; // b2_velocityThreshold (modified)

pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x.floor();
    }
    if x >= 9.0e15 || x <= -9.0e15 {
        return x.floor();
    }
    let mut i = x as i64;
    if (i as f64) > x {
        i -= 1;
    }
    let f = i as f64;
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// Reference `SafeTrig.safeSin`: `Math.round(Math.sin(r) * 1e7) / 1e7`.
pub(crate) fn safe_sin(r: f64) -> f64 {
    if r == 0.0 {
        return r;
    }
    js_round(r.sin() * 10000000.0) / 10000000.0
}

/// Reference `SafeTrig.safeCos`.
pub(crate) fn safe_cos(r: f64) -> f64 {
    if r == 0.0 {
        return 1.0;
    }
    js_round(r.cos() * 10000000.0) / 10000000.0
}

/// Reference `SafeTrig.safeTan`.
pub(crate) fn safe_tan(r: f64) -> f64 {
    js_round(r.tan() * 10000000.0) / 10000000.0
}

/// Reference `SafeTrig.safeATan2`.
pub(crate) fn safe_atan2(y: f64, x: f64) -> f64 {
    js_round(y.atan2(x) * 10000000.0) / 10000000.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f64,
    pub y: f64,
}

impl V2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: Self) -> f64 {
        self.x * o.y - self.y * o.x
    }
    /// z component of the 2D cross product (scalar × vector): (-s*y, s*x).
    pub fn cross_sv(s: f64, v: Self) -> Self {
        Self::new(-s * v.y, s * v.x)
    }
    pub fn len_sq(self) -> f64 {
        self.dot(self)
    }
    pub fn len(self) -> f64 {
        self.len_sq().sqrt()
    }
    /// Reference `b2Vec2.Normalize`: `invLength = 1.0 / length; x *= invLength`.
    pub fn normalized(self) -> Self {
        let l = (self.x * self.x + self.y * self.y).sqrt();
        if l < f64::from_bits(1) {
            return self;
        }
        let inv = 1.0 / l;
        Self::new(self.x * inv, self.y * inv)
    }
    /// Rotate with the reference Box2D `b2Mat22` SafeTrig-rounded sin/cos.
    pub fn rotated(self, angle: f64) -> Self {
        let c = safe_cos(angle);
        let s = safe_sin(angle);
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
    /// Rotate with full-precision trig (game code that calls `Math.cos/sin`).
    pub fn rotated_precise(self, angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }
    pub fn clamped_len(self, max: f64) -> Self {
        let l = self.len();
        if l > max && l > 1e-6 {
            self * (max / l)
        } else {
            self
        }
    }
}

impl Add for V2 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }
}
impl AddAssign for V2 {
    fn add_assign(&mut self, o: Self) {
        self.x += o.x;
        self.y += o.y;
    }
}
impl Sub for V2 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }
}
impl SubAssign for V2 {
    fn sub_assign(&mut self, o: Self) {
        self.x -= o.x;
        self.y -= o.y;
    }
}
impl Mul<f64> for V2 {
    type Output = Self;
    fn mul(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s)
    }
}
impl MulAssign<f64> for V2 {
    fn mul_assign(&mut self, s: f64) {
        self.x *= s;
        self.y *= s;
    }
}
impl Neg for V2 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}
impl std::ops::Div<f64> for V2 {
    type Output = Self;
    fn div(self, s: f64) -> Self {
        Self::new(self.x / s, self.y / s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Static,
    Dynamic,
    Kinematic,
}

#[derive(Clone, Debug)]
pub struct LocalPoly {
    pub(crate) verts: SmallVec<[V2; 8]>,
    pub(crate) normals: SmallVec<[V2; 8]>,
    pub(crate) centroid: V2,
}

pub(crate) fn poly_normals(pts: &[V2]) -> SmallVec<[V2; 8]> {
    let mut normals = SmallVec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let e = pts[(i + 1) % pts.len()] - pts[i];
        normals.push(V2::new(e.y, -e.x).normalized());
    }
    normals
}

/// Precomputed SafeTrig values for a body angle. `ncos`/`nsin` are computed
/// from `-angle` directly to preserve the reference rounding of negative
/// angles.
#[derive(Clone, Copy, Debug)]
pub struct Trig {
    pub cos: f64,
    pub sin: f64,
    pub ncos: f64,
    pub nsin: f64,
}

impl Default for Trig {
    fn default() -> Self {
        Self::from_angle(0.0)
    }
}

impl Trig {
    #[inline]
    pub fn from_angle(angle: f64) -> Self {
        Self {
            cos: safe_cos(angle),
            sin: safe_sin(angle),
            ncos: safe_cos(-angle),
            nsin: safe_sin(-angle),
        }
    }
    #[inline]
    pub fn rot(self, v: V2) -> V2 {
        V2::new(
            v.x * self.cos - v.y * self.sin,
            v.x * self.sin + v.y * self.cos,
        )
    }
    #[inline]
    pub fn rot_neg(self, v: V2) -> V2 {
        V2::new(
            v.x * self.ncos - v.y * self.nsin,
            v.x * self.nsin + v.y * self.ncos,
        )
    }
}

#[derive(Clone, Debug)]
pub enum LocalShape {
    Circle {
        c: V2,
        r: f64,
    },
    Box {
        c: V2,
        half: V2,
        a: f64,
        poly: LocalPoly,
    },
    Poly {
        pts: Vec<V2>,
        poly: LocalPoly,
    },
}

impl LocalShape {
    /// Build a box and precompute its local polygon (verts/normals/centroid).
    pub fn new_box(c: V2, half: V2, a: f64) -> Self {
        let mut verts: SmallVec<[V2; 8]> = SmallVec::new();
        for &(x, y) in &[
            (half.x, -half.y),
            (half.x, half.y),
            (-half.x, half.y),
            (-half.x, -half.y),
        ] {
            verts.push(c + V2::new(x, y).rotated(a));
        }
        let normals = poly_normals(&verts);
        LocalShape::Box {
            c,
            half,
            a,
            poly: LocalPoly {
                verts,
                normals,
                centroid: c,
            },
        }
    }

    /// Build a polygon and precompute its normals/centroid.
    pub fn new_poly(pts: Vec<V2>) -> Self {
        let normals = poly_normals(&pts);
        let centroid = polygon_centroid(&pts);
        let verts: SmallVec<[V2; 8]> = pts.iter().copied().collect();
        LocalShape::Poly {
            pts,
            poly: LocalPoly {
                verts,
                normals,
                centroid,
            },
        }
    }

    pub fn aabb(&self, pos: V2, angle: f64) -> (V2, V2) {
        let cos = safe_cos(angle);
        let sin = safe_sin(angle);
        self.aabb_with_trig(pos, angle, cos, sin)
    }

    pub fn aabb_with_trig(&self, pos: V2, angle: f64, cos: f64, sin: f64) -> (V2, V2) {
        let _ = angle;
        match self {
            LocalShape::Circle { c, r } => {
                let wc = V2::new(
                    pos.x + (c.x * cos - c.y * sin),
                    pos.y + (c.x * sin + c.y * cos),
                );
                (wc - V2::new(*r, *r), wc + V2::new(*r, *r))
            }
            LocalShape::Box { poly, .. } => {
                let mut min = V2::new(f64::MAX, f64::MAX);
                let mut max = V2::new(f64::MIN, f64::MIN);
                // Precomputed verts are stored in [ (hx,-hy), (hx,hy),
                // (-hx,hy), (-hx,-hy) ] order; the reference AABB loop visits
                // [ (-hx,-hy), (hx,-hy), (hx,hy), (-hx,hy) ].
                for &idx in &[3usize, 0, 1, 2] {
                    let v = poly.verts[idx];
                    let px = pos.x + (v.x * cos - v.y * sin);
                    let py = pos.y + (v.x * sin + v.y * cos);
                    min.x = min.x.min(px);
                    min.y = min.y.min(py);
                    max.x = max.x.max(px);
                    max.y = max.y.max(py);
                }
                (min, max)
            }
            LocalShape::Poly { pts, .. } => {
                let mut min = V2::new(f64::MAX, f64::MAX);
                let mut max = V2::new(f64::MIN, f64::MIN);
                for p in pts {
                    let wx = pos.x + (p.x * cos - p.y * sin);
                    let wy = pos.y + (p.x * sin + p.y * cos);
                    min.x = min.x.min(wx);
                    min.y = min.y.min(wy);
                    max.x = max.x.max(wx);
                    max.y = max.y.max(wy);
                }
                (min, max)
            }
        }
    }

    pub fn area(&self) -> f64 {
        match self {
            LocalShape::Circle { r, .. } => std::f64::consts::PI * r * r,
            LocalShape::Box { half, .. } => 4.0 * half.x * half.y,
            LocalShape::Poly { pts, .. } => polygon_area(pts),
        }
    }

    /// Reference `b2Fixture.GetMassData` (Box2D shape `ComputeMass`): returns
    /// `(mass, local_center, inertia_about_local_origin)` for this shape.
    pub fn mass_data(&self, density: f64) -> (f64, V2, f64) {
        match self {
            LocalShape::Circle { c, r } => {
                let mass = density * std::f64::consts::PI * r * r;
                let i = mass * (0.5 * r * r + (c.x * c.x + c.y * c.y));
                (mass, *c, i)
            }
            LocalShape::Box { poly, .. } => polygon_mass_data(&poly.verts, density),
            LocalShape::Poly { pts, .. } => polygon_mass_data(pts, density),
        }
    }
}

/// Reference `b2PolygonShape.ComputeMass` using the origin as the fan apex.
pub fn polygon_mass_data(pts: &[V2], density: f64) -> (f64, V2, f64) {
    if pts.len() == 2 {
        return (0.0, (pts[0] + pts[1]) * 0.5, 0.0);
    }
    let mut center = V2::default();
    let mut area = 0.0;
    let mut i_sum = 0.0;
    let k_inv3 = 1.0 / 3.0;
    let p1 = V2::default();
    let n = pts.len();
    for i in 0..n {
        let p2 = pts[i];
        let p3 = pts[(i + 1) % n];
        let e1 = p2 - p1;
        let e2 = p3 - p1;
        let d = e1.x * e2.y - e1.y * e2.x;
        let triangle_area = 0.5 * d;
        area += triangle_area;
        center += (p1 + p2 + p3) * (triangle_area * k_inv3);
        let px = p1.x;
        let py = p1.y;
        let ex1 = e1.x;
        let ey1 = e1.y;
        let ex2 = e2.x;
        let ey2 = e2.y;
        let intx2 = k_inv3 * (0.25 * (ex1 * ex1 + ex2 * ex1 + ex2 * ex2) + (px * ex1 + px * ex2))
            + 0.5 * px * px;
        let inty2 = k_inv3 * (0.25 * (ey1 * ey1 + ey2 * ey1 + ey2 * ey2) + (py * ey1 + py * ey2))
            + 0.5 * py * py;
        i_sum += d * (intx2 + inty2);
    }
    if area == 0.0 {
        return (0.0, V2::default(), 0.0);
    }
    // Reference: `centerX *= 1.0 / area` (reciprocal then multiply).
    let inv_area = 1.0 / area;
    center = V2::new(center.x * inv_area, center.y * inv_area);
    (density * area, center, density * i_sum)
}

pub fn polygon_area(pts: &[V2]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..pts.len() {
        a += pts[i].cross(pts[(i + 1) % pts.len()]);
    }
    a.abs() * 0.5
}

pub fn polygon_centroid(pts: &[V2]) -> V2 {
    if pts.is_empty() {
        return V2::default();
    }
    let mut c = V2::default();
    let mut a = 0.0;
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        let cr = p.cross(q);
        c.x += (p.x + q.x) * cr;
        c.y += (p.y + q.y) * cr;
        a += cr;
    }
    if a.abs() < 1e-9 {
        let mut s = V2::default();
        for p in pts {
            s += *p;
        }
        s / pts.len() as f64
    } else {
        c / (3.0 * a)
    }
}

pub fn convex_hull(points: &[V2]) -> Vec<V2> {
    if points.len() <= 3 {
        return points.to_vec();
    }
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
    if pts.len() <= 3 {
        return pts;
    }
    let cross = |o: V2, a: V2, b: V2| (a - o).cross(b - o);
    let mut lower: Vec<V2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<V2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    if lower.len() < 3 {
        pts
    } else {
        lower
    }
}

#[derive(Clone, Debug)]
pub struct Fixture {
    pub shape: std::sync::Arc<LocalShape>,
    pub color: u32,
    pub density: f64,
    pub friction: f64,
    pub restitution: f64,
    pub death: bool,
    pub no_physics: bool,
    pub no_grapple: bool,
    pub collide_players: bool,
    /// Whether this fixture's density is multiplied by the body's dynamic
    /// density scale (heavy mode). The reference only rescales the main disc.
    pub density_scaled: bool,
    /// Reference fixture `ig` (allow grappling while the player is inside it).
    pub inner_grapple: bool,
    /// Fixture marked as a cap zone (`capZones`).
    pub cap_zone: bool,
    /// Reference `capType` (1 = capture zone, other = team goal).
    pub cap_type: i32,
    /// Reference `capID` (index into `capZones`).
    pub cap_id: i32,
    /// VTOL wing fixture (`userData.type == "vtolwing"`).
    pub vtolwing: bool,
    /// Explicit Box2D `categoryBits` / `maskBits` override (0 = engine default).
    pub cat_bits: u32,
    pub mask_bits: u32,
    /// Precomputed effective Box2D filter bits (set by `World::add_body`).
    pub filter_cat: u32,
    pub filter_mask: u32,
    /// Precomputed world AABB for fixtures of never-moving static bodies.
    pub static_aabb: Option<(V2, V2)>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            shape: std::sync::Arc::new(LocalShape::Circle {
                c: V2::default(),
                r: 1.0,
            }),
            color: 0xcccccc,
            density: 0.3,
            friction: 0.3,
            restitution: 0.8,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: true,
            inner_grapple: false,
            cap_zone: false,
            cap_type: -1,
            cap_id: -1,
            vtolwing: false,
            cat_bits: 0,
            mask_bits: 0,
            filter_cat: 0,
            filter_mask: 0,
            static_aabb: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub kind: BodyKind,
    pub name: std::sync::Arc<str>,
    /// Transform position (`b2Body.m_xf.position`, state `p`).
    pub pos: V2,
    /// Cached SafeTrig values for `angle` (refreshed whenever `angle` changes).
    pub trig: Trig,
    /// World center of mass (`b2Sweep.c`).
    pub center: V2,
    /// Center of mass in body-local coordinates (`b2Sweep.localCenter`).
    pub local_center: V2,
    pub angle: f64,
    pub vel: V2,
    pub ang_vel: f64,
    pub force: V2,
    pub torque: f64,
    pub mass: f64,
    pub inv_mass: f64,
    pub inertia: f64,
    pub inv_inertia: f64,
    pub damping_lin: f64,
    pub damping_ang: f64,
    pub fixed_rotation: bool,
    pub constant_force: V2,
    pub collide_players: bool,
    pub group_mask: u8,
    pub group: u8,
    pub is_player: bool,
    pub enabled: bool,
    pub bullet: bool,
    /// Sweep start center of mass and angle (`b2Sweep.c0` / `a0`, at `sweep_t0`).
    pub sweep_pos0: V2,
    pub sweep_angle0: f64,
    /// Sweep end center of mass and angle (`b2Sweep.c` / `a`).
    pub sweep_end: V2,
    pub sweep_end_angle: f64,
    pub sweep_t0: f64,
    /// True for map physics bodies (reference `userData.type == "phys"`),
    /// which are the only bodies grapple queries consider.
    pub grapple_target: bool,
    /// Reference body `fz`: freeze/force zone parameters.
    pub force_zone: super::map::ForceZone,
    /// Disc metadata (`userData.type == "disc"`).
    pub is_disc: bool,
    pub disc_id: usize,
    pub team: u32,
    /// Arrow metadata (`userData.type == "arrow"`).
    pub is_arrow: bool,
    pub arrow_owner: i32,
    pub arrow_team: u32,
    pub arrow_fte: i64,
    pub density_scale: f64,
    pub fixtures: Vec<Fixture>,
    pub aabb_min: V2,
    pub aabb_max: V2,
}

fn empty_body_name() -> std::sync::Arc<str> {
    static EMPTY_NAME: std::sync::LazyLock<std::sync::Arc<str>> =
        std::sync::LazyLock::new(|| std::sync::Arc::from(""));
    EMPTY_NAME.clone()
}

impl Default for Body {
    fn default() -> Self {
        Self {
            kind: BodyKind::Static,
            name: empty_body_name(),
            pos: V2::default(),
            trig: Trig::default(),
            center: V2::default(),
            local_center: V2::default(),
            angle: 0.0,
            vel: V2::default(),
            ang_vel: 0.0,
            force: V2::default(),
            torque: 0.0,
            mass: 0.0,
            inv_mass: 0.0,
            inertia: 0.0,
            inv_inertia: 0.0,
            damping_lin: 0.0,
            damping_ang: 0.0,
            fixed_rotation: false,
            constant_force: V2::default(),
            collide_players: true,
            group_mask: 0b1111,
            group: 0b0001,
            is_player: false,
            enabled: true,
            bullet: false,
            sweep_pos0: V2::default(),
            sweep_angle0: 0.0,
            sweep_end: V2::default(),
            sweep_end_angle: 0.0,
            sweep_t0: 0.0,
            grapple_target: false,
            force_zone: super::map::ForceZone::default(),
            is_disc: false,
            disc_id: 0,
            team: 0,
            is_arrow: false,
            arrow_owner: -1,
            arrow_team: 0,
            arrow_fte: 0,
            density_scale: 1.0,
            fixtures: Vec::new(),
            aabb_min: V2::default(),
            aabb_max: V2::default(),
        }
    }
}

impl Body {
    /// World center of mass (`b2Body.GetWorldCenter` / `m_sweep.c`).
    pub fn world_center(&self) -> V2 {
        self.center
    }

    /// Set the transform from a world center of mass and angle
    /// (`b2Body.SynchronizeTransform`).
    #[inline]
    pub fn refresh_trig(&mut self) {
        self.trig = Trig::from_angle(self.angle);
    }

    #[inline]
    pub fn set_angle(&mut self, angle: f64) {
        self.angle = angle;
        self.trig = Trig::from_angle(angle);
    }

    pub fn sync_from_center(&mut self, center: V2, angle: f64) {
        self.center = center;
        if angle.to_bits() != self.angle.to_bits() {
            self.angle = angle;
            self.trig = Trig::from_angle(angle);
        }
        self.pos = center - self.trig.rot(self.local_center);
    }

    /// Set a transform position/angle and derive the matching world center.
    pub fn set_transform(&mut self, pos: V2, angle: f64) {
        self.pos = pos;
        if angle.to_bits() != self.angle.to_bits() {
            self.angle = angle;
            self.trig = Trig::from_angle(angle);
        }
        self.center = pos + self.trig.rot(self.local_center);
    }

    pub fn recompute_mass(&mut self) {
        self.mass = 0.0;
        self.inv_mass = 0.0;
        self.inertia = 0.0;
        self.inv_inertia = 0.0;
        if self.kind != BodyKind::Dynamic {
            return;
        }
        let mut mass = 0.0;
        let mut center = V2::default();
        let mut inertia = 0.0;
        // Reference iterates `body.m_fixtureList`, which prepends: newest
        // fixture first.
        for f in self.fixtures.iter().rev() {
            if f.no_physics {
                continue;
            }
            let scale = if f.density_scaled {
                self.density_scale
            } else {
                1.0
            };
            let density = f.density * scale;
            if density == 0.0 {
                continue;
            }
            let (m, c, i) = f.shape.mass_data(density);
            mass += m;
            center += c * m;
            inertia += i;
        }
        if mass > 0.0 {
            self.inv_mass = 1.0 / mass;
            center = center * self.inv_mass;
        } else {
            mass = 1.0;
            self.inv_mass = 1.0;
        }
        if inertia > 0.0 && !self.fixed_rotation {
            inertia -= mass * (center.x * center.x + center.y * center.y);
            self.inertia = inertia;
            self.inv_inertia = 1.0 / inertia;
        } else {
            self.inertia = 0.0;
            self.inv_inertia = 0.0;
        }
        self.mass = mass;
        self.local_center = center;
    }

    pub fn compute_aabb(&self) -> (V2, V2) {
        let mut min = V2::new(f64::MAX, f64::MAX);
        let mut max = V2::new(f64::MIN, f64::MIN);
        let mut trig: Option<(f64, f64)> = None;
        for f in &self.fixtures {
            if f.no_physics {
                continue;
            }
            let (a, c) = match f.static_aabb {
                Some(aabb) => aabb,
                None => {
                    let (cos, sin) =
                        *trig.get_or_insert_with(|| (safe_cos(self.angle), safe_sin(self.angle)));
                    f.shape.aabb_with_trig(self.pos, self.angle, cos, sin)
                }
            };
            min.x = min.x.min(a.x);
            min.y = min.y.min(a.y);
            max.x = max.x.max(c.x);
            max.y = max.y.max(c.y);
        }
        if min.x > max.x {
            min = self.pos;
            max = self.pos;
        }
        (min, max)
    }

    pub fn update_aabb(&mut self) {
        let (min, max) = self.compute_aabb();
        self.aabb_min = min;
        self.aabb_max = max;
    }

    pub fn point_velocity(&self, world_point: V2) -> V2 {
        self.vel + V2::cross_sv(self.ang_vel, world_point - self.world_center())
    }

    pub fn apply_impulse_at(&mut self, impulse: V2, world_point: V2) {
        if self.kind != BodyKind::Dynamic {
            return;
        }
        self.vel += impulse * self.inv_mass;
        let r = world_point - self.world_center();
        self.ang_vel += r.cross(impulse) * self.inv_inertia;
    }
}

#[derive(Clone, Debug)]
pub struct DistanceJoint {
    pub a: usize,
    pub b: Option<usize>,
    /// Anchor on A in A-local coordinates.
    pub local_a: V2,
    /// Anchor on B in B-local coordinates, or world anchor when `b` is None.
    pub local_b: V2,
    pub length: f64,
    pub frequency_hz: f64,
    pub damping_ratio: f64,
    pub collide_connected: bool,
    pub impulse: f64,
    pub is_grapple: bool,
    /// Cached solver values from `InitVelocityConstraints`.
    pub u: V2,
    pub mass: f64,
    pub gamma: f64,
    pub bias: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitState {
    Inactive,
    AtLower,
    AtUpper,
    Equal,
}

#[derive(Clone, Debug)]
pub struct RevoluteJoint {
    pub a: usize,
    /// Body B; map world joints use the fixtureless ground body.
    pub b: usize,
    pub local_a: V2,
    pub local_b: V2,
    pub reference_angle: f64,
    pub enable_limit: bool,
    pub lower_angle: f64,
    pub upper_angle: f64,
    pub enable_motor: bool,
    pub max_motor_torque: f64,
    pub motor_speed: f64,
    pub collide_connected: bool,
    pub impulse: [f64; 3],
    pub motor_impulse: f64,
    pub limit_state: LimitState,
    pub mass: [[f64; 3]; 3],
    pub motor_mass: f64,
}

#[derive(Clone, Debug)]
pub enum PrismaticGameplay {
    None,
    /// "lpj" map joint: motor reverses at rail ends and zeroes body A velocity.
    Lpj {
        endpoint: V2,
        half_length: f64,
    },
    /// "lsj" map joint: motor speed/force recomputed from body A's rail offset.
    Lsj {
        anchor_x: f64,
        anchor_y: f64,
        half_length: f64,
        max_motor_force: f64,
    },
    /// "p" map joint: optional auto-reversing motor at translation limits.
    AutoReverse {
        auto_reverse: bool,
        enable_limit: bool,
        change_side: i32,
        lower_translation: f64,
        upper_translation: f64,
    },
}

#[derive(Clone, Debug)]
pub struct PrismaticJoint {
    pub a: usize,
    /// Body B; map world joints use the fixtureless ground body.
    pub b: usize,
    pub local_anchor_a: V2,
    pub local_anchor_b: V2,
    pub local_axis_a: V2,
    pub reference_angle: f64,
    pub enable_limit: bool,
    pub lower_translation: f64,
    pub upper_translation: f64,
    pub enable_motor: bool,
    pub max_motor_force: f64,
    pub motor_speed: f64,
    pub collide_connected: bool,
    pub impulse: [f64; 3],
    pub motor_impulse: f64,
    pub limit_state: LimitState,
    // per-step cached solver data
    pub axis: V2,
    pub perp: V2,
    pub a1: f64,
    pub a2: f64,
    pub s1: f64,
    pub s2: f64,
    pub motor_mass: f64,
    pub k: [[f64; 3]; 3],
    pub gameplay: PrismaticGameplay,
}

#[derive(Clone, Copy, Debug)]
pub enum GearRef {
    Revolute(usize),
    Prismatic(usize),
}

#[derive(Clone, Debug)]
pub struct GearJoint {
    pub joint1: GearRef,
    pub joint2: GearRef,
    pub ratio: f64,
    pub constant: f64,
    pub body_a: usize,
    pub body_b: usize,
    pub ground1: usize,
    pub ground2: usize,
    pub local_anchor1: V2,
    pub local_anchor2: V2,
    pub impulse: f64,
    pub mass: f64,
    pub j_lin_a: V2,
    pub j_ang_a: f64,
    pub j_lin_b: V2,
    pub j_ang_b: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PostImpulse {
    pub a: usize,
    pub fa: usize,
    pub b: usize,
    pub fb: usize,
    pub normal_impulse: f64,
    pub normal: V2,
    pub point: V2,
}

#[derive(Clone, Debug)]
pub struct ContactInfo {
    pub a: usize,
    pub b: usize,
    pub fa: usize,
    pub fb: usize,
    pub normal: V2,
    pub penetration: f64,
    pub death_a: bool,
    pub death_b: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManifoldKind {
    Circles,
    FaceA,
    FaceB,
}

#[derive(Clone, Debug)]
struct ManifoldPoint {
    /// Local point on the incident fixture (or circle B local center for
    /// circle-circle manifolds), matching `b2ManifoldPoint.m_localPoint`.
    local_point: V2,
    normal_impulse: f64,
    tangent_impulse: f64,
    /// Packed `b2ContactID.key` (reference edge / incident edge / vertex / flip).
    id: u32,
}

#[derive(Clone, Debug)]
struct Manifold {
    kind: ManifoldKind,
    local_normal: V2,
    local_point: V2,
    points: SmallVec<[ManifoldPoint; 2]>,
}

#[derive(Clone, Debug, Default)]
struct SolverPoint {
    r_a: V2,
    r_b: V2,
    normal_mass: f64,
    equalized_mass: f64,
    tangent_mass: f64,
    velocity_bias: f64,
    normal_impulse: f64,
    tangent_impulse: f64,
    local_point: V2,
    id: u32,
}

#[derive(Clone, Debug)]
struct Contact {
    a: usize,
    b: usize,
    fa: usize,
    fb: usize,
    kind: ManifoldKind,
    local_normal: V2,
    local_point: V2,
    radius: f64,
    normal: V2,
    friction: f64,
    restitution: f64,
    k: [[f64; 2]; 2],
    normal_mass: [[f64; 2]; 2],
    points: SmallVec<[SolverPoint; 2]>,
    death_a: bool,
    death_b: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointRef {
    Distance(usize),
    Revolute(usize),
    Prismatic(usize),
    Gear(usize),
}

pub(crate) type FastHashMap<K, V> = rustc_hash::FxHashMap<K, V>;

#[derive(Default)]
struct Island {
    bodies: Vec<usize>,
    contacts: Vec<usize>,
    joints: Vec<JointRef>,
}

/// Reusable per-step scratch buffers. Everything here keeps its capacity across
/// ticks so the steady-state simulation loop performs no heap allocation.
#[derive(Default)]
struct Scratch {
    // Islands / solver.
    contact_adj: Vec<Vec<usize>>,
    joint_adj: Vec<Vec<usize>>,
    body_flag: Vec<bool>,
    contact_flag: Vec<bool>,
    joint_flag: Vec<bool>,
    stack: Vec<usize>,
    ordered_joints: Vec<JointRef>,
    islands: Vec<Island>,
    island_count: usize,
    // Contact detection.
    pair_buffer: Vec<(usize, usize)>,
    found_contacts: Vec<Contact>,
    keyed: Vec<(u64, Contact)>,
    // Continuous collision (TOI).
    saved_contacts: Vec<Contact>,
    contact_list: Vec<(
        (usize, usize, usize, usize),
        (usize, usize, usize, usize),
        usize,
    )>,
    live: Vec<usize>,
    contact_adj_toi: Vec<Vec<usize>>,
    joint_adj_toi: Vec<Vec<usize>>,
    visited: Vec<bool>,
    queue: VecDeque<usize>,
    island: Vec<usize>,
    island_contacts: Vec<usize>,
    island_joints: Vec<JointRef>,
    used: Vec<bool>,
    joint_used: Vec<bool>,
    contacts_buf: Vec<Contact>,
    dynamic_island: Vec<usize>,
    pairs: Vec<(usize, usize)>,
    // Body fixture-buffer pool (deterministic reuse order).
    fixture_pool: Vec<Vec<Fixture>>,
}

impl Scratch {
    fn reset_adj(v: &mut Vec<Vec<usize>>, len: usize) {
        v.resize_with(len, Vec::new);
        for inner in v.iter_mut() {
            inner.clear();
        }
    }

    fn reset_flags(v: &mut Vec<bool>, len: usize, value: bool) {
        v.clear();
        v.resize(len, value);
    }

    fn take_fixture_vec(&mut self) -> Vec<Fixture> {
        if let Some(mut buf) = self.fixture_pool.pop() {
            buf.clear();
            buf
        } else {
            Vec::new()
        }
    }

    fn recycle_fixture_vec(&mut self, mut buf: Vec<Fixture>) {
        buf.clear();
        self.fixture_pool.push(buf);
    }
}

struct ContactRecord {
    key: (usize, usize, usize, usize),
    order_id: u64,
    orient: (usize, usize, usize, usize),
    manifold: SmallVec<[ManifoldPoint; 2]>,
    created_step: u64,
    manifold_seen_step: u64,
    touching: bool,
    live: Option<Contact>,
    toi_cache: Option<f64>,
}

impl ContactRecord {
    fn new(
        key: (usize, usize, usize, usize),
        order_id: u64,
        orient: (usize, usize, usize, usize),
        created_step: u64,
    ) -> Self {
        Self {
            key,
            order_id,
            orient,
            manifold: SmallVec::new(),
            created_step,
            manifold_seen_step: 0,
            touching: false,
            live: None,
            toi_cache: None,
        }
    }
}

/// Precomputed fixture-pair contact properties for a fixed map whose bodies and
/// fixtures never change. Used by the persistent map-only simulator to skip the
/// per-tick filter/orientation/material derivation (and the broadphase pair
/// cache) while preserving the reference contact creation order.
pub(super) struct FixedPair {
    /// Proxy index of the lower-indexed fixture of the pair (first query).
    q: usize,
    /// Proxy index of the higher-indexed fixture of the pair.
    p: usize,
    /// Factory orientation (polygon before circle) body/fixture indices.
    a: usize,
    fa: usize,
    b: usize,
    fb: usize,
    friction: f64,
    restitution: f64,
    death: bool,
}

pub(super) struct FixedPairs {
    proxy_count: usize,
    pairs: Vec<FixedPair>,
    /// (q proxy index, start, end) slices into `pairs` grouped by query proxy.
    groups: Vec<(usize, usize, usize)>,
}

pub struct World {
    pub bodies: Vec<Body>,
    pub distance_joints: Vec<DistanceJoint>,
    pub revolute_joints: Vec<RevoluteJoint>,
    pub prismatic_joints: Vec<PrismaticJoint>,
    pub gear_joints: Vec<GearJoint>,
    /// Joint creation order (reference world joint list before island traversal).
    pub joint_order: Vec<JointRef>,
    pub contacts: Vec<ContactInfo>,
    /// Reference `b2Island.Report` / `PostSolve` callbacks, in call order.
    pub post_impulses: Vec<PostImpulse>,
    /// Disc bodies touching a map death fixture at `Collide` (includes pairs
    /// disabled by game rules, since the reference BeginContact death check
    /// runs before `SetEnabled(false)`).
    pub raw_death_contacts: Vec<usize>,
    /// Contacts that transitioned to touching during `SolveTOI` (BeginContact
    /// callbacks triggered by `minContact.Update`).
    pub toi_begin_contacts: Vec<(usize, usize, usize, usize)>,
    pub gravity: V2,
    /// Reference game-filter flags (disc-disc / arrow rules).
    pub teams_enabled: bool,
    pub disable_disc_collide: bool,
    pub velocity_iterations: usize,
    pub position_iterations: usize,
    /// Whether `step` runs map-joint gameplay checks (reference GameState
    /// applies them right after joint creation instead).
    pub auto_joint_gameplay: bool,
    /// Precomputed candidate pairs for a fixed map (see `FixedPairs`).
    pub(super) fixed_pairs: Option<FixedPairs>,
    solver_contacts: Vec<Contact>,
    /// Monotonic contact creation counter (reference `b2ContactManager` list
    /// order: newly created contacts are prepended).
    contact_seq: u64,
    /// Per-tick contact table replacing the reference's contact-order,
    /// manifold-memory, and factory-orientation maps plus the TOI per-contact
    /// flags. One record per fixture pair created this step.
    contact_records: Vec<ContactRecord>,
    /// Canonical fixture-pair key -> index into `contact_records`.
    contact_index: FastHashMap<(usize, usize, usize, usize), usize>,
    /// Generation counter for `detect_contacts` passes (dedupe + manifold
    /// retention, matching the reference's per-step `created_keys` /
    /// `seen_keys` scratch lists).
    detect_seq: u64,
    /// Per-body transform at the start of the current step (before Solve), used
    /// to recreate the reference broadphase tree for end-of-solve / TOI
    /// `FindNewContacts` calls.
    step_initial: Vec<(V2, f64)>,
    broadphase: StepBroadphase,
    scratch: Scratch,
}

/// Axis-aligned box matching `b2AABB` (lower/upper bound).
#[derive(Clone, Copy, Debug)]
struct BroadAabb {
    lo: V2,
    hi: V2,
}

impl BroadAabb {
    #[inline]
    fn new(lo: V2, hi: V2) -> Self {
        Self { lo, hi }
    }
    #[inline]
    fn combine(a: Self, b: Self) -> Self {
        Self::new(
            V2::new(a.lo.x.min(b.lo.x), a.lo.y.min(b.lo.y)),
            V2::new(a.hi.x.max(b.hi.x), a.hi.y.max(b.hi.y)),
        )
    }
    #[inline]
    fn contains(&self, other: &Self) -> bool {
        self.lo.x <= other.lo.x
            && self.lo.y <= other.lo.y
            && other.hi.x <= self.hi.x
            && other.hi.y <= self.hi.y
    }
    #[inline]
    fn center(&self) -> V2 {
        V2::new((self.lo.x + self.hi.x) / 2.0, (self.lo.y + self.hi.y) / 2.0)
    }
    /// Reference `b2AABB.TestOverlap` (exact subtraction order).
    #[inline]
    fn overlap(&self, other: &Self) -> bool {
        let d1x = other.lo.x - self.hi.x;
        let d1y = other.lo.y - self.hi.y;
        let d2x = self.lo.x - other.hi.x;
        let d2y = self.lo.y - other.hi.y;
        if d1x > 0.0 || d1y > 0.0 {
            return false;
        }
        if d2x > 0.0 || d2y > 0.0 {
            return false;
        }
        true
    }
}

const NONE: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
struct TreeNode {
    aabb: BroadAabb,
    center: V2,
    parent: usize,
    child1: usize,
    child2: usize,
    user: usize,
}

impl TreeNode {
    #[inline]
    fn empty() -> Self {
        Self {
            aabb: BroadAabb::new(V2::default(), V2::default()),
            center: V2::default(),
            parent: NONE,
            child1: NONE,
            child2: NONE,
            user: NONE,
        }
    }
    #[inline]
    fn set_aabb(&mut self, aabb: BroadAabb) {
        self.aabb = aabb;
        self.center = aabb.center();
    }
}

/// Reference `b2DynamicTree` (freshly built per state step, as the reference
/// game rebuilds its world every `GameState.step`).
#[derive(Default)]
struct DynamicTree {
    nodes: Vec<TreeNode>,
    root: usize,
    free: usize,
    query_stack: Vec<usize>,
    /// Minimum |norm1 - norm2| across the insertion decisions of the current
    /// full rebuild (used to certify cached topology reuse).
    min_margin: f64,
    /// Set when `move_proxy` mutates the tree topology (TOI fixture moves).
    topology_dirty: bool,
}

impl DynamicTree {
    #[inline]
    fn allocate_node(&mut self) -> usize {
        if self.free != NONE {
            let i = self.free;
            self.free = self.nodes[i].parent;
            self.nodes[i] = TreeNode::empty();
            return i;
        }
        self.nodes.push(TreeNode::empty());
        self.nodes.len() - 1
    }

    #[inline]
    fn free_node(&mut self, node: usize) {
        self.nodes[node].parent = self.free;
        self.free = node;
    }
    fn remove_leaf(&mut self, leaf: usize) {
        if self.root == leaf {
            self.root = NONE;
            return;
        }
        let node2 = self.nodes[leaf].parent;
        let node1 = self.nodes[node2].parent;
        let sibling = if self.nodes[node2].child1 == leaf {
            self.nodes[node2].child2
        } else {
            self.nodes[node2].child1
        };
        if node1 != NONE {
            if self.nodes[node1].child1 == node2 {
                self.nodes[node1].child1 = sibling;
            } else {
                self.nodes[node1].child2 = sibling;
            }
            self.nodes[sibling].parent = node1;
            self.free_node(node2);
            let mut cur = node1;
            while cur != NONE {
                let old = self.nodes[cur].aabb;
                let c1 = self.nodes[cur].child1;
                let c2 = self.nodes[cur].child2;
                let combined = BroadAabb::combine(self.nodes[c1].aabb, self.nodes[c2].aabb);
                self.nodes[cur].set_aabb(combined);
                if old.contains(&combined) {
                    break;
                }
                cur = self.nodes[cur].parent;
            }
        } else {
            self.root = sibling;
            self.nodes[sibling].parent = NONE;
            self.free_node(node2);
        }
    }
    fn move_proxy(&mut self, leaf: usize, aabb: BroadAabb, displacement: V2) -> bool {
        if self.nodes[leaf].aabb.contains(&aabb) {
            return false;
        }
        self.remove_leaf(leaf);
        let ext = 0.1 + 2.0 * displacement.x.abs();
        let ety = 0.1 + 2.0 * displacement.y.abs();
        let new_aabb = BroadAabb::new(
            V2::new(aabb.lo.x - ext, aabb.lo.y - ety),
            V2::new(aabb.hi.x + ext, aabb.hi.y + ety),
        );
        self.nodes[leaf].set_aabb(new_aabb);
        self.insert_leaf(leaf);
        self.topology_dirty = true;
        true
    }
    fn create_proxy(&mut self, aabb: BroadAabb, user: usize) -> usize {
        let node = self.allocate_node();
        let ext = 0.1; // b2_aabbExtension
        let lo = V2::new(aabb.lo.x - ext, aabb.lo.y - ext);
        let hi = V2::new(aabb.hi.x + ext, aabb.hi.y + ext);
        self.nodes[node].set_aabb(BroadAabb::new(lo, hi));
        self.nodes[node].user = user;
        self.insert_leaf(node);
        node
    }
    fn insert_leaf(&mut self, leaf: usize) {
        if self.root == NONE {
            self.root = leaf;
            self.nodes[leaf].parent = NONE;
            return;
        }
        let center = self.nodes[leaf].center;
        let mut sibling = self.root;
        while self.nodes[sibling].child1 != NONE {
            let c1 = self.nodes[sibling].child1;
            let c2 = self.nodes[sibling].child2;
            let center1 = self.nodes[c1].center;
            let center2 = self.nodes[c2].center;
            let norm1 = (center1.x - center.x).abs() + (center1.y - center.y).abs();
            let norm2 = (center2.x - center.x).abs() + (center2.y - center.y).abs();
            let margin = (norm1 - norm2).abs();
            if margin < self.min_margin {
                self.min_margin = margin;
            }
            sibling = if norm1 < norm2 { c1 } else { c2 };
        }
        let node1 = self.nodes[sibling].parent;
        let node2 = self.allocate_node();
        self.nodes[node2].parent = node1;
        let leaf_aabb = self.nodes[leaf].aabb;
        let sib_aabb = self.nodes[sibling].aabb;
        self.nodes[node2].set_aabb(BroadAabb::combine(leaf_aabb, sib_aabb));
        self.nodes[node2].child1 = sibling;
        self.nodes[node2].child2 = leaf;
        if node1 != NONE {
            if self.nodes[node1].child1 == sibling {
                self.nodes[node1].child1 = node2;
            } else {
                self.nodes[node1].child2 = node2;
            }
            self.nodes[sibling].parent = node2;
            self.nodes[leaf].parent = node2;
            let mut cur1 = node1;
            let mut cur2 = node2;
            while cur1 != NONE {
                let cur_aabb = self.nodes[cur2].aabb;
                if self.nodes[cur1].aabb.contains(&cur_aabb) {
                    break;
                }
                let c1 = self.nodes[cur1].child1;
                let c2 = self.nodes[cur1].child2;
                let combined = BroadAabb::combine(self.nodes[c1].aabb, self.nodes[c2].aabb);
                self.nodes[cur1].set_aabb(combined);
                cur2 = cur1;
                cur1 = self.nodes[cur1].parent;
            }
        } else {
            self.nodes[sibling].parent = node2;
            self.nodes[leaf].parent = node2;
            self.root = node2;
        }
    }
    /// Reference `b2DynamicTree.Query` (stack pushes child1 then child2, so
    /// child2 is visited first). Calls `f` for every overlapping leaf user id.
    fn query(&mut self, aabb: &BroadAabb, mut f: impl FnMut(usize)) {
        let root = self.root;
        if root == NONE {
            return;
        }
        self.query_stack.clear();
        self.query_stack.push(root);
        while let Some(node) = self.query_stack.pop() {
            if self.nodes[node].aabb.overlap(aabb) {
                if self.nodes[node].child1 == NONE {
                    let u = self.nodes[node].user;
                    if u != NONE {
                        f(u);
                    }
                } else {
                    self.query_stack.push(self.nodes[node].child1);
                    self.query_stack.push(self.nodes[node].child2);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct NodeTopology {
    parent: usize,
    child1: usize,
    child2: usize,
    user: usize,
}

/// Cached broadphase tree topology from the last full rebuild. Reused while
/// every insertion decision is provably unchanged (see `rebuild`).
struct TreeCache {
    body_count: usize,
    proxy_layout: Vec<(usize, usize)>,
    topology: Vec<NodeTopology>,
    internal_postorder: Vec<usize>,
    root: usize,
    base_leaf_aabbs: Vec<BroadAabb>,
    min_margin: f64,
}

/// Per-step broadphase state matching the reference `b2DynamicTreeBroadPhase`
/// + `b2ContactManager` across end-of-solve and TOI `FindNewContacts` calls.
#[derive(Default)]
struct StepBroadphase {
    /// (body index, fixture index, leaf node id), in fixture creation order.
    proxies: Vec<(usize, usize, usize)>,
    /// Per body, per fixture proxy index (`None` for `no_physics` fixtures).
    body_proxies: Vec<Vec<Option<usize>>>,
    tree: DynamicTree,
    move_buffer: Vec<usize>,
    cache: Option<TreeCache>,
    work_aabbs: Vec<BroadAabb>,
}

/// Compute expanded leaf AABBs in proxy order, validating `layout` and
/// returning the largest coordinate change against `base`. Returns `None` if
/// the current body/fixture layout no longer matches the cache.
fn collect_cached_leaf_aabbs(
    world: &World,
    out: &mut Vec<BroadAabb>,
    layout: &[(usize, usize)],
    base: &[BroadAabb],
) -> Option<f64> {
    out.clear();
    let mut max_delta = 0.0f64;
    let mut pi = 0usize;
    for (bi, b) in world.bodies.iter().enumerate() {
        let (pos, angle) = world
            .step_initial
            .get(bi)
            .copied()
            .unwrap_or((b.pos, b.angle));
        let mut trig: Option<(f64, f64)> = None;
        for (fi, f) in b.fixtures.iter().enumerate() {
            if f.no_physics {
                continue;
            }
            if layout.get(pi) != Some(&(bi, fi)) {
                return None;
            }
            let (lo, hi) = match f.static_aabb {
                Some(aabb) => aabb,
                None => {
                    let (cos, sin) = *trig.get_or_insert_with(|| {
                        if angle == b.angle {
                            (b.trig.cos, b.trig.sin)
                        } else {
                            (safe_cos(angle), safe_sin(angle))
                        }
                    });
                    f.shape.aabb_with_trig(pos, angle, cos, sin)
                }
            };
            const EXT: f64 = 0.1; // b2_aabbExtension
            let aabb = BroadAabb::new(
                V2::new(lo.x - EXT, lo.y - EXT),
                V2::new(hi.x + EXT, hi.y + EXT),
            );
            let b = &base[pi];
            let d = (aabb.lo.x - b.lo.x)
                .abs()
                .max((aabb.lo.y - b.lo.y).abs())
                .max((aabb.hi.x - b.hi.x).abs())
                .max((aabb.hi.y - b.hi.y).abs());
            if d > max_delta {
                max_delta = d;
            }
            out.push(aabb);
            pi += 1;
        }
    }
    if pi != layout.len() {
        return None;
    }
    Some(max_delta)
}

impl StepBroadphase {
    /// Rebuild the broadphase tree from step-initial body transforms.
    fn rebuild(&mut self, world: &World) {
        let cache = self.cache.take();
        if let Some(cache) = cache {
            let layout_ok = self.proxies.len() == cache.proxy_layout.len()
                && self.body_proxies.len() == cache.body_count;
            if layout_ok {
                if let Some(max_delta) = collect_cached_leaf_aabbs(
                    world,
                    &mut self.work_aabbs,
                    &cache.proxy_layout,
                    &cache.base_leaf_aabbs,
                ) {
                    // Every subtree AABB coordinate changes by at most
                    // max_delta, so each node center changes by at most
                    // max_delta. An L1 distance changes by at most 2*max_delta,
                    // so the difference of the two L1 distances changes by at
                    // most 4*max_delta. If that cannot cross zero for any
                    // insertion decision, the cached topology is exactly what
                    // a fresh rebuild produces.
                    if 4.0 * max_delta < cache.min_margin {
                        self.install_cached_tree(&cache);
                        self.cache = Some(cache);
                        return;
                    }
                }
            }
        }
        let fixture_count: usize = world.bodies.iter().map(|b| b.fixtures.len()).sum();
        self.proxies.clear();
        self.proxies.reserve(fixture_count);
        self.tree.nodes.clear();
        self.tree.nodes.reserve(fixture_count * 2);
        self.tree.root = NONE;
        self.tree.free = NONE;
        self.tree.min_margin = f64::INFINITY;
        self.tree.topology_dirty = false;
        self.move_buffer.clear();
        self.body_proxies.resize_with(world.bodies.len(), Vec::new);
        for (bi, per_body) in self.body_proxies.iter_mut().enumerate() {
            let b = &world.bodies[bi];
            per_body.clear();
            per_body.reserve(b.fixtures.len());
            let (pos, angle) = world
                .step_initial
                .get(bi)
                .copied()
                .unwrap_or((b.pos, b.angle));
            let mut trig: Option<(f64, f64)> = None;
            for (fi, f) in b.fixtures.iter().enumerate() {
                if f.no_physics {
                    per_body.push(None);
                    continue;
                }
                let (lo, hi) = match f.static_aabb {
                    Some(aabb) => aabb,
                    None => {
                        let (cos, sin) = *trig.get_or_insert_with(|| {
                            if angle == b.angle {
                                (b.trig.cos, b.trig.sin)
                            } else {
                                (safe_cos(angle), safe_sin(angle))
                            }
                        });
                        f.shape.aabb_with_trig(pos, angle, cos, sin)
                    }
                };
                let pi = self.proxies.len();
                let leaf = self.tree.create_proxy(BroadAabb::new(lo, hi), pi);
                self.proxies.push((bi, fi, leaf));
                per_body.push(Some(pi));
            }
        }
        let proxy_layout: Vec<(usize, usize)> =
            self.proxies.iter().map(|&(bi, fi, _)| (bi, fi)).collect();
        let topology: Vec<NodeTopology> = self
            .tree
            .nodes
            .iter()
            .map(|n| NodeTopology {
                parent: n.parent,
                child1: n.child1,
                child2: n.child2,
                user: n.user,
            })
            .collect();
        let base_leaf_aabbs: Vec<BroadAabb> = self
            .proxies
            .iter()
            .map(|&(_, _, leaf)| self.tree.nodes[leaf].aabb)
            .collect();
        let mut internal_postorder: Vec<usize> = Vec::with_capacity(self.tree.nodes.len() / 2);
        if self.tree.root != NONE {
            let mut stack = vec![self.tree.root];
            let mut order = Vec::with_capacity(self.tree.nodes.len());
            while let Some(id) = stack.pop() {
                order.push(id);
                let node = &self.tree.nodes[id];
                if node.child1 != NONE {
                    stack.push(node.child1);
                    stack.push(node.child2);
                }
            }
            for &id in order.iter().rev() {
                if self.tree.nodes[id].child1 != NONE {
                    internal_postorder.push(id);
                }
            }
        }
        self.cache = Some(TreeCache {
            body_count: world.bodies.len(),
            proxy_layout,
            topology,
            internal_postorder,
            root: self.tree.root,
            base_leaf_aabbs,
            min_margin: self.tree.min_margin,
        });
    }

    fn install_cached_tree(&mut self, cache: &TreeCache) {
        let StepBroadphase {
            proxies,
            tree,
            work_aabbs,
            move_buffer,
            ..
        } = self;
        let n = cache.topology.len();
        if tree.nodes.len() != n {
            tree.nodes.clear();
            tree.nodes.resize(n, TreeNode::empty());
        }
        if tree.topology_dirty {
            for (id, topo) in cache.topology.iter().enumerate() {
                let node = &mut tree.nodes[id];
                node.parent = topo.parent;
                node.child1 = topo.child1;
                node.child2 = topo.child2;
                node.user = topo.user;
            }
            tree.topology_dirty = false;
        }
        for (pi, &(_, _, leaf)) in proxies.iter().enumerate() {
            tree.nodes[leaf].set_aabb(work_aabbs[pi]);
        }
        // Internal node children can have higher ids than their parent, so use
        // the cached post-order (children before parents).
        for &id in &cache.internal_postorder {
            let child1 = tree.nodes[id].child1;
            let child2 = tree.nodes[id].child2;
            let combined = BroadAabb::combine(tree.nodes[child1].aabb, tree.nodes[child2].aabb);
            tree.nodes[id].set_aabb(combined);
        }
        tree.root = cache.root;
        tree.free = NONE;
        tree.min_margin = cache.min_margin;
        move_buffer.clear();
    }

    /// Reference `b2Body.SynchronizeFixtures`: loop the body fixture list
    /// newest-first, move proxies, and buffer those that left their fat AABB.
    fn synchronize_body(&mut self, world: &World, bi: usize) {
        let b = &world.bodies[bi];
        if b.kind == BodyKind::Static || !b.enabled {
            return;
        }
        let angle1 = b.sweep_angle0;
        let (cos1, sin1) = (safe_cos(angle1), safe_sin(angle1));
        let pos1 = b.sweep_pos0
            - V2::new(
                b.local_center.x * cos1 - b.local_center.y * sin1,
                b.local_center.x * sin1 + b.local_center.y * cos1,
            );
        let pos2 = b.pos;
        let angle2 = b.angle;
        let displacement = pos2 - pos1;
        let (cos2, sin2) = (b.trig.cos, b.trig.sin);
        for fi in (0..b.fixtures.len()).rev() {
            let f = &b.fixtures[fi];
            if f.no_physics {
                continue;
            }
            let Some(Some(pidx)) = self.body_proxies[bi].get(fi).copied() else {
                continue;
            };
            let leaf = self.proxies[pidx].2;
            let (lo1, hi1) = f.shape.aabb_with_trig(pos1, angle1, cos1, sin1);
            let (lo2, hi2) = f.shape.aabb_with_trig(pos2, angle2, cos2, sin2);
            let combined = BroadAabb::combine(BroadAabb::new(lo1, hi1), BroadAabb::new(lo2, hi2));
            if self.tree.move_proxy(leaf, combined, displacement) {
                self.move_buffer.push(pidx);
            }
        }
    }

    /// Reference `b2ContactManager.FindNewContacts`: process buffered proxy
    /// pairs in broadphase order and create new contacts (narrow-phase state
    /// is created lazily when the contact is later updated).
    fn find_new_contacts(&mut self, world: &mut World, pairs: &mut Vec<(usize, usize)>) {
        pairs.clear();
        for &qidx in &self.move_buffer {
            let qleaf = self.proxies[qidx].2;
            let fat = self.tree.nodes[qleaf].aabb;
            self.tree.query(&fat, |found_pi| {
                if found_pi != qidx {
                    pairs.push((qidx, found_pi));
                }
            });
        }
        self.move_buffer.clear();
        let mut idx = 0usize;
        while idx < pairs.len() {
            let primary = pairs[idx];
            idx += 1;
            while idx < pairs.len() && pairs[idx] == primary {
                idx += 1;
            }
            let (ba, fa) = (self.proxies[primary.0].0, self.proxies[primary.0].1);
            let (bb, fb) = (self.proxies[primary.1].0, self.proxies[primary.1].1);
            if ba == bb {
                continue;
            }
            if world.has_contact_record(ba, fa, bb, fb) {
                continue;
            }
            if !world.body_should_collide(ba, bb) {
                continue;
            }
            if !world.box2d_filter_allowed(ba, fa, bb, fb) {
                continue;
            }
            let (ca, cfa, cb, cfb) = world.factory_orientation(ba, fa, bb, fb);
            let _ = world.ensure_contact_record(ba, fa, bb, fb, (ca, cfa, cb, cfb));
        }
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}
