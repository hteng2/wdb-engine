use super::rays::*;
use super::*;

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
