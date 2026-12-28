//! Per-mode physics metrics used to check parity with the reference Box2D
//! engine (see `work/ref_physics.js` and `work/check_physics_parity.js`).

use super::map::MapFile;
use super::physics::*;
use super::session::*;
use std::fmt::Write;

fn map_json(floor_y: f64, anchor: bool) -> String {
    let floor_py = floor_y * 12.0 - 250.0;
    let ball_px = 30.0 * 12.0 - 365.0;
    let ball_py = 0.0 * 12.0 - 250.0;
    let anchor_py = -4.0 * 12.0 - 250.0;
    let mut shapes = format!(
        r#"{{"type":"bx","w":4800,"h":24,"c":[0,0],"a":0,"sk":false}},
           {{"type":"ci","r":12,"c":[0,0],"sk":false}}"#
    );
    let mut fixtures = format!(
        r#"{{"sh":0,"f":11184810,"fr":0.2,"re":0.65,"d":false,"np":false,"ng":false}},
           {{"sh":1,"f":16777215,"fr":0.2,"re":0.55,"d":false,"np":false,"ng":false}}"#
    );
    let mut bodies = format!(
        r#"{{"p":[-365,{floor_py}],"fx":[0],"s":{{"type":"s","n":"Floor","f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}},
           {{"p":[{ball_px},{ball_py}],"fx":[1],"s":{{"type":"d","n":"Ball","de":0.05,"fric":0.2,"re":0.55,"ld":0.08,"ad":0.25,"f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}}"#
    );
    if anchor {
        shapes.push_str(r#",{"type":"ci","r":6,"c":[0,0],"sk":false}"#);
        fixtures
            .push_str(r#",{"sh":2,"f":1234567,"fr":0.2,"re":0.5,"d":false,"np":false,"ng":false}"#);
        bodies.push_str(&format!(
            r#",{{"p":[-365,{anchor_py}],"fx":[2],"s":{{"type":"s","n":"Anchor","f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}}"#
        ));
    }
    format!(
        r#"{{
          "v":15,
          "m":{{"n":"parity","a":"native"}},
          "s":{{"re":false,"nc":false,"pq":1,"gd":25,"fl":false}},
          "physics":{{
            "ppm":12,
            "shapes":[{shapes}],
            "fixtures":[{fixtures}],
            "bodies":[{bodies}],
            "bro":[0,1{extra_bro}],
            "joints":[]
          }},
          "spawns":[{{"x":-365,"y":-250,"xv":0,"yv":0,"priority":5,"r":true,"b":false,"f":true,"gr":false,"ye":false,"n":"Spawn"}}]
        }}"#,
        extra_bro = if anchor { ",2" } else { "" }
    )
}

fn session_json(floor_y: f64, anchor: bool, mode: GameMode) -> Session {
    let map = MapFile::load_str(&map_json(floor_y, anchor)).expect("parity map");
    let settings = Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode,
    };
    Session::from_map(&map, &settings)
}

fn step_n(s: &mut Session, n: usize, controls: &Controls) {
    for _ in 0..n {
        s.step(TICK_DT, controls);
    }
}

fn fmt_v(v: &mut String, key: &str, value: f64) {
    let _ = write!(v, "\"{}\":{:.5},", key, value);
}

pub fn mode_metrics() -> String {
    let mut entries: Vec<String> = Vec::new();
    for mode in GameMode::ALL {
        let mut m = String::new();
        if mode == GameMode::Football {
            // Arena rules for football (zero gravity, pitch physics).
            let settings = Settings {
                rounds_to_win: 5,
                humans: 1,
                bots: 0,
                mode,
            };
            let mut s = Session::arena(&settings);
            let pb = s.players[0].body;
            // gravity/free drift
            step_n(&mut s, 10, &Controls::default());
            fmt_v(&mut m, "football_idle_vy", s.world.bodies[pb].vel.y);
            fmt_v(&mut m, "football_idle_y", s.world.bodies[pb].pos.y);
            // move
            let mut s = Session::arena(&settings);
            let pb = s.players[0].body;
            let mut c = Controls::default();
            c.p1_move = V2::new(1.0, 0.0);
            step_n(&mut s, 30, &c);
            fmt_v(&mut m, "football_move_x", s.world.bodies[pb].pos.x);
            fmt_v(&mut m, "football_move_vx", s.world.bodies[pb].vel.x);
            // diag
            let mut s = Session::arena(&settings);
            let pb = s.players[0].body;
            let mut c = Controls::default();
            c.p1_move = V2::new(1.0, -1.0);
            step_n(&mut s, 15, &c);
            fmt_v(&mut m, "football_diag_vx", s.world.bodies[pb].vel.x);
            fmt_v(&mut m, "football_diag_vy", s.world.bodies[pb].vel.y);
            // kick
            let mut s = Session::arena(&settings);
            let pb = s.players[0].body;
            let ball = s.ball.unwrap();
            let pb_body = &mut s.world.bodies[pb];
            pb_body.set_transform(V2::new(-1.5, 0.0), 0.0);
            let ball_body = &mut s.world.bodies[ball];
            ball_body.set_transform(V2::new(0.0, 0.0), 0.0);
            s.world.bodies[ball].vel = V2::default();
            let mut c = Controls::default();
            c.p1_heavy = true;
            step_n(&mut s, 5, &c);
            fmt_v(&mut m, "football_kick_ball_vx", s.world.bodies[ball].vel.x);
            fmt_v(&mut m, "football_kick_ball_x", s.world.bodies[ball].pos.x);
            let _ = ball;
            let trimmed = m.trim_end_matches(',');
            entries.push(format!("\"{}\": {{{}}}", mode.id(), trimmed));
            continue;
        }

        // Gravity / free fall (floor far below).
        let mut s = session_json(100.0, false, mode);
        let pb = s.players[0].body;
        step_n(&mut s, 10, &Controls::default());
        fmt_v(&mut m, "gravity_vy", s.world.bodies[pb].vel.y);
        fmt_v(&mut m, "gravity_y", s.world.bodies[pb].pos.y);

        // Rest on floor.
        let mut s = session_json(2.0, false, mode);
        let pb = s.players[0].body;
        step_n(&mut s, 60, &Controls::default());
        fmt_v(&mut m, "rest_y", s.world.bodies[pb].pos.y);
        fmt_v(&mut m, "rest_vy", s.world.bodies[pb].vel.y);

        // Move right on floor.
        let mut s = session_json(2.0, false, mode);
        let pb = s.players[0].body;
        let mut c = Controls::default();
        c.p1_move = V2::new(1.0, 0.0);
        step_n(&mut s, 30, &c);
        fmt_v(&mut m, "move_x", s.world.bodies[pb].pos.x);
        fmt_v(&mut m, "move_vx", s.world.bodies[pb].vel.x);

        // Diagonal in free fall (no floor).
        let mut s = session_json(100.0, false, mode);
        let pb = s.players[0].body;
        let mut c = Controls::default();
        c.p1_move = V2::new(1.0, -1.0);
        step_n(&mut s, 15, &c);
        fmt_v(&mut m, "diag_vx", s.world.bodies[pb].vel.x);
        fmt_v(&mut m, "diag_vy", s.world.bodies[pb].vel.y);
        fmt_v(&mut m, "diag_x", s.world.bodies[pb].pos.x);
        fmt_v(&mut m, "diag_y", s.world.bodies[pb].pos.y);

        // Heavy.
        let mut s = session_json(2.0, false, mode);
        let pb = s.players[0].body;
        let mut c = Controls::default();
        c.p1_move = V2::new(1.0, 0.0);
        c.p1_heavy = true;
        step_n(&mut s, 60, &c);
        fmt_v(&mut m, "heavy_x", s.world.bodies[pb].pos.x);
        fmt_v(&mut m, "heavy_vx", s.world.bodies[pb].vel.x);
        fmt_v(&mut m, "heavy_mass", s.world.bodies[pb].mass);
        fmt_v(&mut m, "heavy_stamina", s.players[0].stamina);

        if mode == GameMode::Vtol {
            let mut s = session_json(100.0, false, mode);
            let pb = s.players[0].body;
            let mut c = Controls::default();
            c.p1_move = V2::new(0.0, -1.0);
            step_n(&mut s, 15, &c);
            fmt_v(&mut m, "vtol_up_vx", s.world.bodies[pb].vel.x);
            fmt_v(&mut m, "vtol_up_vy", s.world.bodies[pb].vel.y);
            fmt_v(&mut m, "vtol_up_ang", s.world.bodies[pb].angle);
            fmt_v(&mut m, "vtol_up_av", s.world.bodies[pb].ang_vel);
            let mut s = session_json(100.0, false, mode);
            let pb = s.players[0].body;
            let mut c = Controls::default();
            c.p1_move = V2::new(-1.0, 0.0);
            step_n(&mut s, 15, &c);
            fmt_v(&mut m, "vtol_left_vx", s.world.bodies[pb].vel.x);
            fmt_v(&mut m, "vtol_left_vy", s.world.bodies[pb].vel.y);
            fmt_v(&mut m, "vtol_left_ang", s.world.bodies[pb].angle);
        }

        if mode == GameMode::Grapple {
            let mut s = session_json(100.0, true, mode);
            let pb = s.players[0].body;
            let mut c = Controls::default();
            c.p1_action2 = true;
            c.p1_grapple = true;
            step_n(&mut s, 60, &c);
            let p = s.world.bodies[pb].pos;
            let anchor = s
                .world
                .bodies
                .iter()
                .find(|b| &*b.name == "Anchor")
                .map(|b| b.pos)
                .unwrap_or_default();
            fmt_v(&mut m, "grapple_x", p.x);
            fmt_v(&mut m, "grapple_y", p.y);
            fmt_v(&mut m, "grapple_dist", (p - anchor).len());
            fmt_v(&mut m, "grapple_stamina", s.players[0].stamina);
        }

        if mode == GameMode::Arrows || mode == GameMode::DeathArrows {
            let mut s = session_json(100.0, false, mode);
            let pb = s.players[0].body;
            s.players[0].stamina = 1000.0;
            s.world.bodies[pb].set_transform(V2::new(0.0, 0.0), 0.0);
            let mut c = Controls::default();
            c.p1_action2 = true;
            step_n(&mut s, 10, &c);
            fmt_v(&mut m, "arrow_charge", s.players[0].charge);
            c.p1_action2 = false;
            s.step(TICK_DT, &c);
            if let Some(a) = s.arrows.last() {
                let ab = the_body(&s, a.body);
                fmt_v(&mut m, "arrow_spawn_vx", ab.vel.x);
                fmt_v(&mut m, "arrow_spawn_vy", ab.vel.y);
            }
            let c2 = Controls::default();
            step_n(&mut s, 20, &c2);
            if let Some(a) = s.arrows.last() {
                let ab = the_body(&s, a.body);
                fmt_v(&mut m, "arrow_x", ab.pos.x);
                fmt_v(&mut m, "arrow_y", ab.pos.y);
                fmt_v(&mut m, "arrow_vx", ab.vel.x);
                fmt_v(&mut m, "arrow_vy", ab.vel.y);
            }
            fmt_v(&mut m, "arrow_stamina", s.players[0].stamina);
            let _ = c2;
        }

        let trimmed = m.trim_end_matches(',');
        entries.push(format!("\"{}\": {{{}}}", mode.id(), trimmed));
    }
    format!("{{\n{}\n}}\n", entries.join(",\n"))
}

fn the_body<'a>(s: &'a Session, idx: usize) -> &'a Body {
    &s.world.bodies[idx]
}

/// Joint parity metrics against `work/ref_joints.js` (synthetic maps in
/// `work/joint_maps/`, one per joint type).
pub fn joint_metrics() -> String {
    let scenarios: [(&str, &str, usize); 6] = [
        ("d", include_str!("../../work/joint_maps/d.json"), 40),
        ("rv", include_str!("../../work/joint_maps/rv.json"), 45),
        ("lpj", include_str!("../../work/joint_maps/lpj.json"), 60),
        ("lsj", include_str!("../../work/joint_maps/lsj.json"), 60),
        ("p", include_str!("../../work/joint_maps/p.json"), 90),
        ("g", include_str!("../../work/joint_maps/g.json"), 45),
    ];
    let mut entries: Vec<String> = Vec::new();
    for (name, json, steps) in scenarios {
        let map = MapFile::load_str(json).expect("joint map");
        let mp = build_physics(&map);
        let mut world = mp.world;
        for _ in 0..steps {
            world.step(TICK_DT);
        }
        let mut m = String::new();
        for bi in 0..map.physics.bodies.len() {
            let b = &world.bodies[mp.body_map[bi]];
            fmt_v(&mut m, &format!("b{}_x", bi), b.pos.x);
            fmt_v(&mut m, &format!("b{}_y", bi), b.pos.y);
            fmt_v(&mut m, &format!("b{}_angle", bi), b.angle);
            fmt_v(&mut m, &format!("b{}_vx", bi), b.vel.x);
            fmt_v(&mut m, &format!("b{}_vy", bi), b.vel.y);
            fmt_v(&mut m, &format!("b{}_av", bi), b.ang_vel);
        }
        let mut prismatic_idx = 0usize;
        for (ji, j) in map.physics.joints.iter().enumerate() {
            match j.kind.as_str() {
                "lpj" | "lsj" | "p" => {
                    if let Some(pj) = world.prismatic_joints.get(prismatic_idx) {
                        if j.kind == "lpj" {
                            fmt_v(&mut m, &format!("j{}_ms", ji), pj.motor_speed);
                        }
                        if j.kind == "p" {
                            if let PrismaticGameplay::AutoReverse { change_side, .. } = pj.gameplay
                            {
                                let _ = write!(m, "\"j{}_cs\":{},", ji, change_side);
                            }
                            fmt_v(&mut m, &format!("j{}_ms", ji), pj.motor_speed);
                        }
                    }
                    prismatic_idx += 1;
                }
                _ => {}
            }
        }
        let trimmed = m.trim_end_matches(',');
        entries.push(format!("\"{}\": {{{}}}", name, trimmed));
    }
    format!("{{\n{}\n}}\n", entries.join(",\n"))
}

#[cfg(test)]
mod tests {
    /// Checks joint simulation against `work/ref_joints.js` (reference Box2D).
    #[test]
    fn reference_joint_metrics_match() {
        let out = super::joint_metrics();
        let v: serde_json::Value = serde_json::from_str(&out).expect("joint metrics json");
        let expected: &[(&str, &str, f64)] = &[
            ("d", "b0_x", 3.9806838466417194),
            ("d", "b0_y", 0.2958889411124235),
            ("d", "b0_vx", -0.3482291975672972),
            ("d", "b0_vy", 3.0779958490091075),
            ("rv", "b0_angle", 0.5196549245028117),
            ("rv", "b0_av", 0.0),
            ("lpj", "b0_y", 0.38421807925369333),
            ("lpj", "b0_vy", -29.999999532029232),
            ("lpj", "j0_ms", 30.0),
            ("lsj", "b0_y", 0.06825013157256149),
            ("lsj", "b0_vy", -0.75877057968448),
            ("p", "b0_x", -0.8579629629629634),
            ("p", "b0_vx", -12.0),
            ("p", "j0_cs", 1.0),
            ("p", "j0_ms", 12.0),
            ("g", "b0_x", -3.2278528653461613),
            ("g", "b0_y", 1.3957383144435616),
            ("g", "b0_angle", 0.9472196963013906),
            ("g", "b0_av", -2.9081316047974393),
            ("g", "b1_x", 2.742667534510667),
            ("g", "b1_y", 1.3906079191206975),
            ("g", "b1_angle", -0.6024177318447671),
            ("g", "b1_av", 1.3000639261904645),
        ];
        let mut failures = Vec::new();
        for &(mode, key, ref_val) in expected {
            let got = v[mode][key].as_f64().unwrap_or(f64::NAN);
            if !((got - ref_val).abs() <= 1e-3) {
                failures.push(format!(
                    "{}.{}: ref {} got {} (tol 1e-3)",
                    mode, key, ref_val, got
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "joint parity mismatches:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn metrics_run_for_all_modes() {
        let out = super::mode_metrics();
        for mode in super::GameMode::ALL {
            assert!(
                out.contains(&format!("\"{}\"", mode.id())),
                "missing {}",
                mode.id()
            );
        }
    }

    /// Checks the Rust simulation against key metrics produced by the real
    /// reference Box2D module (`work/ref_physics.js` / `work/ref_metrics.json`).
    #[test]
    fn reference_metrics_match() {
        let out = super::mode_metrics();
        let v: serde_json::Value = serde_json::from_str(&out).expect("metrics json");
        // (mode, metric, reference value, tolerance)
        let expected: &[(&str, &str, f64, f64)] = &[
            ("b", "gravity_vy", 6.65446, 1e-3),
            ("b", "rest_y", -0.00226, 1e-3),
            ("b", "rest_vy", -0.00095, 1e-3),
            ("b", "move_x", 6.17801, 1e-3),
            ("b", "move_vx", 11.9382, 1e-3),
            ("b", "diag_vx", 5.98402, 1e-3),
            ("b", "heavy_mass", 2.48, 1e-4),
            ("b", "heavy_stamina", 400.0, 1e-4),
            ("bs", "heavy_x", 16.96291, 1e-3),
            ("bs", "heavy_mass", 1.0, 1e-4),
            ("v", "vtol_up_vy", -11.86613, 1e-3),
            ("v", "vtol_left_ang", -2.35384, 1e-3),
            ("v", "heavy_mass", 2.576, 1e-4),
            ("v", "heavy_vx", 6.82553, 0.01),
            ("v", "move_vx", 2.57324, 0.01),
            ("sp", "grapple_y", 0.12631, 1e-5),
            ("sp", "grapple_dist", 4.12631, 1e-5),
            ("sp", "grapple_stamina", 764.0, 1e-4),
            ("ar", "arrow_charge", 10.0, 1e-4),
            ("ar", "arrow_spawn_vy", -24.33333, 1e-3),
            ("ar", "arrow_vy", -11.0, 1e-3),
            ("ar", "arrow_stamina", 660.0, 1e-4),
            ("ard", "arrow_stamina", 660.0, 1e-4),
            ("ard", "heavy_stamina", 980.0, 1e-4),
            ("f", "football_move_vx", 10.72497, 1e-3),
            ("f", "football_diag_vx", 8.33786, 1e-3),
            ("f", "football_kick_ball_vx", 22.59802, 1e-3),
        ];
        let mut failures = Vec::new();
        for &(mode, key, ref_val, tol) in expected {
            let got = v[mode][key].as_f64().unwrap_or(f64::NAN);
            if !((got - ref_val).abs() <= tol) {
                failures.push(format!(
                    "{}.{}: ref {} got {} (tol {})",
                    mode, key, ref_val, got, tol
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "parity mismatches:\n{}",
            failures.join("\n")
        );
    }
}
