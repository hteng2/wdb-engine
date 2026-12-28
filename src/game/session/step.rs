use super::*;

impl Session {
    /// Step the simulation with explicit per-player inputs (indexed by player).
    /// Bots use their built-in controller; other slots read `inputs[i]`.
    pub fn step_inputs(&mut self, dt: f64, inputs: &[PlayerInput]) {
        if self.winner.is_some() {
            return;
        }
        self.time += dt;

        let mut to_respawn = Vec::new();
        for (i, p) in self.players.iter_mut().enumerate() {
            p.kick_cd = (p.kick_cd - dt).max(0.0);
            if !p.alive {
                p.respawn -= dt;
                if p.respawn <= 0.0 {
                    to_respawn.push(i);
                }
            }
        }
        for i in to_respawn {
            let (body, spawn, svel) = {
                let p = &mut self.players[i];
                p.alive = true;
                p.respawn = 0.0;
                p.grapple = None;
                p.swing_info = None;
                p.pending_swing = None;
                p.swing_active = false;
                p.stamina = 1000.0;
                p.charge = 0.0;
                p.drawing = false;
                (p.body, p.spawn, p.spawn_vel)
            };
            let b = &mut self.world.bodies[body];
            b.set_transform(spawn, 0.0);
            b.vel = svel;
            b.ang_vel = 0.0;
            b.enabled = true;
        }

        // Arrow lifetimes.
        for a in &mut self.arrows {
            a.life -= 1;
            if a.life <= 0 {
                if let Some(b) = self.world.bodies.get_mut(a.body) {
                    b.enabled = false;
                }
            }
        }
        self.arrows.retain(|a| a.life > 0);

        let mode = self.mode;
        let base_force: f64 = if self.map_fl { 20.0 } else { 12.0 };
        let mut swing_active_flags = vec![false; self.players.len()];

        for i in 0..self.players.len() {
            if !self.players[i].alive {
                continue;
            }
            let slot = self.players[i].slot;
            let input = inputs.get(i).copied().unwrap_or_default();
            let (left, right, up, down, heavy_in, action2_in, _aim) = match slot {
                Slot::Bot => {
                    let (d, h) = self.bot_controls(i);
                    (d.x < -0.5, d.x > 0.5, d.y < -0.5, d.y > 0.5, h, false, None)
                }
                _ => (
                    input.left,
                    input.right,
                    input.up,
                    input.down,
                    input.heavy,
                    input.action2,
                    if input.has_aim { Some(input.aim) } else { None },
                ),
            };

            if mode == GameMode::Football {
                self.step_football_player(i, left, right, up, down, heavy_in, action2_in, dt);
                continue;
            }

            let heavy = heavy_in;
            self.players[i].heavy = heavy;
            // Reference: `list_18[i].swing = state.swing && input.action2`
            // (the state swing is the previous frame's output).
            let prev_swing = self.players[i].swing_info.is_some();
            let mut swing_active = prev_swing && action2_in;

            // Stamina updates per mode.
            match mode {
                GameMode::Classic | GameMode::Vtol => {
                    let p = &mut self.players[i];
                    if heavy {
                        p.stamina = (p.stamina - 10.0).max(0.0);
                    } else {
                        p.stamina = (p.stamina + 5.0).min(1000.0);
                    }
                }
                GameMode::Grapple => {
                    let p = &mut self.players[i];
                    if swing_active {
                        p.stamina = (p.stamina - 4.0).max(0.0);
                        if p.stamina < 500.0 {
                            p.stamina = 0.0;
                            swing_active = false;
                        }
                    } else {
                        p.stamina = (p.stamina + 3.0).min(1000.0);
                    }
                }
                GameMode::Arrows | GameMode::DeathArrows => {
                    if !self.players[i].drawing {
                        let p = &mut self.players[i];
                        p.stamina = (p.stamina + 8.0).min(1000.0);
                    }
                }
                _ => {}
            }

            // Heavy density scaling.
            let drawing_charge = self.players[i].charge > 0.0 || self.players[i].drawing;
            let scale = if mode != GameMode::Simple && heavy && !drawing_charge {
                1.0 + HEAVY_SCALE * (self.players[i].stamina / 1000.0)
            } else {
                1.0
            };
            let body_idx = self.players[i].body;
            self.world.set_density_scale(body_idx, scale);

            if mode == GameMode::Vtol {
                self.apply_vtol_impulses(i, left, right, up, down);
            } else {
                let mut allow_move = true;
                if matches!(mode, GameMode::Arrows | GameMode::DeathArrows) && drawing_charge {
                    allow_move = false;
                }
                if allow_move {
                    let mut f = 0.0;
                    if (left || right || up || down) && base_force > 0.0 {
                        f = base_force;
                        if heavy {
                            f *= 0.7;
                        }
                    }
                    let fx = if right {
                        f
                    } else if left {
                        -f
                    } else {
                        0.0
                    };
                    let fy = if down {
                        f
                    } else if up {
                        -f
                    } else {
                        0.0
                    };
                    // Reference `ApplyForce` at the world center: accumulate the
                    // force so the Box2D force pass integrates
                    // `v += dt * (gravity + invMass * force)` in one expression.
                    self.world.bodies[body_idx].force += V2::new(fx, fy);
                }
            }

            // Grapple swing joint: exists during this step iff the previous
            // state had a swing and action2 is still held. A newly attached
            // swing (below) only takes effect on the next frame.
            if swing_active {
                if let Some(info) = self.players[i].swing_info {
                    if self.players[i].grapple.is_none() {
                        self.create_grapple_joint(i, info);
                    }
                    if let Some(ji) = self.players[i].grapple {
                        self.update_grapple_frequency(i, ji);
                    }
                }
            } else if self.players[i].grapple.is_some() {
                self.detach_grapple(i);
            }
            self.players[i].swing_active = swing_active;
            swing_active_flags[i] = swing_active;

            // Grapple attach (mode sp only): reference checks `!state.swing`,
            // action2, mode sp and stamina > 500.
            if mode == GameMode::Grapple
                && !prev_swing
                && action2_in
                && self.players[i].stamina > 500.0
            {
                if let Some(info) = self.find_grapple(i) {
                    self.players[i].pending_swing = Some(info);
                }
            }

            // Arrows: draw/release.
            if matches!(mode, GameMode::Arrows | GameMode::DeathArrows) {
                self.step_arrows_player(i, left, right, action2_in);
            }
        }

        // Manual kick (non-football heavy/kick behavior from the native game).
        if mode != GameMode::Football {
            for p in &self.players {
                if !p.alive || !p.heavy || p.kick_cd > 0.0 {
                    continue;
                }
            }
        }

        self.world.step(dt);

        // Reference swing destruction on impact: disc-vs-disc BeginContact and
        // accumulated disc-vs-phys PostSolve impulse >= 300 clear the swing and
        // zero stamina. Then promote any swing attached this frame into the
        // state swing for the next frame.
        let player_of_body: std::collections::HashMap<usize, usize> = self
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| (p.body, i))
            .collect();
        let mut swing_destroy = vec![false; self.players.len()];
        let mut swing_impulse = vec![0.0f64; self.players.len()];
        for c in &self.world.contacts {
            if let (Some(&ia), Some(&ib)) = (player_of_body.get(&c.a), player_of_body.get(&c.b)) {
                if swing_active_flags.get(ia).copied().unwrap_or(false) {
                    swing_destroy[ia] = true;
                }
                if swing_active_flags.get(ib).copied().unwrap_or(false) {
                    swing_destroy[ib] = true;
                }
            }
        }
        for pi in &self.world.post_impulses {
            let other_a = self
                .world
                .bodies
                .get(pi.b)
                .map(|b| b.grapple_target && !b.is_player)
                .unwrap_or(false);
            let other_b = self
                .world
                .bodies
                .get(pi.a)
                .map(|b| b.grapple_target && !b.is_player)
                .unwrap_or(false);
            if let Some(&i) = player_of_body.get(&pi.a) {
                if other_a {
                    swing_impulse[i] += pi.normal_impulse;
                }
            }
            if let Some(&i) = player_of_body.get(&pi.b) {
                if other_b {
                    swing_impulse[i] += pi.normal_impulse;
                }
            }
        }
        for i in 0..self.players.len() {
            if !self.players[i].alive {
                self.players[i].swing_info = None;
                self.players[i].pending_swing = None;
                self.players[i].swing_active = false;
                continue;
            }
            if swing_active_flags.get(i).copied().unwrap_or(false) {
                if swing_destroy[i] || swing_impulse[i] >= 300.0 {
                    self.detach_grapple(i);
                    self.players[i].swing_info = None;
                    self.players[i].stamina = 0.0;
                }
            } else if let Some(sw) = self.players[i].pending_swing.take() {
                self.players[i].swing_info = Some(sw);
            } else {
                self.players[i].swing_info = None;
            }
            self.players[i].pending_swing = None;
            self.players[i].swing_active = false;
        }

        // Arrow hits (Death Arrows kill other players).
        let contacts = self.world.contacts.clone();
        for c in &contacts {
            if !c.death_a {
                continue;
            }
            for i in 0..self.players.len() {
                let p = &self.players[i];
                if !p.alive {
                    continue;
                }
                if c.a == p.body || c.b == p.body {
                    self.kill_player(i);
                }
            }
        }
        if mode == GameMode::DeathArrows {
            let contacts = self.world.contacts.clone();
            let arrow_bodies: Vec<(usize, usize)> = self
                .arrows
                .iter()
                .filter(|a| a.death)
                .map(|a| (a.body, a.owner))
                .collect();
            for c in &contacts {
                for (ab, owner) in &arrow_bodies {
                    if c.a == *ab || c.b == *ab {
                        let other = if c.a == *ab { c.b } else { c.a };
                        for i in 0..self.players.len() {
                            if self.players[i].body == other && self.players[i].alive && i != *owner
                            {
                                self.kill_player(i);
                            }
                        }
                    }
                }
            }
        }

        // Bounds safety.
        let margin = 6.0;
        let (bmin, bmax) = self.bounds;
        for p in &self.players {
            if !p.alive {
                continue;
            }
            let b = &mut self.world.bodies[p.body];
            if b.pos.x < bmin.x - margin
                || b.pos.x > bmax.x + margin
                || b.pos.y < bmin.y - margin
                || b.pos.y > bmax.y + margin
                || !b.pos.x.is_finite()
                || !b.pos.y.is_finite()
            {
                let angle = b.angle;
                b.set_transform(p.spawn, angle);
                b.vel = V2::default();
                b.ang_vel = 0.0;
            }
        }

        // Goals.
        if self.winner.is_none() {
            if let Some(ball) = self.ball {
                let pos = self.world.bodies[ball].pos;
                let in_goal = match self.mode {
                    GameMode::Football if self.is_pitch => {
                        let ppm = 730.0 / (self.bounds.1.x - self.bounds.0.x).max(1e-6);
                        if pos.x < 30.0 / ppm {
                            Some(0)
                        } else if pos.x > (730.0 - 30.0) / ppm {
                            Some(1)
                        } else {
                            None
                        }
                    }
                    GameMode::Football => self
                        .goal
                        .check(pos)
                        .filter(|_| self.world.bodies[ball].pos.x.abs() > 0.0),
                    _ => self.goal.check(pos),
                };
                if let Some(team) = in_goal {
                    self.scores[team] += 1;
                    let w = if self.scores[team] >= self.rounds_to_win {
                        Some(team)
                    } else {
                        None
                    };
                    self.events.push(format!(
                        "{} scores! {}-{}",
                        team_name(team),
                        self.scores[0],
                        self.scores[1]
                    ));
                    self.reset_round();
                    self.winner = w;
                }
            }
        }
    }

    fn apply_vtol_impulses(&mut self, i: usize, left: bool, right: bool, up: bool, down: bool) {
        let body_idx = self.players[i].body;
        let state = if up {
            if left {
                "right"
            } else if right {
                "left"
            } else {
                "both"
            }
        } else if down {
            if left {
                "downright"
            } else if right {
                "downleft"
            } else {
                "downboth"
            }
        } else if left && right {
            "both"
        } else if left {
            "right"
        } else if right {
            "left"
        } else {
            "none"
        };
        if state == "none" {
            return;
        }
        let angle = self.world.bodies[body_idx].angle;
        let pos = self.world.bodies[body_idx].pos;
        // Reference game code rotates the thrust vectors with plain
        // `Math.cos/sin`, while foot world points come from the body transform
        // (`b2Mat22` SafeTrig rotation).
        let mut v_main = V2::new(0.0, -0.8).rotated_precise(angle);
        let mut v_small = V2::new(0.0, -0.16).rotated_precise(angle);
        let left_foot = pos + V2::new(-1.0, 0.0).rotated(angle);
        let right_foot = pos + V2::new(1.0, 0.0).rotated(angle);
        let negate = state.starts_with("down");
        if negate {
            v_main = -v_main;
            v_small = -v_small;
        }
        let (imp_left, imp_right) = match state {
            "both" => (v_main, v_main),
            "left" => (v_main, v_small),
            "right" => (v_small, v_main),
            "downboth" => (v_main, v_main),
            "downleft" => (v_small, v_main),
            "downright" => (v_main, v_small),
            _ => return,
        };
        let b = &mut self.world.bodies[body_idx];
        b.apply_impulse_at(imp_left, left_foot);
        b.apply_impulse_at(imp_right, right_foot);
    }

    fn step_arrows_player(&mut self, i: usize, left: bool, right: bool, action2: bool) {
        let can_draw = self.players[i].stamina >= 1000.0;
        let p = &mut self.players[i];
        if action2 {
            if p.drawing || can_draw {
                if !p.drawing {
                    p.drawing = true;
                    p.charge = 1.0;
                } else {
                    p.charge = (p.charge + 1.0).min(100.0);
                }
                if left {
                    p.aim_deg = (p.aim_deg - 5.0).rem_euclid(360.0);
                }
                if right {
                    p.aim_deg = (p.aim_deg + 5.0).rem_euclid(360.0);
                }
            }
        } else if p.drawing {
            let charge = p.charge;
            let angle = p.aim_deg * PI / 180.0;
            p.drawing = false;
            p.charge = 0.0;
            p.stamina = 500.0;
            let body_idx = p.body;
            let owner = i;
            let death = self.mode == GameMode::DeathArrows;
            let pos = self.world.bodies[body_idx].pos;
            let dir = V2::new(angle.cos(), angle.sin());
            let arrow_pos = pos + dir;
            let speed = 15.0 + charge;
            let ab = self
                .world
                .add_body(arrow_body(arrow_pos, angle, dir * speed));
            self.arrows.push(ArrowProjectile {
                body: ab,
                owner,
                life: ARROW_LIFETIME,
                death,
            });
        }
    }

    fn step_football_player(
        &mut self,
        i: usize,
        left: bool,
        right: bool,
        up: bool,
        down: bool,
        heavy: bool,
        action2: bool,
        _dt: f64,
    ) {
        let body_idx = self.players[i].body;
        let mut fvec = V2::default();
        let mag = 32.0;
        if left {
            fvec.x = -mag;
        } else if right {
            fvec.x = mag;
        }
        if up {
            fvec.y = -mag;
        } else if down {
            fvec.y = mag;
        }
        if heavy {
            fvec *= 0.7;
        }
        if action2 {
            fvec = V2::default();
        }
        self.world.bodies[body_idx].force += fvec;
        // Kick.
        if heavy && self.players[i].kick_ready {
            if let Some(ball) = self.ball {
                let bpos = self.world.bodies[ball].pos;
                let dpos = self.world.bodies[body_idx].pos;
                let delta = dpos - bpos;
                let dist = delta.len();
                let reach = 0.7 + PLAYER_RADIUS + 0.6;
                if dist < reach && dist > 1e-4 {
                    let dir = (-delta).normalized();
                    let impulse = dir * 15.0;
                    self.world.bodies[ball].apply_impulse_at(impulse, bpos);
                    self.players[i].kick_ready = false;
                }
            }
        }
        if !heavy {
            self.players[i].kick_ready = true;
        }
    }

    fn kill_player(&mut self, i: usize) {
        self.detach_grapple(i);
        let p = &mut self.players[i];
        if !p.alive {
            return;
        }
        p.alive = false;
        p.respawn = RESPAWN_TIME;
        p.heavy = false;
        p.swing_info = None;
        p.pending_swing = None;
        p.swing_active = false;
        let body = p.body;
        let b = &mut self.world.bodies[body];
        b.enabled = false;
        b.vel = V2::default();
        b.ang_vel = 0.0;
        self.world.set_density_scale(body, 1.0);
    }

    fn detach_grapple(&mut self, i: usize) {
        let Some(j) = self.players[i].grapple.take() else {
            return;
        };
        self.world.remove_distance_joint(j);
        for p in &mut self.players {
            if let Some(oj) = p.grapple {
                if oj == j {
                    p.grapple = None;
                } else if oj > j {
                    p.grapple = Some(oj - 1);
                }
            }
        }
    }

    fn anchor_world(&self, joint: &DistanceJoint) -> (V2, V2) {
        let a = self.world.bodies[joint.a].pos
            + joint.local_a.rotated(self.world.bodies[joint.a].angle);
        let b = match joint.b {
            Some(bi) => {
                self.world.bodies[bi].pos + joint.local_b.rotated(self.world.bodies[bi].angle)
            }
            None => joint.local_b,
        };
        (a, b)
    }

    fn update_grapple_frequency(&mut self, _player: usize, ji: usize) {
        let Some(j) = self.world.distance_joints.get(ji).cloned() else {
            return;
        };
        let (a, b) = self.anchor_world(&j);
        let dist = (b - a).len();
        let freq = if dist < j.length { 0.01 } else { 2.0 };
        if let Some(jm) = self.world.distance_joints.get_mut(ji) {
            jm.frequency_hz = freq;
        }
    }

    fn find_grapple(&self, i: usize) -> Option<SwingInfo> {
        let pbody = self.players[i].body;
        let body_pos = self.world.bodies[pbody].pos;
        let (point, target, _fi, dist) =
            self.world.nearest_grapple_point(body_pos, GRAPPLE_RANGE)?;
        if target == pbody {
            return None;
        }
        let tb = &self.world.bodies[target];
        let local_b = (point - tb.pos).rotated(-tb.angle);
        Some(SwingInfo {
            target,
            local_b,
            length: dist,
        })
    }

    fn create_grapple_joint(&mut self, i: usize, info: SwingInfo) {
        let pbody = self.players[i].body;
        // Reference joint length/attachment from the state swing; frequency is
        // `0.01` while the rope is slack else `GameState.swingF` (2).
        let dist = {
            let a = &self.world.bodies[pbody];
            let b = &self.world.bodies[info.target];
            let anchor = b.pos + info.local_b.rotated(b.angle);
            (anchor - a.pos).len()
        };
        let freq = if dist < info.length { 0.01 } else { 2.0 };
        self.world.distance_joints.push(DistanceJoint {
            a: pbody,
            b: Some(info.target),
            local_a: V2::default(),
            local_b: info.local_b,
            length: info.length,
            frequency_hz: freq,
            damping_ratio: 0.0,
            collide_connected: true,
            impulse: 0.0,
            is_grapple: true,
            u: V2::default(),
            mass: 0.0,
            gamma: 0.0,
            bias: 0.0,
        });
        let j = self.world.distance_joints.len() - 1;
        self.world.joint_order.push(JointRef::Distance(j));
        self.players[i].grapple = Some(j);
    }

    fn bot_controls(&self, i: usize) -> (V2, bool) {
        let p = &self.players[i];
        let b = &self.world.bodies[p.body];
        let Some(ball_idx) = self.ball else {
            return (V2::default(), false);
        };
        let ball = &self.world.bodies[ball_idx];
        let dist = (ball.pos - b.pos).len();
        let goal_dir = match self.goal.axis {
            GoalAxis::Horizontal => {
                if p.team == 0 {
                    V2::new(1.0, 0.0)
                } else {
                    V2::new(-1.0, 0.0)
                }
            }
            GoalAxis::Vertical => {
                if p.team == 0 {
                    V2::new(0.0, 1.0)
                } else {
                    V2::new(0.0, -1.0)
                }
            }
        };
        let reach = PLAYER_RADIUS + self.ball_radius + 0.5;
        let heavy = dist < reach + 0.3;
        let approach = ball.pos - goal_dir * (PLAYER_RADIUS + self.ball_radius + 0.15);
        let target = if dist > 3.5 || (b.pos - approach).len() < 0.4 {
            ball.pos
        } else {
            approach
        };
        let dir = (target - b.pos).normalized();
        (dir, heavy)
    }
}
