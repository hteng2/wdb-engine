use super::*;

pub fn fixture_test_point(f: &Fixture, pos: V2, angle: f64, p: V2) -> bool {
    fixture_test_point_rot(f, pos, Rot::from_angle(-angle), p)
}

/// `fixture_test_point` using a precomputed rotation.
pub fn fixture_test_point_trig(f: &Fixture, pos: V2, trig: Trig, p: V2) -> bool {
    let neg = Rot {
        c: trig.ncos,
        s: trig.nsin,
    };
    fixture_test_point_rot(f, pos, neg, p)
}

#[inline]
fn fixture_test_point_rot(f: &Fixture, pos: V2, neg: Rot, p: V2) -> bool {
    let local = neg.rot(p - pos);
    match f.shape.as_ref() {
        LocalShape::Circle { c, r } => (local - *c).len_sq() <= r * r,
        _ => {
            let poly = local_polygon(f.shape.as_ref());
            for i in 0..poly.verts.len() {
                if (local - poly.verts[i]).dot(poly.normals[i]) > 0.0 {
                    return false;
                }
            }
            true
        }
    }
}

pub fn closest_point_on_fixture(f: &Fixture, pos: V2, angle: f64, p: V2) -> V2 {
    let local = (p - pos).rotated(-angle);
    let local_closest = match f.shape.as_ref() {
        LocalShape::Circle { c, r } => {
            let d = local - *c;
            let l = d.len();
            let dir = if l > 1e-6 { d / l } else { V2::new(1.0, 0.0) };
            *c + dir * *r
        }
        LocalShape::Box { c, half, a, .. } => {
            let l = (local - *c).rotated(-*a);
            let cl = V2::new(l.x.clamp(-half.x, half.x), l.y.clamp(-half.y, half.y));
            *c + cl.rotated(*a)
        }
        LocalShape::Poly { pts, .. } => {
            let mut best = pts.first().copied().unwrap_or_default();
            let mut best_d = f64::MAX;
            for i in 0..pts.len() {
                let q = closest_on_segment(local, pts[i], pts[(i + 1) % pts.len()]);
                let d = (local - q).len_sq();
                if d < best_d {
                    best_d = d;
                    best = q;
                }
            }
            best
        }
    };
    pos + local_closest.rotated(angle)
}

pub fn world_poly(shape: &LocalShape, pos: V2, angle: f64) -> Vec<V2> {
    match shape {
        LocalShape::Circle { .. } => Vec::new(),
        LocalShape::Box { c, half, a, .. } => {
            let mut pts = Vec::with_capacity(4);
            for &(sx, sy) in &[(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                pts.push(pos + (*c + V2::new(half.x * sx, half.y * sy).rotated(*a)).rotated(angle));
            }
            pts
        }
        LocalShape::Poly { pts, .. } => pts.iter().map(|p| pos + p.rotated(angle)).collect(),
    }
}

pub(super) fn closest_on_segment(p: V2, a: V2, b: V2) -> V2 {
    let ab = b - a;
    let denom = ab.len_sq();
    if denom <= 1e-12 {
        return a;
    }
    let t = ((p - a).dot(ab) / denom).clamp(0.0, 1.0);
    a + ab * t
}

pub(super) fn solve_mat22(a11: f64, a12: f64, a21: f64, a22: f64, bx: f64, by: f64) -> (f64, f64) {
    let mut det = a11 * a22 - a12 * a21;
    if det != 0.0 {
        det = 1.0 / det;
    }
    (det * (a22 * bx - a12 * by), det * (a11 * by - a21 * bx))
}

pub(super) fn solve_mat33(m: [[f64; 3]; 3], bx: f64, by: f64, bz: f64) -> [f64; 3] {
    let a11 = m[0][0];
    let a21 = m[1][0];
    let a31 = m[2][0];
    let a12 = m[0][1];
    let a22 = m[1][1];
    let a32 = m[2][1];
    let a13 = m[0][2];
    let a23 = m[1][2];
    let a33 = m[2][2];
    let mut det = a11 * (a22 * a33 - a32 * a23)
        + a21 * (a32 * a13 - a12 * a33)
        + a31 * (a12 * a23 - a22 * a13);
    if det != 0.0 {
        det = 1.0 / det;
    }
    [
        det * (bx * (a22 * a33 - a32 * a23)
            + by * (a32 * a13 - a12 * a33)
            + bz * (a12 * a23 - a22 * a13)),
        det * (a11 * (by * a33 - bz * a23)
            + a21 * (bz * a13 - bx * a33)
            + a31 * (bx * a23 - by * a13)),
        det * (a11 * (a22 * bz - a32 * by)
            + a21 * (a32 * bx - a12 * bz)
            + a31 * (a12 * by - a22 * bx)),
    ]
}

/// Reference `b2MixFriction` (modified): the player disc uses a special
/// `0.001337` friction constant that mixes to 0 against ordinary fixtures and
/// to half their magnitude against "frictionless player" (negative) fixtures.
pub fn mix_friction(f1: f64, f2: f64) -> f64 {
    if f1 == 0.001337 {
        if f2 < 0.0 {
            (-f2 / 2.0).abs()
        } else {
            0.0
        }
    } else if f2 == 0.001337 {
        if f1 < 0.0 {
            (-f1 / 2.0).abs()
        } else {
            0.0
        }
    } else {
        (f1.abs() * f2.abs()).sqrt()
    }
}

/// Reference `b2MixRestitution` (modified).
pub fn mix_restitution(r1: f64, r2: f64) -> f64 {
    if r1 < 0.0 || r2 < 0.0 {
        (r2 + r1).max(0.0)
    } else {
        r1.max(r2)
    }
}

// Exact port of the reference `b2Distance` / `b2SeparationFunction` /
// `b2TimeOfImpact` from `Box2DModuleGJMod.js` (including its quirks).

pub(super) const JS_MIN_VALUE: f64 = 5e-324; // Number.MIN_VALUE

pub(super) fn js_norm(v: V2) -> V2 {
    let length = (v.x * v.x + v.y * v.y).sqrt();
    if length < JS_MIN_VALUE {
        return v;
    }
    let inv = 1.0 / length;
    V2::new(v.x * inv, v.y * inv)
}

pub(super) fn cross_vf(a: V2, s: f64) -> V2 {
    V2::new(s * a.y, -s * a.x)
}

pub(super) fn cross_fv(s: f64, a: V2) -> V2 {
    V2::new(-s * a.y, s * a.x)
}

/// Cached SafeTrig sin/cos for an angle used across a group of geometry ops.
#[derive(Clone, Copy)]
pub(super) struct Rot {
    pub(super) c: f64,
    pub(super) s: f64,
}

impl Rot {
    #[inline]
    pub(super) fn from_angle(angle: f64) -> Self {
        let (s, c) = safe_sin_cos(angle);
        Self { c, s }
    }
    /// Same formula as `V2::rotated(angle)`.
    #[inline]
    pub(super) fn rot(self, v: V2) -> V2 {
        V2::new(v.x * self.c - v.y * self.s, v.x * self.s + v.y * self.c)
    }
    /// Same formula as reference `b2Math.MulTMV(A, v)`.
    #[inline]
    pub(super) fn mul_tmv(self, v: V2) -> V2 {
        V2::new(v.x * self.c + v.y * self.s, v.x * -self.s + v.y * self.c)
    }
}

pub(super) struct DistanceProxy<'a> {
    vertices: &'a [V2],
    radius: f64,
}

impl<'a> DistanceProxy<'a> {
    pub(super) fn from_fixture(f: &'a Fixture) -> Self {
        match f.shape.as_ref() {
            LocalShape::Circle { c, r } => Self {
                vertices: std::slice::from_ref(c),
                radius: *r,
            },
            _ => Self {
                vertices: local_polygon(f.shape.as_ref()).verts.as_slice(),
                radius: POLY_RADIUS,
            },
        }
    }

    fn get_support(&self, d: V2) -> usize {
        let mut best_index = 0usize;
        let mut best_value = self.vertices[0].dot(d);
        for i in 1..self.vertices.len() {
            let value = self.vertices[i].dot(d);
            if value > best_value {
                best_index = i;
                best_value = value;
            }
        }
        best_index
    }

    fn get_support_vertex(&self, d: V2) -> V2 {
        self.vertices[self.get_support(d)]
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SimplexCache {
    metric: f64,
    count: usize,
    index_a: [usize; 3],
    index_b: [usize; 3],
}

#[derive(Clone, Copy, Default)]
pub(super) struct SimplexVertex {
    wa: V2,
    wb: V2,
    w: V2,
    a: f64,
    index_a: usize,
    index_b: usize,
}

impl SimplexVertex {
    fn set(&mut self, o: &SimplexVertex) {
        *self = *o;
    }
}

pub(super) struct Simplex {
    v: [SimplexVertex; 3],
    count: usize,
}

impl Simplex {
    fn new() -> Self {
        Self {
            v: [SimplexVertex::default(); 3],
            count: 0,
        }
    }

    fn read_cache(
        &mut self,
        cache: &SimplexCache,
        proxy_a: &DistanceProxy<'_>,
        pos_a: V2,
        rot_a: Rot,
        proxy_b: &DistanceProxy<'_>,
        pos_b: V2,
        rot_b: Rot,
    ) {
        self.count = cache.count;
        for i in 0..self.count {
            let v = &mut self.v[i];
            v.index_a = cache.index_a[i];
            v.index_b = cache.index_b[i];
            let w_a_local = proxy_a.vertices[v.index_a];
            let w_b_local = proxy_b.vertices[v.index_b];
            v.wa = pos_a + rot_a.rot(w_a_local);
            v.wb = pos_b + rot_b.rot(w_b_local);
            v.w = v.wb - v.wa;
            v.a = 0.0;
        }
        if self.count > 1 {
            let metric1 = cache.metric;
            let metric2 = self.get_metric();
            if metric2 < 0.5 * metric1 || 2.0 * metric1 < metric2 || metric2 < JS_MIN_VALUE {
                self.count = 0;
            }
        }
        if self.count == 0 {
            let v = &mut self.v[0];
            v.index_a = 0;
            v.index_b = 0;
            let w_a_local = proxy_a.vertices[0];
            let w_b_local = proxy_b.vertices[0];
            v.wa = pos_a + rot_a.rot(w_a_local);
            v.wb = pos_b + rot_b.rot(w_b_local);
            v.w = v.wb - v.wa;
            self.count = 1;
        }
    }

    fn write_cache(&self, cache: &mut SimplexCache) {
        cache.metric = self.get_metric();
        cache.count = self.count;
        for i in 0..self.count {
            cache.index_a[i] = self.v[i].index_a;
            cache.index_b[i] = self.v[i].index_b;
        }
    }

    fn get_search_direction(&self) -> V2 {
        match self.count {
            1 => -self.v[0].w,
            2 => {
                let e12 = self.v[1].w - self.v[0].w;
                let sgn = e12.cross(-self.v[0].w);
                if sgn > 0.0 {
                    cross_fv(1.0, e12)
                } else {
                    cross_vf(e12, 1.0)
                }
            }
            _ => V2::default(),
        }
    }

    fn get_closest_point(&self) -> V2 {
        match self.count {
            0 => V2::default(),
            1 => self.v[0].w,
            2 => self.v[0].w * self.v[0].a + self.v[1].w * self.v[1].a,
            _ => V2::default(),
        }
    }

    fn get_witness_points(&self) -> (V2, V2) {
        match self.count {
            0 => (V2::default(), V2::default()),
            1 => (self.v[0].wa, self.v[0].wb),
            2 => (
                self.v[0].wa * self.v[0].a + self.v[1].wa * self.v[1].a,
                self.v[0].wb * self.v[0].a + self.v[1].wb * self.v[1].a,
            ),
            _ => {
                let p = self.v[0].wa * self.v[0].a
                    + self.v[1].wa * self.v[1].a
                    + self.v[2].wa * self.v[2].a;
                (p, p)
            }
        }
    }

    fn get_metric(&self) -> f64 {
        match self.count {
            0 => 0.0,
            1 => 0.0,
            2 => (self.v[0].w - self.v[1].w).len(),
            _ => (self.v[1].w - self.v[0].w).cross(self.v[2].w - self.v[0].w),
        }
    }

    fn solve2(&mut self) {
        let w1 = self.v[0].w;
        let w2 = self.v[1].w;
        let e12 = w2 - w1;
        let d12_2 = -(w1.x * e12.x + w1.y * e12.y);
        if d12_2 <= 0.0 {
            self.v[0].a = 1.0;
            self.count = 1;
            return;
        }
        let d12_1 = w2.x * e12.x + w2.y * e12.y;
        if d12_1 <= 0.0 {
            self.v[1].a = 1.0;
            self.count = 1;
            let tmp = self.v[1];
            self.v[0].set(&tmp);
            return;
        }
        let inv_d12 = 1.0 / (d12_1 + d12_2);
        self.v[0].a = d12_1 * inv_d12;
        self.v[1].a = d12_2 * inv_d12;
        self.count = 2;
    }

    fn solve3(&mut self) {
        let w1 = self.v[0].w;
        let w2 = self.v[1].w;
        let w3 = self.v[2].w;

        let e12 = w2 - w1;
        let w1e12 = w1.dot(e12);
        let w2e12 = w2.dot(e12);
        let d12_1 = w2e12;
        let d12_2 = -w1e12;

        let e13 = w3 - w1;
        let w1e13 = w1.dot(e13);
        let w3e13 = w3.dot(e13);
        let d13_1 = w3e13;
        let d13_2 = -w1e13;

        let e23 = w3 - w2;
        let w2e23 = w2.dot(e23);
        let w3e23 = w3.dot(e23);
        let d23_1 = w3e23;
        let d23_2 = -w2e23;

        let n123 = e12.cross(e13);
        let d123_1 = n123 * w2.cross(w3);
        let d123_2 = n123 * w3.cross(w1);
        let d123_3 = n123 * w1.cross(w2);

        if d12_2 <= 0.0 && d13_2 <= 0.0 {
            self.v[0].a = 1.0;
            self.count = 1;
            return;
        }
        if d12_1 > 0.0 && d12_2 > 0.0 && d123_3 <= 0.0 {
            let inv_d12 = 1.0 / (d12_1 + d12_2);
            self.v[0].a = d12_1 * inv_d12;
            self.v[1].a = d12_2 * inv_d12;
            self.count = 2;
            return;
        }
        if d13_1 > 0.0 && d13_2 > 0.0 && d123_2 <= 0.0 {
            let inv_d13 = 1.0 / (d13_1 + d13_2);
            self.v[0].a = d13_1 * inv_d13;
            self.v[2].a = d13_2 * inv_d13;
            self.count = 2;
            let tmp = self.v[2];
            self.v[1].set(&tmp);
            return;
        }
        if d12_1 <= 0.0 && d23_2 <= 0.0 {
            self.v[1].a = 1.0;
            self.count = 1;
            let tmp = self.v[1];
            self.v[0].set(&tmp);
            return;
        }
        if d13_1 <= 0.0 && d23_1 <= 0.0 {
            self.v[2].a = 1.0;
            self.count = 1;
            let tmp = self.v[2];
            self.v[0].set(&tmp);
            return;
        }
        if d23_1 > 0.0 && d23_2 > 0.0 && d123_1 <= 0.0 {
            let inv_d23 = 1.0 / (d23_1 + d23_2);
            self.v[1].a = d23_1 * inv_d23;
            self.v[2].a = d23_2 * inv_d23;
            self.count = 2;
            let tmp = self.v[2];
            self.v[0].set(&tmp);
            return;
        }
        let inv_d123 = 1.0 / (d123_1 + d123_2 + d123_3);
        self.v[0].a = d123_1 * inv_d123;
        self.v[1].a = d123_2 * inv_d123;
        self.v[2].a = d123_3 * inv_d123;
        self.count = 3;
    }
}

/// `b2Distance.Distance` with `useRadii = false` (only the core distance and
/// cache matter to `b2TimeOfImpact`).
pub(super) fn distance_gjk(
    proxy_a: &DistanceProxy<'_>,
    pos_a: V2,
    rot_a: Rot,
    proxy_b: &DistanceProxy<'_>,
    pos_b: V2,
    rot_b: Rot,
    cache: &mut SimplexCache,
    simplex: &mut Simplex,
) -> f64 {
    simplex.read_cache(cache, proxy_a, pos_a, rot_a, proxy_b, pos_b, rot_b);
    let k_max_iters = 20;
    let mut save_a = [0usize; 3];
    let mut save_b = [0usize; 3];
    let closest = simplex.get_closest_point();
    let mut distance_sqr1 = closest.len_sq();
    let _distance_sqr2 = distance_sqr1;
    let mut iter = 0usize;
    while iter < k_max_iters {
        let save_count = simplex.count;
        for i in 0..save_count {
            save_a[i] = simplex.v[i].index_a;
            save_b[i] = simplex.v[i].index_b;
        }
        match simplex.count {
            1 => {}
            2 => simplex.solve2(),
            _ => simplex.solve3(),
        }
        if simplex.count == 3 {
            break;
        }
        let p = simplex.get_closest_point();
        let distance_sqr2 = p.len_sq();
        let _ = distance_sqr2;
        distance_sqr1 = distance_sqr2;
        let d = simplex.get_search_direction();
        if d.len_sq() < JS_MIN_VALUE * JS_MIN_VALUE {
            break;
        }
        let idx = simplex.count;
        {
            let vertex = &mut simplex.v[idx];
            vertex.index_a = proxy_a.get_support(rot_a.mul_tmv(-d));
            vertex.wa = pos_a + rot_a.rot(proxy_a.vertices[vertex.index_a]);
            vertex.index_b = proxy_b.get_support(rot_b.mul_tmv(d));
            vertex.wb = pos_b + rot_b.rot(proxy_b.vertices[vertex.index_b]);
            vertex.w = vertex.wb - vertex.wa;
        }
        iter += 1;
        let mut duplicate = false;
        for i in 0..save_count {
            if simplex.v[idx].index_a == save_a[i] && simplex.v[idx].index_b == save_b[i] {
                duplicate = true;
                break;
            }
        }
        if duplicate {
            break;
        }
        simplex.count += 1;
    }
    let (pa, pb) = simplex.get_witness_points();
    let distance = (pa - pb).len();
    simplex.write_cache(cache);
    let _ = distance_sqr1;
    distance
}

pub(super) const SEP_POINTS: u8 = 0x01;
pub(super) const SEP_FACE_A: u8 = 0x02;
pub(super) const SEP_FACE_B: u8 = 0x04;

pub(super) struct SeparationFunction {
    stype: u8,
    axis: V2,
    local_point: V2,
}

impl SeparationFunction {
    fn initialize(
        &mut self,
        cache: &SimplexCache,
        proxy_a: &DistanceProxy<'_>,
        pos_a: V2,
        rot_a: Rot,
        proxy_b: &DistanceProxy<'_>,
        pos_b: V2,
        rot_b: Rot,
    ) {
        let count = cache.count;
        let local_point_a1;
        let local_point_a2;
        let local_point_b1;
        let local_point_b2;
        let point_ax;
        let point_ay;
        let point_bx;
        let point_by;
        let normal_x;
        let normal_y;
        let s;
        if count == 1 {
            self.stype = SEP_POINTS;
            let local_point_a = proxy_a.vertices[cache.index_a[0]];
            let local_point_b = proxy_b.vertices[cache.index_b[0]];
            let pa = pos_a + rot_a.rot(local_point_a);
            let pb = pos_b + rot_b.rot(local_point_b);
            point_ax = pa.x;
            point_ay = pa.y;
            point_bx = pb.x;
            point_by = pb.y;
            self.axis = js_norm(V2::new(point_bx - point_ax, point_by - point_ay));
        } else if cache.index_b[0] == cache.index_b[1] {
            self.stype = SEP_FACE_A;
            local_point_a1 = proxy_a.vertices[cache.index_a[0]];
            local_point_a2 = proxy_a.vertices[cache.index_a[1]];
            local_point_b1 = proxy_b.vertices[cache.index_b[0]];
            self.local_point = (local_point_a1 + local_point_a2) * 0.5;
            self.axis = js_norm(cross_vf(local_point_a2 - local_point_a1, 1.0));
            let normal = rot_a.rot(self.axis);
            normal_x = normal.x;
            normal_y = normal.y;
            let pa = pos_a + rot_a.rot(self.local_point);
            let pb = pos_b + rot_b.rot(local_point_b1);
            point_ax = pa.x;
            point_ay = pa.y;
            point_bx = pb.x;
            point_by = pb.y;
            s = (point_bx - point_ax) * normal_x + (point_by - point_ay) * normal_y;
            if s < 0.0 {
                self.axis = -self.axis;
            }
        } else {
            // Reference `else if (cache.indexA[0] == cache.indexA[0])` is
            // always true, so every remaining case takes the e_faceB path.
            self.stype = SEP_FACE_B;
            local_point_b1 = proxy_b.vertices[cache.index_b[0]];
            local_point_b2 = proxy_b.vertices[cache.index_b[1]];
            let local_point_a = proxy_a.vertices[cache.index_a[0]];
            self.local_point = (local_point_b1 + local_point_b2) * 0.5;
            self.axis = js_norm(cross_vf(local_point_b2 - local_point_b1, 1.0));
            let normal = rot_b.rot(self.axis);
            normal_x = normal.x;
            normal_y = normal.y;
            let pb = pos_b + rot_b.rot(self.local_point);
            let pa = pos_a + rot_a.rot(local_point_a);
            point_bx = pb.x;
            point_by = pb.y;
            point_ax = pa.x;
            point_ay = pa.y;
            s = (point_ax - point_bx) * normal_x + (point_ay - point_by) * normal_y;
            if s < 0.0 {
                self.axis = -self.axis;
            }
        }
    }

    fn evaluate(
        &self,
        proxy_a: &DistanceProxy<'_>,
        pos_a: V2,
        rot_a: Rot,
        proxy_b: &DistanceProxy<'_>,
        pos_b: V2,
        rot_b: Rot,
    ) -> f64 {
        match self.stype {
            SEP_POINTS => {
                let axis_a = rot_a.mul_tmv(self.axis);
                let axis_b = rot_b.mul_tmv(-self.axis);
                let local_a = proxy_a.get_support_vertex(axis_a);
                let local_b = proxy_b.get_support_vertex(axis_b);
                let pa = pos_a + rot_a.rot(local_a);
                let pb = pos_b + rot_b.rot(local_b);
                (pb.x - pa.x) * self.axis.x + (pb.y - pa.y) * self.axis.y
            }
            SEP_FACE_A => {
                let normal = rot_a.rot(self.axis);
                let pa = pos_a + rot_a.rot(self.local_point);
                let axis_b = rot_b.mul_tmv(-normal);
                let local_b = proxy_b.get_support_vertex(axis_b);
                let pb = pos_b + rot_b.rot(local_b);
                (pb.x - pa.x) * normal.x + (pb.y - pa.y) * normal.y
            }
            _ => {
                let normal = rot_b.rot(self.axis);
                let pb = pos_b + rot_b.rot(self.local_point);
                let axis_a = rot_a.mul_tmv(-normal);
                let local_a = proxy_a.get_support_vertex(axis_a);
                let pa = pos_a + rot_a.rot(local_a);
                (pa.x - pb.x) * normal.x + (pa.y - pb.y) * normal.y
            }
        }
    }
}

/// Same as `sweep_transform`, but reuses a precomputed rotation when the
/// interpolated angle is bit-identical to the cached one (fixed-rotation
/// sweeps). Falls back to `Rot::from_angle` otherwise so results stay identical.
#[inline]
fn sweep_transform_cached(
    c0: V2,
    a0: f64,
    c: V2,
    a: f64,
    alpha: f64,
    lc: V2,
    cached: Option<Rot>,
) -> (V2, Rot) {
    let center = c0 * (1.0 - alpha) + c * alpha;
    let angle = a0 * (1.0 - alpha) + a * alpha;
    let rot = match cached {
        Some(r) if angle.to_bits() == a0.to_bits() => r,
        _ => Rot::from_angle(angle),
    };
    (center - rot.rot(lc), rot)
}

/// Sweep transform with an optional fixed-rotation lock (fast engine). When
/// `LOCK` is set and a cached rotation is present, the sweep does not rotate,
/// so the rotation is reused for every interpolated alpha instead of
/// recomputing trig from the (bit-noisy) interpolated angle.
#[inline(always)]
fn sweep_transform_step<const LOCK: bool>(
    c0: V2,
    a0: f64,
    c: V2,
    a: f64,
    alpha: f64,
    lc: V2,
    cached: Option<Rot>,
) -> (V2, Rot) {
    if LOCK {
        if let Some(r) = cached {
            let center = c0 * (1.0 - alpha) + c * alpha;
            return (center - r.rot(lc), r);
        }
    }
    sweep_transform_cached(c0, a0, c, a, alpha, lc, cached)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    #[test]
    fn direct_toi_foot_vs_floor() {
        let foot = Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(
                V2::new(1.0, 0.0),
                V2::new(0.3, 0.2),
                0.0,
            )),
            ..Fixture::default()
        };
        let floor = Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(
                V2::new(0.0, 0.0),
                V2::new(200.0, 1.0),
                0.0,
            )),
            ..Fixture::default()
        };
        let pa = DistanceProxy::from_fixture(&foot);
        let pb = DistanceProxy::from_fixture(&floor);
        let r = time_of_impact_exact(
            &pa,
            V2::new(0.129303984, -0.000878650),
            0.669659305,
            V2::new(0.161197977, -0.016201268),
            0.734797994,
            V2::default(),
            &pb,
            V2::new(0.0, 2.0),
            0.0,
            V2::new(0.0, 2.0),
            0.0,
            V2::default(),
            LINEAR_SLOP,
        );
        assert!((r - 0.7141379698473088).abs() < 1e-12, "TOI {}", r);
    }
}

#[cfg(test)]
pub(super) fn time_of_impact_exact(
    proxy_a: &DistanceProxy<'_>,
    a_c0: V2,
    a_a0: f64,
    a_c: V2,
    a_a: f64,
    a_lc: V2,
    proxy_b: &DistanceProxy<'_>,
    b_c0: V2,
    b_a0: f64,
    b_c: V2,
    b_a: f64,
    b_lc: V2,
    tolerance: f64,
) -> f64 {
    time_of_impact_with_rot::<false>(
        proxy_a, a_c0, a_a0, a_c, a_a, a_lc, proxy_b, b_c0, b_a0, b_c, b_a, b_lc, tolerance, None,
        None,
    )
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn time_of_impact_with_rot<const LOCK: bool>(
    proxy_a: &DistanceProxy<'_>,
    a_c0: V2,
    a_a0: f64,
    a_c: V2,
    a_a: f64,
    a_lc: V2,
    proxy_b: &DistanceProxy<'_>,
    b_c0: V2,
    b_a0: f64,
    b_c: V2,
    b_a: f64,
    b_lc: V2,
    tolerance: f64,
    a_rot0_hint: Option<Rot>,
    b_rot0_hint: Option<Rot>,
) -> f64 {
    let radius = proxy_a.radius + proxy_b.radius;
    let cached_rot_a = if LOCK || a_a0.to_bits() == a_a.to_bits() {
        Some(a_rot0_hint.unwrap_or_else(|| Rot::from_angle(a_a0)))
    } else {
        None
    };
    let cached_rot_b = if LOCK || b_a0.to_bits() == b_a.to_bits() {
        Some(b_rot0_hint.unwrap_or_else(|| Rot::from_angle(b_a0)))
    } else {
        None
    };
    let mut alpha = 0.0;
    let k_max_iterations = 1000;
    let mut iter = 0usize;
    let mut target = 0.0;
    let mut cache = SimplexCache::default();
    let mut simplex = Simplex::new();
    let mut fcn = SeparationFunction {
        stype: SEP_POINTS,
        axis: V2::default(),
        local_point: V2::default(),
    };

    loop {
        let (ax, ra) =
            sweep_transform_step::<LOCK>(a_c0, a_a0, a_c, a_a, alpha, a_lc, cached_rot_a);
        let (bx, rb) =
            sweep_transform_step::<LOCK>(b_c0, b_a0, b_c, b_a, alpha, b_lc, cached_rot_b);

        let distance = distance_gjk(proxy_a, ax, ra, proxy_b, bx, rb, &mut cache, &mut simplex);
        if distance <= 0.0 {
            alpha = 1.0;
            break;
        }
        fcn.initialize(&cache, proxy_a, ax, ra, proxy_b, bx, rb);
        let separation = fcn.evaluate(proxy_a, ax, ra, proxy_b, bx, rb);
        if separation <= 0.0 {
            alpha = 1.0;
            break;
        }
        if iter == 0 {
            if separation > radius {
                target = (radius - tolerance).max(0.75 * radius);
            } else {
                target = (separation - tolerance).max(0.02 * radius);
            }
        }
        if separation - target < 0.5 * tolerance {
            if iter == 0 {
                alpha = 1.0;
                break;
            }
            break;
        }
        let mut new_alpha = alpha;
        {
            let mut x1 = alpha;
            let mut x2 = 1.0;
            let mut f1 = separation;
            let (bx2, rb2) =
                sweep_transform_step::<LOCK>(b_c0, b_a0, b_c, b_a, x2, b_lc, cached_rot_b);
            let (ax2, ra2) =
                sweep_transform_step::<LOCK>(a_c0, a_a0, a_c, a_a, x2, a_lc, cached_rot_a);
            let mut f2 = fcn.evaluate(proxy_a, ax2, ra2, proxy_b, bx2, rb2);
            if f2 >= target {
                alpha = 1.0;
                break;
            }
            let mut root_iter_count = 0usize;
            loop {
                let x = if root_iter_count & 1 != 0 {
                    x1 + ((target - f1) * (x2 - x1)) / (f2 - f1)
                } else {
                    0.5 * (x1 + x2)
                };
                let (axr, rar) =
                    sweep_transform_step::<LOCK>(a_c0, a_a0, a_c, a_a, x, a_lc, cached_rot_a);
                let (bxr, rbr) =
                    sweep_transform_step::<LOCK>(b_c0, b_a0, b_c, b_a, x, b_lc, cached_rot_b);
                let f = fcn.evaluate(proxy_a, axr, rar, proxy_b, bxr, rbr);
                if (f - target).abs() < 0.025 * tolerance {
                    new_alpha = x;
                    break;
                }
                if f > target {
                    x1 = x;
                    f1 = f;
                } else {
                    x2 = x;
                    f2 = f;
                }
                root_iter_count += 1;
                if root_iter_count == 50 {
                    break;
                }
            }
        }
        if new_alpha < (1.0 + 100.0 * JS_MIN_VALUE) * alpha {
            break;
        }
        alpha = new_alpha;
        iter += 1;
        if iter == k_max_iterations {
            break;
        }
    }
    alpha
}

/// Box2D `b2TimeOfImpact`: returns the fraction of the remaining sweep at
/// which the (core) separation reaches the TOI target, or 1.0 if no impact.
pub(super) fn compute_toi_pair(a: &Body, fa: usize, b: &Body, fb: usize) -> f64 {
    compute_toi_pair_impl::<false>(a, fa, b, fb)
}

/// Fast-engine variant of [`compute_toi_pair`]: lock the rotation for sweeps
/// that do not rotate, avoiding per-alpha trig recomputation.
pub(super) fn compute_toi_pair_fast(a: &Body, fa: usize, b: &Body, fb: usize) -> f64 {
    compute_toi_pair_impl::<true>(a, fa, b, fb)
}

#[inline]
fn compute_toi_pair_impl<const LOCK: bool>(a: &Body, fa: usize, b: &Body, fb: usize) -> f64 {
    let proxy_a = DistanceProxy::from_fixture(&a.fixtures[fa]);
    let proxy_b = DistanceProxy::from_fixture(&b.fixtures[fb]);
    // Reuse the body's cached trig when the sweep start matches its current
    // angle; `Trig::from_angle` and `Rot::from_angle` compute the same bits.
    // Fast mode also accepts the current trig when the angle drifted slightly
    // since the sweep start, avoiding a per-pair trig evaluation.
    let rot_hint = |body: &Body| -> Option<Rot> {
        if body.sweep_angle0.to_bits() == body.angle.to_bits()
            || (LOCK && (body.sweep_angle0 - body.angle).abs() < 1e-3)
        {
            Some(Rot {
                c: body.trig.cos,
                s: body.trig.sin,
            })
        } else {
            None
        }
    };
    time_of_impact_with_rot::<LOCK>(
        &proxy_a,
        a.sweep_pos0,
        a.sweep_angle0,
        a.sweep_end,
        a.sweep_end_angle,
        a.local_center,
        &proxy_b,
        b.sweep_pos0,
        b.sweep_angle0,
        b.sweep_end,
        b.sweep_end_angle,
        b.local_center,
        LINEAR_SLOP,
        rot_hint(a),
        rot_hint(b),
    )
}
pub(super) fn fixture_radius(f: &Fixture) -> f64 {
    match f.shape.as_ref() {
        LocalShape::Circle { r, .. } => *r,
        _ => POLY_RADIUS,
    }
}

static EMPTY_LOCAL_POLY: std::sync::LazyLock<LocalPoly> = std::sync::LazyLock::new(|| LocalPoly {
    verts: SmallVec::new(),
    normals: SmallVec::new(),
    centroid: V2::default(),
});

/// Precomputed local polygon geometry for box/polygon shapes.
#[inline]
pub(super) fn local_polygon(shape: &LocalShape) -> &LocalPoly {
    match shape {
        LocalShape::Box { poly, .. } | LocalShape::Poly { poly, .. } => poly,
        LocalShape::Circle { .. } => &EMPTY_LOCAL_POLY,
    }
}

#[inline]
fn xf_point_trig(pos: V2, trig: Trig, local: V2) -> V2 {
    pos + trig.rot(local)
}

pub(super) fn edge_separation(
    p1: &LocalPoly,
    pos1: V2,
    t1: Trig,
    edge1: usize,
    p2: &LocalPoly,
    pos2: V2,
    t2: Trig,
) -> f64 {
    let normal1_world = t1.rot(p1.normals[edge1]);
    let normal1_local2 = t2.rot_neg(normal1_world);
    let mut index = 0usize;
    let mut min_dot = f64::MAX;
    for (i, v) in p2.verts.iter().enumerate() {
        let dot = v.dot(normal1_local2);
        if dot < min_dot {
            min_dot = dot;
            index = i;
        }
    }
    let v1 = xf_point_trig(pos1, t1, p1.verts[edge1]);
    let v2 = xf_point_trig(pos2, t2, p2.verts[index]);
    (v2 - v1).dot(normal1_world)
}

pub(super) fn find_max_separation(
    p1: &LocalPoly,
    pos1: V2,
    t1: Trig,
    p2: &LocalPoly,
    pos2: V2,
    t2: Trig,
) -> (f64, usize) {
    let count1 = p1.verts.len();
    let d = xf_point_trig(pos2, t2, p2.centroid) - xf_point_trig(pos1, t1, p1.centroid);
    let d_local1 = t1.rot_neg(d);
    let mut edge = 0usize;
    let mut max_dot = -f64::MAX;
    for (i, n) in p1.normals.iter().enumerate() {
        let dot = n.dot(d_local1);
        if dot > max_dot {
            max_dot = dot;
            edge = i;
        }
    }
    let s = edge_separation(p1, pos1, t1, edge, p2, pos2, t2);
    let prev_edge = if edge > 0 { edge - 1 } else { count1 - 1 };
    let s_prev = edge_separation(p1, pos1, t1, prev_edge, p2, pos2, t2);
    let next_edge = if edge + 1 < count1 { edge + 1 } else { 0 };
    let s_next = edge_separation(p1, pos1, t1, next_edge, p2, pos2, t2);
    let mut best_edge: usize;
    let mut best_sep: f64;
    let increment: i32;
    if s_prev > s && s_prev > s_next {
        increment = -1;
        best_edge = prev_edge;
        best_sep = s_prev;
    } else if s_next > s {
        increment = 1;
        best_edge = next_edge;
        best_sep = s_next;
    } else {
        return (s, edge);
    }
    loop {
        let edge2 = if increment == -1 {
            if best_edge > 0 {
                best_edge - 1
            } else {
                count1 - 1
            }
        } else if best_edge + 1 < count1 {
            best_edge + 1
        } else {
            0
        };
        let s2 = edge_separation(p1, pos1, t1, edge2, p2, pos2, t2);
        if s2 > best_sep {
            best_edge = edge2;
            best_sep = s2;
        } else {
            break;
        }
    }
    (best_sep, best_edge)
}

pub(super) fn find_incident_edge(
    p_ref: &LocalPoly,
    _pos_ref: V2,
    t_ref: Trig,
    edge_ref: usize,
    p_inc: &LocalPoly,
    pos_inc: V2,
    t_inc: Trig,
) -> [(V2, u32); 2] {
    let normal1_world = t_ref.rot(p_ref.normals[edge_ref]);
    let normal1_local2 = t_inc.rot_neg(normal1_world);
    let mut index = 0usize;
    let mut min_dot = f64::MAX;
    for (i, n) in p_inc.normals.iter().enumerate() {
        let dot = n.dot(normal1_local2);
        if dot < min_dot {
            min_dot = dot;
            index = i;
        }
    }
    let i1 = index;
    let i2 = if i1 + 1 < p_inc.verts.len() {
        i1 + 1
    } else {
        0
    };
    let ref_edge = (edge_ref as u32) & 0xff;
    let id1 = ref_edge | (((i1 as u32) & 0xff) << 8) | (0u32 << 16);
    let id2 = ref_edge | (((i2 as u32) & 0xff) << 8) | (1u32 << 16);
    [
        (xf_point_trig(pos_inc, t_inc, p_inc.verts[i1]), id1),
        (xf_point_trig(pos_inc, t_inc, p_inc.verts[i2]), id2),
    ]
}

pub(super) fn clip_segment_to_line(
    pts: &[(V2, u32); 2],
    normal: V2,
    offset: f64,
) -> SmallVec<[(V2, u32); 2]> {
    let mut out = SmallVec::with_capacity(2);
    let d0 = normal.dot(pts[0].0) - offset;
    let d1 = normal.dot(pts[1].0) - offset;
    if d0 <= 0.0 {
        out.push(pts[0]);
    }
    if d1 <= 0.0 {
        out.push(pts[1]);
    }
    if d0 * d1 < 0.0 {
        let interp = d0 / (d0 - d1);
        let p = pts[0].0 + (pts[1].0 - pts[0].0) * interp;
        let id = if d0 > 0.0 { pts[0].1 } else { pts[1].1 };
        out.push((p, id));
    }
    out
}

pub(super) fn collide_polygons_manifold(
    pa: &LocalPoly,
    pos_a: V2,
    t_a: Trig,
    pb: &LocalPoly,
    pos_b: V2,
    t_b: Trig,
) -> Option<Manifold> {
    let total_radius = POLY_RADIUS + POLY_RADIUS;
    let (sep_a, edge_a) = find_max_separation(pa, pos_a, t_a, pb, pos_b, t_b);
    if sep_a > total_radius {
        return None;
    }
    let (sep_b, edge_b) = find_max_separation(pb, pos_b, t_b, pa, pos_a, t_a);
    if sep_b > total_radius {
        return None;
    }
    let (p_ref, pos_ref, t_ref, edge_ref, p_inc, pos_inc, t_inc, flip) =
        if sep_b > 0.98 * sep_a + 0.001 {
            (pb, pos_b, t_b, edge_b, pa, pos_a, t_a, true)
        } else {
            (pa, pos_a, t_a, edge_a, pb, pos_b, t_b, false)
        };
    let count1 = p_ref.verts.len();
    let v11_local = p_ref.verts[edge_ref];
    let v12_local = p_ref.verts[if edge_ref + 1 < count1 {
        edge_ref + 1
    } else {
        0
    }];
    let local_tangent = (v12_local - v11_local).normalized();
    let local_normal = V2::new(local_tangent.y, -local_tangent.x);
    let plane_point = (v11_local + v12_local) * 0.5;
    let tangent = t_ref.rot(local_tangent);
    let tangent2 = -tangent;
    let normal = V2::new(tangent.y, -tangent.x);
    let v11 = xf_point_trig(pos_ref, t_ref, v11_local);
    let v12 = xf_point_trig(pos_ref, t_ref, v12_local);
    let front_offset = normal.dot(v11);
    let side_offset1 = -tangent.dot(v11) + total_radius;
    let side_offset2 = tangent.dot(v12) + total_radius;
    let pts = find_incident_edge(p_ref, pos_ref, t_ref, edge_ref, p_inc, pos_inc, t_inc);
    let clipped = clip_segment_to_line(&pts, tangent2, side_offset1);
    if clipped.len() < 2 {
        return None;
    }
    let in2 = [clipped[0], clipped[1]];
    let clipped = clip_segment_to_line(&in2, tangent, side_offset2);
    if clipped.len() < 2 {
        return None;
    }
    let mut points: SmallVec<[ManifoldPoint; 2]> = SmallVec::new();
    for &(cv, id) in clipped.iter().take(2) {
        let separation = normal.dot(cv) - front_offset;
        if separation <= total_radius {
            let local_point = t_inc.rot_neg(cv - pos_inc);
            let flip_bit = if flip { 1u32 << 24 } else { 0 };
            points.push(ManifoldPoint {
                local_point,
                normal_impulse: 0.0,
                tangent_impulse: 0.0,
                id: id | flip_bit,
            });
        }
    }
    if points.is_empty() {
        return None;
    }
    Some(Manifold {
        kind: if flip {
            ManifoldKind::FaceB
        } else {
            ManifoldKind::FaceA
        },
        local_normal,
        local_point: plane_point,
        points,
    })
}

pub(super) fn collide_polygon_circle_manifold(
    poly: &LocalPoly,
    pos_p: V2,
    t_p: Trig,
    circle_local: V2,
    pos_c: V2,
    t_c: Trig,
    r_c: f64,
) -> Option<Manifold> {
    let c_world = xf_point_trig(pos_c, t_c, circle_local);
    let c_local = t_p.rot_neg(c_world - pos_p);
    let radius = POLY_RADIUS + r_c;
    let count = poly.verts.len();
    let mut separation = -f64::MAX;
    let mut normal_index = 0usize;
    for i in 0..count {
        let s = poly.normals[i].dot(c_local - poly.verts[i]);
        if s > radius {
            return None;
        }
        if s > separation {
            separation = s;
            normal_index = i;
        }
    }
    let v1 = poly.verts[normal_index];
    let v2 = poly.verts[if normal_index + 1 < count {
        normal_index + 1
    } else {
        0
    }];
    let mut local_normal;
    let mut local_point;
    if separation < f64::MIN_POSITIVE {
        local_normal = poly.normals[normal_index];
        local_point = (v1 + v2) * 0.5;
    } else {
        let u1 = (c_local.x - v1.x) * (v2.x - v1.x) + (c_local.y - v1.y) * (v2.y - v1.y);
        let u2 = (c_local.x - v2.x) * (v1.x - v2.x) + (c_local.y - v2.y) * (v1.y - v2.y);
        if u1 <= 0.0 {
            if (c_local - v1).len_sq() > radius * radius {
                return None;
            }
            local_normal = (c_local - v1).normalized();
            local_point = v1;
        } else if u2 <= 0.0 {
            if (c_local - v2).len_sq() > radius * radius {
                return None;
            }
            local_normal = (c_local - v2).normalized();
            local_point = v2;
        } else {
            let face_center = (v1 + v2) * 0.5;
            separation = (c_local - face_center).dot(poly.normals[normal_index]);
            if separation > radius {
                return None;
            }
            local_normal = poly.normals[normal_index].normalized();
            local_point = face_center;
        }
    }
    let _ = &mut local_normal;
    let _ = &mut local_point;
    Some(Manifold {
        kind: ManifoldKind::FaceA,
        local_normal,
        local_point,
        points: {
            let mut points = SmallVec::new();
            points.push(ManifoldPoint {
                local_point: circle_local,
                normal_impulse: 0.0,
                tangent_impulse: 0.0,
                id: 0,
            });
            points
        },
    })
}

pub(super) fn collide_circles_manifold(
    local_a: V2,
    pos_a: V2,
    t_a: Trig,
    r_a: f64,
    local_b: V2,
    pos_b: V2,
    t_b: Trig,
    r_b: f64,
) -> Option<Manifold> {
    let pa = xf_point_trig(pos_a, t_a, local_a);
    let pb = xf_point_trig(pos_b, t_b, local_b);
    let d = pb - pa;
    let radius = r_a + r_b;
    if d.len_sq() > radius * radius {
        return None;
    }
    Some(Manifold {
        kind: ManifoldKind::Circles,
        local_normal: V2::default(),
        local_point: local_a,
        points: {
            let mut points = SmallVec::new();
            points.push(ManifoldPoint {
                local_point: local_b,
                normal_impulse: 0.0,
                tangent_impulse: 0.0,
                id: 0,
            });
            points
        },
    })
}

/// Returns a manifold in reference orientation: polygon before circle for
/// poly/circle pairs.
pub(super) fn collide_manifold(
    fa: &Fixture,
    pos_a: V2,
    t_a: Trig,
    fb: &Fixture,
    pos_b: V2,
    t_b: Trig,
) -> Option<Manifold> {
    match (fa.shape.as_ref(), fb.shape.as_ref()) {
        (LocalShape::Circle { c: ca, r: ra }, LocalShape::Circle { c: cb, r: rb }) => {
            collide_circles_manifold(*ca, pos_a, t_a, *ra, *cb, pos_b, t_b, *rb)
        }
        (LocalShape::Circle { c: ca, r: ra }, _) => {
            let pb = local_polygon(fb.shape.as_ref());
            collide_polygon_circle_manifold(pb, pos_b, t_b, *ca, pos_a, t_a, *ra)
        }
        (_, LocalShape::Circle { c: cb, r: rb }) => {
            let pa = local_polygon(fa.shape.as_ref());
            collide_polygon_circle_manifold(pa, pos_a, t_a, *cb, pos_b, t_b, *rb)
        }
        _ => {
            let pa = local_polygon(fa.shape.as_ref());
            let pb = local_polygon(fb.shape.as_ref());
            collide_polygons_manifold(pa, pos_a, t_a, pb, pos_b, t_b)
        }
    }
}

pub(super) fn world_manifold(
    m: &Manifold,
    pos_a: V2,
    t_a: Trig,
    r_a: f64,
    pos_b: V2,
    t_b: Trig,
    r_b: f64,
    out: &mut [V2; 2],
) -> (V2, usize) {
    // Reference `b2WorldManifold.Initialize` writes transforms inline as
    // `position.x + col1.x * v.x + col2.x * v.y` (JS left-to-right), unlike
    // `b2Math.MulX` / `b2PositionSolverManifold` which group the rotation.
    fn xf_wm(pos: V2, t: Trig, v: V2) -> V2 {
        V2::new(
            (pos.x + (t.cos * v.x)) + (-t.sin * v.y),
            (pos.y + (t.sin * v.x)) + (t.cos * v.y),
        )
    }
    match m.kind {
        ManifoldKind::Circles => {
            let pa = xf_wm(pos_a, t_a, m.local_point);
            let pb = xf_wm(pos_b, t_b, m.points[0].local_point);
            let d = pb - pa;
            let d2 = d.len_sq();
            let normal = if d2 > f64::MIN_POSITIVE * f64::MIN_POSITIVE {
                d / d2.sqrt()
            } else {
                V2::new(1.0, 0.0)
            };
            let ca = pa + normal * r_a;
            let cb = pb - normal * r_b;
            out[0] = (ca + cb) * 0.5;
            (normal, 1)
        }
        ManifoldKind::FaceA => {
            let normal = t_a.rot(m.local_normal);
            let plane = xf_wm(pos_a, t_a, m.local_point);
            let mut count = 0usize;
            for p in &m.points {
                let clip = xf_wm(pos_b, t_b, p.local_point);
                // JS: radiusA - (clipX-planeX)*normalX - (clipY-planeY)*normalY - radiusB
                let off = r_a - (clip.x - plane.x) * normal.x - (clip.y - plane.y) * normal.y - r_b;
                let s = 0.5 * off;
                out[count] = V2::new(clip.x + s * normal.x, clip.y + s * normal.y);
                count += 1;
            }
            (normal, count)
        }
        ManifoldKind::FaceB => {
            let nb = t_b.rot(m.local_normal);
            let plane = xf_wm(pos_b, t_b, m.local_point);
            let mut count = 0usize;
            for p in &m.points {
                let clip = xf_wm(pos_a, t_a, p.local_point);
                let off = r_b - (clip.x - plane.x) * nb.x - (clip.y - plane.y) * nb.y - r_a;
                let s = 0.5 * off;
                out[count] = V2::new(clip.x + s * nb.x, clip.y + s * nb.y);
                count += 1;
            }
            (-nb, count)
        }
    }
}

/// Box2D `b2PositionSolverManifold`: returns the normal and per-point
/// (world point, separation).
#[inline]
pub(super) fn position_manifold(
    kind: ManifoldKind,
    local_normal: V2,
    local_point: V2,
    points: &[SolverPoint],
    radius: f64,
    pos_a: V2,
    t_a: Trig,
    pos_b: V2,
    t_b: Trig,
    out: &mut [(V2, f64); 2],
) -> (V2, usize) {
    match kind {
        ManifoldKind::Circles => {
            let pa = xf_point_trig(pos_a, t_a, local_point);
            let pb = xf_point_trig(pos_b, t_b, points[0].local_point);
            let d = pb - pa;
            let d2 = d.len_sq();
            let normal = if d2 > f64::MIN_POSITIVE * f64::MIN_POSITIVE {
                d / d2.sqrt()
            } else {
                V2::new(1.0, 0.0)
            };
            let sep = d.dot(normal) - radius;
            out[0] = ((pa + pb) * 0.5, sep);
            (normal, 1)
        }
        ManifoldKind::FaceA => {
            let normal = t_a.rot(local_normal);
            let plane = xf_point_trig(pos_a, t_a, local_point);
            let mut count = 0usize;
            for pt in points {
                let clip = xf_point_trig(pos_b, t_b, pt.local_point);
                let sep = (clip - plane).dot(normal) - radius;
                out[count] = (clip, sep);
                count += 1;
            }
            (normal, count)
        }
        ManifoldKind::FaceB => {
            let nb = t_b.rot(local_normal);
            let plane = xf_point_trig(pos_b, t_b, local_point);
            let mut count = 0usize;
            for pt in points {
                let clip = xf_point_trig(pos_a, t_a, pt.local_point);
                let sep = (clip - plane).dot(nb) - radius;
                out[count] = (clip, sep);
                count += 1;
            }
            (-nb, count)
        }
    }
}
