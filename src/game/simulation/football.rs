use super::init::*;
use super::*;

// ---------------------------------------------------------------------------
// Football mode (reference `PhysicsEngine`)
// ---------------------------------------------------------------------------

/// Reference `PhysicsEngine.createNewState(players, null, seed, ...)`.
pub fn football_create_new_state(players: &Value, seed_in: i64) -> Value {
    let ppm = 11.0f64;
    let mut discs: Vec<Value> = Vec::new();
    let mut counts = [0usize; 4];
    if let Some(arr) = players.as_array() {
        for (i, p) in arr.iter().enumerate() {
            if !p.is_object() {
                continue;
            }
            let team = vi(p, "team");
            if team != 2 && team != 3 {
                continue;
            }
            let tu = team as usize;
            let x_px = 730.0 / 2.0 + if team == 3 { -250.0 } else { 250.0 };
            let count = counts[tu];
            let mut y_off = ((count as f64 / 2.0).ceil()) * 80.0;
            if team == 2 {
                if count % 2 == 0 {
                    y_off = -y_off;
                }
            } else if count % 2 == 1 {
                y_off = -y_off;
            }
            let y_px = 500.0 / 2.0 + y_off;
            if discs.len() <= i {
                discs.resize(i + 1, Value::Null);
            }
            discs[i] = json!({
                "x": x_px / ppm,
                "y": y_px / ppm,
                "xv": 0,
                "yv": 0,
                "team": team,
                "kickReady": true,
            });
            counts[tu] += 1;
        }
    }
    json!({
        "scores": [0, 0, 0, 0],
        "goalHeight": 13,
        "borderThickness": 5,
        "borderThicknessXInner": 25,
        "borderThicknessYInner": 70,
        "ppm": 11,
        "fte": -1,
        "ftu": 120,
        "lscr": -1,
        "ni": true,
        "ball": {"x": 730.0 / 2.0 / ppm, "y": 500.0 / 2.0 / ppm, "xv": 0, "yv": 0},
        "players": players.clone(),
        "seed": seed_in,
        "discs": discs,
        "sts": [],
    })
}

pub fn is_football_gs(gs: &Value) -> bool {
    gs.get("ga").and_then(Value::as_str) == Some("f")
}

fn football_fixture(shape: LocalShape, rest: f64, cat: u32, mask: u32) -> Fixture {
    Fixture {
        shape: std::sync::Arc::new(shape),
        color: 0xffffff,
        density: 0.0,
        friction: 0.0,
        restitution: rest,
        death: false,
        no_physics: false,
        no_grapple: false,
        collide_players: true,
        density_scaled: false,
        inner_grapple: false,
        cap_zone: false,
        cap_type: -1,
        cap_id: -1,
        vtolwing: false,
        cat_bits: cat,
        mask_bits: mask,
        filter_cat: 0,
        filter_mask: 0,
        ..Fixture::default()
    }
}

/// Reference `PhysicsEngine.prototype.step(state, inputs, admin, 30, gs, ...)`.
pub fn football_step(state: &Value, inputs: &[Option<SimInput>], admin: &Value) -> Value {
    let ppm = vf(state, "ppm");
    let goal_height = vf(state, "goalHeight");
    let border = vf(state, "borderThickness");
    let inner_x = vf(state, "borderThicknessXInner");
    let inner_y = vf(state, "borderThicknessYInner");
    let scores_in = state.get("scores").cloned().unwrap_or_else(|| json!([]));
    let ftu_in = vi(state, "ftu");
    let fte_in = vi(state, "fte");
    let lscr_in = vi(state, "lscr");
    let in_discs = as_array(state, "discs");
    let in_players = as_array(state, "players");
    let in_sts = as_array(state, "sts");
    let in_ball = state.get("ball").cloned().unwrap_or_else(|| json!({}));

    let players_left: Vec<usize> = admin
        .get("playersLeft")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|x| x as usize)
                .collect()
        })
        .unwrap_or_default();
    let is_left = |id: usize| players_left.contains(&id);

    let mut world = World::new();
    world.gravity = V2::default();
    world.teams_enabled = false;
    world.auto_joint_gameplay = false;
    world.velocity_iterations = 2;
    world.position_iterations = 6;

    // --- Arena ---
    let w = (730.0 - border * 2.0 - inner_x * 2.0) / ppm;
    let h = (500.0 - border * 2.0 - inner_y * 2.0) / ppm;
    let t = border / ppm;
    let r = 8.0 / ppm;
    let gh = goal_height;
    let hw = w / 2.0;
    let hh = h / 2.0;
    let arena_pos = V2::new(730.0 / 2.0 / ppm, 500.0 / 2.0 / ppm);
    let polys: [Vec<V2>; 6] = [
        vec![
            V2::new(hw + t, -hh),
            V2::new(-hw - t, -hh),
            V2::new(-hw - t, -hh - t),
            V2::new(hw + t, -hh - t),
        ],
        vec![
            V2::new(hw + t, hh + t),
            V2::new(-hw - t, hh + t),
            V2::new(-hw - t, hh),
            V2::new(hw + t, hh),
        ],
        vec![
            V2::new(-hw, -hh + (h - gh) / 2.0),
            V2::new(-hw - t, -hh + (h - gh) / 2.0),
            V2::new(-hw - t, -hh),
            V2::new(-hw, -hh),
        ],
        vec![
            V2::new(hw, -hh),
            V2::new(hw + t, -hh),
            V2::new(hw + t, -gh / 2.0),
            V2::new(hw, -gh / 2.0),
        ],
        vec![
            V2::new(-hw, hh),
            V2::new(-hw - t, hh),
            V2::new(-hw - t, hh - (h - gh) / 2.0),
            V2::new(-hw, hh - (h - gh) / 2.0),
        ],
        vec![
            V2::new(hw, gh / 2.0),
            V2::new(hw + t, gh / 2.0),
            V2::new(hw + t, hh),
            V2::new(hw, hh),
        ],
    ];
    let corners = [
        V2::new(-hw, -gh / 2.0),
        V2::new(hw, -gh / 2.0),
        V2::new(-hw, gh / 2.0),
        V2::new(hw, gh / 2.0),
    ];
    let mut arena = Body {
        kind: BodyKind::Static,
        name: "Pitch".into(),
        pos: arena_pos,
        ..Body::default()
    };
    for pts in polys {
        arena
            .fixtures
            .push(football_fixture(LocalShape::new_poly(pts), 0.8, 1, 4));
    }
    for c in corners {
        arena
            .fixtures
            .push(football_fixture(LocalShape::Circle { c, r }, 0.9, 1, 6));
    }
    world.add_body(arena);

    // --- Ball ---
    let ball_pos = V2::new(vf(&in_ball, "x"), vf(&in_ball, "y"));
    let ball_vel = V2::new(vf(&in_ball, "xv"), vf(&in_ball, "yv"));
    let ball_r = 0.7f64;
    let mut ball = Body {
        kind: BodyKind::Dynamic,
        name: "Ball".into(),
        pos: ball_pos,
        vel: ball_vel,
        fixed_rotation: true,
        damping_lin: 0.6,
        damping_ang: 0.0,
        bullet: true,
        collide_players: true,
        ..Body::default()
    };
    ball.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: ball_r,
        }),
        density: 0.6 / (std::f64::consts::PI * 0.49),
        friction: 0.0,
        restitution: 0.4,
        cat_bits: 4,
        mask_bits: 0xffff,
        filter_cat: 0,
        filter_mask: 0,
        ..Fixture::default()
    });
    let ball_body = world.add_body(ball);

    // --- Discs ---
    let mut disc_bodies: Vec<Option<usize>> = vec![None; in_discs.len()];
    let mut kick_ready: Vec<bool> = vec![true; in_discs.len()];
    let mut disc_team: Vec<i64> = vec![0; in_discs.len()];
    for i in 0..in_discs.len() {
        let d = &in_discs[i];
        if !d.is_object() || is_left(i) {
            continue;
        }
        let mut body = Body {
            kind: BodyKind::Dynamic,
            name: std::sync::Arc::from("Disc"),
            pos: V2::new(vf(d, "x"), vf(d, "y")),
            vel: V2::new(vf(d, "xv"), vf(d, "yv")),
            fixed_rotation: true,
            damping_lin: 2.4,
            damping_ang: 0.0,
            bullet: true,
            collide_players: true,
            ..Body::default()
        };
        body.fixtures.push(Fixture {
            shape: std::sync::Arc::new(LocalShape::Circle {
                c: V2::default(),
                r: 1.0,
            }),
            density: 1.05 / std::f64::consts::PI,
            friction: 0.0,
            restitution: 0.4,
            cat_bits: 2,
            mask_bits: 0xffff,
            filter_cat: 0,
            filter_mask: 0,
            ..Fixture::default()
        });
        disc_bodies[i] = Some(world.add_body(body));
        kick_ready[i] = vb(d, "kickReady");
        disc_team[i] = vi(d, "team");
    }

    let mut sounds: Vec<Value> = Vec::new();
    let mut kicked = false;
    if ftu_in == -1 {
        for i in 0..in_discs.len() {
            let Some(bi) = disc_bodies[i] else { continue };
            let Some(inp) = inputs.get(i).copied().flatten() else {
                continue;
            };
            // applyInputs
            let mag = 32.0f64;
            let mut fvec = V2::default();
            if inp.left {
                fvec.x = -mag;
            } else if inp.right {
                fvec.x = mag;
            }
            if inp.up {
                fvec.y = -mag;
            } else if inp.down {
                fvec.y = mag;
            }
            if inp.action {
                fvec *= 0.7;
            }
            if inp.action2 {
                fvec = V2::default();
            }
            let center = world.bodies[bi].world_center();
            world.bodies[bi].force += fvec;
            // Reference ApplyForce at GetWorldCenter = m_sweep.c (no torque).
            let _ = center;
            // doKick
            if inp.action && kick_ready[i] {
                let dpos = world.bodies[bi].pos;
                let bpos = world.bodies[ball_body].pos;
                let delta = dpos - bpos;
                let len = delta.len();
                if len < 0.7 + 1.0 + 0.6 {
                    let l4 = len / 15.0;
                    let imp = V2::new(-delta.x / l4, -delta.y / l4);
                    let point = world.bodies[ball_body].pos;
                    world.bodies[ball_body].apply_impulse_at(imp, point);
                    kick_ready[i] = false;
                    kicked = true;
                }
            }
            if !inp.action {
                kick_ready[i] = true;
            }
        }
        if kicked {
            sounds.push(json!({"i": "footKick", "v": 1, "f": 10}));
        }
        world.step(TICK_DT);
        for pi in &world.post_impulses {
            if pi.a == ball_body || pi.b == ball_body {
                if pi.normal_impulse > 1.0 {
                    sounds.push(json!({
                        "i": "footBounce",
                        "v": pi.normal_impulse,
                        "f": 5
                    }));
                }
            }
        }
    }
    // Clamp discs to pitch.
    for i in 0..in_discs.len() {
        let Some(bi) = disc_bodies[i] else { continue };
        let b = &mut world.bodies[bi];
        if b.pos.x < 1.0 {
            b.pos.x = 1.0;
            b.vel.x = 0.0;
            b.center = b.pos + b.local_center.rotated(b.angle);
        }
        if b.pos.x > 730.0 / ppm - 1.0 {
            b.pos.x = 730.0 / ppm - 1.0;
            b.vel.x = 0.0;
            b.center = b.pos + b.local_center.rotated(b.angle);
        }
        if b.pos.y < 1.0 {
            b.pos.y = 1.0;
            b.vel.y = 0.0;
            b.center = b.pos + b.local_center.rotated(b.angle);
        }
        if b.pos.y > 500.0 / ppm - 1.0 {
            b.pos.y = 500.0 / ppm - 1.0;
            b.vel.y = 0.0;
            b.center = b.pos + b.local_center.rotated(b.angle);
        }
    }

    // Goals.
    let mut scores = scores_in.clone();
    if let Some(arr) = scores.as_array_mut() {
        if arr.len() < 4 {
            arr.resize(4, json!(0));
        }
    }
    let mut lscr = lscr_in;
    let mut goal = false;
    let mut goal_side: Option<&str> = None;
    if ftu_in == -1 && fte_in == -1 {
        let bx = world.bodies[ball_body].pos.x;
        let mut add_score = |idx: usize| {
            if let Some(a) = scores.as_array_mut() {
                let cur = a.get(idx).and_then(Value::as_f64).unwrap_or(0.0);
                a[idx] = json!(cur + 1.0);
            }
        };
        if bx < (border + inner_x) / ppm {
            add_score(2);
            lscr = 2;
            goal = true;
            goal_side = Some("l");
        }
        if bx > (730.0 - border - inner_x) / ppm {
            add_score(3);
            lscr = 3;
            goal = true;
            goal_side = Some("r");
        }
    }
    if let Some(side) = goal_side {
        sounds.push(json!({"i": "footGoal", "v": 1, "p": side, "f": 5}));
    }

    // Output state.
    let mut out_players: Vec<Value> = Vec::new();
    for (i, p) in in_players.iter().enumerate() {
        if !p.is_object() {
            continue;
        }
        let id = vi(p, "id") as usize;
        if is_left(id) {
            continue;
        }
        if out_players.len() <= i {
            out_players.resize(i + 1, Value::Null);
        }
        out_players[i] = p.clone();
    }
    let mut out_sts: Vec<Value> = Vec::new();
    for s in &in_sts {
        if !s.is_object() {
            continue;
        }
        let f = vi(s, "f");
        if f <= 0 {
            continue;
        }
        let mut obj = Map::new();
        obj.insert("i".into(), s.get("i").cloned().unwrap_or(Value::Null));
        obj.insert("f".into(), json!(f - 1));
        obj.insert("v".into(), s.get("v").cloned().unwrap_or(Value::Null));
        if let Some(v) = s.get("p") {
            obj.insert("p".into(), v.clone());
        }
        if let Some(v) = s.get("pl") {
            obj.insert("pl".into(), v.clone());
        }
        out_sts.push(Value::Object(obj));
    }
    for snd in &sounds {
        out_sts.push(snd.clone());
    }
    let out_fte = if goal { 90 } else { (fte_in - 1).max(-1) };
    let out_ftu = (ftu_in - 1).max(-1);
    let out_ball = {
        let b = &world.bodies[ball_body];
        json!({"x": b.pos.x, "y": b.pos.y, "xv": b.vel.x, "yv": b.vel.y})
    };
    let mut out_discs: Vec<Value> = Vec::new();
    for i in 0..in_discs.len() {
        let Some(bi) = disc_bodies[i] else { continue };
        let b = &world.bodies[bi];
        if out_discs.len() <= i {
            out_discs.resize(i + 1, Value::Null);
        }
        out_discs[i] = json!({
            "x": b.pos.x,
            "y": b.pos.y,
            "xv": b.vel.x,
            "yv": b.vel.y,
            "team": disc_team[i],
            "kickReady": kick_ready[i],
        });
    }
    let out = json!({
        "scores": scores,
        "goalHeight": goal_height,
        "borderThickness": border,
        "borderThicknessXInner": inner_x,
        "borderThicknessYInner": inner_y,
        "ppm": ppm,
        "lscr": lscr,
        "seed": state.get("seed").cloned().unwrap_or(json!(0)),
        "ni": false,
        "sts": out_sts,
        "players": out_players.clone(),
        "fte": out_fte,
        "ftu": out_ftu,
        "ball": out_ball,
        "discs": out_discs,
    });
    if fte_in == 0 {
        let mut fresh = football_create_new_state(&Value::Array(out_players), vi(state, "seed"));
        set(&mut fresh, "scores", scores);
        return fresh;
    }
    out
}
