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
    closest_point_on_fixture, fixture_test_point, fixture_test_point_trig, mix_friction,
    mix_restitution, world_poly,
};
pub use map_build::{body_draw_order, build_physics, point_to_v2, MapPhysics};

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

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn floor_fast(x: f64) -> f64 {
    let out: f64;
    unsafe {
        std::arch::asm!(
            "roundsd {out}, {x}, 9",
            out = lateout(xmm_reg) out,
            x = in(xmm_reg) x,
            options(pure, nomem, nostack)
        );
    }
    out
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn floor_fast(x: f64) -> f64 {
    x.floor()
}

pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x.floor();
    }
    if x >= 9.0e15 || x <= -9.0e15 {
        return x.floor();
    }
    // For finite values in this range `floor` gives the truncation-toward-
    // negative-infinity integer directly (bit-identical to the old
    // cast-to-i64 + adjust sequence).
    let f = floor_fast(x);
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

/// Combined `safe_sin` + `safe_cos` so the compiler can emit one sin/cos
/// evaluation. Bit-identical to calling each separately.
#[inline]
pub(crate) fn safe_sin_cos(r: f64) -> (f64, f64) {
    if r == 0.0 {
        return (r, 1.0);
    }
    let s = r.sin();
    let c = r.cos();
    (
        js_round(s * 10000000.0) / 10000000.0,
        js_round(c * 10000000.0) / 10000000.0,
    )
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
        let (s, c) = safe_sin_cos(angle);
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
        // cos(-a) == cos(a) and sin(-a) == -sin(a) bit-for-bit in the system
        // libm, so one sin/cos pair produces both the positive and negative
        // tables. The negated sine still goes through `js_round` on `-s` to
        // preserve Math.round's tie-toward-+inf rounding and signed zeros.
        if angle == 0.0 {
            return Self {
                cos: 1.0,
                sin: angle,
                ncos: 1.0,
                nsin: -angle,
            };
        }
        let s = angle.sin();
        let c = angle.cos();
        let cos = js_round(c * 10000000.0) / 10000000.0;
        let ss = s * 10000000.0;
        let sr = js_round(ss);
        let sin = sr / 10000000.0;
        // `js_round(-ss)` differs from `-js_round(ss)` only at exact half-integer
        // ties (round toward +inf) and signed zero; derive it without a third
        // rounding pass while preserving those bit-for-bit.
        let nsr = if ss == 0.0 {
            -sr
        } else if sr - ss == 0.5 {
            1.0 - sr
        } else {
            (-sr) + 0.0
        };
        let nsin = nsr / 10000000.0;
        Self {
            cos,
            sin,
            ncos: cos,
            nsin,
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
        let (sin, cos) = safe_sin_cos(angle);
        self.aabb_with_trig(pos, angle, cos, sin)
    }

    #[inline(always)]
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
                    if px < min.x {
                        min.x = px;
                    }
                    if px > max.x {
                        max.x = px;
                    }
                    if py < min.y {
                        min.y = py;
                    }
                    if py > max.y {
                        max.y = py;
                    }
                }
                (
                    V2::new(min.x - POLY_RADIUS, min.y - POLY_RADIUS),
                    V2::new(max.x + POLY_RADIUS, max.y + POLY_RADIUS),
                )
            }
            LocalShape::Poly { pts, .. } => {
                let mut min = V2::new(f64::MAX, f64::MAX);
                let mut max = V2::new(f64::MIN, f64::MIN);
                for p in pts {
                    let wx = pos.x + (p.x * cos - p.y * sin);
                    let wy = pos.y + (p.x * sin + p.y * cos);
                    if wx < min.x {
                        min.x = wx;
                    }
                    if wx > max.x {
                        max.x = wx;
                    }
                    if wy < min.y {
                        min.y = wy;
                    }
                    if wy > max.y {
                        max.y = wy;
                    }
                }
                (
                    V2::new(min.x - POLY_RADIUS, min.y - POLY_RADIUS),
                    V2::new(max.x + POLY_RADIUS, max.y + POLY_RADIUS),
                )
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
    /// Fixture marked as a cap zone (`capZones`).
    pub cap_zone: bool,
    /// Reference `capType` (1 = capture zone, other = team goal).
    pub cap_type: i32,
    /// VTOL wing fixture (`userData.type == "vtolwing"`).
    pub vtolwing: bool,
    /// Precomputed effective Box2D filter bits (set by `World::add_body` or
    /// the static fixture cache).
    pub filter_cat: u32,
    pub filter_mask: u32,
    /// Precomputed world AABB for fixtures of never-moving static bodies.
    pub static_aabb: Option<(V2, V2)>,
}

/// Effective Box2D contact filter bits for a fixture.
#[inline]
pub(crate) fn fixture_filter_bits(
    is_disc: bool,
    is_arrow: bool,
    group: u8,
    group_mask: u8,
    collide_players: bool,
) -> (u32, u32) {
    if is_disc || is_arrow {
        return (1, 0xffff);
    }
    let cat = (group as u32) << 2;
    let mut mask = 0xffffu32;
    if !collide_players {
        mask &= !1;
    }
    if (group_mask & 1) == 0 {
        mask &= !4;
    }
    if (group_mask & 2) == 0 {
        mask &= !8;
    }
    if (group_mask & 4) == 0 {
        mask &= !16;
    }
    if (group_mask & 8) == 0 {
        mask &= !32;
    }
    (cat, mask)
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            shape: std::sync::Arc::new(LocalShape::Circle {
                c: V2::default(),
                r: 1.0,
            }),
            density: 0.3,
            friction: 0.3,
            restitution: 0.8,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: true,
            cap_zone: false,
            cap_type: -1,
            vtolwing: false,
            filter_cat: 0,
            filter_mask: 0,
            static_aabb: None,
        }
    }
}

/// Fixture storage that can share an immutable map template across ticks.
#[derive(Clone, Debug)]
pub enum FixtureList {
    Owned(Vec<Fixture>),
    Shared(std::sync::Arc<[Fixture]>),
}

impl FixtureList {
    pub fn new() -> Self {
        FixtureList::Owned(Vec::new())
    }
    pub fn push(&mut self, fixture: Fixture) {
        match self {
            FixtureList::Owned(v) => v.push(fixture),
            FixtureList::Shared(shared) => {
                let mut v = shared.to_vec();
                v.push(fixture);
                *self = FixtureList::Owned(v);
            }
        }
    }
    pub fn extend_from_slice(&mut self, slice: &[Fixture]) {
        match self {
            FixtureList::Owned(v) => v.extend_from_slice(slice),
            FixtureList::Shared(shared) => {
                let mut v = shared.to_vec();
                v.extend_from_slice(slice);
                *self = FixtureList::Owned(v);
            }
        }
    }
    pub fn reserve(&mut self, additional: usize) {
        match self {
            FixtureList::Owned(v) => v.reserve(additional),
            FixtureList::Shared(_) => {}
        }
    }
    pub fn capacity(&self) -> usize {
        match self {
            FixtureList::Owned(v) => v.capacity(),
            FixtureList::Shared(_) => usize::MAX,
        }
    }
}

impl Default for FixtureList {
    fn default() -> Self {
        FixtureList::new()
    }
}

impl std::ops::Deref for FixtureList {
    type Target = [Fixture];
    fn deref(&self) -> &[Fixture] {
        match self {
            FixtureList::Owned(v) => v,
            FixtureList::Shared(s) => s,
        }
    }
}

impl<'a> IntoIterator for &'a FixtureList {
    type Item = &'a Fixture;
    type IntoIter = std::slice::Iter<'a, Fixture>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub kind: BodyKind,
    /// Transform position (`b2Body.m_xf.position`, state `p`).
    pub pos: V2,
    /// Cached SafeTrig values for `angle` (refreshed whenever `angle` changes).
    pub trig: Trig,
    /// World center of mass (`b2Sweep.c`).
    pub center: V2,
    /// Cached `trig.rot(local_center)`, refreshed whenever `trig` or
    /// `local_center` changes.
    pub center_offset: V2,
    /// Center of mass in body-local coordinates (`b2Sweep.localCenter`).
    pub local_center: V2,
    pub angle: f64,
    pub vel: V2,
    pub ang_vel: f64,
    pub force: V2,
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
    /// Team-colored floor body tag (WDB optimization): 0 none, 2 red, 3 blue.
    pub floor_team: u32,
    /// Disc metadata (`userData.type == "disc"`).
    pub is_disc: bool,
    pub disc_id: usize,
    pub team: u32,
    /// Arrow metadata (`userData.type == "arrow"`).
    pub is_arrow: bool,
    pub arrow_owner: i32,
    pub arrow_team: u32,
    pub density_scale: f64,
    pub fixtures: FixtureList,
    /// Fast-engine mode: reuse cached trig for negligible angle deltas.
    pub fast_mode: bool,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            kind: BodyKind::Static,
            pos: V2::default(),
            trig: Trig::default(),
            center: V2::default(),
            center_offset: V2::default(),
            local_center: V2::default(),
            angle: 0.0,
            vel: V2::default(),
            ang_vel: 0.0,
            force: V2::default(),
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
            bullet: false,
            sweep_pos0: V2::default(),
            sweep_angle0: 0.0,
            sweep_end: V2::default(),
            sweep_end_angle: 0.0,
            sweep_t0: 0.0,
            grapple_target: false,
            floor_team: 0,
            is_disc: false,
            disc_id: 0,
            team: 0,
            is_arrow: false,
            arrow_owner: -1,
            arrow_team: 0,
            density_scale: 1.0,
            fixtures: FixtureList::new(),
            fast_mode: false,
        }
    }
}

/// Team tag for a map floor body derived from its name (WDB optimization).
/// 0 = not a team floor, 2 = red, 3 = blue.
#[inline]
pub fn floor_team_for_name(name: &str) -> u32 {
    match name {
        "Blue Floor" => 3,
        "Red Floor" => 2,
        _ => 0,
    }
}

/// True when a disc on `disc_team` must not touch/grapple a floor body tagged
/// `floor_team`. FFA (team 1) and non-red/blue teams keep default behavior.
#[inline]
pub fn floor_blocks_disc(disc_team: u32, floor_team: u32) -> bool {
    floor_team != 0 && (disc_team == 2 || disc_team == 3) && disc_team != floor_team
}

/// True for the flat floor slabs (axis-aligned boxes). The floor bodies also
/// contain angled center ramps that cross the map midline and are genuinely
/// reachable from the other side, so only the flat slabs are team-filtered.
#[inline]
pub fn fixture_is_floor_slab(f: &Fixture) -> bool {
    matches!(f.shape.as_ref(), LocalShape::Box { a, .. } if *a == 0.0)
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
        self.center_offset = self.trig.rot(self.local_center);
    }

    #[inline]
    pub fn set_angle(&mut self, angle: f64) {
        self.angle = angle;
        self.trig = Trig::from_angle(angle);
        self.center_offset = self.trig.rot(self.local_center);
    }

    #[inline(always)]
    pub fn sync_from_center(&mut self, center: V2, angle: f64) {
        self.center = center;
        if angle.to_bits() != self.angle.to_bits() {
            let skip_trig = self.fast_mode && (angle - self.angle).abs() < 1e-6;
            self.angle = angle;
            if !skip_trig {
                self.trig = Trig::from_angle(angle);
                self.center_offset = self.trig.rot(self.local_center);
            }
        }
        self.pos = center - self.center_offset;
    }
    /// Set a transform position/angle and derive the matching world center.
    pub fn set_transform(&mut self, pos: V2, angle: f64) {
        self.pos = pos;
        if angle.to_bits() != self.angle.to_bits() {
            self.angle = angle;
            self.trig = Trig::from_angle(angle);
            self.center_offset = self.trig.rot(self.local_center);
        }
        self.center = pos + self.center_offset;
    }

    /// Reset every field except `fixtures` to its `Default` value, for reusing
    /// a body slot in place.
    pub fn reset_in_place(&mut self) {
        self.kind = BodyKind::Static;
        self.pos = V2::default();
        self.trig = Trig::default();
        self.center = V2::default();
        self.center_offset = V2::default();
        self.local_center = V2::default();
        self.angle = 0.0;
        self.vel = V2::default();
        self.ang_vel = 0.0;
        self.force = V2::default();
        self.mass = 0.0;
        self.inv_mass = 0.0;
        self.inertia = 0.0;
        self.inv_inertia = 0.0;
        self.damping_lin = 0.0;
        self.damping_ang = 0.0;
        self.fixed_rotation = false;
        self.fast_mode = false;
        self.constant_force = V2::default();
        self.collide_players = true;
        self.group_mask = 0b1111;
        self.group = 0b0001;
        self.bullet = false;
        self.sweep_pos0 = V2::default();
        self.sweep_angle0 = 0.0;
        self.sweep_end = V2::default();
        self.sweep_end_angle = 0.0;
        self.sweep_t0 = 0.0;
        self.grapple_target = false;
        self.floor_team = 0;
        self.is_disc = false;
        self.disc_id = 0;
        self.team = 0;
        self.is_arrow = false;
        self.arrow_owner = -1;
        self.arrow_team = 0;
        self.density_scale = 1.0;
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
        self.center_offset = self.trig.rot(self.local_center);
    }

    pub fn compute_aabb(&self) -> (V2, V2) {
        let mut min = V2::new(f64::MAX, f64::MAX);
        let mut max = V2::new(f64::MIN, f64::MIN);
        for f in &self.fixtures {
            if f.no_physics {
                continue;
            }
            let (a, c) = match f.static_aabb {
                Some(aabb) => aabb,
                None => f
                    .shape
                    .aabb_with_trig(self.pos, self.angle, self.trig.cos, self.trig.sin),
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

#[derive(Clone, Copy, Debug)]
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
    /// World-space anchor offsets on A/B, cached for the velocity iterations.
    pub r_a: V2,
    pub r_b: V2,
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug, Default)]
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
    // Continuous collision (TOI).
    saved_contacts: Vec<Contact>,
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
    live_contacts: Vec<Contact>,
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

enum LiveContact {
    /// Index into the per-step saved contact list (avoids cloning contacts).
    Saved(usize),
    /// Index into the per-step TOI contact buffer.
    Owned(usize),
}

struct ContactRecord {
    key: (usize, usize, usize, usize),
    order_id: u64,
    orient: (usize, usize, usize, usize),
    manifold: SmallVec<[ManifoldPoint; 2]>,
    created_step: u64,
    manifold_seen_step: u64,
    touching: bool,
    live: Option<LiveContact>,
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
    /// Whether game/contact rules allow the manifold (false pairs still touch
    /// and occupy a contact-order slot).
    allowed: bool,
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
    /// Fast-engine broadphase: bypass the dynamic tree and use direct
    /// category-specific fat-AABB overlap checks.
    pub fast_contacts: bool,
    /// Precomputed candidate pairs for a fixed map (see `FixedPairs`).
    pub(super) fixed_pairs: Option<FixedPairs>,
    /// Precomputed map-only pairs for worlds that also contain discs (local
    /// map body/proxy indices; installed with a per-step offset).
    map_fixed: Option<FixedPairs>,
    /// True while `fixture_offsets`/`fixture_count` match the current body
    /// fixture layout.
    fixture_layout_valid: bool,
    /// Cached coarse check from the last fixture-layout rebuild: a disc-only
    /// world with a static/rotation-locked-shaped body carrying >= 8 physical
    /// fixtures. Lets `compute_fixture_culling` bail in one branch on maps
    /// (like WDB) where the optimization cannot apply.
    fixture_cull_feasible: bool,
    /// Set by the typed step after rebuilding all joints with fresh impulse
    /// state, letting `step_with_begin` skip `reset_joints`.
    joints_fresh: bool,
    map_fixed_key: u64,
    map_fixed_key_valid: bool,
    /// Body pairs that cannot collide because of a joint (refreshed per tick).
    disabled_collision: Vec<(usize, usize)>,
    solver_contacts: Vec<Contact>,
    /// Monotonic contact creation counter (reference `b2ContactManager` list
    /// order: newly created contacts are prepended).
    contact_seq: u64,
    /// Per-tick contact table replacing the reference's contact-order,
    /// manifold-memory, and factory-orientation maps plus the TOI per-contact
    /// flags. One record per fixture pair created this step.
    contact_records: Vec<ContactRecord>,
    /// Canonical fixture-pair key -> index into `contact_records`, stored in a
    /// dense fixture-pair matrix with generation stamping.
    fixture_offsets: Vec<u32>,
    fixture_count: u32,
    contact_cells: Vec<u64>,
    contact_gen: u32,
    /// Generation counter for `detect_contacts` passes (dedupe + manifold
    /// retention, matching the reference's per-step `created_keys` /
    /// `seen_keys` scratch lists).
    detect_seq: u64,
    /// Per-body transform at the start of the current step (before Solve), used
    /// to recreate the reference broadphase tree for end-of-solve / TOI
    /// `FindNewContacts` calls.
    step_initial: Vec<(V2, f64)>,
    broadphase: Option<Box<StepBroadphase>>,
    scratch: Option<Box<Scratch>>,
    /// Next body slot index to write when building bodies in place.
    build_cursor: usize,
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
        // Plain comparisons instead of `f64::min`/`max`: all broadphase
        // coordinates are finite, and the intrinsic's NaN handling is not
        // needed here.
        Self::new(
            V2::new(
                if a.lo.x < b.lo.x { a.lo.x } else { b.lo.x },
                if a.lo.y < b.lo.y { a.lo.y } else { b.lo.y },
            ),
            V2::new(
                if a.hi.x > b.hi.x { a.hi.x } else { b.hi.x },
                if a.hi.y > b.hi.y { a.hi.y } else { b.hi.y },
            ),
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
    fn center_sum(&self) -> V2 {
        V2::new(self.lo.x + self.hi.x, self.lo.y + self.hi.y)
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
            parent: NONE,
            child1: NONE,
            child2: NONE,
            user: NONE,
        }
    }
    #[inline]
    fn set_aabb(&mut self, aabb: BroadAabb) {
        self.aabb = aabb;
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
    track_margin: bool,
    /// Set when `move_proxy` mutates the tree topology (TOI fixture moves).
    topology_dirty: bool,
    /// Sequential allocation cursor used during a full `rebuild`.
    rebuild_cursor: usize,
    rebuilding: bool,
}

impl DynamicTree {
    #[inline]
    fn allocate_node(&mut self) -> usize {
        if self.rebuilding {
            let i = self.rebuild_cursor;
            self.rebuild_cursor += 1;
            return i;
        }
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
        if self.rebuilding {
            self.insert_leaf_rebuild(node);
        } else {
            self.insert_leaf(node);
        }
        node
    }
    #[inline]
    fn insert_leaf(&mut self, leaf: usize) {
        if self.track_margin {
            self.insert_leaf_impl::<true, false>(leaf);
        } else {
            self.insert_leaf_impl::<false, false>(leaf);
        }
    }

    #[inline]
    fn insert_leaf_rebuild(&mut self, leaf: usize) {
        if self.track_margin {
            self.insert_leaf_impl::<true, true>(leaf);
        } else {
            self.insert_leaf_impl::<false, true>(leaf);
        }
    }

    #[inline]
    fn insert_leaf_impl<const TRACK: bool, const REBUILD: bool>(&mut self, leaf: usize) {
        if self.root == NONE {
            self.root = leaf;
            self.nodes[leaf].parent = NONE;
            return;
        }
        let mut sibling = self.root;
        let mut min_margin = if TRACK {
            self.min_margin
        } else {
            f64::INFINITY
        };
        // SAFETY: every node index stored in the tree refers to a live slot in
        // `self.nodes`. `allocate_node` is only called after the traversal.
        unsafe {
            let base = self.nodes.as_ptr();
            // Doubled centers: scaling by 2 is exact and preserves every
            // subtraction/comparison bit-for-bit, while avoiding `/2` per node.
            let center = (*base.add(leaf)).aabb.center_sum();
            if TRACK {
                loop {
                    let node = &*base.add(sibling);
                    let c1 = node.child1;
                    if c1 == NONE {
                        break;
                    }
                    let c2 = node.child2;
                    let center1 = (*base.add(c1)).aabb.center_sum();
                    let center2 = (*base.add(c2)).aabb.center_sum();
                    let norm1 = (center1.x - center.x).abs() + (center1.y - center.y).abs();
                    let norm2 = (center2.x - center.x).abs() + (center2.y - center.y).abs();
                    let margin = ((norm1 - norm2) * 0.5).abs();
                    if margin < min_margin {
                        min_margin = margin;
                    }
                    sibling = if norm1 < norm2 { c1 } else { c2 };
                }
            } else {
                loop {
                    let node = &*base.add(sibling);
                    let c1 = node.child1;
                    if c1 == NONE {
                        break;
                    }
                    let c2 = node.child2;
                    let center1 = (*base.add(c1)).aabb.center_sum();
                    let center2 = (*base.add(c2)).aabb.center_sum();
                    let norm1 = (center1.x - center.x).abs() + (center1.y - center.y).abs();
                    let norm2 = (center2.x - center.x).abs() + (center2.y - center.y).abs();
                    sibling = if norm1 < norm2 { c1 } else { c2 };
                }
            }
        }
        if TRACK {
            self.min_margin = min_margin;
        }
        let node1 = self.nodes[sibling].parent;
        let node2 = if REBUILD {
            let n = self.rebuild_cursor;
            self.rebuild_cursor += 1;
            n
        } else {
            self.allocate_node()
        };
        let nodes = self.nodes.as_mut_ptr();
        // SAFETY: `node1`, `sibling`, `leaf`, `node2` are all valid node indices.
        unsafe {
            let leaf_node = &mut *nodes.add(leaf);
            let sib_node = &mut *nodes.add(sibling);
            let new_node = &mut *nodes.add(node2);
            new_node.parent = node1;
            let combined = BroadAabb::combine(leaf_node.aabb, sib_node.aabb);
            new_node.set_aabb(combined);
            new_node.child1 = sibling;
            new_node.child2 = leaf;
            if node1 != NONE {
                let p = &mut *nodes.add(node1);
                if p.child1 == sibling {
                    p.child1 = node2;
                } else {
                    p.child2 = node2;
                }
                sib_node.parent = node2;
                leaf_node.parent = node2;
                let mut cur1 = node1;
                let mut cur2 = node2;
                while cur1 != NONE {
                    let cur_aabb = (*nodes.add(cur2)).aabb;
                    let cur1_node = &mut *nodes.add(cur1);
                    if cur1_node.aabb.contains(&cur_aabb) {
                        break;
                    }
                    let c1 = cur1_node.child1;
                    let c2 = cur1_node.child2;
                    let combined = BroadAabb::combine((*nodes.add(c1)).aabb, (*nodes.add(c2)).aabb);
                    cur1_node.set_aabb(combined);
                    cur2 = cur1;
                    cur1 = cur1_node.parent;
                }
            } else {
                sib_node.parent = node2;
                leaf_node.parent = node2;
                self.root = node2;
            }
        }
    }
    /// Reference `b2DynamicTree.Query` (stack pushes child1 then child2, so
    /// child2 is visited first). Calls `f` for every overlapping leaf user id.
    fn query(&mut self, aabb: &BroadAabb, mut f: impl FnMut(usize)) {
        let root = self.root;
        if root == NONE {
            return;
        }
        // A tree traversal visits each node at most once, so `nodes.len()` is a
        // safe upper bound for the explicit DFS stack. Writing through a raw
        // pointer here avoids repeated Vec push/pop bounds and capacity checks
        // on this hot path.
        let needed = self.nodes.len();
        if self.query_stack.capacity() < needed {
            self.query_stack.reserve(needed);
        }
        unsafe {
            let stack = self.query_stack.as_mut_ptr();
            let mut len = 1usize;
            *stack = root;
            while len != 0 {
                len -= 1;
                let node = *stack.add(len);
                let n = self.nodes.get_unchecked(node);
                if n.aabb.overlap(aabb) {
                    if n.child1 == NONE {
                        let u = n.user;
                        if u != NONE {
                            f(u);
                        }
                    } else {
                        *stack.add(len) = n.child1;
                        len += 1;
                        *stack.add(len) = n.child2;
                        len += 1;
                    }
                }
            }
        }
        self.query_stack.clear();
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

/// A single swept-AABB target used by velocity-aware fixture culling.
#[derive(Clone, Copy)]
struct CullTarget {
    aabb: BroadAabb,
    category_bits: u32,
    mask_bits: u32,
    body: usize,
    is_static: bool,
}

/// Per-step broadphase state matching the reference `b2DynamicTreeBroadPhase`
/// + `b2ContactManager` across end-of-solve and TOI `FindNewContacts` calls.
#[derive(Default)]
struct StepBroadphase {
    /// (body index, fixture index, leaf node id), in fixture creation order.
    /// A leaf of `NONE` marks a culled placeholder proxy.
    proxies: Vec<(usize, usize, usize)>,
    /// Per proxy, the unexpanded fixture AABB at the step-initial transform
    /// (only populated by a full rebuild, empty when the cached tree is used).
    tight_aabbs: Vec<BroadAabb>,
    /// Flat per-fixture proxy indices; body `bi` owns
    /// `fixture_proxies[body_proxy_start[bi]..body_proxy_start[bi+1]]`.
    body_proxy_start: Vec<usize>,
    fixture_proxies: Vec<Option<usize>>,
    tree: DynamicTree,
    move_buffer: Vec<usize>,
    cache: Option<TreeCache>,
    work_aabbs: Vec<BroadAabb>,
    flat: bool,
    flat_valid: bool,
    flat_layout: Vec<(u8, usize)>,
    /// Exact-tree proxy layout reuse: fixture count per body for the last full
    /// rebuild. When body/fixture counts are unchanged, proxies, leaf node ids,
    /// and body/fixture proxy indices are deterministic and can be reused.
    exact_layout: Vec<usize>,
    /// Fast-mode dynamic fixture worklist: (body, fixture, proxy index).
    flat_dynamic: Vec<(usize, usize, usize)>,
    /// Per-call canonical pair dedup matrix for `find_new_contacts` / flat detect.
    pair_seen: Vec<u32>,
    pair_gen: u32,
    /// Velocity-aware fixture culling state for the current step.
    cull_dominant: Option<usize>,
    cull_mask: Vec<bool>,
    cull_targets: Vec<CullTarget>,
    cull_target_hits: Vec<usize>,
    cull_prev_active: bool,
}

impl World {
    /// Coarse fixture-culling feasibility scan used when the body/fixture
    /// layout changes (see `fixture_cull_feasible`).
    fn compute_fixture_cull_feasible(&self) -> bool {
        let mut has_disc = false;
        let mut any_large = false;
        let mut total = 0usize;
        for b in &self.bodies {
            if b.is_arrow {
                return false;
            }
            total += b.fixtures.len();
            if b.is_disc {
                if b.fixtures.len() > 1 {
                    // Vtol discs have extra wing fixtures and rotate.
                    return false;
                }
                has_disc = true;
                continue;
            }
            if b.fixtures.len() >= 8 && b.fixtures.iter().filter(|f| !f.no_physics).count() >= 8 {
                any_large = true;
            }
        }
        has_disc && any_large && total >= 16
    }
}

impl StepBroadphase {
    #[inline]
    fn is_culled(&self, body: usize, fixture: usize) -> bool {
        self.cull_dominant == Some(body) && self.cull_mask.get(fixture).copied().unwrap_or(false)
    }

    fn empty_aabb() -> BroadAabb {
        BroadAabb::new(
            V2::new(f64::INFINITY, f64::INFINITY),
            V2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        )
    }

    /// Velocity-aware swept-AABB fixture culling for a dominant static or
    /// rotation-locked map body. Disabled unless a body has at least 8 physical
    /// fixtures; exact mode aborts whenever contact-order preservation cannot
    /// be guaranteed, while fast mode skips the tie-break guard.
    fn compute_fixture_culling(&mut self, world: &World) {
        self.cull_dominant = None;
        self.cull_mask.clear();
        self.cull_targets.clear();
        if !world.fixture_cull_feasible {
            return;
        }
        // Cheap single-pass feasibility scan: bail before any swept-AABB work
        // unless there is a grapple-free, disc-only world with a large
        // static/rotation-locked map body (>= 8 physical fixtures).
        let mut has_disc = false;
        let mut total_fixtures = 0usize;
        let mut best: Option<(usize, usize)> = None;
        for (bi, b) in world.bodies.iter().enumerate() {
            if b.is_arrow {
                return;
            }
            let mut fx_count = 0usize;
            for f in b.fixtures.iter() {
                if !f.no_physics {
                    fx_count += 1;
                }
            }
            total_fixtures += fx_count;
            if b.is_disc {
                if fx_count > 1 {
                    // Vtol discs have extra wing fixtures and rotate.
                    return;
                }
                has_disc = true;
                continue;
            }
            if fx_count < 8 {
                continue;
            }
            if best.is_some_and(|(_, best_count)| fx_count <= best_count) {
                continue;
            }
            let has_prismatic = world
                .prismatic_joints
                .iter()
                .any(|j| j.a == bi || j.b == bi);
            let locked = b.kind == BodyKind::Static
                || (b.fixed_rotation && b.ang_vel.abs() < 1e-4)
                || (has_prismatic && b.angle.abs() < 1e-6 && b.ang_vel.abs() < 1e-4);
            if locked {
                best = Some((bi, fx_count));
            }
        }
        if !has_disc || total_fixtures < 16 {
            return;
        }
        let Some((dom_bi, _)) = best else {
            return;
        };
        let dom_body = &world.bodies[dom_bi];
        let dom_static = dom_body.kind == BodyKind::Static;
        const DT: f64 = 1.0 / 30.0;
        let vel_pad = |v: f64, margin: f64| -> (f64, f64) {
            let disp = (v * DT).clamp(-2.0, 2.0);
            if disp >= 0.0 {
                (margin, disp + margin)
            } else {
                (-disp + margin, margin)
            }
        };
        let (dom_px0, dom_px1, dom_py0, dom_py1) = if dom_static {
            (0.12, 0.12, 0.12, 0.12)
        } else {
            let (x0, x1) = vel_pad(dom_body.vel.x, 0.25);
            let (y0, y1) = vel_pad(dom_body.vel.y, 0.25);
            (x0, x1, y0, y1)
        };
        let fixture_aabb = |b: &Body, f: &Fixture| -> BroadAabb {
            if let Some((lo, hi)) = f.static_aabb {
                return BroadAabb::new(lo, hi);
            }
            let (lo, hi) = f
                .shape
                .aabb_with_trig(b.pos, b.angle, b.trig.cos, b.trig.sin);
            BroadAabb::new(lo, hi)
        };
        // Collect all swept targets: alive/dead disc bodies (conservative) and
        // non-dominant map bodies that can collide with the dominant body.
        for (bi, b) in world.bodies.iter().enumerate() {
            if bi == dom_bi || b.is_arrow {
                continue;
            }
            if b.is_disc {
                let (px0, px1) = vel_pad(b.vel.x, 0.28);
                let (py0, py1) = vel_pad(b.vel.y, 0.28);
                for f in b.fixtures.iter().filter(|f| !f.no_physics) {
                    let a = fixture_aabb(b, f);
                    let aabb = BroadAabb::new(
                        V2::new(a.lo.x - px0, a.lo.y - py0),
                        V2::new(a.hi.x + px1, a.hi.y + py1 + 0.15),
                    );
                    self.cull_targets.push(CullTarget {
                        aabb,
                        category_bits: f.filter_cat,
                        mask_bits: f.filter_mask,
                        body: bi,
                        is_static: false,
                    });
                }
                continue;
            }
            if b.kind == BodyKind::Static && dom_static {
                continue;
            }
            if b.kind != BodyKind::Static && b.ang_vel.abs() >= 1e-4 {
                // Rotating target: swept AABB would need an angular bound.
                self.cull_targets.clear();
                return;
            }
            let target_static = b.kind == BodyKind::Static;
            let (px0, px1, py0, py1) = if target_static {
                (0.12, 0.12, 0.12, 0.12)
            } else {
                let (x0, x1) = vel_pad(b.vel.x, 0.28);
                let (y0, y1) = vel_pad(b.vel.y, 0.28);
                (x0, x1, y0, y1)
            };
            for f in b.fixtures.iter().filter(|f| !f.no_physics) {
                let a = fixture_aabb(b, f);
                let aabb = BroadAabb::new(
                    V2::new(a.lo.x - px0, a.lo.y - py0),
                    V2::new(a.hi.x + px1, a.hi.y + py1),
                );
                self.cull_targets.push(CullTarget {
                    aabb,
                    category_bits: f.filter_cat,
                    mask_bits: f.filter_mask,
                    body: bi,
                    is_static: target_static,
                });
            }
        }
        self.cull_target_hits.clear();
        self.cull_target_hits.resize(self.cull_targets.len(), 0);
        self.cull_mask.clear();
        self.cull_mask.resize(dom_body.fixtures.len(), false);
        let mut any_culled = false;
        let mut abort = false;
        for (fi, f) in dom_body.fixtures.iter().enumerate() {
            if f.no_physics {
                continue;
            }
            let a = fixture_aabb(dom_body, f);
            let padded = BroadAabb::new(
                V2::new(a.lo.x - dom_px0, a.lo.y - dom_py0),
                V2::new(a.hi.x + dom_px1, a.hi.y + dom_py1),
            );
            let mut any_hit = false;
            for (ti, t) in self.cull_targets.iter().enumerate() {
                if (f.filter_mask & t.category_bits) == 0 || (t.mask_bits & f.filter_cat) == 0 {
                    continue;
                }
                if padded.overlap(&t.aabb) {
                    any_hit = true;
                    if !world.fast_contacts {
                        self.cull_target_hits[ti] += 1;
                        if self.cull_target_hits[ti] >= 2 {
                            abort = true;
                            break;
                        }
                    }
                }
            }
            if abort {
                break;
            }
            if any_hit {
                continue;
            }
            self.cull_mask[fi] = true;
            any_culled = true;
        }
        if !any_culled || abort {
            self.cull_mask.clear();
            self.cull_dominant = None;
            return;
        }
        if !world.fast_contacts {
            // Removing dominant fixtures changes tree topology; abort if any
            // target could have >= 2 contacts so contact order stays exact.
            for (ti, t) in self.cull_targets.iter().enumerate() {
                let hits = self.cull_target_hits[ti];
                if hits == 0 {
                    continue;
                }
                let mut total = hits;
                for (tj, o) in self.cull_targets.iter().enumerate() {
                    if tj == ti || t.body == o.body || (t.is_static && o.is_static) {
                        continue;
                    }
                    if (t.mask_bits & o.category_bits) != 0
                        && (o.mask_bits & t.category_bits) != 0
                        && t.aabb.overlap(&o.aabb)
                    {
                        total += 1;
                        if total >= 2 {
                            abort = true;
                            break;
                        }
                    }
                }
                if abort {
                    break;
                }
            }
            if abort {
                self.cull_mask.clear();
                self.cull_dominant = None;
                return;
            }
        }
        self.cull_dominant = Some(dom_bi);
    }

    #[inline]
    fn begin_pair_dedup(&mut self, n: usize) -> u32 {
        let size = n.saturating_mul(n);
        if self.pair_seen.len() < size {
            self.pair_seen.resize(size, 0);
        }
        self.pair_gen = self.pair_gen.wrapping_add(1);
        if self.pair_gen == 0 {
            self.pair_seen.fill(0);
            self.pair_gen = 1;
        }
        self.pair_gen
    }

    #[inline]
    fn mark_pair(&mut self, gen: u32, a: usize, b: usize, n: usize) -> bool {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let cell = lo * n + hi;
        if self.pair_seen[cell] == gen {
            false
        } else {
            self.pair_seen[cell] = gen;
            true
        }
    }
}

/// Query the broadphase. In fast mode this is a direct linear scan over the
/// flat proxy fat-AABBs (ascending proxy order); otherwise the reference tree
/// DFS is used.
fn broadphase_query(
    flat: bool,
    proxy_count: usize,
    tree: &mut DynamicTree,
    aabb: &BroadAabb,
    mut f: impl FnMut(usize),
) {
    if flat {
        let count = proxy_count.min(tree.nodes.len());
        for (pi, node) in tree.nodes[..count].iter().enumerate() {
            if node.aabb.overlap(aabb) {
                f(pi);
            }
        }
    } else {
        tree.query(aabb, f);
    }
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
    fn update_tree_cache(&mut self, world: &World) {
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

    /// Rebuild the dynamic tree in place using the previous rebuild's stable
    /// proxy layout and deterministic leaf node ids. Returns false if the tree
    /// buffer does not match the expected layout.
    fn rebuild_reusing_layout(
        &mut self,
        world: &World,
        total_nodes: usize,
        total_fixtures: usize,
        cache_eligible: bool,
    ) -> bool {
        if self.proxies.is_empty()
            || self.tree.nodes.len() != total_nodes
            || self.tight_aabbs.len() != self.proxies.len()
            || self.body_proxy_start.len() != world.bodies.len() + 1
            || self.fixture_proxies.len() != total_fixtures
        {
            return false;
        }
        let StepBroadphase {
            proxies,
            tight_aabbs,
            tree,
            move_buffer,
            ..
        } = self;
        tree.root = NONE;
        tree.free = NONE;
        tree.min_margin = f64::INFINITY;
        tree.track_margin = cache_eligible;
        tree.topology_dirty = false;
        tree.rebuild_cursor = 0;
        tree.rebuilding = true;
        move_buffer.clear();
        if tree.nodes.len() != total_nodes {
            tree.nodes.resize(total_nodes, TreeNode::empty());
        }
        let mut pi = 0usize;
        for (bi, b) in world.bodies.iter().enumerate() {
            let (pos, angle) = world
                .step_initial
                .get(bi)
                .copied()
                .unwrap_or((b.pos, b.angle));
            let mut trig: Option<(f64, f64)> = None;
            for f in b.fixtures.iter() {
                if f.no_physics {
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
                let tight = BroadAabb::new(lo, hi);
                tight_aabbs[pi] = tight;
                let leaf = proxies[pi].2;
                // Full rebuild obtains this leaf from `allocate_node()`; advance
                // the cursor identically so internal nodes get the same ids.
                if leaf != tree.rebuild_cursor {
                    tree.rebuilding = false;
                    return false;
                }
                tree.rebuild_cursor = leaf + 1;
                const EXT: f64 = 0.1;
                let node = &mut tree.nodes[leaf];
                node.set_aabb(BroadAabb::new(
                    V2::new(tight.lo.x - EXT, tight.lo.y - EXT),
                    V2::new(tight.hi.x + EXT, tight.hi.y + EXT),
                ));
                node.user = pi;
                // Leaf node ids are deterministic for a fixed layout and
                // are never reused as internal nodes; their child links are
                // already NONE and `insert_leaf_rebuild` sets the parent.
                tree.insert_leaf_rebuild(leaf);
                pi += 1;
            }
        }
        tree.rebuilding = false;
        pi == proxies.len()
    }

    /// Rebuild the broadphase tree from step-initial body transforms.
    fn rebuild(&mut self, world: &World) {
        self.compute_fixture_culling(world);
        let culling = self.cull_dominant.is_some();
        let had_culling = self.cull_prev_active;
        self.cull_prev_active = culling;
        let cull_active = culling || had_culling;
        let flat = world.fast_contacts
            && !world.bodies.iter().any(|b| b.is_arrow)
            && world.map_fixed.is_some();
        self.flat = flat;
        let cache_eligible =
            !flat && !cull_active && !world.bodies.iter().any(|b| b.is_disc || b.is_arrow);
        let cache = if cache_eligible {
            self.cache.take()
        } else {
            self.cache = None;
            None
        };
        if let Some(cache) = cache {
            let layout_ok = self.proxies.len() == cache.proxy_layout.len()
                && self.body_proxy_start.len() == cache.body_count + 1;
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
        if flat && !cull_active {
            let layout_stable = self.flat_valid
                && self.flat_layout.len() == world.bodies.len()
                && world.bodies.iter().enumerate().all(|(bi, b)| {
                    self.flat_layout[bi]
                        == (
                            (b.kind == BodyKind::Static) as u8
                                + 2 * (b.kind == BodyKind::Dynamic) as u8,
                            b.fixtures.len(),
                        )
                });
            if layout_stable {
                self.flat = true;
                self.flat_valid = true;
                self.move_buffer.clear();
                self.tree.rebuilding = false;
                self.tree.root = NONE;
                self.tree.free = NONE;
                let mut cur_bi = usize::MAX;
                let mut pos = V2::default();
                let mut angle = 0.0f64;
                let mut cos = 1.0f64;
                let mut sin = 0.0f64;
                for idx in 0..self.flat_dynamic.len() {
                    let (bi, fi, pidx) = self.flat_dynamic[idx];
                    if bi != cur_bi {
                        cur_bi = bi;
                        let b = &world.bodies[bi];
                        pos = b.pos;
                        angle = b.angle;
                        cos = b.trig.cos;
                        sin = b.trig.sin;
                    }
                    let f = &world.bodies[bi].fixtures[fi];
                    let (lo, hi) = f.shape.aabb_with_trig(pos, angle, cos, sin);
                    let tight = BroadAabb::new(lo, hi);
                    let ext = 0.1;
                    let fat = BroadAabb::new(
                        V2::new(tight.lo.x - ext, tight.lo.y - ext),
                        V2::new(tight.hi.x + ext, tight.hi.y + ext),
                    );
                    self.tight_aabbs[pidx] = tight;
                    let node = &mut self.tree.nodes[pidx];
                    node.set_aabb(fat);
                    node.user = pidx;
                }
                return;
            }
        }
        self.flat_valid = flat;
        let fixture_count: usize = world.bodies.iter().map(|b| b.fixtures.len()).sum();
        let total_nodes = if flat {
            fixture_count
        } else {
            fixture_count.saturating_mul(2).saturating_sub(1)
        };
        if !flat
            && !cull_active
            && self.exact_layout.len() == world.bodies.len()
            && self
                .exact_layout
                .iter()
                .zip(world.bodies.iter())
                .all(|(&n, b)| n == b.fixtures.len())
            && self.rebuild_reusing_layout(world, total_nodes, fixture_count, cache_eligible)
        {
            if cache_eligible {
                self.update_tree_cache(world);
            }
            return;
        }
        if flat {
            self.flat_layout.clear();
            self.flat_layout.extend(world.bodies.iter().map(|b| {
                (
                    (b.kind == BodyKind::Static) as u8 + 2 * (b.kind == BodyKind::Dynamic) as u8,
                    b.fixtures.len(),
                )
            }));
            self.flat_dynamic.clear();
        }
        if !flat {
            self.exact_layout.clear();
            self.exact_layout
                .extend(world.bodies.iter().map(|b| b.fixtures.len()));
        }
        self.proxies.clear();
        self.proxies.reserve(fixture_count);
        self.tight_aabbs.clear();
        self.tight_aabbs.reserve(fixture_count);
        self.tree.nodes.clear();
        self.tree.nodes.resize(total_nodes, TreeNode::empty());
        self.tree.rebuild_cursor = 0;
        self.tree.rebuilding = true;
        self.tree.root = NONE;
        self.tree.free = NONE;
        self.tree.min_margin = f64::INFINITY;
        self.tree.track_margin = cache_eligible;
        self.tree.topology_dirty = false;
        self.move_buffer.clear();
        self.body_proxy_start.clear();
        self.body_proxy_start.resize(world.bodies.len() + 1, 0);
        self.fixture_proxies.clear();
        self.fixture_proxies.reserve(fixture_count);
        for bi in 0..world.bodies.len() {
            self.body_proxy_start[bi] = self.fixture_proxies.len();
            let b = &world.bodies[bi];
            let is_dynamic_body = b.kind == BodyKind::Dynamic;
            let (pos, angle) = world
                .step_initial
                .get(bi)
                .copied()
                .unwrap_or((b.pos, b.angle));
            let mut trig: Option<(f64, f64)> = None;
            for (fi, f) in b.fixtures.iter().enumerate() {
                if f.no_physics {
                    self.fixture_proxies.push(None);
                    continue;
                }
                let pi = self.proxies.len();
                if self.is_culled(bi, fi) {
                    let empty = Self::empty_aabb();
                    if flat {
                        let node = &mut self.tree.nodes[pi];
                        node.set_aabb(empty);
                        node.user = pi;
                    }
                    self.proxies.push((bi, fi, NONE));
                    self.tight_aabbs.push(empty);
                    self.fixture_proxies.push(Some(pi));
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
                let tight = BroadAabb::new(lo, hi);
                let leaf = if flat {
                    let ext = 0.1;
                    let fat = BroadAabb::new(
                        V2::new(tight.lo.x - ext, tight.lo.y - ext),
                        V2::new(tight.hi.x + ext, tight.hi.y + ext),
                    );
                    let node = &mut self.tree.nodes[pi];
                    node.set_aabb(fat);
                    node.user = pi;
                    pi
                } else {
                    self.tree.create_proxy(tight, pi)
                };
                self.proxies.push((bi, fi, leaf));
                self.tight_aabbs.push(tight);
                self.fixture_proxies.push(Some(pi));
                if flat && is_dynamic_body {
                    self.flat_dynamic.push((bi, fi, pi));
                }
            }
        }
        self.body_proxy_start[world.bodies.len()] = self.fixture_proxies.len();
        self.tree.rebuilding = false;
        if flat {
            return;
        }
        if cache_eligible {
            self.update_tree_cache(world);
        }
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
        if b.kind == BodyKind::Static {
            return;
        }
        let angle1 = b.sweep_angle0;
        let (cos1, sin1) = if angle1.to_bits() == b.angle.to_bits() || world.fast_contacts {
            (b.trig.cos, b.trig.sin)
        } else {
            (safe_cos(angle1), safe_sin(angle1))
        };
        let pos1 = b.sweep_pos0
            - V2::new(
                b.local_center.x * cos1 - b.local_center.y * sin1,
                b.local_center.x * sin1 + b.local_center.y * cos1,
            );
        let pos2 = b.pos;
        let angle2 = b.angle;
        let displacement = pos2 - pos1;
        let (cos2, sin2) = (b.trig.cos, b.trig.sin);
        let same_second = pos2.x.to_bits() == pos1.x.to_bits()
            && pos2.y.to_bits() == pos1.y.to_bits()
            && angle2.to_bits() == angle1.to_bits();
        let reuse_first = self.tight_aabbs.len() == self.proxies.len()
            && (world.fast_contacts
                || world.step_initial.get(bi).map_or(false, |&(p, a)| {
                    p.x.to_bits() == pos1.x.to_bits()
                        && p.y.to_bits() == pos1.y.to_bits()
                        && a.to_bits() == angle1.to_bits()
                }));
        // A body that did not move at all keeps every leaf's fat AABB unchanged
        // (the rebuild leaf already contains the tight AABB), so no proxy moves
        // or gets buffered.
        if same_second && reuse_first {
            return;
        }
        let proxy_start = self.body_proxy_start[bi];
        for fi in (0..b.fixtures.len()).rev() {
            let f = &b.fixtures[fi];
            if f.no_physics {
                continue;
            }
            let Some(Some(pidx)) = self.fixture_proxies.get(proxy_start + fi).copied() else {
                continue;
            };
            let leaf = self.proxies[pidx].2;
            if leaf == NONE {
                continue;
            }
            let a1 = if reuse_first {
                self.tight_aabbs[pidx]
            } else {
                let (lo1, hi1) = f.shape.aabb_with_trig(pos1, angle1, cos1, sin1);
                BroadAabb::new(lo1, hi1)
            };
            let a2 = if same_second {
                a1
            } else {
                let (lo2, hi2) = f.shape.aabb_with_trig(pos2, angle2, cos2, sin2);
                BroadAabb::new(lo2, hi2)
            };
            let moved = if self.flat {
                // The rebuild fat box already contains `a1`; only `a2` can
                // extend past it, so test that first and avoid the union on
                // the common stationary case.
                if self.tree.nodes[leaf].aabb.contains(&a2) {
                    false
                } else {
                    let combined = BroadAabb::combine(a1, a2);
                    // Fast engine: keep the fat AABB tight (0.1 margin only);
                    // the displacement-expanded fat box creates large
                    // candidate sets for fast-moving discs.
                    let ext = 0.1;
                    let ety = 0.1;
                    self.tree.nodes[leaf].set_aabb(BroadAabb::new(
                        V2::new(combined.lo.x - ext, combined.lo.y - ety),
                        V2::new(combined.hi.x + ext, combined.hi.y + ety),
                    ));
                    true
                }
            } else {
                let combined = BroadAabb::combine(a1, a2);
                self.tree.move_proxy(leaf, combined, displacement)
            };
            if moved {
                self.move_buffer.push(pidx);
            }
        }
    }

    /// Reference `b2ContactManager.FindNewContacts`: process buffered proxy
    /// pairs in broadphase order and create new contacts (narrow-phase state
    /// is created lazily when the contact is later updated).
    fn find_new_contacts(&mut self, world: &mut World, pairs: &mut Vec<(usize, usize)>) {
        pairs.clear();
        let flat = self.flat;
        let proxy_count = self.proxies.len();
        let gen = self.begin_pair_dedup(proxy_count);
        let StepBroadphase {
            proxies,
            tree,
            move_buffer,
            pair_seen,
            ..
        } = self;
        for &qidx in move_buffer.iter() {
            let qleaf = proxies[qidx].2;
            if qleaf == NONE {
                continue;
            }
            let fat = tree.nodes[qleaf].aabb;
            broadphase_query(flat, proxy_count, tree, &fat, |found_pi| {
                if found_pi == qidx {
                    return;
                }
                let (lo, hi) = if qidx <= found_pi {
                    (qidx, found_pi)
                } else {
                    (found_pi, qidx)
                };
                let cell = lo * proxy_count + hi;
                if pair_seen[cell] == gen {
                    return;
                }
                pair_seen[cell] = gen;
                let (ba, fa) = (proxies[qidx].0, proxies[qidx].1);
                let (bb, fb) = (proxies[found_pi].0, proxies[found_pi].1);
                if ba == bb {
                    return;
                }
                if world.has_contact_record(ba, fa, bb, fb) {
                    return;
                }
                if !world.body_should_collide(ba, bb) {
                    return;
                }
                if !world.box2d_filter_allowed(ba, fa, bb, fb) {
                    return;
                }
                let (ca, cfa, cb, cfb) = world.factory_orientation(ba, fa, bb, fb);
                let _ = world.ensure_contact_record(ba, fa, bb, fb, (ca, cfa, cb, cfb));
            });
        }
        move_buffer.clear();
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod fixture_culling_tests {
    use super::*;
    use std::sync::Arc;

    fn test_world(dominant_fixtures: usize, near_disc: bool) -> World {
        let mut world = World::new();
        let (map_cat, map_mask) = fixture_filter_bits(false, false, 1, 0b1111, true);
        let mut dom = Body::default();
        dom.kind = BodyKind::Static;
        for i in 0..dominant_fixtures {
            let mut f = Fixture::default();
            let (cx, cy) = if near_disc && i == 0 {
                (0.0, 0.0)
            } else {
                (i as f64 * 1000.0, 1000.0)
            };
            f.shape = Arc::new(LocalShape::new_box(V2::new(cx, cy), V2::new(1.0, 1.0), 0.0));
            f.filter_cat = map_cat;
            f.filter_mask = map_mask;
            dom.fixtures.push(f);
        }
        world.bodies.push(dom);
        let mut disc = Body::default();
        disc.kind = BodyKind::Dynamic;
        disc.is_disc = true;
        let (disc_cat, disc_mask) = fixture_filter_bits(true, false, 1, 0b1111, true);
        let mut df = Fixture::default();
        df.shape = Arc::new(LocalShape::Circle {
            c: V2::new(0.0, 0.0),
            r: 1.0,
        });
        df.filter_cat = disc_cat;
        df.filter_mask = disc_mask;
        disc.fixtures.push(df);
        world.bodies.push(disc);
        world.fixture_cull_feasible = world.compute_fixture_cull_feasible();
        world
    }

    #[test]
    fn culling_activates_and_skips_far_fixtures() {
        let world = test_world(15, true);
        let mut bp = StepBroadphase::default();
        bp.compute_fixture_culling(&world);
        assert_eq!(bp.cull_dominant, Some(0));
        assert!(
            !bp.cull_mask[0],
            "fixture overlapping the disc must be kept"
        );
        assert!(bp.cull_mask[1..].iter().all(|&c| c), "far fixtures culled");

        // The fast engine skips the exact contact-order tie-break guard and
        // still culls the same far fixtures.
        let mut fast = test_world(15, true);
        fast.fast_contacts = true;
        bp.compute_fixture_culling(&fast);
        assert_eq!(bp.cull_dominant, Some(0));
        assert!(bp.cull_mask[1..].iter().all(|&c| c));
    }

    #[test]
    fn culling_inactive_without_large_body() {
        let mut world = World::new();
        let mut small = Body::default();
        small.kind = BodyKind::Static;
        for i in 0..4 {
            let mut f = Fixture::default();
            f.shape = Arc::new(LocalShape::new_box(
                V2::new(i as f64 * 1000.0, 1000.0),
                V2::new(1.0, 1.0),
                0.0,
            ));
            small.fixtures.push(f);
        }
        world.bodies.push(small);
        world.fixture_cull_feasible = world.compute_fixture_cull_feasible();
        let mut bp = StepBroadphase::default();
        bp.compute_fixture_culling(&world);
        assert_eq!(bp.cull_dominant, None);
    }
}
