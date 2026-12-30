use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, SimInput, V1Simulation};
use bonk_game::game::v2::map::CompiledMap;
use bonk_game::game::v2::state::V2State;
use bonk_game::game::v2::{V2Engine, V2Simulation};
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

fn test_map() -> MapFile {
    let json = r#"{
      "v":15,
      "m":{"n":"test","a":"tester"},
      "s":{"re":false,"nc":false,"pq":1,"gd":25,"fl":false},
      "physics":{
        "ppm":15,
        "shapes":[{"type":"bx","w":3000,"h":15,"c":[0,0],"a":0,"sk":false}],
        "fixtures":[{"sh":0,"f":123456,"fr":0.2,"re":0.3,"d":false,"np":false,"ng":false}],
        "bodies":[{"p":[-365,-235],"fx":[0],"s":{"type":"s","n":"Floor","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}],
        "bro":[0],
        "joints":[]
      },
      "spawns":[
        {"x":0,"y":0,"xv":0,"yv":0,"priority":5,"r":true,"b":false,"gr":false,"ye":false,"f":true,"n":"R"},
        {"x":200,"y":0,"xv":0,"yv":0,"priority":5,"r":false,"b":true,"gr":false,"ye":false,"f":true,"n":"B"}
      ],
      "capZones":[]
    }"#;
    MapFile::load_str(json).expect("test map")
}

fn first_difference(a: &Value, b: &Value, path: &str) -> Option<String> {
    if a == b {
        return None;
    }
    match (a, b) {
        (Value::Object(a_obj), Value::Object(b_obj)) => {
            let keys: Vec<&String> = a_obj.keys().chain(b_obj.keys()).collect();
            for key in keys {
                let child = format!("{path}.{key}");
                match (a_obj.get(key), b_obj.get(key)) {
                    (Some(av), Some(bv)) => {
                        if let Some(diff) = first_difference(av, bv, &child) {
                            return Some(diff);
                        }
                    }
                    (av, bv) => {
                        return Some(format!("{child}: {av:?} != {bv:?}"));
                    }
                }
            }
            None
        }
        (Value::Array(a_arr), Value::Array(b_arr)) => {
            let len = a_arr.len().max(b_arr.len());
            for index in 0..len {
                let child = format!("{path}[{index}]");
                match (a_arr.get(index), b_arr.get(index)) {
                    (Some(av), Some(bv)) => {
                        if let Some(diff) = first_difference(av, bv, &child) {
                            return Some(diff);
                        }
                    }
                    (av, bv) => {
                        return Some(format!("{child}: {av:?} != {bv:?}"));
                    }
                }
            }
            None
        }
        _ => Some(format!("{path}: {a:?} != {b:?}")),
    }
}

fn assert_same_every_tick(
    map: &MapFile,
    gs: &Value,
    initial: &Value,
    inputs_per_tick: &[Vec<Option<SimInput>>],
) {
    let admin = json!({});
    let compiled = CompiledMap::new(map);
    let mut v1 = V1Simulation::new(initial, map, gs, &admin);
    let mut v2 = V2Simulation::new(initial, map, gs, &admin);
    assert_eq!(v2.to_value(), v1.to_value(), "fresh state mismatch");
    assert_eq!(v2.to_value(), *initial, "fresh state changed template");

    for (tick, inputs) in inputs_per_tick.iter().enumerate() {
        v1.step(inputs, map);
        v2.step(inputs, map);
        assert_eq!(
            v2.to_value(),
            v1.to_value(),
            "V2 state diverged at tick {}",
            tick + 1
        );
        let v2_state = V2State::from_canonical(v1.state());
        let v2_value = v2_state.to_value(initial, &compiled);
        let v1_value = v1.to_value();
        // On a round-reset tick the v1 engine returns the lazily built
        // reset state directly instead of serializing the typed state. The
        // reset template bridge follows in the gameplay migration step.
        if v1_value.get("dontInterpolate") != Some(&Value::Bool(true)) {
            assert_eq!(
                v2_value,
                v1_value,
                "V2 wire state diverged at tick {}: {}",
                tick + 1,
                first_difference(&v2_value, &v1_value, "$").unwrap_or_default()
            );
        }
        assert_eq!(
            v2.has_new_death(),
            v1.has_new_death(),
            "V2 death flag diverged at tick {}",
            tick + 1
        );
    }
}

#[test]
fn v2_uses_state_physics_payload() {
    let map = test_map();
    let gs = json!({"mo":"b","tea":true,"bal":[]});
    let players = json!([{"id":0,"team":2},{"id":1,"team":3}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    // Diverge the serialized state's fixture flags from the local map file.
    initial["physics"]["fixtures"][0]["np"] = json!(true);

    let admin = json!({});
    let mut v1 = V1Simulation::new(&initial, &map, &gs, &admin);
    let mut v2 = V2Simulation::new(&initial, &map, &gs, &admin);
    for tick in 1..=90 {
        let inputs: Vec<Option<SimInput>> = (0..2)
            .map(|player| Some(SimInput::from_bits(action_bits(11, tick, player))))
            .collect();
        v1.step(&inputs, &map);
        v2.step(&inputs, &map);
        assert_eq!(
            v2.to_value(),
            v1.to_value(),
            "V2 state diverged at tick {tick} with non-default state physics"
        );
    }
}

#[test]
fn v2_matches_v1_on_synthetic_map_every_tick() {
    let map = test_map();
    let gs = json!({"mo":"b","tea":true,"bal":[]});
    let players = json!([{"id":0,"team":2},{"id":1,"team":3}]);
    let mut initial = create_new_state(&players, &map, 0, None, &gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);

    let inputs: Vec<Vec<Option<SimInput>>> = (1..=90u64)
        .map(|tick| {
            (0..2)
                .map(|player| Some(SimInput::from_bits(action_bits(7, tick, player))))
                .collect()
        })
        .collect();
    assert_same_every_tick(&map, &gs, &initial, &inputs);
}

#[test]
fn v2_compiled_map_matches_wdb_layout() {
    let wdb = std::path::Path::new("../wdb-experiments/WDB.json");
    if !wdb.exists() {
        return;
    }
    let map = MapFile::load(wdb).expect("WDB map");
    let compiled = bonk_game::game::v2::map::CompiledMap::new(&map);
    assert_eq!(compiled.body_count(), map.physics.bodies.len());
    assert_eq!(compiled.fixture_count(), map.physics.fixtures.len());
    assert_eq!(compiled.joint_count(), map.physics.joints.len());
    assert_eq!(compiled.layout().ppm, map.physics.ppm);
    assert_eq!(compiled.queries().cap_fixture_marks.len(), 2);
    assert_eq!(compiled.queries().floor_bodies.len(), 2);
    assert_eq!(compiled.layout().draw_order.len(), map.physics.bodies.len());
}

#[test]
fn v2_matches_v1_on_wdb_input_log_every_tick() {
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
    let inputs: Vec<Vec<Option<SimInput>>> = include_str!("data/wdb_spinning_ball_bits.txt")
        .split_whitespace()
        .map(|bits| {
            vec![Some(SimInput::from_bits(
                bits.parse::<u8>().expect("valid input bits"),
            ))]
        })
        .collect();
    assert_same_every_tick(&map, &gs, &initial, &inputs);

    // Engine handle exposes the compiled map while continuing to match.
    let admin = json!({});
    let mut engine = V2Engine::new(&initial, &map, &gs, &admin);
    for inputs in &inputs {
        engine.step(inputs);
    }
    let mut v1 = V1Simulation::new(&initial, &map, &gs, &admin);
    for inputs in &inputs {
        v1.step(inputs, &map);
    }
    assert_eq!(engine.to_value(), v1.to_value());
    assert_eq!(
        engine.compiled_map().fixture_count(),
        map.physics.fixtures.len()
    );
}
