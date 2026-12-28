use super::*;
fn assert_same_json(got: &Value, want: &Value, path: &str) {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let (x, y) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            assert!(x == y, "{path}: {x} != {y}");
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path} length");
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                assert_same_json(x, y, &format!("{path}[{i}]"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            // The captured reference vectors predate host-start setting
            // `rc` on the initial state, so they omit `rc`; live states
            // now carry it (like the real client's `y7f`). Only ignore
            // `rc` when the reference capture has no such key at all.
            let skip_rc = !b.contains_key("rc");
            let a_keys = a
                .keys()
                .filter(|k| !(skip_rc && k.as_str() == "rc"))
                .count();
            let b_keys = b
                .keys()
                .filter(|k| !(skip_rc && k.as_str() == "rc"))
                .count();
            assert_eq!(a_keys, b_keys, "{path} key count");
            for (k, x) in a.iter() {
                if skip_rc && k == "rc" {
                    continue;
                }
                let y = b
                    .get(k)
                    .unwrap_or_else(|| panic!("{path}.{k} missing in reference"));
                assert_same_json(x, y, &format!("{path}.{k}"));
            }
        }
        _ => assert!(got == want, "{path}: {got} != {want}"),
    }
}

fn sample_map() -> MapFile {
    let path = std::path::Path::new("maps/Atlantis_Emerge_771575.json");
    MapFile::load(path).unwrap_or_else(|_| {
        let mut m = MapFile::default();
        m.settings = MapSettings::default();
        m.meta.name = "Test".into();
        m.meta.author = "Tester".into();
        m
    })
}

fn metas(n: usize) -> Vec<Option<NetPlayerMeta>> {
    (0..n)
        .map(|i| {
            Some(NetPlayerMeta {
                id: i,
                user_name: format!("P{}", i),
                team: 2 + (i as u32 % 2),
                avatar: None,
            })
        })
        .collect()
}

#[test]
fn host_state_roundtrips_and_steps() {
    let map = sample_map();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let mut m = NetMatch::new_host(map.clone(), gs.clone(), metas(2), 42, 0).unwrap();
    let state = m.snapshot();
    let wire = super::super::codec::encode_state_string(&state);
    let decoded = super::super::codec::decode_state_string(&wire).unwrap();
    assert!(decoded["discs"].is_array());
    assert!(decoded["physics"]["bodies"].is_array());
    assert_eq!(decoded["fte"], json!(-1));
    assert_eq!(decoded["ftu"], json!(60));

    // Two clients started from the same state stay identical when fed
    // the same inputs.
    let mut c = NetMatch::from_state(&decoded, map, gs, metas(2), 1).unwrap();
    m.store_input(0, 0, 0b0000_0010); // right
    c.store_input(0, 0, 0b0000_0010);
    m.store_input(1, 0, 0b0000_0001); // left
    c.store_input(1, 0, 0b0000_0001);
    for _ in 0..10 {
        let f = m.frame;
        let inputs = m.inputs_at(f);
        m.step_frame(&inputs);
        let f = c.frame;
        let inputs_c = c.inputs_at(f);
        c.step_frame(&inputs_c);
    }
    assert_eq!(m.frame, 10);
    let s1 = m.snapshot();
    let s2 = c.snapshot();
    assert_eq!(s1["discs"], s2["discs"], "client discs diverged");
    for i in 0..2 {
        assert_eq!(s1["discs"][i]["team"], json!(2 + i as u64));
    }
}

#[test]
fn join_in_progress_replays_to_host_frame() {
    let map = sample_map();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let mut host = NetMatch::new_host(map.clone(), gs.clone(), metas(1), 7, 0).unwrap();
    for f in 0..40u32 {
        let bits = if f % 2 == 0 { 0b10 } else { 0 };
        host.store_input(0, f, bits);
        let inputs = host.inputs_at(f);
        host.step_frame(&inputs);
    }
    let (state_frame, snap) = host.join_snapshot();
    let inputs = host.inputs_since(state_frame);
    let mut joiner = NetMatch::from_state(&snap, map, gs, metas(1), 0).unwrap();
    joiner.frame = state_frame;
    joiner.install_inputs(&Value::Array(inputs));
    joiner.replay_to(host.frame);
    assert_eq!(joiner.frame, host.frame);
    let a = host.snapshot();
    let b = joiner.snapshot();
    assert_eq!(a["discs"], b["discs"], "join-in-progress diverged");
}

#[test]
fn late_admin_rewinds_and_removes_player() {
    let map = sample_map();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let mut m = NetMatch::new_host(map, gs, metas(2), 5, 0).unwrap();
    for f in 0..20u32 {
        m.store_input(0, f, 2);
        m.step_from_history();
    }
    assert_eq!(m.frame, 20);
    assert!(m.snapshot()["discs"][1].is_object());
    // A leave event for frame 10 arrives late (at frame 20).
    m.apply_late_admin(
        10,
        AdminFrame {
            players_left: vec![1],
            ..Default::default()
        },
    );
    assert_eq!(m.frame, 20);
    assert!(m.snapshot()["discs"][1].is_null());
    assert_eq!(m.snapshot()["players"][1], Value::Null);
    // Player 0 still has a disc and its input history was preserved.
    assert!(m.snapshot()["discs"][0].is_object());
    assert_eq!(m.inputs[0][0], Some(2));
}

#[test]
fn wdb_team_spawns_and_survival() {
    let path = std::path::Path::new("../wdb-experiments/WDB.json");
    if !path.exists() {
        return;
    }
    let map = MapFile::load(path).unwrap();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    for (team, want_x) in [(2u32, (100.0 + 365.0) / 12.0), (3, (-100.0 + 365.0) / 12.0)] {
        let ms = vec![Some(NetPlayerMeta {
            id: 0,
            user_name: "P".into(),
            team,
            avatar: None,
        })];
        let mut m = NetMatch::new_host(map.clone(), gs.clone(), ms, 42, 0).unwrap();
        let disc = &m.state["discs"][0];
        assert_eq!(disc["team"], json!(team));
        assert!(
            (disc["x"].as_f64().unwrap() - want_x).abs() < 0.5,
            "team {} x={}",
            team,
            disc["x"]
        );
        for f in 0..90u32 {
            m.store_input(0, f, 0);
            m.step_from_history();
            let state = &m.state;
            let alive = state["discs"][0].is_object();
            if !alive {
                panic!("team {} disc vanished at frame {}: {}", team, f, state);
            }
        }
    }
}

#[test]
fn wdb_up_boost_and_grapple() {
    let path = std::path::Path::new("../wdb-experiments/WDB.json");
    if !path.exists() {
        return;
    }
    let map = MapFile::load(path).unwrap();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "sp", "bal": []});
    let ms = vec![Some(NetPlayerMeta {
        id: 0,
        user_name: "P".into(),
        team: 2,
        avatar: None,
    })];
    let mut m = NetMatch::new_host(map.clone(), gs, ms, 42, 0).unwrap();
    // Pass the start countdown and let the disc settle on the dynamic floor.
    for _ in 0..61 + 60 {
        m.step_from_history();
    }
    let y_rest = m.state["discs"][0]["y"].as_f64().unwrap();
    // Hold up: the surface-boost ray must still hit the (slightly rotated)
    // floor box.
    for f in m.frame..m.frame + 40 {
        m.store_input(0, f, 4);
        m.step_from_history();
    }
    let y_up = m.state["discs"][0]["y"].as_f64().unwrap();
    assert!(
        y_up < y_rest - 1.0,
        "up did not lift disc: rest {} up {}",
        y_rest,
        y_up
    );
    assert!(m.state["discs"][0].get("swing").is_none() || m.state["discs"][0]["swing"].is_null());
    // Special grapples in Grapple mode.
    for f in m.frame..m.frame + 15 {
        m.store_input(0, f, 32);
        m.step_from_history();
    }
    assert!(
        m.state["discs"][0]["swing"].is_object(),
        "special did not create a swing"
    );
}

/// WDB's dynamic floor bodies carry a constant upward force (`cf`) that is
/// cancelled by their prismatic pins. In the reference engine, grappling
/// the floor shares the solver with that pinned, forced body, so its
/// pre-solve velocity leaks through the grapple distance joint and launches
/// the disc. Regression values captured from the reference `GameState`.
#[test]
fn wdb_grapple_transfers_floor_force() {
    let path = std::path::Path::new("../wdb-experiments/WDB.json");
    if !path.exists() {
        return;
    }
    let map = MapFile::load(path).unwrap();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "sp", "bal": []});
    let ms = vec![Some(NetPlayerMeta {
        id: 0,
        user_name: "P".into(),
        team: 2,
        avatar: None,
    })];
    let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
    let approx = |label: &str, got: f64, want: f64| {
        assert!(
            (got - want).abs() < 1e-3,
            "{}: got {} want {}",
            label,
            got,
            want
        );
    };
    let drain = |m: &mut NetMatch, n: u32, inp: u8| {
        for f in m.frame..m.frame + n {
            m.store_input(0, f, inp);
            m.step_from_history();
        }
    };
    drain(&mut m, 121, 0);
    {
        let d = &m.state["discs"][0];
        approx("rest x", d["x"].as_f64().unwrap(), 38.75000007);
        approx("rest y", d["y"].as_f64().unwrap(), 38.58580401);
        approx("rest yv", d["yv"].as_f64().unwrap(), 0.009594996);
        let b7 = &m.state["physics"]["bodies"][7];
        approx("rest floor7 px", b7["p"][0].as_f64().unwrap(), 30.416667);
        approx("rest floor7 py", b7["p"][1].as_f64().unwrap(), 20.833333);
        approx("rest floor7 lvx", b7["lv"][0].as_f64().unwrap(), -0.0003357);
        approx("rest floor7 lvy", b7["lv"][1].as_f64().unwrap(), 0.008422);
    }
    drain(&mut m, 15, 32);
    {
        let d = &m.state["discs"][0];
        approx("after15 x", d["x"].as_f64().unwrap(), 38.75000119);
        approx("after15 y", d["y"].as_f64().unwrap(), 36.94488557);
        approx("after15 yv", d["yv"].as_f64().unwrap(), 7.98489260);
        approx("after15 a1a", d["a1a"].as_f64().unwrap(), 944.0);
        let sw = &d["swing"];
        assert_eq!(sw["b"], json!(7));
        approx("swing px", sw["p"][0].as_f64().unwrap(), 8.333333);
        approx("swing py", sw["p"][1].as_f64().unwrap(), 18.75);
        approx("swing l", sw["l"].as_f64().unwrap(), 0.99752928);
    }
    drain(&mut m, 15, 32);
    {
        let d = &m.state["discs"][0];
        approx("after30 x", d["x"].as_f64().unwrap(), 38.75000586);
        approx("after30 y", d["y"].as_f64().unwrap(), 36.72392298);
        approx("after30 yv", d["yv"].as_f64().unwrap(), 2.41107652);
        approx("after30 a1a", d["a1a"].as_f64().unwrap(), 884.0);
    }
    drain(&mut m, 10, 0);
    {
        let d = &m.state["discs"][0];
        approx("released x", d["x"].as_f64().unwrap(), 38.75000915);
        approx("released y", d["y"].as_f64().unwrap(), 38.58476801);
        approx("released yv", d["yv"].as_f64().unwrap(), 0.12250632);
        approx("released a1a", d["a1a"].as_f64().unwrap(), 914.0);
        assert!(d.get("swing").is_none() || d["swing"].is_null());
        assert_eq!(m.state["discDeaths"], json!([]));
    }
}

/// Full-state bit-exact regression against snapshots captured from the
/// reference `GameState.step` on WDB (bodies, discs, joints, physics,
/// `shk`/`sts` all serialized identically).
#[test]
fn wdb_reference_state_exact() {
    let map_path = std::path::Path::new("../wdb-experiments/WDB.json");
    let ref_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/ref_states_wdb.json");
    if !map_path.exists() || !ref_path.exists() {
        return;
    }
    let ref_text = std::fs::read_to_string(&ref_path).unwrap();
    let ref_states: Value = serde_json::from_str(&ref_text).unwrap();
    let map = MapFile::load(map_path).unwrap();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "sp", "bal": []});
    let ms = vec![Some(NetPlayerMeta {
        id: 0,
        user_name: "P".into(),
        team: 2,
        avatar: None,
    })];
    let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
    let goto = |target: u32, bits: u8, m: &mut NetMatch| {
        while m.frame < target {
            let f = m.frame;
            m.store_input(0, f, bits);
            m.step_from_history();
        }
    };
    goto(62, 0, &mut m);
    assert_same_json(&m.state, &ref_states["62"], "frame62");
    goto(121, 0, &mut m);
    assert_same_json(&m.state, &ref_states["121"], "frame121");
    goto(136, 32, &mut m);
    assert_same_json(&m.state, &ref_states["136"], "frame136");
    goto(151, 32, &mut m);
    assert_same_json(&m.state, &ref_states["151"], "frame151");
    goto(161, 0, &mut m);
    assert_same_json(&m.state, &ref_states["161"], "frame161");
}

/// Bit-exact regression for held player movement inputs against
/// reference `GameState.step` snapshots (`work/move_ref.json`).
#[test]
fn wdb_movement_reference_state_exact() {
    let map_path = std::path::Path::new("../wdb-experiments/WDB.json");
    let ref_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/move_ref.json");
    if !map_path.exists() || !ref_path.exists() {
        return;
    }
    let ref_data: Value =
        serde_json::from_str(&std::fs::read_to_string(&ref_path).unwrap()).unwrap();
    let inputs: Vec<u8> = ref_data["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    for mode in ["b", "bs", "sp", "ar", "ard", "v"] {
        let frames = ref_data["modes"][mode].as_object().unwrap();
        let map = MapFile::load(map_path).unwrap();
        let gs = json!({"map":"","gt":2,"wl":3,"q":false,"tl":false,"tea":true,"ga":"b","mo":mode,"bal":[]});
        let ms = vec![Some(NetPlayerMeta {
            id: 0,
            user_name: "P".into(),
            team: 2,
            avatar: None,
        })];
        let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
        for (frame, bits) in inputs.iter().enumerate() {
            let f = m.frame;
            m.store_input(0, f, *bits);
            m.step_from_history();
            if let Some(want) = frames.get(&(frame + 1).to_string()) {
                assert_same_json(&m.state, want, &format!("move {mode} frame{}", frame + 1));
            }
        }
    }
}

#[test]
fn grapple_reference_state_exact() {
    let ref_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/grapple_ref.json");
    let map_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/grapple_map.json");
    if !ref_path.exists() || !map_path.exists() {
        return;
    }
    let ref_data: Value =
        serde_json::from_str(&std::fs::read_to_string(&ref_path).unwrap()).unwrap();
    let inputs: Vec<u8> = ref_data["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    let frames = ref_data["frames"].as_object().unwrap();
    let map = MapFile::load(&map_path).unwrap();
    let gs =
        json!({"map":"","gt":2,"wl":3,"q":false,"tl":false,"tea":true,"ga":"b","mo":"sp","bal":[]});
    let ms = vec![Some(NetPlayerMeta {
        id: 0,
        user_name: "P".into(),
        team: 2,
        avatar: None,
    })];
    let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
    for (frame, bits) in inputs.iter().enumerate() {
        let f = m.frame;
        m.store_input(0, f, *bits);
        m.step_from_history();
        if let Some(want) = frames.get(&(frame + 1).to_string()) {
            assert_same_json(&m.state, want, &format!("grapple frame{}", frame + 1));
        }
    }
}

#[test]
/// Death-fixture contacts match reference `GameState.step` snapshots:
/// fast TOI hits (`death_tunnel`), force-zone bodies (`death_fz`), and
/// cap-zone fixtures (`death_cap`) whose game rules disable the contact
/// only after the BeginContact death check.
fn death_fixture_reference_state_exact() {
    let ref_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/death_ref.json");
    if !ref_path.exists() {
        return;
    }
    let ref_data: Value =
        serde_json::from_str(&std::fs::read_to_string(&ref_path).unwrap()).unwrap();
    for name in ["death_tunnel", "death_fz", "death_cap"] {
        let map_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("work/{name}.json"));
        if !map_path.exists() {
            continue;
        }
        let map = MapFile::load(&map_path).unwrap();
        let frames = ref_data[name].as_object().unwrap();
        let gs = json!({"map":"","gt":2,"wl":3,"q":false,"tl":false,"tea":true,"ga":"b","mo":"b","bal":[]});
        let ms = vec![Some(NetPlayerMeta {
            id: 0,
            user_name: "P".into(),
            team: 2,
            avatar: None,
        })];
        let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
        for frame in 1..=75u32 {
            let f = m.frame;
            m.store_input(0, f, 0);
            m.step_from_history();
            if let Some(want) = frames.get(&frame.to_string()) {
                assert_same_json(
                    &m.state["discs"],
                    &want["discs"],
                    &format!("{name} frame {frame} discs"),
                );
                assert_same_json(
                    &m.state["discDeaths"],
                    &want["discDeaths"],
                    &format!("{name} frame {frame} discDeaths"),
                );
            }
        }
        eprintln!("{name}: OK");
    }
}

#[test]
fn dyn_reference_state_exact() {
    let ref_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/dyn_bundle_ref.json");
    if !ref_path.exists() {
        return;
    }
    let bundle: Value = serde_json::from_str(&std::fs::read_to_string(ref_path).unwrap()).unwrap();
    let run_case =
        |map_name: &str, gs: Value, metas: Vec<Option<NetPlayerMeta>>, ref_states: &Value| {
            let map_path = std::path::Path::new("work").join(map_name);
            let map = MapFile::load(&map_path).unwrap();
            let mut m = NetMatch::new_host(map, gs, metas, 42, 0).unwrap();
            let mut checked = 0;
            for f in 0..=180u32 {
                if let Some(want) = ref_states.get(f.to_string()) {
                    assert_same_json(&m.state, want, &format!("{map_name} frame{f}"));
                    checked += 1;
                }
                if f < 180 {
                    m.step_from_history();
                }
            }
            assert!(checked > 50, "{map_name}: only {checked} frames checked");
        };
    let gs_no_tea = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": false, "ga": "b", "mo": "b", "bal": []});
    run_case("dyn_map.json", gs_no_tea, vec![], &bundle["dyn"]);
    let gs_tea = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let metas = vec![Some(NetPlayerMeta {
        id: 0,
        user_name: "P".into(),
        team: 2,
        avatar: None,
    })];
    run_case("dyn2_map.json", gs_tea, metas, &bundle["dyn2"]);
    let dyn3_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/dyn3_ref.json");
    if dyn3_path.exists() {
        let ref3: Value =
            serde_json::from_str(&std::fs::read_to_string(dyn3_path).unwrap()).unwrap();
        let map = MapFile::load(std::path::Path::new("work/dyn3_map.json")).unwrap();
        let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
        let ms = vec![Some(NetPlayerMeta {
            id: 0,
            user_name: "P".into(),
            team: 2,
            avatar: None,
        })];
        let mut m = NetMatch::new_host(map, gs, ms, 42, 0).unwrap();
        let mut checked = 0;
        for f in 0..=240u32 {
            if let Some(want) = ref3.get(f.to_string()) {
                assert_same_json(&m.state, want, &format!("dyn3 frame{f}"));
                checked += 1;
            }
            if f < 240 {
                m.step_from_history();
            }
        }
        assert!(checked > 100);
    }
}

#[test]
fn round_two_reference_state_exact() {
    let ref_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/round_ref.json");
    let map_path = std::path::Path::new("../wdb-experiments/WDB.json");
    if !ref_path.exists() || !map_path.exists() {
        return;
    }
    let ref_data: Value =
        serde_json::from_str(&std::fs::read_to_string(&ref_path).unwrap()).unwrap();
    let map = MapFile::load(map_path).unwrap();
    let gs = json!({"map": "", "gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let mk_metas = || {
        vec![Some(NetPlayerMeta {
            id: 0,
            user_name: "P".into(),
            team: 2,
            avatar: None,
        })]
    };
    // Mirror the live client: the host computes the initial state from the
    // original map, but every client (host included) rebuilds subsequent
    // rounds from the map decoded from the wire `gs.map` string.
    let init = NetMatch::new_host(map.clone(), gs.clone(), mk_metas(), 42, 0).unwrap();
    // The captured `round_ref.json` vectors were generated from an initial
    // state without `rc`; strip it so the reference comparison stays valid
    // (live states now include `rc`, matching the real host start).
    let mut state0 = init.state.clone();
    if let Some(obj) = state0.as_object_mut() {
        obj.remove("rc");
    }
    let state_wire = crate::game::codec::encode_state_string(&state0);
    let state_wire = crate::game::codec::decode_state_string(&state_wire).unwrap();
    let enc_map = crate::game::codec::encode_map_string(&map);
    let wire_map = crate::game::codec::decode_map_string(&enc_map).unwrap();
    let mut m = NetMatch::from_state(&state_wire, wire_map, gs, mk_metas(), 0).unwrap();
    let mut killed = false;
    let mut reset_frame: i64 = -1;
    for fr in 1..=260i64 {
        if !killed && m.state["ftu"].as_i64() == Some(-1) {
            m.state["discs"][0]["y"] = json!(45);
            killed = true;
        }
        let bits = if reset_frame >= 0 {
            let df = fr - reset_frame;
            if (10..40).contains(&df) {
                2u8
            } else if (40..55).contains(&df) {
                6u8
            } else {
                0u8
            }
        } else {
            0u8
        };
        let f = m.frame;
        m.store_input(0, f, bits);
        m.step_from_history();
        if killed && reset_frame < 0 && m.state["ftu"].as_i64() == Some(90) {
            reset_frame = fr;
            let want = &ref_data["reset"];
            assert_same_json(&m.state, want, "round2 reset");
            continue;
        }
        if reset_frame >= 0 {
            let df = fr - reset_frame;
            if let Some(want) = ref_data["frames"].get(df.to_string()) {
                assert_same_json(&m.state, want, &format!("round2 frame df{df}"));
            }
            if df >= 60 {
                break;
            }
        }
    }
    assert_eq!(reset_frame, ref_data["reset_frame"].as_i64().unwrap());
}

#[test]
fn normalizes_real_map_physics() {
    let map = sample_map();
    let (physics, bodies) = normalized_physics(&map);
    assert!(!bodies.is_empty());
    assert_eq!(physics["ppm"], json!(map.physics.ppm.max(2.0).min(300.0)));
    assert_eq!(
        physics["shapes"].as_array().unwrap().len(),
        map.physics.shapes.len()
    );
}
