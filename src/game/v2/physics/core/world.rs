use super::geometry::*;
use super::*;

fn kind_tag(kind: BodyKind) -> u8 {
    match kind {
        BodyKind::Static => 0,
        BodyKind::Dynamic => 1,
        BodyKind::Kinematic => 2,
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            bodies: Vec::new(),
            distance_joints: Vec::new(),
            revolute_joints: Vec::new(),
            prismatic_joints: Vec::new(),
            gear_joints: Vec::new(),
            joint_order: Vec::new(),
            contacts: Vec::new(),
            post_impulses: Vec::new(),
            raw_death_contacts: Vec::new(),
            toi_begin_contacts: Vec::new(),
            gravity: V2::new(0.0, 20.0),
            teams_enabled: false,
            disable_disc_collide: false,
            velocity_iterations: VELOCITY_ITERATIONS,
            position_iterations: POSITION_ITERATIONS,
            auto_joint_gameplay: true,
            fast_contacts: false,
            fixed_pairs: None,
            map_fixed: None,
            fixture_layout_valid: false,
            joints_fresh: false,
            map_fixed_key: 0,
            map_fixed_key_valid: false,
            disabled_collision: Vec::new(),
            solver_contacts: Vec::new(),
            contact_seq: 0,
            contact_records: Vec::new(),
            fixture_offsets: Vec::new(),
            fixture_count: 0,
            contact_cells: Vec::new(),
            contact_gen: 1,
            detect_seq: 0,
            step_initial: Vec::new(),
            broadphase: Some(Box::default()),
            scratch: Some(Box::default()),
            build_cursor: 0,
        }
    }

    /// Clear per-tick state while retaining allocated buffers.
    pub fn reset(&mut self) {
        for body in self.bodies.drain(..).rev() {
            if let FixtureList::Owned(v) = body.fixtures {
                self.scratch
                    .as_deref_mut()
                    .expect("scratch")
                    .recycle_fixture_vec(v);
            }
        }
        self.fixed_pairs = None;
        self.fixture_layout_valid = false;
        self.reset_step_state();
    }

    /// Clear per-tick state but keep the existing `Body` slots and recycle
    /// their owned fixture buffers for rebuilding the same bodies in place.
    pub fn reset_reuse(&mut self) {
        // Reverse order matches the old drain-rev order so the fixture pool
        // hands each body slot its previous buffer back (same capacity).
        for body in self.bodies.iter_mut().rev() {
            let old = std::mem::replace(&mut body.fixtures, FixtureList::new());
            if let FixtureList::Owned(v) = old {
                self.scratch
                    .as_deref_mut()
                    .expect("scratch")
                    .recycle_fixture_vec(v);
            }
        }
        self.fixed_pairs = None;
        self.fixture_layout_valid = false;
        self.reset_step_state();
    }

    /// Clear per-tick state while recycling fixture buffers for the first
    /// `bodies.len() - tail_len` slots; the trailing map body slots are kept
    /// intact for in-place updates.
    pub fn reset_reuse_keeping_tail(&mut self, tail_len: usize) {
        let prefix = self.bodies.len().saturating_sub(tail_len);
        for body in self.bodies[..prefix].iter_mut().rev() {
            let old = std::mem::replace(&mut body.fixtures, FixtureList::new());
            if let FixtureList::Owned(v) = old {
                self.scratch
                    .as_deref_mut()
                    .expect("scratch")
                    .recycle_fixture_vec(v);
            }
        }
        self.fixed_pairs = None;
        self.fixture_layout_valid = false;
        self.reset_step_state();
    }

    /// Set the active body count after updating retained tail slots in place.
    pub fn set_build_cursor(&mut self, cursor: usize) {
        self.build_cursor = cursor;
    }

    /// Drop any unused body slots after building bodies in place.
    pub fn finish_bodies(&mut self) {
        let count = self.build_cursor;
        while self.bodies.len() > count {
            let body = self.bodies.pop().expect("body slot");
            if let FixtureList::Owned(v) = body.fixtures {
                self.scratch
                    .as_deref_mut()
                    .expect("scratch")
                    .recycle_fixture_vec(v);
            }
        }
    }

    /// Clear per-tick state while keeping the persistent `bodies` (used by the
    /// fixed WDB map simulation, where bodies/fixtures never change).
    /// Clear per-tick simulation state while retaining all body slots and
    /// their fixtures (fast-engine body reuse across ticks).
    pub fn reset_state_keep_bodies(&mut self) {
        self.fixed_pairs = None;
        self.reset_step_state();
    }

    pub fn reset_step_state(&mut self) {
        self.build_cursor = 0;
        self.distance_joints.clear();
        self.revolute_joints.clear();
        self.prismatic_joints.clear();
        self.gear_joints.clear();
        self.joint_order.clear();
        self.contacts.clear();
        self.post_impulses.clear();
        self.raw_death_contacts.clear();
        self.toi_begin_contacts.clear();
        self.solver_contacts.clear();
        self.contact_seq = 0;
        self.contact_records.clear();
        self.bump_contact_gen();
        self.detect_seq = 0;
        self.step_initial.clear();
        self.gravity = V2::new(0.0, 20.0);
        self.teams_enabled = false;
        self.disable_disc_collide = false;
        self.velocity_iterations = VELOCITY_ITERATIONS;
        self.position_iterations = POSITION_ITERATIONS;
        self.auto_joint_gameplay = true;
        self.disabled_collision.clear();
        self.joints_fresh = false;
    }

    pub(crate) fn mark_joints_fresh(&mut self) {
        self.joints_fresh = true;
    }

    /// Reference `b2Contact.Update`: copy warm-start impulses from the previous
    /// manifold when feature ids match, then store this manifold as current.
    fn remember_manifold(&mut self, a: usize, fa: usize, b: usize, fb: usize, m: &mut Manifold) {
        let key = Self::contact_key(a, fa, b, fb);
        let Some(idx) = self.contact_record_index(key) else {
            return;
        };
        let detect_seq = self.detect_seq;
        let record = &mut self.contact_records[idx];
        for p in &mut m.points {
            p.normal_impulse = 0.0;
            p.tangent_impulse = 0.0;
            if let Some(old) = record.manifold.iter().find(|q| q.id == p.id) {
                p.normal_impulse = old.normal_impulse;
                p.tangent_impulse = old.tangent_impulse;
            }
        }
        record.manifold = m.points.clone();
        record.manifold_seen_step = detect_seq;
    }

    pub(super) fn contact_key(
        a: usize,
        fa: usize,
        b: usize,
        fb: usize,
    ) -> (usize, usize, usize, usize) {
        if a <= b {
            (a, fa, b, fb)
        } else {
            (b, fb, a, fa)
        }
    }

    fn bump_contact_gen(&mut self) {
        self.contact_gen = self.contact_gen.wrapping_add(1);
        if self.contact_gen == 0 {
            self.contact_cells.fill(0);
            self.contact_gen = 1;
        }
    }

    /// Recompute the global fixture offsets and the dense pair-matrix size
    /// after bodies have been created for this step.
    fn rebuild_fixture_index(&mut self) {
        if self.fixture_layout_valid {
            return;
        }
        self.fixture_offsets.clear();
        let mut off = 0u32;
        for b in &self.bodies {
            self.fixture_offsets.push(off);
            off = off.saturating_add(b.fixtures.len() as u32);
        }
        self.fixture_offsets.push(off);
        if off != self.fixture_count {
            self.fixture_count = off;
            let cells = (off as usize).saturating_mul(off as usize);
            self.contact_cells.clear();
            self.contact_cells.resize(cells, 0);
            self.bump_contact_gen();
        }
        self.fixture_layout_valid = true;
    }

    #[inline]
    fn contact_cell_index(&self, key: (usize, usize, usize, usize)) -> Option<usize> {
        let (a, fa, b, fb) = key;
        let n = self.fixture_count as usize;
        if n == 0 {
            return None;
        }
        let offs = &self.fixture_offsets;
        let ga = (*offs.get(a)?).checked_add(fa as u32)? as usize;
        let gb = (*offs.get(b)?).checked_add(fb as u32)? as usize;
        if ga >= n || gb >= n {
            return None;
        }
        Some(ga * n + gb)
    }

    #[inline]
    fn contact_record_index(&self, key: (usize, usize, usize, usize)) -> Option<usize> {
        let cell_idx = self.contact_cell_index(key)?;
        let cell = *self.contact_cells.get(cell_idx)?;
        let gen = (cell >> 32) as u32;
        let val = cell & 0xffff_ffff;
        if gen == self.contact_gen && val != 0 {
            Some(val as usize - 1)
        } else {
            None
        }
    }

    #[inline]
    fn set_contact_record_index(&mut self, key: (usize, usize, usize, usize), idx: usize) {
        if let Some(cell_idx) = self.contact_cell_index(key) {
            self.contact_cells[cell_idx] =
                ((self.contact_gen as u64) << 32) | ((idx as u64 + 1) & 0xffff_ffff);
        }
    }

    /// Create the per-tick record for a fixture pair (assigning the fresh
    /// contact-list order id) or return the existing record's id.
    pub(super) fn ensure_contact_record(
        &mut self,
        a: usize,
        fa: usize,
        b: usize,
        fb: usize,
        orient: (usize, usize, usize, usize),
    ) -> u64 {
        let key = Self::contact_key(a, fa, b, fb);
        if let Some(idx) = self.contact_record_index(key) {
            return self.contact_records[idx].order_id;
        }
        self.contact_seq += 1;
        let id = self.contact_seq;
        let idx = self.contact_records.len();
        let created_step = self.detect_seq;
        self.contact_records
            .push(ContactRecord::new(key, id, orient, created_step));
        self.set_contact_record_index(key, idx);
        id
    }

    pub(super) fn has_contact_record(&self, a: usize, fa: usize, b: usize, fb: usize) -> bool {
        self.contact_record_index(Self::contact_key(a, fa, b, fb))
            .is_some()
    }

    fn contact_created_this_detect(&self, a: usize, fa: usize, b: usize, fb: usize) -> bool {
        let key = Self::contact_key(a, fa, b, fb);
        self.contact_record_index(key)
            .map(|idx| self.contact_records[idx].created_step == self.detect_seq)
            .unwrap_or(false)
    }

    /// Mark a fixture pair as created/seen in the current detect pass,
    /// updating its factory orientation in place if the contact persisted from
    /// an earlier step (matching reference `contact_orient.insert` +
    /// `contact_order_id`).
    fn touch_detect_record(
        &mut self,
        a: usize,
        fa: usize,
        b: usize,
        fb: usize,
        orient: (usize, usize, usize, usize),
    ) {
        let key = Self::contact_key(a, fa, b, fb);
        if let Some(idx) = self.contact_record_index(key) {
            let detect_seq = self.detect_seq;
            let r = &mut self.contact_records[idx];
            r.orient = orient;
            r.created_step = detect_seq;
        } else {
            let _ = self.ensure_contact_record(a, fa, b, fb, orient);
        }
    }

    pub fn add_body(&mut self, body: Body) -> usize {
        let mut body = body;
        body.recompute_mass();
        self.add_body_inner(body)
    }

    /// Take a reusable fixture buffer from the pool (recycled on `reset`).
    pub fn take_fixture_vec(&mut self) -> Vec<Fixture> {
        self.scratch
            .as_deref_mut()
            .expect("scratch")
            .take_fixture_vec()
    }

    /// Add a body whose mass data was precomputed by the caller (identical to
    /// what `recompute_mass` would produce).
    pub fn add_body_precomputed(&mut self, body: Body) -> usize {
        self.add_body_inner(body)
    }

    fn add_body_inner(&mut self, mut body: Body) -> usize {
        Self::finish_body(&mut body);
        self.bodies.push(body);
        self.fixture_layout_valid = false;
        self.bodies.len() - 1
    }

    /// Finish a body after its fields have been written directly into the
    /// `bodies` buffer (filter bits, trig, center of mass).
    #[inline]
    fn finish_body(body: &mut Body) {
        // Precompute the effective Box2D filter bits for each fixture. Cached
        // map templates arrive with bits already filled in.
        if let FixtureList::Owned(fixtures) = &mut body.fixtures {
            for f in fixtures.iter_mut() {
                if f.filter_cat != 0 && f.filter_mask != 0 {
                    continue;
                }
                let (cat, mask) = fixture_filter_bits(
                    body.is_disc,
                    body.is_arrow,
                    body.group,
                    body.group_mask,
                    body.collide_players,
                );
                f.filter_cat = cat;
                f.filter_mask = mask;
            }
        }
        // Reference `b2Body` creation + fixture `ResetMassData`: the final
        // sweep center is `MulX(xf, localCenter)`. GameState then overwrites
        // the linear velocity via `SetLinearVelocity(state lv)` after fixture
        // creation, so the center-shift velocity adjustment does not stick.
        body.refresh_trig();
        body.center = body.pos + body.center_offset;
    }

    /// Append a body by initializing it in place in the `bodies` buffer,
    /// reusing the previous tick's slot when one exists.
    pub fn add_body_in_place(&mut self, make: impl FnOnce(&mut Body)) -> usize {
        self.fixture_layout_valid = false;
        let idx = self.build_cursor;
        self.build_cursor = idx + 1;
        if idx < self.bodies.len() {
            let old = std::mem::replace(&mut self.bodies[idx].fixtures, FixtureList::new());
            if let FixtureList::Owned(v) = old {
                if v.capacity() > 0 {
                    self.scratch
                        .as_deref_mut()
                        .expect("scratch")
                        .recycle_fixture_vec(v);
                }
            }
            let body = &mut self.bodies[idx];
            body.reset_in_place();
            make(body);
            Self::finish_body(body);
        } else {
            self.bodies.reserve(1);
            // SAFETY: `reserve(1)` guarantees capacity for index `idx`; the slot
            // is written before `set_len` exposes it, and `make` cannot access
            // `self`.
            unsafe {
                let ptr = self.bodies.as_mut_ptr().add(idx);
                ptr.write(Body::default());
                let body = &mut *ptr;
                make(body);
                Self::finish_body(body);
                self.bodies.set_len(idx + 1);
            }
        }
        idx
    }

    pub fn set_density_scale(&mut self, idx: usize, scale: f64) {
        if let Some(b) = self.bodies.get_mut(idx) {
            if (b.density_scale - scale).abs() > 1e-5 {
                let old_center = b.center;
                b.density_scale = scale;
                b.recompute_mass();
                let new_center = b.pos + b.center_offset;
                b.center = new_center;
                if b.ang_vel != 0.0 {
                    b.vel.x += b.ang_vel * -(new_center.y - old_center.y);
                    b.vel.y += b.ang_vel * (new_center.x - old_center.x);
                }
            }
        }
    }

    /// Remove a distance joint by index; returns the removed joint.
    pub fn remove_distance_joint(&mut self, idx: usize) -> Option<DistanceJoint> {
        if idx >= self.distance_joints.len() {
            return None;
        }
        let removed = self.distance_joints.remove(idx);
        let mut order = Vec::with_capacity(self.joint_order.len());
        for jr in self.joint_order.drain(..) {
            match jr {
                JointRef::Distance(i) if i == idx => {}
                JointRef::Distance(i) if i > idx => order.push(JointRef::Distance(i - 1)),
                other => order.push(other),
            }
        }
        self.joint_order = order;
        Some(removed)
    }

    fn reset_joints(&mut self) {
        for j in &mut self.distance_joints {
            j.impulse = 0.0;
        }
        for j in &mut self.revolute_joints {
            j.impulse = [0.0; 3];
            j.motor_impulse = 0.0;
            j.limit_state = LimitState::Inactive;
        }
        for j in &mut self.prismatic_joints {
            j.impulse = [0.0; 3];
            j.motor_impulse = 0.0;
            j.limit_state = LimitState::Inactive;
        }
        for j in &mut self.gear_joints {
            j.impulse = 0.0;
        }
    }

    fn prismatic_translation(&self, j: &PrismaticJoint) -> f64 {
        let a = &self.bodies[j.a];
        let b = &self.bodies[j.b];
        let p1 = a.pos + a.trig.rot(j.local_anchor_a);
        let p2 = b.pos + b.trig.rot(j.local_anchor_b);
        let axis = a.trig.rot(j.local_axis_a);
        axis.dot(p2 - p1)
    }

    /// Run map-joint creation/step gameplay checks explicitly.
    pub fn apply_joint_gameplay_now(&mut self) {
        self.apply_joint_gameplay();
    }

    /// Test whether two fixtures overlap at their current transforms.
    pub fn fixtures_overlap(&self, ai: usize, fi: usize, bi: usize, fj: usize) -> bool {
        let ba = &self.bodies[ai];
        let bb = &self.bodies[bi];
        collide_manifold(
            &ba.fixtures[fi],
            ba.pos,
            ba.trig,
            &bb.fixtures[fj],
            bb.pos,
            bb.trig,
        )
        .is_some()
    }

    /// Per-step map-joint gameplay behavior from the reference GameState.step
    /// (lpj/lsj motor logic and `p` auto-reversing limits).
    fn apply_joint_gameplay(&mut self) {
        for idx in 0..self.prismatic_joints.len() {
            let gameplay = self.prismatic_joints[idx].gameplay.clone();
            match gameplay {
                PrismaticGameplay::None => {}
                PrismaticGameplay::Lpj {
                    endpoint,
                    half_length,
                } => {
                    let a = self.prismatic_joints[idx].a;
                    let pos = self.bodies[a].pos;
                    let len = (pos - endpoint).len();
                    let mut rail_progress = len / (half_length * 2.0);
                    rail_progress -= 0.5;
                    rail_progress *= 2.0;
                    let motor_speed = self.prismatic_joints[idx].motor_speed;
                    if (motor_speed < 0.0 && rail_progress > 0.99)
                        || (motor_speed > 0.0 && rail_progress < -0.99)
                    {
                        self.prismatic_joints[idx].motor_speed = -motor_speed;
                        self.bodies[a].vel = V2::default();
                    }
                }
                PrismaticGameplay::Lsj {
                    anchor_x,
                    anchor_y,
                    half_length,
                    max_motor_force,
                } => {
                    let a = self.prismatic_joints[idx].a;
                    let pos = self.bodies[a].pos;
                    let angle = self.bodies[a].angle;
                    let perp_angle = angle - std::f64::consts::FRAC_PI_2;
                    let anchor_x_shifted = anchor_x + safe_cos(perp_angle) * (-half_length);
                    let anchor_y_shifted = anchor_y + safe_sin(perp_angle) * (-half_length);
                    let offset = pos - V2::new(anchor_x_shifted, anchor_y_shifted);
                    let offset_abs = offset.len();
                    let relative_angle =
                        (safe_atan2(offset.y, offset.x) - angle) % (2.0 * std::f64::consts::PI);
                    let signed_offset = if (relative_angle < 0.0
                        && relative_angle >= -std::f64::consts::PI)
                        || relative_angle > std::f64::consts::PI
                    {
                        offset_abs
                    } else {
                        -offset_abs
                    };
                    let mut progress = signed_offset / (half_length * 2.0);
                    progress -= 0.5;
                    progress *= 2.0;
                    let j = &mut self.prismatic_joints[idx];
                    j.max_motor_force = max_motor_force * progress.abs();
                    j.motor_speed = if progress > 0.0 { -300.0 } else { 300.0 };
                }
                PrismaticGameplay::AutoReverse {
                    auto_reverse,
                    enable_limit,
                    ..
                } => {
                    let j = self.prismatic_joints[idx];
                    let translation = self.prismatic_translation(&j);
                    let PrismaticGameplay::AutoReverse {
                        change_side,
                        lower_translation,
                        upper_translation,
                        ..
                    } = j.gameplay
                    else {
                        continue;
                    };
                    let mut new_side = change_side;
                    if auto_reverse && enable_limit {
                        if (change_side == 0 || change_side == 1)
                            && translation > 0.0
                            && upper_translation != 0.0
                            && translation / upper_translation > 0.99
                        {
                            self.prismatic_joints[idx].motor_speed = -j.motor_speed;
                            new_side = 2;
                        } else if (change_side == 0 || change_side == 2)
                            && translation < 0.0
                            && lower_translation != 0.0
                            && translation / lower_translation > 0.99
                        {
                            self.prismatic_joints[idx].motor_speed = -j.motor_speed;
                            new_side = 1;
                        }
                    }
                    self.prismatic_joints[idx].gameplay = PrismaticGameplay::AutoReverse {
                        auto_reverse,
                        enable_limit,
                        change_side: new_side,
                        lower_translation,
                        upper_translation,
                    };
                }
            }
        }
    }

    fn init_joint_velocities(&mut self, dt: f64) {
        // Revolute joints.
        for idx in 0..self.revolute_joints.len() {
            let j = self.revolute_joints[idx];
            let a = &self.bodies[j.a];
            let b = &self.bodies[j.b];
            let r1 = a.trig.rot(j.local_a - a.local_center);
            let r2 = b.trig.rot(j.local_b - b.local_center);
            let (m1, m2, i1, i2) = (a.inv_mass, b.inv_mass, a.inv_inertia, b.inv_inertia);
            let a11 = m1 + m2 + r1.y * r1.y * i1 + r2.y * r2.y * i2;
            let a12 = -r1.y * r1.x * i1 - r2.y * r2.x * i2;
            let a13 = -r1.y * i1 - r2.y * i2;
            let a22 = m1 + m2 + r1.x * r1.x * i1 + r2.x * r2.x * i2;
            let a23 = r1.x * i1 + r2.x * i2;
            let a33 = i1 + i2;
            let mass = [[a11, a12, a13], [a12, a22, a23], [a13, a23, a33]];
            let motor_mass = if i1 + i2 > 0.0 { 1.0 / (i1 + i2) } else { 0.0 };
            let mut impulse = j.impulse;
            let mut motor_impulse = j.motor_impulse;
            if !j.enable_motor {
                motor_impulse = 0.0;
            }
            let limit_state;
            if j.enable_limit {
                let joint_angle = b.angle - a.angle - j.reference_angle;
                if (j.upper_angle - j.lower_angle).abs() < 2.0 * ANGULAR_SLOP {
                    limit_state = LimitState::Equal;
                } else if joint_angle <= j.lower_angle {
                    if j.limit_state != LimitState::AtLower {
                        impulse[2] = 0.0;
                    }
                    limit_state = LimitState::AtLower;
                } else if joint_angle >= j.upper_angle {
                    if j.limit_state != LimitState::AtUpper {
                        impulse[2] = 0.0;
                    }
                    limit_state = LimitState::AtUpper;
                } else {
                    limit_state = LimitState::Inactive;
                    impulse[2] = 0.0;
                }
            } else {
                limit_state = LimitState::Inactive;
            }
            let rj = &mut self.revolute_joints[idx];
            rj.mass = mass;
            rj.motor_mass = motor_mass;
            rj.impulse = impulse;
            rj.motor_impulse = motor_impulse;
            rj.limit_state = limit_state;
        }

        // Prismatic joints.
        for idx in 0..self.prismatic_joints.len() {
            let j = self.prismatic_joints[idx];
            let a = &self.bodies[j.a];
            let b = &self.bodies[j.b];
            let r1 = a.trig.rot(j.local_anchor_a - a.local_center);
            let r2 = b.trig.rot(j.local_anchor_b - b.local_center);
            // JS: bB.m_sweep.c.x + r2X - bA.m_sweep.c.x - r1X (left to right)
            let d = V2::new(
                b.world_center().x + r2.x - a.world_center().x - r1.x,
                b.world_center().y + r2.y - a.world_center().y - r1.y,
            );
            let (m1, m2, i1, i2) = (a.inv_mass, b.inv_mass, a.inv_inertia, b.inv_inertia);
            let axis = a.trig.rot(j.local_axis_a);
            let a1 = (d.x + r1.x) * axis.y - (d.y + r1.y) * axis.x;
            let a2 = r2.x * axis.y - r2.y * axis.x;
            let mut inv_motor_mass = m1 + m2 + i1 * a1 * a1 + i2 * a2 * a2;
            if inv_motor_mass > f64::from_bits(1) {
                inv_motor_mass = 1.0 / inv_motor_mass;
            }
            let motor_mass = inv_motor_mass;
            let local_y_axis = V2::new(-j.local_axis_a.y, j.local_axis_a.x);
            let perp = a.trig.rot(local_y_axis);
            let s1 = (d.x + r1.x) * perp.y - (d.y + r1.y) * perp.x;
            let s2 = r2.x * perp.y - r2.y * perp.x;
            let k11 = m1 + m2 + i1 * s1 * s1 + i2 * s2 * s2;
            let k12 = i1 * s1 + i2 * s2;
            let k13 = i1 * s1 * a1 + i2 * s2 * a2;
            let k22 = i1 + i2;
            let k23 = i1 * a1 + i2 * a2;
            let k33 = m1 + m2 + i1 * a1 * a1 + i2 * a2 * a2;
            let k = [[k11, k12, k13], [k12, k22, k23], [k13, k23, k33]];
            let mut motor_impulse = j.motor_impulse;
            if !j.enable_motor {
                motor_impulse = 0.0;
            }
            let mut limit_state = LimitState::Inactive;
            if j.enable_limit {
                let joint_transition = axis.dot(d);
                if (j.upper_translation - j.lower_translation).abs() < 2.0 * LINEAR_SLOP {
                    limit_state = LimitState::Equal;
                } else if joint_transition <= j.lower_translation {
                    limit_state = LimitState::AtLower;
                } else if joint_transition >= j.upper_translation {
                    limit_state = LimitState::AtUpper;
                } else {
                    limit_state = LimitState::Inactive;
                }
            }
            let rj = &mut self.prismatic_joints[idx];
            rj.axis = axis;
            rj.perp = perp;
            rj.a1 = a1;
            rj.a2 = a2;
            rj.s1 = s1;
            rj.s2 = s2;
            rj.motor_mass = motor_mass;
            rj.k = k;
            rj.motor_impulse = motor_impulse;
            rj.limit_state = limit_state;
        }

        // Distance joints.
        for idx in 0..self.distance_joints.len() {
            let (ai, bi, local_a, local_b, length_target, frequency_hz, damping_ratio) = {
                let j = &self.distance_joints[idx];
                (
                    j.a,
                    j.b,
                    j.local_a,
                    j.local_b,
                    j.length,
                    j.frequency_hz,
                    j.damping_ratio,
                )
            };
            let a = &self.bodies[ai];
            let r1 = a.trig.rot(local_a - a.local_center);
            let (b, r2, inv_mass_b, inv_i_b) = match bi {
                Some(bi) => {
                    let b = &self.bodies[bi];
                    let r2 = b.trig.rot(local_b - b.local_center);
                    (Some(b), r2, b.inv_mass, b.inv_inertia)
                }
                None => (None, V2::default(), 0.0, 0.0),
            };
            let d = match b {
                Some(b) => (b.world_center() + r2) - (a.world_center() + r1),
                None => local_b - (a.world_center() + r1),
            };
            let length = d.len();
            let u = if length > LINEAR_SLOP {
                d * (1.0 / length)
            } else {
                V2::default()
            };
            let cr1u = r1.x * u.y - r1.y * u.x;
            let cr2u = r2.x * u.y - r2.y * u.x;
            let inv_mass =
                a.inv_mass + a.inv_inertia * cr1u * cr1u + inv_mass_b + inv_i_b * cr2u * cr2u;
            let mut mass = if inv_mass != 0.0 { 1.0 / inv_mass } else { 0.0 };
            let mut gamma = 0.0;
            let mut bias = 0.0;
            if frequency_hz > 0.0 {
                let c = length - length_target;
                let omega = 2.0 * std::f64::consts::PI * frequency_hz;
                let dmp = 2.0 * mass * damping_ratio * omega;
                let k = mass * omega * omega;
                let g = dt * (dmp + dt * k);
                gamma = if g != 0.0 { 1.0 / g } else { 0.0 };
                bias = c * dt * k * gamma;
                mass = inv_mass + gamma;
                mass = if mass != 0.0 { 1.0 / mass } else { 0.0 };
            }
            let rj = &mut self.distance_joints[idx];
            rj.u = u;
            rj.r_a = r1;
            rj.r_b = r2;
            rj.mass = mass;
            rj.gamma = gamma;
            rj.bias = bias;
            rj.impulse = 0.0;
        }

        // Gear joints.
        for idx in 0..self.gear_joints.len() {
            let gj = self.gear_joints[idx];
            let g1 = &self.bodies[gj.ground1];
            let g2 = &self.bodies[gj.ground2];
            let c1 = self.gear_coord_inverse(gj.joint1);
            let c2 = self.gear_coord_inverse(gj.joint2);
            let constant = c1 + gj.ratio * c2;
            let b_a = &self.bodies[gj.body_a];
            let b_b = &self.bodies[gj.body_b];
            let mut j_lin_a = V2::default();
            let j_ang_a;
            let mut j_lin_b = V2::default();
            let j_ang_b;
            let mut k_acc = 0.0f64;
            match gj.joint1 {
                GearRef::Revolute(_) => {
                    j_ang_a = -1.0;
                    k_acc += b_a.inv_inertia;
                }
                GearRef::Prismatic(pi) => {
                    let pj = &self.prismatic_joints[pi];
                    let ug = pj.local_axis_a.rotated(g1.angle);
                    let r = b_a.trig.rot(gj.local_anchor1 - b_a.local_center);
                    let crug = r.cross(ug);
                    j_lin_a = -ug;
                    j_ang_a = -crug;
                    k_acc += b_a.inv_mass + b_a.inv_inertia * crug * crug;
                }
            }
            match gj.joint2 {
                GearRef::Revolute(_) => {
                    j_ang_b = -gj.ratio;
                    k_acc += gj.ratio * gj.ratio * b_b.inv_inertia;
                }
                GearRef::Prismatic(pi) => {
                    let pj = &self.prismatic_joints[pi];
                    let ug = pj.local_axis_a.rotated(g2.angle);
                    let r = b_b.trig.rot(gj.local_anchor2 - b_b.local_center);
                    let crug = r.cross(ug);
                    j_lin_b = -ug * gj.ratio;
                    j_ang_b = -gj.ratio * crug;
                    k_acc += gj.ratio * gj.ratio * (b_b.inv_mass + b_b.inv_inertia * crug * crug);
                }
            }
            let mass = if k_acc > 0.0 { 1.0 / k_acc } else { 0.0 };
            let gj_mut = &mut self.gear_joints[idx];
            gj_mut.constant = constant;
            gj_mut.j_lin_a = j_lin_a;
            gj_mut.j_ang_a = j_ang_a;
            gj_mut.j_lin_b = j_lin_b;
            gj_mut.j_ang_b = j_ang_b;
            gj_mut.mass = mass;
            gj_mut.impulse = 0.0;
        }
    }

    pub(crate) fn gear_coord_inverse(&self, r: GearRef) -> f64 {
        match r {
            GearRef::Revolute(i) => {
                let j = &self.revolute_joints[i];
                self.bodies[j.a].angle - self.bodies[j.b].angle - j.reference_angle
            }
            GearRef::Prismatic(i) => {
                let j = &self.prismatic_joints[i];
                let b_a = &self.bodies[j.b];
                let b_b = &self.bodies[j.a];
                let p1 = b_a.pos + b_a.trig.rot(j.local_anchor_a);
                let p2 = b_b.pos + b_b.trig.rot(j.local_anchor_b);
                let axis = b_a.trig.rot(j.local_axis_a);
                axis.dot(p2 - p1)
            }
        }
    }

    fn joint_bodies(&self, jr: JointRef) -> (usize, Option<usize>) {
        match jr {
            JointRef::Distance(i) => {
                let j = &self.distance_joints[i];
                (j.a, j.b)
            }
            JointRef::Revolute(i) => {
                let j = &self.revolute_joints[i];
                (j.a, Some(j.b))
            }
            JointRef::Prismatic(i) => {
                let j = &self.prismatic_joints[i];
                (j.a, Some(j.b))
            }
            JointRef::Gear(i) => {
                let j = &self.gear_joints[i];
                (j.body_a, Some(j.body_b))
            }
        }
    }

    /// Full ordered joint list: reference creation order plus any joints added
    /// directly to the typed lists without going through `joint_order`.
    fn ordered_joint_refs_into(&self, out: &mut Vec<JointRef>) {
        out.clear();
        out.extend_from_slice(&self.joint_order);
        let total = self.distance_joints.len()
            + self.revolute_joints.len()
            + self.prismatic_joints.len()
            + self.gear_joints.len();
        if out.len() == total {
            return;
        }
        for i in 0..self.distance_joints.len() {
            let jr = JointRef::Distance(i);
            if !out.contains(&jr) {
                out.push(jr);
            }
        }
        for i in 0..self.revolute_joints.len() {
            let jr = JointRef::Revolute(i);
            if !out.contains(&jr) {
                out.push(jr);
            }
        }
        for i in 0..self.prismatic_joints.len() {
            let jr = JointRef::Prismatic(i);
            if !out.contains(&jr) {
                out.push(jr);
            }
        }
        for i in 0..self.gear_joints.len() {
            let jr = JointRef::Gear(i);
            if !out.contains(&jr) {
                out.push(jr);
            }
        }
    }

    /// Reference `b2World.Solve` island construction. Bodies seed from the
    /// newest-first world body list; each body expands contacts then joints
    /// through its prepended adjacency lists (newest created first).
    fn build_islands_into(&self, scratch: &mut Scratch) {
        let n = self.bodies.len();
        scratch.ordered_joints.clear();
        self.ordered_joint_refs_into(&mut scratch.ordered_joints);
        Scratch::reset_adj(&mut scratch.contact_adj, n);
        for (ci, c) in self.solver_contacts.iter().enumerate() {
            if c.a < n {
                scratch.contact_adj[c.a].push(ci);
            }
            if c.b < n && c.b != c.a {
                scratch.contact_adj[c.b].push(ci);
            }
        }
        Scratch::reset_adj(&mut scratch.joint_adj, n);
        // `solver_contacts` is already ordered newest-created first, matching
        // Box2D's prepended body contact lists. Iterate joints newest-first so
        // each body's adjacency list is directly in the same order.
        for (ji, &jr) in scratch.ordered_joints.iter().enumerate().rev() {
            let (a, b) = self.joint_bodies(jr);
            if a < n {
                scratch.joint_adj[a].push(ji);
            }
            if let Some(b) = b {
                if b < n && b != a {
                    scratch.joint_adj[b].push(ji);
                }
            }
        }

        Scratch::reset_flags(&mut scratch.body_flag, n, false);
        Scratch::reset_flags(&mut scratch.contact_flag, self.solver_contacts.len(), false);
        Scratch::reset_flags(&mut scratch.joint_flag, scratch.ordered_joints.len(), false);
        let mut island_count = 0usize;
        for seed in (0..n).rev() {
            if scratch.body_flag[seed] {
                continue;
            }
            if self.bodies[seed].kind == BodyKind::Static {
                continue;
            }
            scratch.stack.clear();
            scratch.stack.push(seed);
            scratch.body_flag[seed] = true;
            let island_index = if island_count < scratch.islands.len() {
                let index = island_count;
                scratch.islands[index].bodies.clear();
                scratch.islands[index].contacts.clear();
                scratch.islands[index].joints.clear();
                index
            } else {
                scratch.islands.push(Island::default());
                scratch.islands.len() - 1
            };
            island_count += 1;
            while let Some(b) = scratch.stack.pop() {
                scratch.islands[island_index].bodies.push(b);
                if self.bodies[b].kind == BodyKind::Static {
                    continue;
                }
                for &ci in &scratch.contact_adj[b] {
                    if scratch.contact_flag[ci] {
                        continue;
                    }
                    scratch.contact_flag[ci] = true;
                    let island = &mut scratch.islands[island_index];
                    island.contacts.push(ci);
                    let c = &self.solver_contacts[ci];
                    let other = if c.a == b { c.b } else { c.a };
                    if !scratch.body_flag[other] {
                        scratch.body_flag[other] = true;
                        scratch.stack.push(other);
                    }
                }
                for &ji in &scratch.joint_adj[b] {
                    if scratch.joint_flag[ji] {
                        continue;
                    }
                    let jr = scratch.ordered_joints[ji];
                    let (ja, jb) = self.joint_bodies(jr);
                    let other = if ja == b { jb } else { Some(ja) };
                    scratch.joint_flag[ji] = true;
                    scratch.islands[island_index].joints.push(jr);
                    if let Some(other) = other {
                        if !scratch.body_flag[other] {
                            scratch.body_flag[other] = true;
                            scratch.stack.push(other);
                        }
                    }
                }
            }
        }
        scratch.island_count = island_count;
    }

    pub fn step(&mut self, dt: f64) {
        let v = self.velocity_iterations;
        let p = self.position_iterations;
        self.step_with_begin(dt, v, p, |_| {});
    }

    /// Run one Box2D step, invoking `on_collide` after contact detection /
    /// manifold updates and before force integration and the velocity solve
    /// (where the reference runs its `BeginContact` listener).
    pub fn step_with_begin<F: FnMut(&mut World)>(
        &mut self,
        dt: f64,
        vel_iters: usize,
        pos_iters: usize,
        mut on_collide: F,
    ) {
        self.post_impulses.clear();
        self.toi_begin_contacts.clear();
        self.raw_death_contacts.clear();
        self.step_initial.clear();
        if !self.fast_contacts {
            for b in &self.bodies {
                self.step_initial.push((b.pos, b.angle));
            }
        }
        if !self.joints_fresh {
            self.reset_joints();
        }
        self.joints_fresh = false;
        self.rebuild_disabled_collision_pairs();
        self.rebuild_fixture_index();
        if self.fixed_pairs.is_none() {
            self.configure_map_fixed_pairs();
        } else {
            self.map_fixed = None;
            self.map_fixed_key_valid = false;
        }
        if self.auto_joint_gameplay {
            self.apply_joint_gameplay();
        }
        // 1. Broad/narrow phase at current transforms (Box2D Collide).
        self.detect_contacts();
        let mut contact_infos = std::mem::take(&mut self.contacts);
        contact_infos.clear();
        self.build_contact_infos_into(&mut contact_infos);
        self.contacts = contact_infos;
        on_collide(self);
        // 2. Apply forces and damping (Box2D: b2Island.Solve force pass).
        for b in &mut self.bodies {
            if b.kind != BodyKind::Dynamic {
                continue;
            }
            let accel = self.gravity + b.constant_force + b.force * b.inv_mass;
            b.vel += accel * dt;
            let lin = (1.0 - dt * b.damping_lin).clamp(0.0, 1.0);
            let ang = (1.0 - dt * b.damping_ang).clamp(0.0, 1.0);
            b.vel *= lin;
            b.ang_vel *= ang;
            b.force = V2::default();
        }
        self.refresh_contact_velocity_bias();
        // Reference world uses warm starting = false, so
        // `b2ContactSolver.InitVelocityConstraints` zeroes the accumulated
        // impulses before the velocity iterations.
        for c in &mut self.solver_contacts {
            for p in &mut c.points {
                p.normal_impulse = 0.0;
                p.tangent_impulse = 0.0;
            }
        }

        // 3. Solve velocity constraints (joints first, then contacts) per island.
        self.init_joint_velocities(dt);
        let mut scratch = std::mem::take(&mut self.scratch).expect("scratch");
        self.build_islands_into(&mut scratch);
        for island in &scratch.islands[..scratch.island_count] {
            for _ in 0..vel_iters {
                for &jr in &island.joints {
                    self.solve_joint_velocity(jr, dt);
                }
                for &ci in &island.contacts {
                    self.solve_contact_velocity(ci);
                }
            }
        }
        // Reference `b2ContactSolver.FinalizeVelocityConstraints`: write the
        // solved impulses back into the persistent manifold.
        self.finalize_contact_impulses();

        // 4. Integrate positions (with Box2D linear/angular speed clamps).
        for b in &mut self.bodies {
            let center0 = b.world_center();
            b.sweep_pos0 = center0;
            b.sweep_angle0 = b.angle;
            b.sweep_end = center0;
            b.sweep_end_angle = b.angle;
            b.sweep_t0 = 0.0;
            if b.kind == BodyKind::Static {
                continue;
            }
            let inv_dt = 1.0 / dt;
            let tx = dt * b.vel.x;
            let ty = dt * b.vel.y;
            const MAX_TRANSLATION_SQ: f64 = 4.0; // b2_maxTranslation^2
            if tx * tx + ty * ty > MAX_TRANSLATION_SQ {
                b.vel = b.vel.normalized() * (2.0 * inv_dt);
            }
            let rot = dt * b.ang_vel;
            const MAX_ROTATION_SQ: f64 =
                (std::f64::consts::PI * 0.5) * (std::f64::consts::PI * 0.5);
            if rot * rot > MAX_ROTATION_SQ {
                let max_ang = (std::f64::consts::PI * 0.5) * inv_dt;
                b.ang_vel = if b.ang_vel < 0.0 { -max_ang } else { max_ang };
            }
            let center = center0 + b.vel * dt;
            let angle = b.angle + b.ang_vel * dt;
            b.sweep_end = center;
            b.sweep_end_angle = angle;
            b.sync_from_center(center, angle);
        }

        // 5. Positional correction per island (Box2D: contacts then joints,
        // up to 6 iterations, baumgarte 0.2, early exit per island).
        for island in &scratch.islands[..scratch.island_count] {
            for _ in 0..pos_iters {
                let mut contacts_ok = true;
                for &ci in &island.contacts {
                    if self.solve_contact_position(ci, PENETRATION_PERCENT) <= -1.5 * LINEAR_SLOP {
                        contacts_ok = false;
                    }
                }
                let mut joints_ok = true;
                for &jr in &island.joints {
                    if !self.solve_joint_position(jr) {
                        joints_ok = false;
                    }
                }
                if contacts_ok && joints_ok {
                    break;
                }
            }
            // Reference `b2Island.Report`: PostSolve per contact in island order,
            // after this island's position iterations.
            for &ci in &island.contacts {
                let pi = self.post_impulse_for(ci);
                self.post_impulses.push(pi);
            }
        }
        self.scratch = Some(scratch);
        // Position correction moves the body center/angle directly; in Box2D
        // that is `m_sweep.c`/`a`, which TOI interpolates from.
        for b in &mut self.bodies {
            let c = b.world_center();
            b.sweep_end = c;
            b.sweep_end_angle = b.angle;
        }

        // 6. Continuous collision (TOI) for continuous contacts.
        if self.fast_contacts {
            self.solve_fast_toi(dt);
        } else {
            self.solve_toi(dt);
        }
    }

    fn post_impulse_for(&self, ci: usize) -> PostImpulse {
        let c = &self.solver_contacts[ci];
        let normal_impulse = c.points.first().map(|p| p.normal_impulse).unwrap_or(0.0);
        if self.fast_contacts {
            return PostImpulse {
                a: c.a,
                fa: c.fa,
                b: c.b,
                fb: c.fb,
                normal_impulse,
                normal: V2::default(),
                point: V2::default(),
            };
        }
        let ba = &self.bodies[c.a];
        let bb = &self.bodies[c.b];
        let ra = fixture_radius(&ba.fixtures[c.fa]);
        let rb = fixture_radius(&bb.fixtures[c.fb]);
        let m = Manifold {
            kind: c.kind,
            local_normal: c.local_normal,
            local_point: c.local_point,
            points: c
                .points
                .iter()
                .map(|p| ManifoldPoint {
                    local_point: p.local_point,
                    normal_impulse: p.normal_impulse,
                    tangent_impulse: p.tangent_impulse,
                    id: p.id,
                })
                .collect(),
        };
        let mut pts = [V2::default(); 2];
        let (normal, count) =
            world_manifold(&m, ba.pos, ba.trig, ra, bb.pos, bb.trig, rb, &mut pts);
        PostImpulse {
            a: c.a,
            fa: c.fa,
            b: c.b,
            fb: c.fb,
            normal_impulse,
            normal,
            point: if count > 0 { pts[0] } else { V2::default() },
        }
    }

    /// Reference `b2ContactSolver.Initialize` computes the restitution bias
    /// after forces have been integrated into velocities.
    fn refresh_contact_velocity_bias(&mut self) {
        for c in &mut self.solver_contacts {
            let normal = c.normal;
            let restitution = c.restitution;
            let (va, wa, vb, wb) = {
                let ba = &self.bodies[c.a];
                let bb = &self.bodies[c.b];
                (ba.vel, ba.ang_vel, bb.vel, bb.ang_vel)
            };
            for p in &mut c.points {
                let dv = V2::new(
                    vb.x - wb * p.r_b.y - va.x + wa * p.r_a.y,
                    vb.y + wb * p.r_b.x - va.y - wa * p.r_a.x,
                );
                let v_rel = normal.dot(dv);
                p.velocity_bias = if v_rel < -RESTITUTION_THRESHOLD {
                    -restitution * v_rel
                } else {
                    0.0
                };
            }
        }
    }

    pub(crate) fn collides(&self, ai: usize, bi: usize) -> bool {
        let a = &self.bodies[ai];
        let b = &self.bodies[bi];
        if a.kind == BodyKind::Static && b.kind == BodyKind::Static {
            return false;
        }
        if a.is_disc || b.is_disc || a.is_arrow || b.is_arrow {
            return true; // fixture-level `collide_players` decides below
        }
        (a.group_mask & b.group) != 0 && (b.group_mask & a.group) != 0
    }

    fn fixture_pair_allowed(&self, ai: usize, fa: &Fixture, bi: usize, fb: &Fixture) -> bool {
        if fa.no_physics || fb.no_physics {
            return false;
        }
        let a = &self.bodies[ai];
        let b = &self.bodies[bi];
        // Reference GameState contact rules (BeginContact SetEnabled(false)).
        if a.is_disc && b.is_disc {
            if self.disable_disc_collide {
                return false;
            }
            if self.teams_enabled && a.team == b.team {
                return false;
            }
        }
        if a.is_arrow && b.is_disc {
            if (!self.teams_enabled && a.arrow_owner == b.disc_id as i32)
                || (self.teams_enabled && a.arrow_team == b.team)
            {
                return false;
            }
        }
        if b.is_arrow && a.is_disc {
            if (!self.teams_enabled && b.arrow_owner == a.disc_id as i32)
                || (self.teams_enabled && b.arrow_team == a.team)
            {
                return false;
            }
        }
        // Cap-zone fixture contacts disabled in BeginContact.
        if a.is_disc && !fa.vtolwing && fb.cap_zone && fb.cap_type == 1 {
            return false;
        }
        if b.is_disc && !fb.vtolwing && fa.cap_zone && fa.cap_type == 1 {
            return false;
        }
        if (a.is_arrow && fb.cap_zone) || (b.is_arrow && fa.cap_zone) {
            return false;
        }
        if (a.is_disc && fa.vtolwing && fb.cap_zone) || (b.is_disc && fb.vtolwing && fa.cap_zone) {
            return false;
        }
        if a.grapple_target && b.grapple_target {
            if (fa.cap_zone && fa.cap_type != 1) || (fb.cap_zone && fb.cap_type != 1) {
                return false;
            }
        }
        if a.is_arrow || b.is_arrow {
            let (other_f, other_b) = if a.is_arrow { (fb, b) } else { (fa, a) };
            if other_b.is_arrow {
                return true;
            }
            return other_f.collide_players && other_b.collide_players;
        }
        if a.is_disc && b.is_disc {
            return true;
        }
        if a.is_disc {
            return fb.collide_players && b.collide_players;
        }
        if b.is_disc {
            return fa.collide_players && a.collide_players;
        }
        true
    }

    fn rebuild_disabled_collision_pairs(&mut self) {
        self.disabled_collision.clear();
        let mut push_pair = |a: usize, b: usize| {
            if a != b {
                let pair = if a < b { (a, b) } else { (b, a) };
                self.disabled_collision.push(pair);
            }
        };
        for j in &self.distance_joints {
            if !j.collide_connected {
                if let Some(b) = j.b {
                    push_pair(j.a, b);
                }
            }
        }
        for j in &self.revolute_joints {
            if !j.collide_connected {
                push_pair(j.a, j.b);
            }
        }
        for j in &self.prismatic_joints {
            if !j.collide_connected {
                push_pair(j.a, j.b);
            }
        }
        for j in &self.gear_joints {
            push_pair(j.body_a, j.body_b);
        }
    }

    fn joint_disables_collision(&self, ai: usize, bi: usize) -> bool {
        if self.disabled_collision.is_empty() {
            return false;
        }
        let pair = if ai < bi { (ai, bi) } else { (bi, ai) };
        self.disabled_collision.iter().any(|&p| p == pair)
    }

    pub(super) fn body_should_collide(&self, ai: usize, bi: usize) -> bool {
        let a = &self.bodies[ai];
        let b = &self.bodies[bi];
        if a.kind != BodyKind::Dynamic && b.kind != BodyKind::Dynamic {
            return false;
        }
        if self.joint_disables_collision(ai, bi) {
            return false;
        }
        true
    }

    /// Reference Box2D default contact filter (`categoryBits` / `maskBits`).
    #[inline]
    fn filter_bits(&self, bi: usize, fi: usize) -> (u32, u32) {
        if let Some(f) = self.bodies[bi].fixtures.get(fi) {
            (f.filter_cat, f.filter_mask)
        } else {
            (0, 0)
        }
    }

    pub(super) fn box2d_filter_allowed(&self, ai: usize, fa: usize, bi: usize, fb: usize) -> bool {
        let (ca, ma) = self.filter_bits(ai, fa);
        let (cb, mb) = self.filter_bits(bi, fb);
        (ma & cb) != 0 && (ca & mb) != 0
    }

    /// Reference `b2ContactFactory.Create` orientation: polygon before circle;
    /// same-type pairs keep the broadphase query/found order.
    pub(super) fn factory_orientation(
        &self,
        ai: usize,
        fa: usize,
        bi: usize,
        fb: usize,
    ) -> (usize, usize, usize, usize) {
        let a_circle = matches!(
            self.bodies[ai].fixtures[fa].shape.as_ref(),
            LocalShape::Circle { .. }
        );
        let b_circle = matches!(
            self.bodies[bi].fixtures[fb].shape.as_ref(),
            LocalShape::Circle { .. }
        );
        if a_circle && !b_circle {
            (bi, fb, ai, fa)
        } else {
            (ai, fa, bi, fb)
        }
    }

    /// Build the precomputed candidate contact table for a fixed map. Safe
    /// only while the world contains no disc/arrow bodies and the exact
    /// body/fixture/joint layout is reused on subsequent steps (the persistent
    /// map-only simulator).
    pub fn configure_fixed_pairs(&mut self) {
        self.rebuild_disabled_collision_pairs();
        if self.bodies.iter().any(|b| b.is_disc || b.is_arrow) {
            self.fixed_pairs = None;
            return;
        }
        let mut proxies: Vec<(usize, usize)> = Vec::new();
        for (bi, b) in self.bodies.iter().enumerate() {
            for (fi, f) in b.fixtures.iter().enumerate() {
                if !f.no_physics {
                    proxies.push((bi, fi));
                }
            }
        }
        let mut pairs = Vec::new();
        for i in 0..proxies.len() {
            let (ai, afi) = proxies[i];
            for j in (i + 1)..proxies.len() {
                let (bi, bfi) = proxies[j];
                if ai == bi {
                    continue;
                }
                if self.bodies[ai].kind != BodyKind::Dynamic
                    && self.bodies[bi].kind != BodyKind::Dynamic
                {
                    continue;
                }
                if self.joint_disables_collision(ai, bi) {
                    continue;
                }
                if !self.box2d_filter_allowed(ai, afi, bi, bfi) {
                    continue;
                }
                let (ca, cfa, cb, cfb) = self.factory_orientation(ai, afi, bi, bfi);
                let fa = &self.bodies[ca].fixtures[cfa];
                let fb = &self.bodies[cb].fixtures[cfb];
                let allowed = self.fixture_pair_allowed(ca, fa, cb, fb);
                let death_pair =
                    (self.bodies[ca].is_disc && self.bodies[cb].grapple_target && fb.death)
                        || (self.bodies[cb].is_disc && self.bodies[ca].grapple_target && fa.death);
                if death_pair {
                    self.fixed_pairs = None;
                    return;
                }
                let friction = mix_friction(fa.friction, fb.friction);
                let restitution = mix_restitution(fa.restitution, fb.restitution);
                let death = fa.death || fb.death;
                pairs.push(FixedPair {
                    q: i,
                    p: j,
                    a: ca,
                    fa: cfa,
                    b: cb,
                    fb: cfb,
                    friction,
                    restitution,
                    death,
                    allowed,
                });
            }
        }
        pairs.sort_by_key(|p| (p.q, p.p));
        let mut groups: Vec<(usize, usize, usize)> = Vec::new();
        let mut start = 0usize;
        while start < pairs.len() {
            let q = pairs[start].q;
            let mut end = start + 1;
            while end < pairs.len() && pairs[end].q == q {
                end += 1;
            }
            groups.push((q, start, end));
            start = end;
        }

        self.fixed_pairs = Some(FixedPairs {
            proxy_count: proxies.len(),
            pairs,
            groups,
        });
    }

    /// Locate the contiguous block of map bodies (grapple targets) and return
    /// `(first_body, body_count)`.
    fn map_layout(&self) -> Option<(usize, usize)> {
        let is_map = |b: &Body| b.grapple_target && !b.is_disc && !b.is_arrow;
        let start = self.bodies.iter().position(|b| is_map(b))?;
        let mut count = 0usize;
        while start + count < self.bodies.len() && is_map(&self.bodies[start + count]) {
            count += 1;
        }
        for b in &self.bodies[start + count..] {
            if is_map(b) {
                return None;
            }
        }
        Some((start, count))
    }

    #[allow(dead_code)]
    pub(crate) fn invalidate_map_fixed(&mut self) {
        self.map_fixed_key_valid = false;
    }

    fn map_fixed_fingerprint(&self, body_start: usize, body_count: usize) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(&mut h, body_start as u64);
        mix(&mut h, body_count as u64);
        for b in &self.bodies[body_start..body_start + body_count] {
            mix(&mut h, kind_tag(b.kind) as u64);
            mix(&mut h, b.is_disc as u64);
            mix(&mut h, b.is_arrow as u64);
            mix(&mut h, b.grapple_target as u64);
            mix(&mut h, b.floor_team as u64);
            mix(&mut h, b.collide_players as u64);
            mix(&mut h, b.group_mask as u64);
            mix(&mut h, b.group as u64);
            mix(&mut h, b.fixtures.len() as u64);
            for f in &b.fixtures {
                mix(&mut h, f.no_physics as u64);
                mix(&mut h, f.collide_players as u64);
                mix(&mut h, f.death as u64);
                mix(&mut h, f.cap_zone as u64);
                mix(&mut h, f.cap_type as u64);
                mix(&mut h, f.vtolwing as u64);
                mix(&mut h, f.filter_cat as u64);
                mix(&mut h, f.filter_mask as u64);
                mix(&mut h, f.friction.to_bits());
                mix(&mut h, f.restitution.to_bits());
                mix(
                    &mut h,
                    matches!(f.shape.as_ref(), LocalShape::Circle { .. }) as u64,
                );
            }
        }
        for &(a, b) in &self.disabled_collision {
            mix(&mut h, a as u64);
            mix(&mut h, b as u64);
        }
        h
    }

    fn configure_map_fixed_pairs(&mut self) {
        if self.map_fixed_key_valid && self.map_fixed.is_some() {
            return;
        }
        let Some((body_start, body_count)) = self.map_layout() else {
            self.map_fixed = None;
            self.map_fixed_key_valid = false;
            return;
        };
        let key = self.map_fixed_fingerprint(body_start, body_count);
        let mut proxies: Vec<(usize, usize)> = Vec::new();
        for ord in 0..body_count {
            let bi = body_start + ord;
            for (fi, f) in self.bodies[bi].fixtures.iter().enumerate() {
                if !f.no_physics {
                    proxies.push((ord, fi));
                }
            }
        }
        let mut pairs: Vec<FixedPair> = Vec::new();
        for i in 0..proxies.len() {
            let (oa, afi) = proxies[i];
            let ba = body_start + oa;
            for j in (i + 1)..proxies.len() {
                let (ob, bfi) = proxies[j];
                if oa == ob {
                    continue;
                }
                let bb = body_start + ob;
                if self.bodies[ba].kind != BodyKind::Dynamic
                    && self.bodies[bb].kind != BodyKind::Dynamic
                {
                    continue;
                }
                if self.joint_disables_collision(ba, bb) {
                    continue;
                }
                if !self.box2d_filter_allowed(ba, afi, bb, bfi) {
                    continue;
                }
                let (ca, cfa, cb, cfb) = self.factory_orientation(ba, afi, bb, bfi);
                let fa = &self.bodies[ca].fixtures[cfa];
                let fb = &self.bodies[cb].fixtures[cfb];
                let allowed = self.fixture_pair_allowed(ca, fa, cb, fb);
                let friction = mix_friction(fa.friction, fb.friction);
                let restitution = mix_restitution(fa.restitution, fb.restitution);
                let death = fa.death || fb.death;
                pairs.push(FixedPair {
                    q: i,
                    p: j,
                    a: ca - body_start,
                    fa: cfa,
                    b: cb - body_start,
                    fb: cfb,
                    friction,
                    restitution,
                    death,
                    allowed,
                });
            }
        }
        pairs.sort_by_key(|p| (p.q, p.p));
        let mut groups: Vec<(usize, usize, usize)> = Vec::new();
        let mut start = 0usize;
        while start < pairs.len() {
            let q = pairs[start].q;
            let mut end = start + 1;
            while end < pairs.len() && pairs[end].q == q {
                end += 1;
            }
            groups.push((q, start, end));
            start = end;
        }
        self.map_fixed = Some(FixedPairs {
            proxy_count: proxies.len(),
            pairs,
            groups,
        });
        self.map_fixed_key = key;
        self.map_fixed_key_valid = true;
    }

    fn process_fixed_map_pair(
        &mut self,
        fp: &FixedPair,
        body_start: usize,
        found_contacts: &mut Vec<Contact>,
    ) {
        let a = body_start + fp.a;
        let b = body_start + fp.b;
        self.touch_detect_record(a, fp.fa, b, fp.fb, (a, fp.fa, b, fp.fb));
        if !fp.allowed {
            return;
        }
        let manifold = {
            let ba = &self.bodies[a];
            let bb = &self.bodies[b];
            collide_manifold(
                &ba.fixtures[fp.fa],
                ba.pos,
                ba.trig,
                &bb.fixtures[fp.fb],
                bb.pos,
                bb.trig,
            )
        };
        let Some(mut manifold) = manifold else {
            return;
        };
        self.remember_manifold(a, fp.fa, b, fp.fb, &mut manifold);
        if let Some(contact) = self.make_contact_with(
            a,
            b,
            fp.fa,
            fp.fb,
            &manifold,
            fp.friction,
            fp.restitution,
            fp.death,
        ) {
            found_contacts.push(contact);
        }
    }

    /// Fast contact pass for a fixed map: query the broadphase tree only for the
    /// precomputed candidate query proxies and process only candidate pairs, in
    /// the reference broadphase query order.
    fn detect_contacts_fixed(
        &mut self,
        broadphase: &mut StepBroadphase,
        fixed: &FixedPairs,
        scratch: &mut Scratch,
    ) {
        if broadphase.proxies.len() != fixed.proxy_count {
            return;
        }
        for &(q, start, end) in &fixed.groups {
            let group = &fixed.pairs[start..end];
            let leaf = broadphase.proxies[q].2;
            let fat = broadphase.tree.nodes[leaf].aabb;
            // Directly test candidate partners first. Only when multiple
            // candidates overlap do we need the tree query to reproduce the
            // reference DFS discovery order.
            let mut overlap_count = 0usize;
            let mut single: Option<usize> = None;
            for (idx, fp) in group.iter().enumerate() {
                let partner_leaf = broadphase.proxies[fp.p].2;
                if broadphase.tree.nodes[partner_leaf].aabb.overlap(&fat) {
                    overlap_count += 1;
                    single = Some(idx);
                    if overlap_count > 1 {
                        break;
                    }
                }
            }
            if overlap_count == 0 {
                continue;
            }
            if overlap_count == 1 {
                let fp = &group[single.unwrap()];
                self.process_fixed_pair(fp, scratch);
                continue;
            }
            scratch.pair_buffer.clear();
            let pair_buffer = &mut scratch.pair_buffer;
            broadphase_query(
                broadphase.flat,
                broadphase.proxies.len(),
                &mut broadphase.tree,
                &fat,
                |found_pi| {
                    if found_pi > q && group.iter().any(|fp| fp.p == found_pi) {
                        pair_buffer.push((q, found_pi));
                    }
                },
            );
            let list_len = scratch.pair_buffer.len();
            for list_idx in 0..list_len {
                let p = scratch.pair_buffer[list_idx].1;
                let fp = group.iter().find(|fp| fp.p == p).unwrap();
                self.process_fixed_pair(fp, scratch);
            }
        }
        scratch.pair_buffer.clear();
    }

    fn process_fixed_pair(&mut self, fp: &FixedPair, scratch: &mut Scratch) {
        self.touch_detect_record(fp.a, fp.fa, fp.b, fp.fb, (fp.a, fp.fa, fp.b, fp.fb));
        if !fp.allowed {
            return;
        }
        let manifold = {
            let ba = &self.bodies[fp.a];
            let bb = &self.bodies[fp.b];
            collide_manifold(
                &ba.fixtures[fp.fa],
                ba.pos,
                ba.trig,
                &bb.fixtures[fp.fb],
                bb.pos,
                bb.trig,
            )
        };
        let Some(mut manifold) = manifold else {
            return;
        };
        self.remember_manifold(fp.a, fp.fa, fp.b, fp.fb, &mut manifold);
        if let Some(contact) = self.make_contact_with(
            fp.a,
            fp.b,
            fp.fa,
            fp.fb,
            &manifold,
            fp.friction,
            fp.restitution,
            fp.death,
        ) {
            scratch.found_contacts.push(contact);
        }
    }

    fn finish_detect(&mut self, scratch: &mut Scratch) {
        // Any contact not touching at Collide has its current manifold cleared
        // in the reference (`m_pointCount = 0`), so its stored impulses vanish.
        let detect_seq = self.detect_seq;
        for r in &mut self.contact_records {
            if r.manifold_seen_step != detect_seq {
                r.manifold.clear();
            }
        }
        // Contacts are discovered in ascending `order_id` order, so reversing
        // yields the reference newest-contact-first solver order.
        self.solver_contacts.clear();
        self.solver_contacts
            .extend(scratch.found_contacts.drain(..).rev());
    }

    fn process_detect_pair(
        &mut self,
        primary: (usize, usize),
        proxies: &[(usize, usize, usize)],
        found_contacts: &mut Vec<Contact>,
    ) {
        let (ba, fa) = (proxies[primary.0].0, proxies[primary.0].1);
        let (bb, fb) = (proxies[primary.1].0, proxies[primary.1].1);
        if ba == bb {
            return;
        }
        let body_a = &self.bodies[ba];
        let body_b = &self.bodies[bb];
        if body_a.kind != BodyKind::Dynamic && body_b.kind != BodyKind::Dynamic {
            return;
        }
        if self.contact_created_this_detect(ba, fa, bb, fb) {
            return;
        }
        if self.joint_disables_collision(ba, bb) {
            return;
        }
        if !self.box2d_filter_allowed(ba, fa, bb, fb) {
            return;
        }
        let (ca, cfa, cb, cfb) = self.factory_orientation(ba, fa, bb, fb);
        self.touch_detect_record(ba, fa, bb, fb, (ca, cfa, cb, cfb));
        // WDB assumption: discs only touch the flat floor slab of their own team.
        if (self.bodies[ca].is_disc
            && fixture_is_floor_slab(&self.bodies[cb].fixtures[cfb])
            && floor_blocks_disc(self.bodies[ca].team, self.bodies[cb].floor_team))
            || (self.bodies[cb].is_disc
                && fixture_is_floor_slab(&self.bodies[ca].fixtures[cfa])
                && floor_blocks_disc(self.bodies[cb].team, self.bodies[ca].floor_team))
        {
            return;
        }
        let allowed = self.fixture_pair_allowed(
            ca,
            &self.bodies[ca].fixtures[cfa],
            cb,
            &self.bodies[cb].fixtures[cfb],
        );
        let death_pair = (self.bodies[ca].is_disc
            && self.bodies[cb].grapple_target
            && self.bodies[cb].fixtures[cfb].death)
            || (self.bodies[cb].is_disc
                && self.bodies[ca].grapple_target
                && self.bodies[ca].fixtures[cfa].death);
        if !allowed && !death_pair {
            return;
        }
        let manifold = {
            let ba = &self.bodies[ca];
            let bb = &self.bodies[cb];
            collide_manifold(
                &ba.fixtures[cfa],
                ba.pos,
                ba.trig,
                &bb.fixtures[cfb],
                bb.pos,
                bb.trig,
            )
        };
        let Some(mut manifold) = manifold else {
            return;
        };
        if death_pair {
            let disc_body = if self.bodies[ca].is_disc { ca } else { cb };
            self.raw_death_contacts.push(disc_body);
        }
        if !allowed {
            return;
        }
        self.remember_manifold(ca, cfa, cb, cfb, &mut manifold);
        if let Some(contact) = self.make_contact(ca, cb, cfa, cfb, &manifold) {
            found_contacts.push(contact);
        }
    }

    fn detect_contacts(&mut self) {
        // Reference `GameState.step` builds a fresh Box2D world each frame, so
        // the broadphase tree starts empty and every fixture proxy is created
        // (and buffered as moved) in fixture creation order.
        let mut scratch = std::mem::take(&mut self.scratch).expect("scratch");
        let mut broadphase = std::mem::take(&mut self.broadphase).expect("broadphase");
        broadphase.rebuild(self);
        scratch.found_contacts.clear();
        self.detect_seq = self.detect_seq.wrapping_add(1);
        if let Some(fixed) = self.fixed_pairs.take() {
            self.detect_contacts_fixed(&mut broadphase, &fixed, &mut scratch);
            self.fixed_pairs = Some(fixed);
            self.finish_detect(&mut scratch);
            self.broadphase = Some(broadphase);
            self.scratch = Some(scratch);
            return;
        }
        if let Some(fixed) = self.map_fixed.take() {
            let mut handled = false;
            let cached = if broadphase.layout_reused && !broadphase.flat {
                broadphase.map_layout_cache.filter(|c| {
                    c.proxy_count == broadphase.proxies.len()
                        && c.fixed_proxy_count == fixed.proxy_count
                })
            } else {
                None
            };
            let (body_start_opt, map_gap, map_proxy_start, layout_ok) = if let Some(c) = cached {
                (c.body_start, c.map_gap, c.map_proxy_start, c.layout_ok)
            } else {
                // Find the contiguous map-body block and arrow presence in one pass.
                let mut body_start_opt = None;
                let mut body_count = 0usize;
                let mut has_arrows = false;
                let mut map_gap = false;
                for (bi, b) in self.bodies.iter().enumerate() {
                    if b.is_arrow {
                        has_arrows = true;
                    }
                    let is_map = b.grapple_target && !b.is_disc && !b.is_arrow;
                    if is_map {
                        match body_start_opt {
                            None => {
                                body_start_opt = Some(bi);
                                body_count = 1;
                            }
                            Some(start) if !map_gap && bi == start + body_count => {
                                body_count += 1;
                            }
                            Some(_) => map_gap = true,
                        }
                    }
                }
                let mut map_proxy_start = 0usize;
                let mut layout_ok = false;
                if let Some(body_start) = body_start_opt.filter(|_| !map_gap) {
                    while map_proxy_start < broadphase.proxies.len()
                        && broadphase.proxies[map_proxy_start].0 < body_start
                    {
                        map_proxy_start += 1;
                    }
                    let map_proxy_end = map_proxy_start + fixed.proxy_count;
                    layout_ok = !has_arrows && map_proxy_end == broadphase.proxies.len();
                    if layout_ok && !broadphase.flat {
                        let mut pi = map_proxy_start;
                        'validate: for ord in 0..body_count {
                            let bi = body_start + ord;
                            for (fi, f) in self.bodies[bi].fixtures.iter().enumerate() {
                                if f.no_physics {
                                    continue;
                                }
                                if pi >= broadphase.proxies.len()
                                    || broadphase.proxies[pi].0 != bi
                                    || broadphase.proxies[pi].1 != fi
                                {
                                    layout_ok = false;
                                    break 'validate;
                                }
                                pi += 1;
                            }
                        }
                        if pi != map_proxy_end {
                            layout_ok = false;
                        }
                    }
                }
                if !broadphase.flat {
                    broadphase.map_layout_cache = Some(MapLayoutCache {
                        proxy_count: broadphase.proxies.len(),
                        fixed_proxy_count: fixed.proxy_count,
                        body_start: body_start_opt,
                        map_gap,
                        map_proxy_start,
                        layout_ok,
                    });
                }
                (body_start_opt, map_gap, map_proxy_start, layout_ok)
            };
            if let Some(body_start) = body_start_opt.filter(|_| !map_gap) {
                if layout_ok {
                    handled = true;
                    let dedup_n = broadphase.proxies.len();
                    let dedup_gen = broadphase.begin_pair_dedup(dedup_n);
                    // Non-map proxies (discs) are queried normally, in order.
                    for qb in 0..map_proxy_start {
                        let leaf = broadphase.proxies[qb].2;
                        let fat = broadphase.tree.nodes[leaf].aabb;
                        scratch.pair_buffer.clear();
                        {
                            let pair_buffer = &mut scratch.pair_buffer;
                            broadphase_query(
                                broadphase.flat,
                                broadphase.proxies.len(),
                                &mut broadphase.tree,
                                &fat,
                                |found_pi| {
                                    if found_pi != qb {
                                        pair_buffer.push((qb, found_pi));
                                    }
                                },
                            );
                        }
                        let count = scratch.pair_buffer.len();
                        for idx in 0..count {
                            let pair = scratch.pair_buffer[idx];
                            if !broadphase.mark_pair(dedup_gen, pair.0, pair.1, dedup_n) {
                                continue;
                            }
                            self.process_detect_pair(
                                pair,
                                &broadphase.proxies,
                                &mut scratch.found_contacts,
                            );
                        }
                    }
                    // Map proxies use the cached candidate groups.
                    if broadphase.flat {
                        for &(q_local, start, end) in &fixed.groups {
                            let q_proxy = map_proxy_start + q_local;
                            let fat = broadphase.tree.nodes[q_proxy].aabb;
                            let group = &fixed.pairs[start..end];
                            // The reference dynamic-tree query visits higher-index
                            // map proxies first (right-first DFS); mirror that
                            // order so simultaneous contacts are solved in the
                            // same sequence.
                            for fp in group.iter().rev() {
                                let p_proxy = map_proxy_start + fp.p;
                                if broadphase.tree.nodes[p_proxy].aabb.overlap(&fat) {
                                    self.process_fixed_map_pair(
                                        fp,
                                        body_start,
                                        &mut scratch.found_contacts,
                                    );
                                }
                            }
                        }
                        self.map_fixed = Some(fixed);
                        self.finish_detect(&mut scratch);
                        self.broadphase = Some(broadphase);
                        self.scratch = Some(scratch);
                        return;
                    }
                    for &(q_local, start, end) in &fixed.groups {
                        let q_proxy = map_proxy_start + q_local;
                        let q_leaf = broadphase.proxies[q_proxy].2;
                        let fat = broadphase.tree.nodes[q_leaf].aabb;
                        let group = &fixed.pairs[start..end];
                        let mut overlap_count = 0usize;
                        let mut single = 0usize;
                        for (idx, fp) in group.iter().enumerate() {
                            let partner_leaf = broadphase.proxies[map_proxy_start + fp.p].2;
                            if broadphase.tree.nodes[partner_leaf].aabb.overlap(&fat) {
                                overlap_count += 1;
                                single = idx;
                                if overlap_count > 1 {
                                    break;
                                }
                            }
                        }
                        if overlap_count == 0 {
                            continue;
                        }
                        if overlap_count == 1 {
                            self.process_fixed_map_pair(
                                &group[single],
                                body_start,
                                &mut scratch.found_contacts,
                            );
                            continue;
                        }
                        scratch.pair_buffer.clear();
                        {
                            let pair_buffer = &mut scratch.pair_buffer;
                            broadphase_query(
                                broadphase.flat,
                                broadphase.proxies.len(),
                                &mut broadphase.tree,
                                &fat,
                                |found_pi| {
                                    if found_pi > q_proxy {
                                        let local = found_pi - map_proxy_start;
                                        if group.iter().any(|fp| fp.p == local) {
                                            pair_buffer.push((q_proxy, found_pi));
                                        }
                                    }
                                },
                            );
                        }
                        let count = scratch.pair_buffer.len();
                        for idx in 0..count {
                            let found = scratch.pair_buffer[idx].1;
                            let local = found - map_proxy_start;
                            if let Some(fp) = group.iter().find(|fp| fp.p == local) {
                                self.process_fixed_map_pair(
                                    fp,
                                    body_start,
                                    &mut scratch.found_contacts,
                                );
                            }
                        }
                    }
                }
            }
            self.map_fixed = Some(fixed);
            if handled {
                self.finish_detect(&mut scratch);
                self.broadphase = Some(broadphase);
                self.scratch = Some(scratch);
                return;
            }
        }
        // `b2DynamicTreeBroadPhase.UpdatePairs`: query every buffered proxy in
        // move-buffer order; each query appends (query, found) pairs in tree
        // traversal order.
        scratch.pair_buffer.clear();
        for qb in 0..broadphase.proxies.len() {
            let leaf = broadphase.proxies[qb].2;
            let fat = broadphase.tree.nodes[leaf].aabb;
            let pair_buffer = &mut scratch.pair_buffer;
            broadphase_query(
                broadphase.flat,
                broadphase.proxies.len(),
                &mut broadphase.tree,
                &fat,
                |found_pi| {
                    if found_pi != qb {
                        pair_buffer.push((qb, found_pi));
                    }
                },
            );
        }
        let count = scratch.pair_buffer.len();
        for idx in 0..count {
            let primary = scratch.pair_buffer[idx];
            self.process_detect_pair(primary, &broadphase.proxies, &mut scratch.found_contacts);
        }
        self.finish_detect(&mut scratch);
        self.broadphase = Some(broadphase);
        self.scratch = Some(scratch);
    }

    fn make_contact(
        &self,
        a: usize,
        b: usize,
        fa: usize,
        fb: usize,
        m: &Manifold,
    ) -> Option<Contact> {
        let ba = &self.bodies[a];
        let bb = &self.bodies[b];
        let friction = mix_friction(ba.fixtures[fa].friction, bb.fixtures[fb].friction);
        let restitution = mix_restitution(ba.fixtures[fa].restitution, bb.fixtures[fb].restitution);
        let death = ba.fixtures[fa].death || bb.fixtures[fb].death;
        self.make_contact_with(a, b, fa, fb, m, friction, restitution, death)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_contact_with(
        &self,
        a: usize,
        b: usize,
        fa: usize,
        fb: usize,
        m: &Manifold,
        friction: f64,
        restitution: f64,
        death: bool,
    ) -> Option<Contact> {
        let ba = &self.bodies[a];
        let bb = &self.bodies[b];
        let ra = fixture_radius(&ba.fixtures[fa]);
        let rb = fixture_radius(&bb.fixtures[fb]);
        let mut wpts = [V2::default(); 2];
        let (normal, count) =
            world_manifold(m, ba.pos, ba.trig, ra, bb.pos, bb.trig, rb, &mut wpts);
        if count == 0 {
            return None;
        }
        let tangent = V2::new(normal.y, -normal.x);
        let center_a = ba.world_center();
        let center_b = bb.world_center();
        let mut points: SmallVec<[SolverPoint; 2]> = SmallVec::new();
        for k in 0..m.points.len().min(2) {
            let p = wpts[k];
            let r_a = p - center_a;
            let r_b = p - center_b;
            // Match the JS evaluation order exactly (b2ContactSolver.Initialize):
            // rnA *= rnA happens before the multiplication by invI, and the
            // equalized terms are accumulated as two grouped sums.
            let mut rn_a = r_a.cross(normal);
            let mut rn_b = r_b.cross(normal);
            rn_a *= rn_a;
            rn_b *= rn_b;
            let kn = ba.inv_mass + bb.inv_mass + ba.inv_inertia * rn_a + bb.inv_inertia * rn_b;
            let normal_mass = 1.0 / kn;
            let mut ke = ba.mass * ba.inv_mass + bb.mass * bb.inv_mass;
            ke += ba.mass * ba.inv_inertia * rn_a + bb.mass * bb.inv_inertia * rn_b;
            let equalized_mass = 1.0 / ke;
            let mut rt_a = r_a.cross(tangent);
            let mut rt_b = r_b.cross(tangent);
            rt_a *= rt_a;
            rt_b *= rt_b;
            let kt = ba.inv_mass + bb.inv_mass + ba.inv_inertia * rt_a + bb.inv_inertia * rt_b;
            let tangent_mass = 1.0 / kt;
            let dv = V2::new(
                bb.vel.x - bb.ang_vel * r_b.y - ba.vel.x + ba.ang_vel * r_a.y,
                bb.vel.y + bb.ang_vel * r_b.x - ba.vel.y - ba.ang_vel * r_a.x,
            );
            let v_rel = normal.dot(dv);
            let mut velocity_bias = 0.0;
            if v_rel < -RESTITUTION_THRESHOLD {
                velocity_bias = -restitution * v_rel;
            }
            points.push(SolverPoint {
                r_a,
                r_b,
                normal_mass,
                equalized_mass,
                tangent_mass,
                velocity_bias,
                normal_impulse: m.points[k].normal_impulse,
                tangent_impulse: m.points[k].tangent_impulse,
                local_point: m.points[k].local_point,
                id: m.points[k].id,
            });
        }
        let mut k_mat = [[0.0; 2]; 2];
        let mut normal_mass_mat = [[0.0; 2]; 2];
        if points.len() == 2 {
            let rn1_a = points[0].r_a.cross(normal);
            let rn1_b = points[0].r_b.cross(normal);
            let rn2_a = points[1].r_a.cross(normal);
            let rn2_b = points[1].r_b.cross(normal);
            let inv_mass_a = ba.inv_mass;
            let inv_ia = ba.inv_inertia;
            let inv_mass_b = bb.inv_mass;
            let inv_ib = bb.inv_inertia;
            let k11 = inv_mass_a + inv_mass_b + inv_ia * rn1_a * rn1_a + inv_ib * rn1_b * rn1_b;
            let k22 = inv_mass_a + inv_mass_b + inv_ia * rn2_a * rn2_a + inv_ib * rn2_b * rn2_b;
            let k12 = inv_mass_a + inv_mass_b + inv_ia * rn1_a * rn2_a + inv_ib * rn1_b * rn2_b;
            if k11 * k11 < 100.0 * (k11 * k22 - k12 * k12) {
                k_mat = [[k11, k12], [k12, k22]];
                // Reference `b2Mat22.GetInverse`: reciprocal once, then
                // multiply each element (`det * d`, `-det * b`, ...).
                let det0 = k11 * k22 - k12 * k12;
                let det = if det0 != 0.0 { 1.0 / det0 } else { det0 };
                normal_mass_mat = [[det * k22, -det * k12], [-det * k12, det * k11]];
            } else {
                points.truncate(1);
            }
        }
        Some(Contact {
            a,
            b,
            fa,
            fb,
            kind: m.kind,
            local_normal: m.local_normal,
            local_point: m.local_point,
            radius: ra + rb,
            normal,
            friction,
            restitution,
            k: k_mat,
            normal_mass: normal_mass_mat,
            points,
            death_a: death,
            death_b: death,
        })
    }

    fn build_contact_infos_into(&self, out: &mut Vec<ContactInfo>) {
        for c in &self.solver_contacts {
            // V1Simulation callbacks consume only contact ids/death flags; the
            // normal/penetration fields are not part of the serialized state.
            out.push(ContactInfo {
                a: c.a,
                b: c.b,
                fa: c.fa,
                fb: c.fb,
                normal: V2::default(),
                penetration: 0.0,
                death_a: c.death_a,
                death_b: c.death_b,
            });
        }
    }

    /// Drop a contact from the solver (reference `SetEnabled(false)`).
    pub fn remove_contact(&mut self, a: usize, fa: usize, b: usize, fb: usize) -> bool {
        let key = Self::contact_key(a, fa, b, fb);
        let before = self.solver_contacts.len();
        self.solver_contacts
            .retain(|c| Self::contact_key(c.a, c.fa, c.b, c.fb) != key);
        self.solver_contacts.len() != before
    }

    fn finalize_contact_impulses(&mut self) {
        for ci in 0..self.solver_contacts.len() {
            let (a, fa, b, fb) = {
                let c = &self.solver_contacts[ci];
                (c.a, c.fa, c.b, c.fb)
            };
            let key = Self::contact_key(a, fa, b, fb);
            let Some(idx) = self.contact_record_index(key) else {
                continue;
            };
            let pts = &mut self.contact_records[idx].manifold;
            for p in &self.solver_contacts[ci].points {
                if let Some(mp) = pts.iter_mut().find(|q| q.id == p.id) {
                    mp.normal_impulse = p.normal_impulse;
                    mp.tangent_impulse = p.tangent_impulse;
                }
            }
        }
    }

    fn solve_contact_velocity(&mut self, ci: usize) {
        let c = &mut self.solver_contacts[ci];
        let (a, b) = (c.a, c.b);
        let normal = c.normal;
        let tangent = V2::new(normal.y, -normal.x);
        let friction = c.friction;
        let point_count = c.points.len();
        let inv_ma = self.bodies[a].inv_mass;
        let inv_ia = self.bodies[a].inv_inertia;
        let inv_mb = self.bodies[b].inv_mass;
        let inv_ib = self.bodies[b].inv_inertia;
        let mut va = self.bodies[a].vel;
        let mut wa = self.bodies[a].ang_vel;
        let mut vb = self.bodies[b].vel;
        let mut wb = self.bodies[b].ang_vel;

        for pj in c.points.iter_mut() {
            let r_a = pj.r_a;
            let r_b = pj.r_b;
            let tangent_mass = pj.tangent_mass;
            let dv = V2::new(
                vb.x - wb * r_b.y - va.x + wa * r_a.y,
                vb.y + wb * r_b.x - va.y - wa * r_a.x,
            );
            let vt = dv.dot(tangent);
            let lambda = tangent_mass * -vt;
            let max_friction = friction * pj.normal_impulse;
            let new_impulse = (pj.tangent_impulse + lambda).clamp(-max_friction, max_friction);
            let lambda = new_impulse - pj.tangent_impulse;
            pj.tangent_impulse = new_impulse;
            let p = tangent * lambda;
            va.x -= inv_ma * p.x;
            va.y -= inv_ma * p.y;
            wa -= inv_ia * (r_a.x * p.y - r_a.y * p.x);
            vb.x += inv_mb * p.x;
            vb.y += inv_mb * p.y;
            wb += inv_ib * (r_b.x * p.y - r_b.y * p.x);
        }

        if point_count == 1 {
            let p0 = &mut c.points[0];
            let r_a = p0.r_a;
            let r_b = p0.r_b;
            let dv = V2::new(
                vb.x - wb * r_b.y - va.x + wa * r_a.y,
                vb.y + wb * r_b.x - va.y - wa * r_a.x,
            );
            let vn = dv.dot(normal);
            let lambda = -p0.normal_mass * (vn - p0.velocity_bias);
            let old = p0.normal_impulse;
            let new_impulse = (old + lambda).max(0.0);
            let lambda = new_impulse - old;
            let p = normal * lambda;
            va.x -= inv_ma * p.x;
            va.y -= inv_ma * p.y;
            wa -= inv_ia * (r_a.x * p.y - r_a.y * p.x);
            vb.x += inv_mb * p.x;
            vb.y += inv_mb * p.y;
            wb += inv_ib * (r_b.x * p.y - r_b.y * p.x);
            p0.normal_impulse = new_impulse;
        } else {
            let k_mat = c.k;
            let nm = c.normal_mass;
            let a_x;
            let a_y;
            let cp1_r_a;
            let cp1_r_b;
            let cp2_r_a;
            let cp2_r_b;
            let cp1_velocity_bias;
            let cp2_velocity_bias;
            let cp1_normal_mass;
            let cp2_normal_mass;
            {
                let cp1 = &c.points[0];
                let cp2 = &c.points[1];
                a_x = cp1.normal_impulse;
                a_y = cp2.normal_impulse;
                cp1_r_a = cp1.r_a;
                cp1_r_b = cp1.r_b;
                cp2_r_a = cp2.r_a;
                cp2_r_b = cp2.r_b;
                cp1_velocity_bias = cp1.velocity_bias;
                cp2_velocity_bias = cp2.velocity_bias;
                cp1_normal_mass = cp1.normal_mass;
                cp2_normal_mass = cp2.normal_mass;
            }
            let dv1 = V2::new(
                vb.x - wb * cp1_r_b.y - va.x + wa * cp1_r_a.y,
                vb.y + wb * cp1_r_b.x - va.y - wa * cp1_r_a.x,
            );
            let dv2 = V2::new(
                vb.x - wb * cp2_r_b.y - va.x + wa * cp2_r_a.y,
                vb.y + wb * cp2_r_b.x - va.y - wa * cp2_r_a.x,
            );
            let vn1 = dv1.dot(normal);
            let vn2 = dv2.dot(normal);
            let mut b_x = vn1 - cp1_velocity_bias;
            let mut b_y = vn2 - cp2_velocity_bias;
            b_x -= k_mat[0][0] * a_x + k_mat[0][1] * a_y;
            b_y -= k_mat[1][0] * a_x + k_mat[1][1] * a_y;
            let mut x_x;
            let mut x_y;
            let mut apply_impulse = true;
            loop {
                x_x = -(nm[0][0] * b_x + nm[0][1] * b_y);
                x_y = -(nm[1][0] * b_x + nm[1][1] * b_y);
                if x_x >= 0.0 && x_y >= 0.0 {
                    break;
                }
                x_x = -cp1_normal_mass * b_x;
                x_y = 0.0;
                let vn2_ = k_mat[1][0] * x_x + b_y;
                if x_x >= 0.0 && vn2_ >= 0.0 {
                    break;
                }
                x_x = 0.0;
                x_y = -cp2_normal_mass * b_y;
                let vn1_ = k_mat[0][1] * x_y + b_x;
                if x_y >= 0.0 && vn1_ >= 0.0 {
                    break;
                }
                x_x = 0.0;
                x_y = 0.0;
                let vn1_2 = b_x;
                let vn2_2 = b_y;
                if vn1_2 >= 0.0 && vn2_2 >= 0.0 {
                    break;
                }
                // Reference breaks out without applying any impulse when
                // neither point can satisfy the complementarity condition.
                apply_impulse = false;
                break;
            }
            if apply_impulse {
                let d_x = x_x - a_x;
                let d_y = x_y - a_y;
                let p1 = normal * d_x;
                let p2 = normal * d_y;
                va.x -= inv_ma * (p1.x + p2.x);
                va.y -= inv_ma * (p1.y + p2.y);
                wa -= inv_ia
                    * (cp1_r_a.x * p1.y - cp1_r_a.y * p1.x + cp2_r_a.x * p2.y - cp2_r_a.y * p2.x);
                vb.x += inv_mb * (p1.x + p2.x);
                vb.y += inv_mb * (p1.y + p2.y);
                wb += inv_ib
                    * (cp1_r_b.x * p1.y - cp1_r_b.y * p1.x + cp2_r_b.x * p2.y - cp2_r_b.y * p2.x);
                c.points[0].normal_impulse = x_x;
                c.points[1].normal_impulse = x_y;
            }
        }
        self.bodies[a].vel = va;
        self.bodies[a].ang_vel = wa;
        self.bodies[b].vel = vb;
        self.bodies[b].ang_vel = wb;
    }

    fn solve_contact_position(&mut self, ci: usize, baumgarte: f64) -> f64 {
        let mut min_separation = 0.0f64;
        {
            let (a, b) = (self.solver_contacts[ci].a, self.solver_contacts[ci].b);
            let mass_a = self.bodies[a].mass;
            let inv_mass_a = mass_a * self.bodies[a].inv_mass;
            let inv_ia = mass_a * self.bodies[a].inv_inertia;
            let mass_b = self.bodies[b].mass;
            let inv_mass_b = mass_b * self.bodies[b].inv_mass;
            let inv_ib = mass_b * self.bodies[b].inv_inertia;
            let mut pts = [(V2::default(), 0.0); 2];
            let (normal, count, equalized_mass) = {
                let c = &self.solver_contacts[ci];
                let pa = &self.bodies[a];
                let pb = &self.bodies[b];
                let eq = [
                    c.points.first().map(|p| p.equalized_mass).unwrap_or(0.0),
                    c.points.get(1).map(|p| p.equalized_mass).unwrap_or(0.0),
                ];
                let (normal, count) = position_manifold(
                    c.kind,
                    c.local_normal,
                    c.local_point,
                    &c.points,
                    c.radius,
                    pa.pos,
                    pa.trig,
                    pb.pos,
                    pb.trig,
                    &mut pts,
                );
                (normal, count, eq)
            };
            for (j, (point, separation)) in pts[..count].iter().enumerate() {
                let center_a = self.bodies[a].world_center();
                let center_b = self.bodies[b].world_center();
                let r_a = *point - center_a;
                let r_b = *point - center_b;
                min_separation = min_separation.min(*separation);
                let c_val =
                    (baumgarte * (*separation + LINEAR_SLOP)).clamp(-MAX_LINEAR_CORRECTION, 0.0);
                let equalized = equalized_mass[j];
                let impulse = -equalized * c_val;
                let p = normal * impulse;
                if inv_mass_a != 0.0 || inv_ia != 0.0 {
                    let body_a = &mut self.bodies[a];
                    let aa = body_a.angle - inv_ia * (r_a.x * p.y - r_a.y * p.x);
                    body_a.sync_from_center(center_a - p * inv_mass_a, aa);
                }
                if inv_mass_b != 0.0 || inv_ib != 0.0 {
                    let body_b = &mut self.bodies[b];
                    let ab = body_b.angle + inv_ib * (r_b.x * p.y - r_b.y * p.x);
                    body_b.sync_from_center(center_b + p * inv_mass_b, ab);
                }
            }
        }
        min_separation
    }

    fn solve_joint_velocity(&mut self, jr: JointRef, dt: f64) {
        match jr {
            JointRef::Gear(idx) => {
                let j = self.gear_joints[idx];
                let (ai, bi) = (j.body_a, j.body_b);
                let mut v1 = self.bodies[ai].vel;
                let w1 = self.bodies[ai].ang_vel;
                let mut v2 = self.bodies[bi].vel;
                let w2 = self.bodies[bi].ang_vel;
                let cdot = j.j_lin_a.dot(v1) + j.j_ang_a * w1 + j.j_lin_b.dot(v2) + j.j_ang_b * w2;
                let impulse = -j.mass * cdot;
                let new_impulse = j.impulse + impulse;
                v1 += j.j_lin_a * (self.bodies[ai].inv_mass * impulse);
                let a1 = &mut self.bodies[ai];
                a1.vel = v1;
                a1.ang_vel += a1.inv_inertia * impulse * j.j_ang_a;
                v2 += j.j_lin_b * (self.bodies[bi].inv_mass * impulse);
                let b1 = &mut self.bodies[bi];
                b1.vel = v2;
                b1.ang_vel += b1.inv_inertia * impulse * j.j_ang_b;
                self.gear_joints[idx].impulse = new_impulse;
            }
            JointRef::Revolute(idx) => {
                let j = self.revolute_joints[idx];
                let (ai, bi) = (j.a, j.b);
                let mut v1 = self.bodies[ai].vel;
                let mut w1 = self.bodies[ai].ang_vel;
                let mut v2 = self.bodies[bi].vel;
                let mut w2 = self.bodies[bi].ang_vel;
                let m1 = self.bodies[ai].inv_mass;
                let m2 = self.bodies[bi].inv_mass;
                let i1 = self.bodies[ai].inv_inertia;
                let i2 = self.bodies[bi].inv_inertia;
                let mut motor_impulse = j.motor_impulse;
                if j.enable_motor && j.limit_state != LimitState::Equal {
                    let cdot = w2 - w1 - j.motor_speed;
                    let mut impulse = j.motor_mass * -cdot;
                    let old_impulse = motor_impulse;
                    let max_impulse = dt * j.max_motor_torque;
                    motor_impulse = (motor_impulse + impulse).clamp(-max_impulse, max_impulse);
                    impulse = motor_impulse - old_impulse;
                    w1 -= i1 * impulse;
                    w2 += i2 * impulse;
                }
                let r1 = self.bodies[ai]
                    .trig
                    .rot(j.local_a - self.bodies[ai].local_center);
                let r2 = self.bodies[bi]
                    .trig
                    .rot(j.local_b - self.bodies[bi].local_center);
                let mut impulse = j.impulse;
                if j.enable_limit && j.limit_state != LimitState::Inactive {
                    let cdot1x = v2.x - w2 * r2.y - v1.x + w1 * r1.y;
                    let cdot1y = v2.y + w2 * r2.x - v1.y - w1 * r1.x;
                    let cdot2 = w2 - w1;
                    let mut impulse3 = solve_mat33(j.mass, -cdot1x, -cdot1y, -cdot2);
                    match j.limit_state {
                        LimitState::Equal => {
                            for k in 0..3 {
                                impulse[k] += impulse3[k];
                            }
                        }
                        LimitState::AtLower => {
                            let new_impulse = impulse[2] + impulse3[2];
                            if new_impulse < 0.0 {
                                let (rx, ry) = solve_mat22(
                                    j.mass[0][0],
                                    j.mass[0][1],
                                    j.mass[1][0],
                                    j.mass[1][1],
                                    -cdot1x,
                                    -cdot1y,
                                );
                                impulse3 = [rx, ry, -impulse[2]];
                                impulse[0] += rx;
                                impulse[1] += ry;
                                impulse[2] = 0.0;
                            }
                        }
                        LimitState::AtUpper => {
                            let new_impulse = impulse[2] + impulse3[2];
                            if new_impulse > 0.0 {
                                let (rx, ry) = solve_mat22(
                                    j.mass[0][0],
                                    j.mass[0][1],
                                    j.mass[1][0],
                                    j.mass[1][1],
                                    -cdot1x,
                                    -cdot1y,
                                );
                                impulse3 = [rx, ry, -impulse[2]];
                                impulse[0] += rx;
                                impulse[1] += ry;
                                impulse[2] = 0.0;
                            }
                        }
                        LimitState::Inactive => {}
                    }
                    v1.x -= m1 * impulse3[0];
                    v1.y -= m1 * impulse3[1];
                    w1 -= i1 * (r1.x * impulse3[1] - r1.y * impulse3[0] + impulse3[2]);
                    v2.x += m2 * impulse3[0];
                    v2.y += m2 * impulse3[1];
                    w2 += i2 * (r2.x * impulse3[1] - r2.y * impulse3[0] + impulse3[2]);
                } else {
                    let cdotx = v2.x - w2 * r2.y - v1.x + w1 * r1.y;
                    let cdoty = v2.y + w2 * r2.x - v1.y - w1 * r1.x;
                    let (ix, iy) = solve_mat22(
                        j.mass[0][0],
                        j.mass[0][1],
                        j.mass[1][0],
                        j.mass[1][1],
                        -cdotx,
                        -cdoty,
                    );
                    impulse[0] += ix;
                    impulse[1] += iy;
                    v1.x -= m1 * ix;
                    v1.y -= m1 * iy;
                    w1 -= i1 * (r1.x * iy - r1.y * ix);
                    v2.x += m2 * ix;
                    v2.y += m2 * iy;
                    w2 += i2 * (r2.x * iy - r2.y * ix);
                }
                {
                    let b1 = &mut self.bodies[ai];
                    b1.vel = v1;
                    b1.ang_vel = w1;
                    let b2 = &mut self.bodies[bi];
                    b2.vel = v2;
                    b2.ang_vel = w2;
                }
                let rj = &mut self.revolute_joints[idx];
                rj.impulse = impulse;
                rj.motor_impulse = motor_impulse;
            }
            JointRef::Prismatic(idx) => {
                let (
                    ai,
                    bi,
                    axis,
                    perp,
                    a1,
                    a2,
                    s1,
                    s2,
                    motor_mass,
                    motor_speed,
                    max_motor_force,
                    enable_motor,
                    enable_limit,
                    limit_state,
                    k_mat,
                    mut impulse,
                    mut motor_impulse,
                ) = {
                    let j = &self.prismatic_joints[idx];
                    (
                        j.a,
                        j.b,
                        j.axis,
                        j.perp,
                        j.a1,
                        j.a2,
                        j.s1,
                        j.s2,
                        j.motor_mass,
                        j.motor_speed,
                        j.max_motor_force,
                        j.enable_motor,
                        j.enable_limit,
                        j.limit_state,
                        j.k,
                        j.impulse,
                        j.motor_impulse,
                    )
                };
                let mut v1 = self.bodies[ai].vel;
                let mut w1 = self.bodies[ai].ang_vel;
                let mut v2 = self.bodies[bi].vel;
                let mut w2 = self.bodies[bi].ang_vel;
                let m1 = self.bodies[ai].inv_mass;
                let m2 = self.bodies[bi].inv_mass;
                let i1 = self.bodies[ai].inv_inertia;
                let i2 = self.bodies[bi].inv_inertia;
                if enable_motor && limit_state != LimitState::Equal {
                    let cdot = axis.x * (v2.x - v1.x) + axis.y * (v2.y - v1.y) + a2 * w2 - a1 * w1;
                    let impulse = motor_mass * (motor_speed - cdot);
                    let old_impulse = motor_impulse;
                    let max_impulse = dt * max_motor_force;
                    motor_impulse = (motor_impulse + impulse).clamp(-max_impulse, max_impulse);
                    let delta = motor_impulse - old_impulse;
                    let px = delta * axis.x;
                    let py = delta * axis.y;
                    let l1 = delta * a1;
                    let l2 = delta * a2;
                    v1.x -= m1 * px;
                    v1.y -= m1 * py;
                    w1 -= i1 * l1;
                    v2.x += m2 * px;
                    v2.y += m2 * py;
                    w2 += i2 * l2;
                }
                let cdot1x = perp.x * (v2.x - v1.x) + perp.y * (v2.y - v1.y) + s2 * w2 - s1 * w1;
                let cdot1y = w2 - w1;
                if enable_limit && limit_state != LimitState::Inactive {
                    let cdot2 = axis.x * (v2.x - v1.x) + axis.y * (v2.y - v1.y) + a2 * w2 - a1 * w1;
                    let f1 = impulse;
                    let df = solve_mat33(k_mat, -cdot1x, -cdot1y, -cdot2);
                    for k in 0..3 {
                        impulse[k] += df[k];
                    }
                    if limit_state == LimitState::AtLower {
                        impulse[2] = impulse[2].max(0.0);
                    } else if limit_state == LimitState::AtUpper {
                        impulse[2] = impulse[2].min(0.0);
                    }
                    let bx = -cdot1x - (impulse[2] - f1[2]) * k_mat[0][2];
                    let by = -cdot1y - (impulse[2] - f1[2]) * k_mat[1][2];
                    let (mut fx, mut fy) =
                        solve_mat22(k_mat[0][0], k_mat[0][1], k_mat[1][0], k_mat[1][1], bx, by);
                    fx += f1[0];
                    fy += f1[1];
                    impulse[0] = fx;
                    impulse[1] = fy;
                    let dfx = impulse[0] - f1[0];
                    let dfy = impulse[1] - f1[1];
                    let dfz = impulse[2] - f1[2];
                    let px = dfx * perp.x + dfz * axis.x;
                    let py = dfx * perp.y + dfz * axis.y;
                    let l1 = dfx * s1 + dfy + dfz * a1;
                    let l2 = dfx * s2 + dfy + dfz * a2;
                    v1.x -= m1 * px;
                    v1.y -= m1 * py;
                    w1 -= i1 * l1;
                    v2.x += m2 * px;
                    v2.y += m2 * py;
                    w2 += i2 * l2;
                } else {
                    let (dfx, dfy) = solve_mat22(
                        k_mat[0][0],
                        k_mat[0][1],
                        k_mat[1][0],
                        k_mat[1][1],
                        -cdot1x,
                        -cdot1y,
                    );
                    impulse[0] += dfx;
                    impulse[1] += dfy;
                    let px = dfx * perp.x;
                    let py = dfx * perp.y;
                    let l1 = dfx * s1 + dfy;
                    let l2 = dfx * s2 + dfy;
                    v1.x -= m1 * px;
                    v1.y -= m1 * py;
                    w1 -= i1 * l1;
                    v2.x += m2 * px;
                    v2.y += m2 * py;
                    w2 += i2 * l2;
                }
                {
                    let b1 = &mut self.bodies[ai];
                    b1.vel = v1;
                    b1.ang_vel = w1;
                    let b2 = &mut self.bodies[bi];
                    b2.vel = v2;
                    b2.ang_vel = w2;
                }
                let rj = &mut self.prismatic_joints[idx];
                rj.impulse = impulse;
                rj.motor_impulse = motor_impulse;
            }
            JointRef::Distance(idx) => {
                let (ai, ab, r1, r2, u, mass, gamma, bias, old_impulse) = {
                    let j = &self.distance_joints[idx];
                    (
                        j.a, j.b, j.r_a, j.r_b, j.u, j.mass, j.gamma, j.bias, j.impulse,
                    )
                };
                let v1 = self.bodies[ai].vel + V2::cross_sv(self.bodies[ai].ang_vel, r1);
                let v2 = match ab {
                    Some(b) => self.bodies[b].vel + V2::cross_sv(self.bodies[b].ang_vel, r2),
                    None => V2::default(),
                };
                let cdot = u.dot(v2 - v1);
                let impulse = -mass * (cdot + bias + gamma * old_impulse);
                let new_impulse = old_impulse + impulse;
                self.distance_joints[idx].impulse = new_impulse;
                let p = u * impulse;
                if self.bodies[ai].kind == BodyKind::Dynamic {
                    let b = &mut self.bodies[ai];
                    b.vel -= p * b.inv_mass;
                    b.ang_vel -= r1.cross(p) * b.inv_inertia;
                }
                if let Some(bi) = ab {
                    if self.bodies[bi].kind == BodyKind::Dynamic {
                        let b = &mut self.bodies[bi];
                        b.vel += p * b.inv_mass;
                        b.ang_vel += r2.cross(p) * b.inv_inertia;
                    }
                }
            }
        }
    }

    fn solve_joint_position(&mut self, jr: JointRef) -> bool {
        match jr {
            JointRef::Gear(idx) => {
                let j = self.gear_joints[idx];
                let c1 = self.gear_coord_inverse(j.joint1);
                let c2 = self.gear_coord_inverse(j.joint2);
                let c = j.constant - (c1 + j.ratio * c2);
                let impulse = -j.mass * c;
                let (ai, bi) = (j.body_a, j.body_b);
                {
                    let b = &mut self.bodies[ai];
                    let cc = b.world_center();
                    let aa = b.angle + b.inv_inertia * impulse * j.j_ang_a;
                    b.sync_from_center(cc + j.j_lin_a * (b.inv_mass * impulse), aa);
                }
                {
                    let b = &mut self.bodies[bi];
                    let cc = b.world_center();
                    let aa = b.angle + b.inv_inertia * impulse * j.j_ang_b;
                    b.sync_from_center(cc + j.j_lin_b * (b.inv_mass * impulse), aa);
                }
                true
            }
            JointRef::Revolute(idx) => {
                let j = self.revolute_joints[idx];
                let (ai, bi) = (j.a, j.b);
                let mut angular_error = 0.0f64;
                if j.enable_limit && j.limit_state != LimitState::Inactive {
                    let angle = self.bodies[bi].angle - self.bodies[ai].angle - j.reference_angle;
                    let mut c = 0.0f64;
                    if j.limit_state == LimitState::Equal {
                        c = (angle - j.lower_angle)
                            .clamp(-MAX_ANGULAR_CORRECTION, MAX_ANGULAR_CORRECTION);
                        angular_error = c.abs();
                    } else if j.limit_state == LimitState::AtLower {
                        c = angle - j.lower_angle;
                        angular_error = -c;
                        c = (c + ANGULAR_SLOP).clamp(-MAX_ANGULAR_CORRECTION, 0.0);
                    } else if j.limit_state == LimitState::AtUpper {
                        c = angle - j.upper_angle;
                        angular_error = c;
                        c = (c - ANGULAR_SLOP).clamp(0.0, MAX_ANGULAR_CORRECTION);
                    }
                    let limit_impulse = -j.motor_mass * c;
                    let ai_angle =
                        self.bodies[ai].angle - self.bodies[ai].inv_inertia * limit_impulse;
                    self.bodies[ai].set_angle(ai_angle);
                    let bi_angle =
                        self.bodies[bi].angle + self.bodies[bi].inv_inertia * limit_impulse;
                    self.bodies[bi].set_angle(bi_angle);
                }
                let r1 = self.bodies[ai]
                    .trig
                    .rot(j.local_a - self.bodies[ai].local_center);
                let r2 = self.bodies[bi]
                    .trig
                    .rot(j.local_b - self.bodies[bi].local_center);
                let center_a = self.bodies[ai].world_center();
                let center_b = self.bodies[bi].world_center();
                let mut cx = center_b.x + r2.x - center_a.x - r1.x;
                let mut cy = center_b.y + r2.y - center_a.y - r1.y;
                let clen_sq = cx * cx + cy * cy;
                let clen = clen_sq.sqrt();
                let position_error = clen;
                let inv_mass1 = self.bodies[ai].inv_mass;
                let inv_mass2 = self.bodies[bi].inv_mass;
                let inv_i1 = self.bodies[ai].inv_inertia;
                let inv_i2 = self.bodies[bi].inv_inertia;
                let allowed = 10.0 * LINEAR_SLOP;
                if clen_sq > allowed * allowed {
                    let k = inv_mass1 + inv_mass2;
                    let m = if k > 0.0 { 1.0 / k } else { 0.0 };
                    let impulse_x = m * -cx;
                    let impulse_y = m * -cy;
                    let k_beta = 0.5;
                    {
                        let b = &mut self.bodies[ai];
                        let cc = b.world_center();
                        b.sync_from_center(
                            V2::new(
                                cc.x - k_beta * inv_mass1 * impulse_x,
                                cc.y - k_beta * inv_mass1 * impulse_y,
                            ),
                            b.angle,
                        );
                    }
                    {
                        let b = &mut self.bodies[bi];
                        let cc = b.world_center();
                        b.sync_from_center(
                            V2::new(
                                cc.x + k_beta * inv_mass2 * impulse_x,
                                cc.y + k_beta * inv_mass2 * impulse_y,
                            ),
                            b.angle,
                        );
                    }
                    let ca = self.bodies[ai].world_center();
                    let cb = self.bodies[bi].world_center();
                    cx = cb.x + r2.x - ca.x - r1.x;
                    cy = cb.y + r2.y - ca.y - r1.y;
                }
                let k11 = inv_mass1 + inv_mass2 + inv_i1 * r1.y * r1.y + inv_i2 * r2.y * r2.y;
                let k12 = -inv_i1 * r1.x * r1.y - inv_i2 * r2.x * r2.y;
                let k22 = inv_mass1 + inv_mass2 + inv_i1 * r1.x * r1.x + inv_i2 * r2.x * r2.x;
                let (impulse_x, impulse_y) = solve_mat22(k11, k12, k12, k22, -cx, -cy);
                {
                    let b = &mut self.bodies[ai];
                    let cc = b.world_center();
                    let aa = b.angle - inv_i1 * (r1.x * impulse_y - r1.y * impulse_x);
                    b.sync_from_center(
                        V2::new(cc.x - inv_mass1 * impulse_x, cc.y - inv_mass1 * impulse_y),
                        aa,
                    );
                }
                {
                    let b = &mut self.bodies[bi];
                    let cc = b.world_center();
                    let aa = b.angle + inv_i2 * (r2.x * impulse_y - r2.y * impulse_x);
                    b.sync_from_center(
                        V2::new(cc.x + inv_mass2 * impulse_x, cc.y + inv_mass2 * impulse_y),
                        aa,
                    );
                }
                position_error <= LINEAR_SLOP && angular_error <= ANGULAR_SLOP
            }
            JointRef::Prismatic(idx) => {
                let j = self.prismatic_joints[idx];
                let (ai, bi) = (j.a, j.b);
                let mut linear_error = 0.0f64;
                let angular_error;
                let mut active = false;
                let mut c2 = 0.0f64;
                let trig_a = self.bodies[ai].trig;
                let trig_b = self.bodies[bi].trig;
                let angle_a = self.bodies[ai].angle;
                let angle_b = self.bodies[bi].angle;
                let r1 = trig_a.rot(j.local_anchor_a - self.bodies[ai].local_center);
                let r2 = trig_b.rot(j.local_anchor_b - self.bodies[bi].local_center);
                let center_a = self.bodies[ai].world_center();
                let center_b = self.bodies[bi].world_center();
                // JS: c2.x + r2X - c1.x - r1X (left to right)
                let d = V2::new(
                    center_b.x + r2.x - center_a.x - r1.x,
                    center_b.y + r2.y - center_a.y - r1.y,
                );
                let axis = trig_a.rot(j.local_axis_a);
                let mut a1 = j.a1;
                let mut a2 = j.a2;
                if j.enable_limit {
                    a1 = (d.x + r1.x) * axis.y - (d.y + r1.y) * axis.x;
                    a2 = r2.x * axis.y - r2.y * axis.x;
                    let translation = axis.dot(d);
                    if (j.upper_translation - j.lower_translation).abs() < 2.0 * LINEAR_SLOP {
                        c2 = translation.clamp(-MAX_LINEAR_CORRECTION, MAX_LINEAR_CORRECTION);
                        linear_error = translation.abs();
                        active = true;
                    } else if translation <= j.lower_translation {
                        c2 = (translation - j.lower_translation + LINEAR_SLOP)
                            .clamp(-MAX_LINEAR_CORRECTION, 0.0);
                        linear_error = j.lower_translation - translation;
                        active = true;
                    } else if translation >= j.upper_translation {
                        c2 = (translation - j.upper_translation + LINEAR_SLOP)
                            .clamp(0.0, MAX_LINEAR_CORRECTION);
                        linear_error = translation - j.upper_translation;
                        active = true;
                    }
                }
                let local_y_axis = V2::new(-j.local_axis_a.y, j.local_axis_a.x);
                let perp = trig_a.rot(local_y_axis);
                let s1 = (d.x + r1.x) * perp.y - (d.y + r1.y) * perp.x;
                let s2 = r2.x * perp.y - r2.y * perp.x;
                let c1x = perp.dot(d);
                let c1y = angle_b - angle_a - j.reference_angle;
                linear_error = linear_error.max(c1x.abs());
                angular_error = c1y.abs();
                let m1 = self.bodies[ai].inv_mass;
                let m2 = self.bodies[bi].inv_mass;
                let i1 = self.bodies[ai].inv_inertia;
                let i2 = self.bodies[bi].inv_inertia;
                let impulse;
                if active {
                    let k11 = m1 + m2 + i1 * s1 * s1 + i2 * s2 * s2;
                    let k12 = i1 * s1 + i2 * s2;
                    let k13 = i1 * s1 * a1 + i2 * s2 * a2;
                    let k22 = i1 + i2;
                    let k23 = i1 * a1 + i2 * a2;
                    let k33 = m1 + m2 + i1 * a1 * a1 + i2 * a2 * a2;
                    let k = [[k11, k12, k13], [k12, k22, k23], [k13, k23, k33]];
                    impulse = solve_mat33(k, -c1x, -c1y, -c2);
                } else {
                    let k11 = m1 + m2 + i1 * s1 * s1 + i2 * s2 * s2;
                    let k12 = i1 * s1 + i2 * s2;
                    let k22 = i1 + i2;
                    let (fx, fy) = solve_mat22(k11, k12, k12, k22, -c1x, -c1y);
                    impulse = [fx, fy, 0.0];
                }
                let px = impulse[0] * perp.x + impulse[2] * axis.x;
                let py = impulse[0] * perp.y + impulse[2] * axis.y;
                let l1 = impulse[0] * s1 + impulse[1] + impulse[2] * a1;
                let l2 = impulse[0] * s2 + impulse[1] + impulse[2] * a2;
                if m1 != 0.0 || i1 != 0.0 {
                    let b = &mut self.bodies[ai];
                    let aa = angle_a - i1 * l1;
                    b.sync_from_center(V2::new(center_a.x - m1 * px, center_a.y - m1 * py), aa);
                }
                if m2 != 0.0 || i2 != 0.0 {
                    let b = &mut self.bodies[bi];
                    let aa = angle_b + i2 * l2;
                    b.sync_from_center(V2::new(center_b.x + m2 * px, center_b.y + m2 * py), aa);
                }
                linear_error <= LINEAR_SLOP && angular_error <= ANGULAR_SLOP
            }
            JointRef::Distance(idx) => {
                let j = self.distance_joints[idx];
                if j.frequency_hz > 0.0 {
                    return true;
                }
                let ai = j.a;
                let ab = j.b;
                let r1 = self.bodies[ai]
                    .trig
                    .rot(j.local_a - self.bodies[ai].local_center);
                let (center_b, r2, ib, iib) = match ab {
                    Some(b) => {
                        let bb = &self.bodies[b];
                        let r2 = bb.trig.rot(j.local_b - bb.local_center);
                        (bb.world_center(), r2, bb.inv_mass, bb.inv_inertia)
                    }
                    None => (j.local_b, V2::default(), 0.0, 0.0),
                };
                let center_a = self.bodies[ai].world_center();
                let delta = (center_b + r2) - (center_a + r1);
                let dist = delta.len();
                if dist == 0.0 {
                    return true;
                }
                let u = delta / dist;
                let ia = self.bodies[ai].inv_mass;
                let iia = self.bodies[ai].inv_inertia;
                let cr1 = r1.cross(u);
                let cr2 = r2.cross(u);
                let inv_mass = ia + iia * cr1 * cr1 + ib + iib * cr2 * cr2;
                if inv_mass <= 0.0 {
                    return true;
                }
                let c = (dist - j.length).clamp(-MAX_LINEAR_CORRECTION, MAX_LINEAR_CORRECTION);
                let impulse = -j.mass * c;
                let p = u * impulse;
                if self.bodies[ai].kind == BodyKind::Dynamic {
                    let b = &mut self.bodies[ai];
                    let cc = b.world_center();
                    let aa = b.angle - iia * (r1.x * p.y - r1.y * p.x);
                    b.sync_from_center(V2::new(cc.x - ia * p.x, cc.y - ia * p.y), aa);
                }
                if let Some(bi) = ab {
                    if ib != 0.0 || iib != 0.0 {
                        let b = &mut self.bodies[bi];
                        let cc = b.world_center();
                        let aa = b.angle + iib * (r2.x * p.y - r2.y * p.x);
                        b.sync_from_center(V2::new(cc.x + ib * p.x, cc.y + ib * p.y), aa);
                    }
                }
                c.abs() < LINEAR_SLOP
            }
        }
    }
    /// Rebuild a solver contact from a stored manifold against the bodies'
    /// current transforms, mirroring `b2ContactSolver.Initialize`.
    fn rebuild_contact(&self, base: &Contact) -> Option<Contact> {
        let manifold = Manifold {
            kind: base.kind,
            local_normal: base.local_normal,
            local_point: base.local_point,
            points: base
                .points
                .iter()
                .map(|p| ManifoldPoint {
                    local_point: p.local_point,
                    normal_impulse: p.normal_impulse,
                    tangent_impulse: p.tangent_impulse,
                    id: p.id,
                })
                .collect(),
        };
        self.make_contact(base.a, base.b, base.fa, base.fb, &manifold)
    }

    fn solve_toi(&mut self, dt: f64) {
        let n = self.bodies.len();
        if n == 0 {
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch).expect("scratch");
        let mut saved_contacts = std::mem::take(&mut scratch.saved_contacts);
        std::mem::swap(&mut saved_contacts, &mut self.solver_contacts);
        scratch.live_contacts.clear();
        // Reset per-contact TOI state for this step. Touching contacts stay in
        // the world contact list across TOI loops; later loops' islands can
        // include contacts solved/updated earlier.
        for r in &mut self.contact_records {
            r.touching = false;
            r.live = None;
            r.toi_cache = None;
        }
        // Reference `b2Contact.e_touchingFlag`: contacts already touching at
        // `Collide` (and any made touching by an earlier TOI `Update`) do not
        // fire BeginContact again.
        for (saved_idx, c) in saved_contacts.iter().enumerate() {
            let key = Self::contact_key(c.a, c.fa, c.b, c.fb);
            if let Some(idx) = self.contact_record_index(key) {
                let r = &mut self.contact_records[idx];
                r.touching = true;
                r.live = Some(LiveContact::Saved(saved_idx));
            }
        }
        // Reference `b2World.Solve` end: `SynchronizeFixtures` for every awake
        // non-static body (newest body first, newest fixture first), then
        // `FindNewContacts` creates the contacts visible to `SolveTOI`.
        let mut bp = std::mem::take(&mut self.broadphase).expect("broadphase");
        if self.auto_joint_gameplay || bp.proxies.is_empty() {
            bp.rebuild(self);
        }
        for bi in (0..self.bodies.len()).rev() {
            bp.synchronize_body(self, bi);
        }
        bp.find_new_contacts(self, &mut scratch.pairs);
        for _loop in 0..100 {
            // Reference walks `m_contactList` (newest contact first) and tests
            // every contact descriptor. The scan order matters: each
            // uncached `ComputeTOI` may call `sweep.Advance(t0)` on one body,
            // which mutates that body's sweep start for later contacts.
            let mut min_toi = 1.0f64;
            let mut best: Option<(usize, usize, usize, usize, usize)> = None;
            for ridx in (0..self.contact_records.len()).rev() {
                let (oa, ofa, ob, ofb) = self.contact_records[ridx].orient;
                let ba = &self.bodies[oa];
                let bb = &self.bodies[ob];
                let a_dyn = ba.kind == BodyKind::Dynamic;
                let b_dyn = bb.kind == BodyKind::Dynamic;
                // Reference: skip when neither body is an awake dynamic body.
                if !a_dyn && !b_dyn {
                    continue;
                }
                // `b2Contact::IsEnabled` (game contact rules).
                if !self.fixture_pair_allowed(oa, &ba.fixtures[ofa], ob, &bb.fixtures[ofb]) {
                    continue;
                }
                // `b2Contact::IsContinuous`.
                if a_dyn && b_dyn && !ba.bullet && !bb.bullet {
                    continue;
                }
                let toi = if let Some(cached) = self.contact_records[ridx].toi_cache {
                    cached
                } else {
                    let t0 = if ba.sweep_t0 < bb.sweep_t0 {
                        let t0 = bb.sweep_t0;
                        self.sweep_advance(oa, t0);
                        t0
                    } else if bb.sweep_t0 < ba.sweep_t0 {
                        let t0 = ba.sweep_t0;
                        self.sweep_advance(ob, t0);
                        t0
                    } else {
                        ba.sweep_t0
                    };
                    let val = if self.fast_toi_swept_reject(oa, ofa, ob, ofb) {
                        1.0
                    } else {
                        let raw = compute_toi_pair(&self.bodies[oa], ofa, &self.bodies[ob], ofb);
                        let mut val = raw;
                        if raw > 0.0 && raw < 1.0 {
                            val = (1.0 - raw) * t0 + raw;
                            if val > 1.0 {
                                val = 1.0;
                            }
                        }
                        val
                    };
                    self.contact_records[ridx].toi_cache = Some(val);
                    val
                };
                if toi > JS_MIN_VALUE && toi < min_toi {
                    min_toi = toi;
                    best = Some((oa, ofa, ob, ofb, ridx));
                }
            }
            let Some((ci, cfa, cj, cfb, ridx)) = best else {
                break;
            };
            if 1.0 - 100.0 * JS_MIN_VALUE < min_toi {
                break;
            }

            if !self.solve_toi_event(
                dt,
                ci,
                cfa,
                cj,
                cfb,
                ridx,
                min_toi,
                &mut scratch,
                &saved_contacts,
            ) {
                continue;
            }
            for &bi in &scratch.dynamic_island {
                bp.synchronize_body(self, bi);
            }
            bp.find_new_contacts(self, &mut scratch.pairs);
        }
        std::mem::swap(&mut saved_contacts, &mut self.solver_contacts);
        scratch.saved_contacts = saved_contacts;
        self.broadphase = Some(bp);
        self.scratch = Some(scratch);
    }

    /// Conservative swept-distance rejection for a TOI candidate pair. The
    /// WDB dynamic bodies are centered circles, so for circle/box and
    /// circle/circle pairs the swept path can be tested directly (exact for a
    /// linear sweep against a static box or another linear circle). Returns
    /// true when the pair cannot produce a TOI in the remaining sweep.
    fn fast_toi_swept_reject(&self, oa: usize, ofa: usize, ob: usize, ofb: usize) -> bool {
        fn segment_hits_aabb(p0: V2, p1: V2, lo: V2, hi: V2) -> bool {
            let d = p1 - p0;
            let mut tmin = 0.0f64;
            let mut tmax = 1.0f64;
            for (start, delta, min, max) in [(p0.x, d.x, lo.x, hi.x), (p0.y, d.y, lo.y, hi.y)] {
                if delta == 0.0 {
                    if start < min || start > max {
                        return false;
                    }
                } else {
                    let mut t1 = (min - start) / delta;
                    let mut t2 = (max - start) / delta;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                    }
                    if t1 > tmin {
                        tmin = t1;
                    }
                    if t2 < tmax {
                        tmax = t2;
                    }
                    if tmin > tmax {
                        return false;
                    }
                }
            }
            true
        }
        let is_centered_circle = |bi: usize, fi: usize| -> Option<f64> {
            let b = &self.bodies[bi];
            if b.kind != BodyKind::Dynamic || b.local_center.x != 0.0 || b.local_center.y != 0.0 {
                return None;
            }
            match b.fixtures[fi].shape.as_ref() {
                LocalShape::Circle { c, r } if c.x == 0.0 && c.y == 0.0 => Some(*r),
                _ => None,
            }
        };
        let (ci, _cfi, oi, ofi, radius) = if let Some(r) = is_centered_circle(oa, ofa) {
            (oa, ofa, ob, ofb, r)
        } else if let Some(r) = is_centered_circle(ob, ofb) {
            (ob, ofb, oa, ofa, r)
        } else {
            return false;
        };
        let p0 = self.bodies[ci].sweep_pos0;
        let p1 = self.bodies[ci].sweep_end;
        let other = &self.bodies[oi];
        let other_fixture = &other.fixtures[ofi];
        match other_fixture.shape.as_ref() {
            LocalShape::Circle { c, r: other_r } => {
                let (q0, q1) = if other.kind == BodyKind::Static {
                    let center = other.pos + other.trig.rot(*c);
                    (center, center)
                } else if other.local_center.x == 0.0
                    && other.local_center.y == 0.0
                    && c.x == 0.0
                    && c.y == 0.0
                {
                    (other.sweep_pos0, other.sweep_end)
                } else {
                    return false;
                };
                let r = radius + *other_r;
                let start = p0 - q0;
                let d = (p1 - q1) - start;
                let dd = d.len_sq();
                let t = if dd > 0.0 {
                    (-start.dot(d) / dd).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = start + d * t;
                closest.len_sq() > r * r
            }
            LocalShape::Box { c, half, poly, .. } => {
                if poly.normals.len() < 2 {
                    return false;
                }
                let (origin0, origin1, margin) = if other.kind == BodyKind::Static {
                    (other.pos, other.pos, 0.0)
                } else {
                    let offset = other.trig.rot(other.local_center);
                    let origin0 = other.sweep_pos0 - offset;
                    let origin1 = other.sweep_end - offset;
                    if other.angle.to_bits() == other.sweep_angle0.to_bits()
                        && other.angle.to_bits() == other.sweep_end_angle.to_bits()
                    {
                        (origin0, origin1, 0.0)
                    } else {
                        // The box orientation is treated as fixed at `other.trig`.
                        // Over the sweep, a local axis can rotate by at most
                        // `delta` radians, changing a projection of a relative
                        // vector by at most `delta * |relative|`. Inflate the box
                        // by that bound (plus a small roundoff cushion) so a
                        // miss remains a proof of no impact for the rotating box.
                        let delta = (other.sweep_angle0 - other.angle)
                            .abs()
                            .max((other.sweep_end_angle - other.angle).abs());
                        let r0 = (p0 - other.sweep_pos0).len();
                        let r1 = (p1 - other.sweep_end).len();
                        let margin = r0.max(r1) * delta * 1.01 + 1e-9;
                        (origin0, origin1, margin)
                    }
                };
                let local = |p: V2, origin: V2| -> V2 {
                    let q = other.trig.rot_neg(p - origin) - *c;
                    V2::new(q.dot(poly.normals[0]), q.dot(poly.normals[1]))
                };
                let a0 = local(p0, origin0);
                let a1 = local(p1, origin1);
                let radius = radius + POLY_RADIUS + margin;
                let lo = V2::new(-half.x - radius, -half.y - radius);
                let hi = V2::new(half.x + radius, half.y + radius);
                !segment_hits_aabb(a0, a1, lo, hi)
            }
            _ => {
                if other.kind != BodyKind::Static {
                    return false;
                }
                let (mut lo, mut hi) = match other_fixture.static_aabb {
                    Some(aabb) => aabb,
                    None => other_fixture.shape.aabb_with_trig(
                        other.pos,
                        other.angle,
                        other.trig.cos,
                        other.trig.sin,
                    ),
                };
                lo -= V2::new(radius, radius);
                hi += V2::new(radius, radius);
                !segment_hits_aabb(p0, p1, lo, hi)
            }
        }
    }

    /// Fast-engine continuous collision for the WDB map in teams-enabled
    /// grapple mode. Dynamic bodies are the player discs, the deathball and
    /// the floor bodies. Non-dynamic contacts are skipped, and the swept
    /// distance prune avoids full GJK TOI queries for unreachable pairs.
    fn solve_fast_toi(&mut self, dt: f64) {
        if !self
            .bodies
            .iter()
            .any(|b| b.kind == BodyKind::Dynamic && !b.is_arrow)
        {
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch).expect("scratch");
        let mut saved_contacts = std::mem::take(&mut scratch.saved_contacts);
        std::mem::swap(&mut saved_contacts, &mut self.solver_contacts);
        scratch.live_contacts.clear();
        for r in &mut self.contact_records {
            r.touching = false;
            r.live = None;
            r.toi_cache = None;
        }
        for (saved_idx, c) in saved_contacts.iter().enumerate() {
            let key = Self::contact_key(c.a, c.fa, c.b, c.fb);
            if let Some(idx) = self.contact_record_index(key) {
                let r = &mut self.contact_records[idx];
                r.touching = true;
                r.live = Some(LiveContact::Saved(saved_idx));
            }
        }
        let mut bp = std::mem::take(&mut self.broadphase).expect("broadphase");
        if self.auto_joint_gameplay || bp.proxies.is_empty() {
            bp.rebuild(self);
        }
        for bi in (0..self.bodies.len()).rev() {
            bp.synchronize_body(self, bi);
        }
        bp.find_new_contacts(self, &mut scratch.pairs);
        for _loop in 0..100 {
            let mut min_toi = 1.0f64;
            let mut best: Option<(usize, usize, usize, usize, usize)> = None;
            for ridx in (0..self.contact_records.len()).rev() {
                let (oa, ofa, ob, ofb) = self.contact_records[ridx].orient;
                let ba = &self.bodies[oa];
                let bb = &self.bodies[ob];
                let a_dyn = ba.kind == BodyKind::Dynamic;
                let b_dyn = bb.kind == BodyKind::Dynamic;
                if !a_dyn && !b_dyn {
                    continue;
                }
                if !self.fixture_pair_allowed(oa, &ba.fixtures[ofa], ob, &bb.fixtures[ofb]) {
                    continue;
                }
                if a_dyn && b_dyn && !ba.bullet && !bb.bullet {
                    continue;
                }
                let toi = if let Some(cached) = self.contact_records[ridx].toi_cache {
                    cached
                } else {
                    if self.fast_toi_swept_reject(oa, ofa, ob, ofb) {
                        self.contact_records[ridx].toi_cache = Some(1.0);
                        continue;
                    }
                    let t0 = if ba.sweep_t0 < bb.sweep_t0 {
                        let t0 = bb.sweep_t0;
                        self.sweep_advance(oa, t0);
                        t0
                    } else if bb.sweep_t0 < ba.sweep_t0 {
                        let t0 = ba.sweep_t0;
                        self.sweep_advance(ob, t0);
                        t0
                    } else {
                        ba.sweep_t0
                    };
                    let raw = compute_toi_pair_fast(&self.bodies[oa], ofa, &self.bodies[ob], ofb);
                    let mut val = raw;
                    if raw > 0.0 && raw < 1.0 {
                        val = (1.0 - raw) * t0 + raw;
                        if val > 1.0 {
                            val = 1.0;
                        }
                    }
                    self.contact_records[ridx].toi_cache = Some(val);
                    val
                };
                if toi > JS_MIN_VALUE && toi < min_toi {
                    min_toi = toi;
                    best = Some((oa, ofa, ob, ofb, ridx));
                }
            }
            let Some((ci, cfa, cj, cfb, ridx)) = best else {
                break;
            };
            if 1.0 - 100.0 * JS_MIN_VALUE < min_toi {
                break;
            }
            if self.solve_toi_event(
                dt,
                ci,
                cfa,
                cj,
                cfb,
                ridx,
                min_toi,
                &mut scratch,
                &saved_contacts,
            ) {
                for &bi in &scratch.dynamic_island {
                    bp.synchronize_body(self, bi);
                }
                bp.find_new_contacts(self, &mut scratch.pairs);
            }
        }
        std::mem::swap(&mut saved_contacts, &mut self.solver_contacts);
        scratch.saved_contacts = saved_contacts;
        self.broadphase = Some(bp);
        self.scratch = Some(scratch);
    }

    /// Resolve one continuous-collision event at `min_toi`. Returns false
    /// when the contact stopped touching after advancing (caller continues).
    #[allow(clippy::too_many_arguments)]
    fn solve_toi_event(
        &mut self,
        dt: f64,
        ci: usize,
        cfa: usize,
        cj: usize,
        cfb: usize,
        ridx: usize,
        min_toi: f64,
        scratch: &mut Scratch,
        saved_contacts: &[Contact],
    ) -> bool {
        let n = self.bodies.len();
        // Advance both bodies to the time of impact.
        self.advance_body(ci, min_toi);
        self.advance_body(cj, min_toi);

        // Reference `minContact.Update`: re-evaluate the winning contact's
        // manifold at the advanced transforms. If it is no longer touching
        // the loop simply continues from the advanced state.
        let manifold = {
            let a = &self.bodies[ci];
            let b = &self.bodies[cj];
            collide_manifold(
                &a.fixtures[cfa],
                a.pos,
                a.trig,
                &b.fixtures[cfb],
                b.pos,
                b.trig,
            )
        };
        // Reference clears the winning contact's `e_toiFlag` after Update.
        self.contact_records[ridx].toi_cache = None;
        let Some(mut fresh_manifold) = manifold else {
            let r = &mut self.contact_records[ridx];
            r.manifold.clear();
            r.live = None;
            r.touching = false;
            return false;
        };
        {
            let r = &mut self.contact_records[ridx];
            if !r.touching {
                r.touching = true;
                self.toi_begin_contacts.push((ci, cfa, cj, cfb));
            }
        }
        self.remember_manifold(ci, cfa, cj, cfb, &mut fresh_manifold);
        let Some(min_contact) = self.make_contact(ci, cj, cfa, cfb, &fresh_manifold) else {
            self.contact_records[ridx].live = None;
            return false;
        };
        let seed = if self.bodies[min_contact.a].kind == BodyKind::Dynamic {
            min_contact.a
        } else {
            min_contact.b
        };

        // Live touching contacts: contacts that were touching at the start
        // of SolveTOI (cached flag from Collide), contacts carried over from
        // earlier TOI loops, plus the freshly updated min contact.
        let live_idx = scratch.live_contacts.len();
        scratch.live_contacts.push(min_contact);
        self.contact_records[ridx].live = Some(LiveContact::Owned(live_idx));
        scratch.live.clear();
        for idx in (0..self.contact_records.len()).rev() {
            if self.contact_records[idx].live.is_some() {
                scratch.live.push(idx);
            }
        }

        Scratch::reset_adj(&mut scratch.contact_adj_toi, n);
        for (idx, &ridx) in scratch.live.iter().enumerate() {
            let (ca, cb) = match self.contact_records[ridx].live.as_ref().unwrap() {
                LiveContact::Saved(i) => {
                    let c = &saved_contacts[*i];
                    (c.a, c.b)
                }
                LiveContact::Owned(i) => {
                    let c = &scratch.live_contacts[*i];
                    (c.a, c.b)
                }
            };
            if ca < n {
                scratch.contact_adj_toi[ca].push(idx);
            }
            if cb < n && cb != ca {
                scratch.contact_adj_toi[cb].push(idx);
            }
        }
        Scratch::reset_adj(&mut scratch.joint_adj_toi, n);
        scratch.ordered_joints.clear();
        self.ordered_joint_refs_into(&mut scratch.ordered_joints);
        for (ji, &jr) in scratch.ordered_joints.iter().enumerate() {
            let (a, b) = self.joint_bodies(jr);
            if a < n {
                scratch.joint_adj_toi[a].push(ji);
            }
            if let Some(b) = b {
                if b < n && b != a {
                    scratch.joint_adj_toi[b].push(ji);
                }
            }
        }
        for v in scratch.joint_adj_toi.iter_mut() {
            v.reverse();
        }

        // Build the TOI island with a FIFO queue, matching
        // `b2World.SolveTOI` (dynamic bodies expand contacts and joints;
        // non-dynamic bodies are leaves).
        Scratch::reset_flags(&mut scratch.visited, n, false);
        scratch.queue.clear();
        scratch.island.clear();
        scratch.island_contacts.clear();
        scratch.island_joints.clear();
        Scratch::reset_flags(&mut scratch.used, scratch.live.len(), false);
        Scratch::reset_flags(&mut scratch.joint_used, scratch.ordered_joints.len(), false);
        scratch.visited[seed] = true;
        scratch.queue.push_back(seed);
        while let Some(k) = scratch.queue.pop_front() {
            scratch.island.push(k);
            if self.bodies[k].kind != BodyKind::Dynamic {
                continue;
            }
            for &lidx in &scratch.contact_adj_toi[k] {
                if scratch.used[lidx] {
                    continue;
                }
                scratch.used[lidx] = true;
                let ridx = scratch.live[lidx];
                let (ca, cb) = {
                    let c = match self.contact_records[ridx].live.as_ref().unwrap() {
                        LiveContact::Saved(i) => &saved_contacts[*i],
                        LiveContact::Owned(i) => &scratch.live_contacts[*i],
                    };
                    (c.a, c.b)
                };
                scratch.island_contacts.push(ridx);
                let other = if ca == k { cb } else { ca };
                if scratch.visited[other] {
                    continue;
                }
                scratch.visited[other] = true;
                if self.bodies[other].kind != BodyKind::Static {
                    self.advance_body(other, min_toi);
                }
                scratch.queue.push_back(other);
            }
            for &ji in &scratch.joint_adj_toi[k] {
                if scratch.joint_used[ji] {
                    continue;
                }
                let jr = scratch.ordered_joints[ji];
                let (ja, jb) = self.joint_bodies(jr);
                let other = if ja == k { jb } else { Some(ja) };
                scratch.joint_used[ji] = true;
                scratch.island_joints.push(jr);
                if let Some(other) = other {
                    if scratch.visited[other] {
                        continue;
                    }
                    scratch.visited[other] = true;
                    if self.bodies[other].kind != BodyKind::Static {
                        self.advance_body(other, min_toi);
                    }
                    scratch.queue.push_back(other);
                }
            }
        }

        // Re-initialize constraints from each contact's stored manifold at
        // the island's current transforms (order preserved).
        scratch.contacts_buf.clear();
        for &ridx in &scratch.island_contacts {
            let base = match self.contact_records[ridx].live.as_ref().unwrap() {
                LiveContact::Saved(i) => &saved_contacts[*i],
                LiveContact::Owned(i) => &scratch.live_contacts[*i],
            };
            if let Some(c) = self.rebuild_contact(base) {
                scratch.contacts_buf.push(c);
            }
        }
        // Reference `b2Island.SolveTOI` does not call
        // `b2ContactSolver.InitVelocityConstraints`; contact points keep the
        // impulses captured by `Initialize` from the persistent manifolds.
        std::mem::swap(&mut scratch.contacts_buf, &mut self.solver_contacts);
        let sub_dt = (1.0 - min_toi) * dt;
        // Reference `b2Island.SolveTOI` calls each joint's
        // `InitVelocityConstraints(subStep)` with `warmStarting = false`,
        // which zeroes accumulated impulses.
        self.reset_joints();
        self.init_joint_velocities(sub_dt);
        // Velocity iterations (Box2D SolveTOI: contacts first, then joints).
        let vi_count = self.velocity_iterations;
        for _vi in 0..vi_count {
            for ci in 0..self.solver_contacts.len() {
                self.solve_contact_velocity(ci);
            }
            for &jr in &scratch.island_joints {
                self.solve_joint_velocity(jr, sub_dt);
            }
        }
        if sub_dt > 0.0 {
            for &bi in &scratch.island {
                let b = &mut self.bodies[bi];
                if b.kind == BodyKind::Static {
                    continue;
                }
                let inv_dt = 1.0 / sub_dt;
                let tx = sub_dt * b.vel.x;
                let ty = sub_dt * b.vel.y;
                const MAX_TRANSLATION_SQ: f64 = 4.0;
                if tx * tx + ty * ty > MAX_TRANSLATION_SQ {
                    b.vel = b.vel.normalized() * (2.0 * inv_dt);
                }
                let rot = sub_dt * b.ang_vel;
                const MAX_ROT_SQ: f64 = (std::f64::consts::PI * 0.5) * (std::f64::consts::PI * 0.5);
                if rot * rot > MAX_ROT_SQ {
                    let max_ang = (std::f64::consts::PI * 0.5) * inv_dt;
                    b.ang_vel = if b.ang_vel < 0.0 { -max_ang } else { max_ang };
                }
                b.sweep_pos0 = b.sweep_end;
                b.sweep_angle0 = b.sweep_end_angle;
                b.sweep_end = b.sweep_end + b.vel * sub_dt;
                b.sweep_end_angle = b.sweep_end_angle + b.ang_vel * sub_dt;
                let (c, a) = (b.sweep_end, b.sweep_end_angle);
                b.sync_from_center(c, a);
            }
            // Position iterations (Box2D: 6, contacts 0.75, joints 0.2,
            // contacts then joints, early exit).
            let pi_count = self.position_iterations;
            for _ in 0..pi_count {
                let mut contacts_ok = true;
                for ci in 0..self.solver_contacts.len() {
                    if self.solve_contact_position(ci, 0.75) <= -1.5 * LINEAR_SLOP {
                        contacts_ok = false;
                    }
                }
                let mut joints_ok = true;
                for &jr in &scratch.island_joints {
                    if !self.solve_joint_position(jr) {
                        joints_ok = false;
                    }
                }
                if contacts_ok && joints_ok {
                    break;
                }
            }
            for ci in 0..self.solver_contacts.len() {
                let pi = self.post_impulse_for(ci);
                self.post_impulses.push(pi);
            }
            for &bi in &scratch.island {
                let b = &mut self.bodies[bi];
                let c = b.world_center();
                b.sweep_end = c;
                b.sweep_end_angle = b.angle;
            }
        }

        // Reference clears `e_toiFlag` for every contact attached to a
        // dynamic body in the solved island.
        scratch.dynamic_island.clear();
        scratch.dynamic_island.extend(
            scratch
                .island
                .iter()
                .copied()
                .filter(|&bi| self.bodies[bi].kind == BodyKind::Dynamic),
        );
        let dynamic_island = &scratch.dynamic_island;
        for r in &mut self.contact_records {
            if r.toi_cache.is_some()
                && dynamic_island
                    .iter()
                    .any(|&bi| bi == r.key.0 || bi == r.key.2)
            {
                r.toi_cache = None;
            }
        }
        self.solver_contacts.clear();
        true
    }

    /// Reference `b2Sweep.Advance`: align the sweep start to fraction `t`
    /// without discarding the sweep end center/angle.
    fn sweep_advance(&mut self, bi: usize, t: f64) {
        let b = &mut self.bodies[bi];
        if b.sweep_t0 < t && 1.0 - b.sweep_t0 > JS_MIN_VALUE {
            let alpha = (t - b.sweep_t0) / (1.0 - b.sweep_t0);
            b.sweep_pos0 = b.sweep_pos0 * (1.0 - alpha) + b.sweep_end * alpha;
            b.sweep_angle0 = b.sweep_angle0 * (1.0 - alpha) + b.sweep_end_angle * alpha;
            b.sweep_t0 = t;
        }
    }

    /// Reference `b2Body.Advance`: advance the sweep start and synchronize the
    /// transform to it.
    fn advance_body(&mut self, bi: usize, t: f64) {
        self.sweep_advance(bi, t);
        let b = &mut self.bodies[bi];
        // Reference sets sweep.c = sweep.c0 and sweep.a = sweep.a0.
        b.sweep_end = b.sweep_pos0;
        b.sweep_end_angle = b.sweep_angle0;
        let (c, a) = (b.sweep_pos0, b.sweep_angle0);
        b.sync_from_center(c, a);
    }

    /// Ray/closest surface point for grapple attachment: nearest fixture surface
    /// point within `max_dist` of `from` (returns point, body, fixture, distance).
    /// Reference grapple query: collect fixture surface points within
    /// `max_dist`, sort by distance, and pick the first fixture that is either
    /// `innerGrapple` or does not contain the player point.
    pub fn nearest_grapple_point(
        &self,
        from: V2,
        max_dist: f64,
    ) -> Option<(V2, usize, usize, f64)> {
        let mut cands: Vec<(f64, V2, usize, usize)> = Vec::new();
        for (bi, b) in self.bodies.iter().enumerate() {
            if !b.grapple_target {
                continue;
            }
            for (fi, f) in b.fixtures.iter().enumerate() {
                if f.no_grapple || f.no_physics || f.cap_zone {
                    continue;
                }
                match f.shape.as_ref() {
                    LocalShape::Circle { c, r } => {
                        let center = b.pos + b.trig.rot(*c);
                        let dvec = center - from;
                        let d = dvec.len();
                        let surf = d - *r;
                        // Reference skips a zero-length direction (NaN surface point).
                        if d > 0.0 && surf < max_dist {
                            let wp = from + dvec * (surf / d);
                            cands.push((surf, wp, bi, fi));
                        }
                    }
                    _ => {
                        let pts = world_poly(f.shape.as_ref(), b.pos, b.angle);
                        if pts.len() < 3 {
                            continue;
                        }
                        for i in 0..pts.len() {
                            let q = closest_on_segment(from, pts[i], pts[(i + 1) % pts.len()]);
                            let d = (q - from).len();
                            if d < max_dist {
                                cands.push((d, q, bi, fi));
                            }
                        }
                    }
                }
            }
        }
        cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_d, wp, bi, fi) in cands {
            let b = &self.bodies[bi];
            let f = &b.fixtures[fi];
            if !fixture_test_point(f, b.pos, b.angle, from) {
                return Some((wp, bi, fi, (wp - from).len()));
            }
        }
        None
    }
}
