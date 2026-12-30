use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{
    create_new_state, step, step_in_place_cached, FastSimulation, MapSim, SimInput, Simulation,
    StepCache,
};
use serde_json::{json, Value};

fn action_bits(seed: u32, tick: u64, player: usize) -> u8 {
    let mut x = seed
        ^ (tick as u32).wrapping_mul(0x9e37_79b1)
        ^ ((player as u32) + 1).wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 63) as u8
}

fn diff_against_generic(
    map: &MapFile,
    gs: &Value,
    initial: &Value,
    players: usize,
    ticks: u64,
    action_seed: u32,
) {
    let admin = json!({});
    let mut generic = initial.clone();
    let mut cache = StepCache::default();
    let mut sim = Simulation::new(initial, map, gs, &admin);
    assert_eq!(sim.to_value(), generic, "fresh state mismatch");
    let mut inputs: Vec<Option<SimInput>> = vec![None; players];
    for tick in 1..=ticks {
        for (p, slot) in inputs.iter_mut().enumerate() {
            *slot = Some(SimInput::from_bits(action_bits(action_seed, tick, p)));
        }
        generic = step_in_place_cached(&mut generic, &inputs, &admin, map, gs, &mut cache);
        sim.step(&inputs, map);
        let generic_dead = generic
            .get("discDeaths")
            .and_then(Value::as_array)
            .map(|d| {
                d.iter()
                    .any(|e| e.get("f").and_then(Value::as_i64) == Some(0))
            })
            .unwrap_or(false);
        let typed_dead = sim.has_new_death();
        assert_eq!(
            typed_dead, generic_dead,
            "death detection diverged at tick {tick}"
        );
        if generic_dead {
            generic = initial.clone();
            sim.restart();
        }
        let typed = sim.to_value();
        assert_eq!(typed, generic, "typed state diverged at tick {tick}");
    }
}

#[test]
fn simulation_matches_generic_round_reset() {
    let map = test_map("", "", "", "");
    let gs = json!({
        "mo": "b", "tea": false, "bal": [], "gt": 1, "maps": [1, 2, 3]
    });
    let players = json!([{"id":0,"team":1},{"id":1,"team":1}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    initial["scores"] = json!([2, 1]);
    initial["rc"] = json!(0);
    // Kill player 1 immediately so the round ends and the finish timer expires.
    initial["discs"][1]["y"] = json!(40.0);
    let admin = json!({});
    let mut generic = initial.clone();
    let mut cache = StepCache::default();
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    let inputs: Vec<Option<SimInput>> = vec![Some(SimInput::default()); 2];
    for tick in 1..=100 {
        generic = step_in_place_cached(&mut generic, &inputs, &admin, &map, &gs, &mut cache);
        sim.step(&inputs, &map);
        assert_eq!(
            sim.to_value(),
            generic,
            "round reset diverged at tick {tick}"
        );
    }
}

#[test]
fn simulation_matches_generic_admin_changes() {
    let map = test_map("", "", "", "");
    let gs = json!({"mo":"b","tea":false,"bal":[]});
    let players = json!([{"id":0,"team":1},{"id":1,"team":1}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let admin = json!({"playersLeft":[1],"playersJoined":[{"id":2,"t":1}]});
    let mut generic = initial.clone();
    let mut cache = StepCache::default();
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    let inputs: Vec<Option<SimInput>> = vec![Some(SimInput::default()); 3];
    for tick in 1..=5 {
        generic = step_in_place_cached(&mut generic, &inputs, &admin, &map, &gs, &mut cache);
        sim.step(&inputs, &map);
        assert_eq!(
            sim.to_value(),
            generic,
            "admin change diverged at tick {tick}"
        );
    }
}

#[test]
fn simulation_matches_generic_wdb_2v2_bonk() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "b", "bal": []
    });
    let players = json!([
        {"id": 0, "team": 3}, {"id": 1, "team": 3},
        {"id": 2, "team": 2}, {"id": 3, "team": 2}
    ]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    diff_against_generic(&map, &gs, &initial, 4, 150, 1);
}

#[test]
fn simulation_matches_generic_wdb_grapple() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "sp", "bal": []
    });
    let players = json!([{"id": 0, "team": 3}, {"id": 1, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    diff_against_generic(&map, &gs, &initial, 2, 150, 7);
}

#[test]
fn simulation_matches_generic_test_map_arrows() {
    let map = test_map("", "", "", "");
    let gs = json!({"mo":"ar","tea":false,"bal":[]});
    let players = json!([{"id":0,"team":1}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    diff_against_generic(&map, &gs, &initial, 1, 80, 3);
}

#[test]
fn simulation_matches_generic_cap_zone() {
    let map = test_map(
        r#",{"sh":1,"f":123456,"fr":0.2,"re":0.3,"d":false,"np":false,"ng":false}"#,
        r#",{"p":[-365,-250],"fx":[1],"s":{"type":"s","n":"Cap","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":false,"f_2":false,"f_3":false,"f_4":false,"f_c":1}}"#,
        r#",{"type":"ci","r":300,"c":[0,0],"sk":false}"#,
        r#"{"ty":1,"l":0.2,"i":1}"#,
    );
    let gs = json!({"mo":"b","tea":true,"bal":[]});
    let players = json!([{"id":0,"team":2},{"id":1,"team":3}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["discs"][0]["x"] = json!(5.0);
    initial["discs"][0]["y"] = json!(5.0);
    initial["discs"][1]["x"] = json!(-40.0);
    initial["discs"][1]["y"] = json!(16.0);
    diff_against_generic(&map, &gs, &initial, 2, 60, 5);
}

fn scenario_max_position_deviation(a: &Value, b: &Value) -> f64 {
    fn pair(v: &Value) -> Option<(f64, f64)> {
        let arr = v.as_array()?;
        Some((arr.first()?.as_f64()?, arr.get(1)?.as_f64()?))
    }
    let mut max_d = 0.0f64;
    let compare = |a: Option<&Value>, b: Option<&Value>, is_body: bool, max_d: &mut f64| {
        let (Some(a), Some(b)) = (a, b) else { return };
        let (Value::Array(a), Value::Array(b)) = (a, b) else {
            return;
        };
        for (x, y) in a.iter().zip(b.iter()) {
            let (Some(x), Some(y)) = (x.as_object(), y.as_object()) else {
                continue;
            };
            let (Some(px), Some(py)) = (x.get("p").and_then(pair), y.get("p").and_then(pair))
            else {
                if is_body {
                    continue;
                } else {
                    let (Some(xx), Some(xy)) = (
                        x.get("x").and_then(Value::as_f64),
                        x.get("y").and_then(Value::as_f64),
                    ) else {
                        continue;
                    };
                    let (Some(yx), Some(yy)) = (
                        y.get("x").and_then(Value::as_f64),
                        y.get("y").and_then(Value::as_f64),
                    ) else {
                        continue;
                    };
                    let d = ((xx - yx).powi(2) + (xy - yy).powi(2)).sqrt();
                    if d > *max_d {
                        *max_d = d;
                    }
                    continue;
                }
            };
            if is_body {
                let d = ((px.0 - py.0).powi(2) + (px.1 - py.1).powi(2)).sqrt();
                if d > *max_d {
                    *max_d = d;
                }
            }
        }
    };
    // Discs: compare x/y objects.
    compare(a.get("discs"), b.get("discs"), false, &mut max_d);
    // Physics bodies: compare p arrays.
    compare(
        a.get("physics").and_then(|p| p.get("bodies")),
        b.get("physics").and_then(|p| p.get("bodies")),
        true,
        &mut max_d,
    );
    max_d
}

fn diff_scenario_exact_and_fast(
    map: &MapFile,
    gs: &Value,
    initial: &Value,
    inputs_per_tick: &[Vec<Option<SimInput>>],
    fast_tolerance: f64,
) {
    let admin = json!({});
    let mut generic = initial.clone();
    let mut cache = StepCache::default();
    let mut exact = Simulation::new(initial, map, gs, &admin);
    let mut fast = FastSimulation::new(initial, map, gs, &admin);
    assert_eq!(exact.to_value(), generic, "fresh state mismatch");
    let mut max_dev = 0.0f64;
    for (tick, inputs) in inputs_per_tick.iter().enumerate() {
        let tick = tick + 1;
        generic = step_in_place_cached(&mut generic, inputs, &admin, map, gs, &mut cache);
        exact.step(inputs, map);
        fast.step(inputs, map);
        assert_eq!(
            exact.to_value(),
            generic,
            "typed state diverged at tick {tick}"
        );
        let dev = scenario_max_position_deviation(&fast.to_value(), &generic);
        if dev > max_dev {
            max_dev = dev;
        }
    }
    assert!(
        max_dev <= fast_tolerance,
        "fast engine deviation {max_dev} exceeded tolerance {fast_tolerance} over {} ticks",
        inputs_per_tick.len()
    );
}

fn wdb_ball_collision_state(map: &MapFile) -> (Value, Value) {
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "b", "bal": []
    });
    let players = json!([
        {"id": 0, "team": 3}, {"id": 1, "team": 3},
        {"id": 2, "team": 2}, {"id": 3, "team": 2}
    ]);
    let mut initial = create_new_state(&players, map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    // Death ball initial horizontal velocity toward red offense (+x).
    initial["physics"]["bodies"][2]["lv"] = json!([60.0, 0.0]);
    (initial, gs)
}

#[test]
fn wdb_ball_collision_2v2() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let (initial, gs) = wdb_ball_collision_state(&map);
    let inputs: Vec<Option<SimInput>> = vec![Some(SimInput::default()); 4];
    let ticks = 120;
    let inputs_per_tick: Vec<Vec<Option<SimInput>>> = (0..ticks).map(|_| inputs.clone()).collect();
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs_per_tick, 10.0);
    // Sanity: the ball moved along +x toward the red offense side.
    let admin = json!({});
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    for inputs in &inputs_per_tick {
        sim.step(inputs, &map);
    }
    let out = sim.to_value();
    let start_bx = initial["physics"]["bodies"][2]["p"][0].as_f64().unwrap();
    let bx = out["physics"]["bodies"][2]["p"][0].as_f64().unwrap();
    assert!(
        bx > start_bx,
        "ball should have moved toward red offense, start={start_bx} bx={bx}"
    );
    let red_changed = out["discs"][2] != initial["discs"][2];
    assert!(
        red_changed,
        "red player should interact with the incoming ball"
    );
}

fn wdb_ball_grapple_inputs(ticks: usize) -> Vec<Vec<Option<SimInput>>> {
    let blue = Some(SimInput::default());
    let red = Some(SimInput {
        action2: true,
        ..Default::default()
    });
    vec![vec![blue, red]; ticks]
}

fn wdb_ball_grapple_initial(map: &MapFile, red_y: f64) -> (Value, Value) {
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "sp", "bal": []
    });
    let players = json!([{"id": 0, "team": 3}, {"id": 1, "team": 2}]);
    let mut initial = create_new_state(&players, map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    // Positions are given in raw map coordinates; the simulation state stores
    // normalized world coordinates `(raw + [365, 250]) / ppm`.
    let ppm = map.physics.ppm;
    let raw_x = 100.0;
    let ball_r_raw = 12.5;
    let px = (raw_x + 365.0) / ppm;
    let py = (red_y + 250.0) / ppm;
    // Red player mid-air at the requested y.
    initial["discs"][1]["x"] = json!(px);
    initial["discs"][1]["y"] = json!(py);
    // Ball directly above (smaller world y) by 25 raw units.
    let ball_y = (red_y - 25.0 + 250.0) / ppm;
    initial["physics"]["bodies"][2]["p"] = json!([px, ball_y]);
    initial["physics"]["bodies"][2]["lv"] = json!([-60.0, 0.0]);
    // Grapple anchored to the ball's lower surface (facing the player below),
    // with a taut rope length equal to the center-to-surface distance.
    let ball_r = ball_r_raw / ppm;
    initial["discs"][1]["swing"] = json!({"b": 2, "p": [0.0, ball_r], "l": ball_r});
    (initial, gs)
}

#[test]
fn wdb_ball_grapple_y0() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let (initial, gs) = wdb_ball_grapple_initial(&map, 0.0);
    let inputs = wdb_ball_grapple_inputs(60);
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, 10.0);
}

#[test]
fn wdb_ball_grapple_y150() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let (initial, gs) = wdb_ball_grapple_initial(&map, 150.0);
    let inputs = wdb_ball_grapple_inputs(60);
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, 10.0);
}

/// Replays the input log recorded from the web app, starting from the web
/// server's default WDB state. The player grapples the ball, swings into the
/// centre barrier, and the ball picks up spin; the fast engine then diverges
/// from the exact engine.
#[test]
fn wdb_spinning_ball_web_input_log_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    // Same game settings as the web server.
    let gs = json!({
        "map": "", "gt": 2, "wl": 999, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "sp", "bal": [], "maps": [1]
    });
    let players = json!([{"id": 0, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    // Input bits per tick from input_log_0_223.json (tps 30, ticks 1..=223).
    let inputs: Vec<Vec<Option<SimInput>>> = include_str!("data/wdb_spinning_ball_bits.txt")
        .split_whitespace()
        .map(|bits| {
            vec![Some(SimInput::from_bits(
                bits.parse::<u8>().expect("valid input bits"),
            ))]
        })
        .collect();
    // 10 map pixels, converted to world units.
    let tolerance = 10.0 / map.physics.ppm;
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, tolerance);
}

/// Replays input_log_0_61.json (web app default WDB state, tps 5, 61 ticks).
/// The player grapples near the centre barrier and swings off it; the fast
/// engine must stay within a 10 px position bound.
#[test]
fn wdb_web_input_log_61_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 999, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "sp", "bal": [], "maps": [1]
    });
    let players = json!([{"id": 0, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let inputs: Vec<Vec<Option<SimInput>>> = include_str!("data/wdb_input_log_0_61_bits.txt")
        .split_whitespace()
        .map(|bits| {
            vec![Some(SimInput::from_bits(
                bits.parse::<u8>().expect("valid input bits"),
            ))]
        })
        .collect();
    let tolerance = 10.0 / map.physics.ppm;
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, tolerance);
}

/// Replays input_log_0_423.json (web app default WDB state, tps 30, 423 ticks).
/// The ball rolls across the floor seam while grappling; contact ordering must
/// match the reference tree query order.
#[test]
fn wdb_web_input_log_423_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 999, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "sp", "bal": [], "maps": [1]
    });
    let players = json!([{"id": 0, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let inputs: Vec<Vec<Option<SimInput>>> = include_str!("data/wdb_input_log_0_423_bits.txt")
        .split_whitespace()
        .map(|bits| {
            vec![Some(SimInput::from_bits(
                bits.parse::<u8>().expect("valid input bits"),
            ))]
        })
        .collect();
    let tolerance = 10.0 / map.physics.ppm;
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, tolerance);
}

/// Replays input_log_0_197.json (web app default WDB state, tps 30, 197 ticks).
/// Small per-step trig skips on the floor/ball must not accumulate into a
/// different trajectory during the floor grapple.
#[test]
fn wdb_web_input_log_197_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 999, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "sp", "bal": [], "maps": [1]
    });
    let players = json!([{"id": 0, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let inputs: Vec<Vec<Option<SimInput>>> = include_str!("data/wdb_input_log_0_197_bits.txt")
        .split_whitespace()
        .map(|bits| {
            vec![Some(SimInput::from_bits(
                bits.parse::<u8>().expect("valid input bits"),
            ))]
        })
        .collect();
    let tolerance = 10.0 / map.physics.ppm;
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, tolerance);
}

/// A disc at max speed into a ramp/floor stays accurate within the 1% / 10 px
/// fast-engine tolerance.
#[test]
fn wdb_disc_ramp_impact_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "sp", "bal": []
    });
    let players = json!([{"id": 0, "team": 3}, {"id": 1, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let ppm = map.physics.ppm;
    // Red player in mid-air over the red floor slab, moving straight down at
    // the integration speed limit (60 units/s), away from the deathball.
    initial["discs"][1]["x"] = json!((175.0 + 365.0) / ppm);
    initial["discs"][1]["y"] = json!((150.0 + 250.0) / ppm);
    initial["discs"][1]["xv"] = json!(0.0);
    initial["discs"][1]["yv"] = json!(60.0);
    let inputs = vec![vec![Some(SimInput::default()), Some(SimInput::default())]; 60];
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, 10.0);
    let admin = json!({});
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    for inputs in &inputs {
        sim.step(inputs, &map);
    }
    let out = sim.to_value();
    assert!(
        out["discs"][1] != initial["discs"][1],
        "red disc should have collided with the ramp/floor"
    );
}

/// Red player moving down-right at max speed through the bottom-left corner of
/// the right wall. Both tick endpoints are clear of the wall, so without
/// sub-tick collision the disc tunnels through the corner.
#[test]
fn wdb_disc_wall_corner_impact_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "sp", "bal": []
    });
    let players = json!([{"id": 0, "team": 3}, {"id": 1, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let ppm = map.physics.ppm;
    // Right wall left edge / bottom edge in world units:
    // x = (355 - 12.5 + 365) / ppm, y = (-134 + 208.5 + 250) / ppm.
    let wall_left = (355.0 - 12.5 + 365.0) / ppm;
    let wall_bottom = (-134.0 + 208.5 + 250.0) / ppm;
    // Start up-left of the bottom-left corner, clear of the wall by > radius.
    let x = wall_left - 1.058;
    let y = wall_bottom - 0.142;
    initial["discs"][1]["x"] = json!(x);
    initial["discs"][1]["y"] = json!(y);
    let speed = 60.0 / 2.0f64.sqrt();
    initial["discs"][1]["xv"] = json!(speed);
    initial["discs"][1]["yv"] = json!(speed);
    let inputs = vec![vec![Some(SimInput::default()), Some(SimInput::default())]; 60];
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, 10.0);
    let admin = json!({});
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    for inputs in &inputs {
        sim.step(inputs, &map);
    }
    let out = sim.to_value();
    assert!(
        out["discs"][1] != initial["discs"][1],
        "red disc should have collided with the wall corner"
    );
}

/// Red player starts on the inner face of the right wall just above its
/// bottom corner and grapples onto the wall (action2 held). Gravity drops the
/// player into the corner, where it repeatedly hits the corner and bounces.
/// The fast engine diverges from the exact engine at the corner.
#[test]
fn wdb_wall_corner_grapple_fast() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true,
        "ga": "b", "mo": "sp", "bal": []
    });
    let players = json!([{"id": 0, "team": 3}, {"id": 1, "team": 2}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let ppm = map.physics.ppm;
    // Right wall inner face x and bottom edge y in world units.
    let wall_left = (355.0 - 12.5 + 365.0) / ppm;
    let wall_bottom = (-134.0 + 208.5 + 250.0) / ppm;
    // Player center sits on the wall just above the bottom corner.
    initial["discs"][1]["x"] = json!(wall_left - 0.25);
    initial["discs"][1]["y"] = json!(wall_bottom - 0.25);
    let blue = Some(SimInput::default());
    let red = Some(SimInput {
        action2: true,
        ..Default::default()
    });
    let inputs = vec![vec![blue, red]; 160];
    // Sanity: the player grappled and dropped into the wall corner.
    let admin = json!({});
    let mut sim = Simulation::new(&initial, &map, &gs, &admin);
    let mut max_y = initial["discs"][1]["y"].as_f64().unwrap();
    let mut grappled = false;
    for inputs in &inputs {
        sim.step(inputs, &map);
        let out = sim.to_value();
        if out["discs"][1]["swing"].is_object() {
            grappled = true;
        }
        max_y = max_y.max(out["discs"][1]["y"].as_f64().unwrap());
    }
    assert!(grappled, "red disc should have grappled onto the wall");
    assert!(
        max_y > wall_bottom,
        "red disc should have dropped into the wall corner"
    );
    diff_scenario_exact_and_fast(&map, &gs, &initial, &inputs, 10.0);
}

fn test_map(extra_fixture: &str, extra_body: &str, extra_shapes: &str, cap: &str) -> MapFile {
    let json = format!(
        r#"{{
              "v":15,
              "m":{{"n":"test","a":"tester"}},
              "s":{{"re":false,"nc":false,"pq":1,"gd":25,"fl":false}},
              "physics":{{
                "ppm":15,
                "shapes":[{{"type":"bx","w":3000,"h":15,"c":[0,0],"a":0,"sk":false}}{extra_shapes}],
                "fixtures":[{{"sh":0,"f":123456,"fr":0.2,"re":0.3,"d":false,"np":false,"ng":false}}{extra_fixture}],
                "bodies":[{{"p":[-365,-235],"fx":[0],"s":{{"type":"s","n":"Floor","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}}{extra_body}],
                "bro":[0],
                "joints":[]
              }},
              "spawns":[
                {{"x":0,"y":0,"xv":0,"yv":0,"priority":5,"r":true,"b":false,"gr":false,"ye":false,"f":true,"n":"R"}},
                {{"x":200,"y":0,"xv":0,"yv":0,"priority":5,"r":false,"b":true,"gr":false,"ye":false,"f":true,"n":"B"}}
              ],
              "capZones":[{cap}]
            }}"#
    );
    MapFile::load_str(&json).expect("test map")
}

#[test]
fn create_state_assigns_spawns_and_teams() {
    let map = test_map("", "", "", "");
    let players = json!([{"id":0,"team":2},{"id":1,"team":3}]);
    let gs = json!({"mo":"b","tea":true,"bal":[]});
    let st = create_new_state(&players, &map, 0, None, &gs, true, false);
    assert_eq!(st["ftu"], json!(60));
    assert_eq!(st["discs"][0]["team"], json!(2));
    assert_eq!(st["discs"][1]["team"], json!(3));
    let x0 = st["discs"][0]["x"].as_f64().unwrap();
    let x1 = st["discs"][1]["x"].as_f64().unwrap();
    assert!((x0 - 365.0 / 15.0).abs() < 1e-9, "x0 {}", x0);
    assert!((x1 - 565.0 / 15.0).abs() < 1e-9, "x1 {}", x1);
    assert_eq!(st["scores"][2], json!(0));
    assert_eq!(st["scores"][3], json!(0));
}

#[test]
fn typed_map_sim_matches_json_step_on_wdb() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "b", "bal": []
    });
    let admin = json!({});
    let players = json!([]);
    let mut generic = create_new_state(&players, &map, 0, None, &gs, false, false);
    let typed_start = generic.clone();
    let mut sim = MapSim::new(&typed_start, &map, &gs, &admin).expect("typed WDB sim");
    let inputs: Vec<Option<SimInput>> = Vec::new();
    let mut cache = StepCache::default();
    for tick in 1..=250 {
        generic = step_in_place_cached(&mut generic, &inputs, &admin, &map, &gs, &mut cache);
        sim.step(&[]);
        let typed = sim.to_value();
        assert_eq!(typed, generic, "typed state diverged at tick {tick}");
    }
}

#[test]
fn typed_map_sim_fixed_pairs_matches_json_on_perturbed_wdb() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": false,
        "ga": "b", "mo": "b", "bal": []
    });
    let admin = json!({});
    let players = json!([]);
    let base = create_new_state(&players, &map, 0, None, &gs, false, false);
    let inputs: Vec<Option<SimInput>> = Vec::new();
    let mut cache = StepCache::default();
    let cases: &[(f64, f64, f64, f64)] = &[
        (0.0, 0.0, 0.0, 0.0),
        (0.0, -15.0, 0.0, 2.0),
        (12.0, -8.0, -1.5, 0.5),
        (-12.0, -2.0, 1.5, -0.5),
        (0.0, 12.0, 0.0, -3.0),
        (18.0, 6.0, -2.0, 1.0),
        (-18.0, 6.0, 2.0, 1.0),
    ];
    for &(dx, dy, dvx, dvy) in cases {
        let mut start = base.clone();
        start["ftu"] = json!(-1);
        let bx = base["physics"]["bodies"][2]["p"][0].as_f64().unwrap() + dx;
        let by = base["physics"]["bodies"][2]["p"][1].as_f64().unwrap() + dy;
        start["physics"]["bodies"][2]["p"] = json!([bx, by]);
        start["physics"]["bodies"][2]["lv"] = json!([dvx, dvy]);
        let mut generic = start.clone();
        let mut sim = MapSim::new(&start, &map, &gs, &admin).expect("typed WDB sim");
        for tick in 1..=20 {
            generic = step_in_place_cached(&mut generic, &inputs, &admin, &map, &gs, &mut cache);
            sim.step(&[]);
            assert_eq!(
                sim.to_value(),
                generic,
                "typed fixed-pair state diverged (case {dx},{dy},{dvx},{dvy} tick {tick})"
            );
        }
    }
}

#[test]
fn step_applies_movement_force() {
    let map = test_map("", "", "", "");
    let players = json!([{"id":0,"team":1}]);
    let gs = json!({"mo":"b","tea":false,"bal":[]});
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    let inp = SimInput {
        right: true,
        ..Default::default()
    };
    let mut last = st.clone();
    for _ in 0..10 {
        last = step(&last, &[Some(inp)], &json!({}), &map, &gs);
    }
    let xv = last["discs"][0]["xv"].as_f64().unwrap();
    let x = last["discs"][0]["x"].as_f64().unwrap();
    let x0 = 365.0 / 15.0;
    assert!(xv > 3.5, "vx {}", xv);
    assert!(x > x0 + 0.5, "x {} x0 {}", x, x0);
}

#[test]
fn arrows_charge_and_fire() {
    let map = test_map("", "", "", "");
    let players = json!([{"id":0,"team":1}]);
    let gs = json!({"mo":"ar","tea":false,"bal":[]});
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    st["discs"][0]["a1a"] = json!(1000);
    let hold = SimInput {
        action2: true,
        ..Default::default()
    };
    for _ in 0..5 {
        st = step(&st, &[Some(hold)], &json!({}), &map, &gs);
    }
    assert_eq!(st["discs"][0]["ds"].as_f64(), Some(5.0));
    assert_eq!(st["discs"][0]["a1a"].as_f64(), Some(1000.0));
    st = step(&st, &[Some(SimInput::default())], &json!({}), &map, &gs);
    assert_eq!(st["discs"][0]["ds"].as_f64(), Some(0.0));
    assert_eq!(st["discs"][0]["a1a"].as_f64(), Some(500.0));
    let projs = st["projectiles"].as_array().unwrap();
    assert_eq!(projs.len(), 1);
    assert_eq!(projs[0]["type"], json!("arrow"));
    assert_eq!(projs[0]["did"], json!(0));
    assert_eq!(projs[0]["fte"], json!(150));
    let yv = projs[0]["yv"].as_f64().unwrap();
    assert!((yv + 20.0).abs() < 1e-6, "yv {}", yv);
}

#[test]
fn out_of_bounds_death_is_type_4() {
    let map = test_map("", "", "", "");
    let players = json!([{"id":0,"team":1}]);
    let gs = json!({"mo":"b","tea":false,"bal":[]});
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    st["discs"][0]["y"] = json!(40.0); // > 500/15
    st = step(&st, &[Some(SimInput::default())], &json!({}), &map, &gs);
    assert!(st["discs"][0].is_null());
    let deaths = st["discDeaths"].as_array().unwrap();
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0]["m"], json!(4));
}

#[test]
fn cap_zone_progress_kills_other_teams() {
    // Cap fixture is a large circle around the red spawn.
    let map = test_map(
        r#",{"sh":1,"f":123456,"fr":0.2,"re":0.3,"d":false,"np":false,"ng":false}"#,
        r#",{"p":[-365,-250],"fx":[1],"s":{"type":"s","n":"Cap","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":false,"f_2":false,"f_3":false,"f_4":false,"f_c":1}}"#,
        r#",{"type":"ci","r":300,"c":[0,0],"sk":false}"#,
        r#"{"ty":1,"l":0.2,"i":1}"#,
    );
    let players = json!([{"id":0,"team":2},{"id":1,"team":3}]);
    let gs = json!({"mo":"b","tea":true,"bal":[]});
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    // Player 0 sits inside the cap zone; player 1 stays outside.
    st["discs"][0]["x"] = json!(5.0);
    st["discs"][0]["y"] = json!(5.0);
    st["discs"][1]["x"] = json!(-40.0);
    st["discs"][1]["y"] = json!(16.0);
    let mut out = st.clone();
    for _ in 0..30 {
        out = step(
            &out,
            &[Some(SimInput::default()), Some(SimInput::default())],
            &json!({}),
            &map,
            &gs,
        );
    }
    let p = out["capZones"][0]["p"].as_f64().unwrap();
    assert!(p > 0.0, "cap progress {} zones {:?}", p, out["capZones"]);
    // The capturing team eventually eliminates the other team's disc.
    assert!(out["discs"][1].is_null(), "disc1 {:?}", out["discs"][1]);
}
