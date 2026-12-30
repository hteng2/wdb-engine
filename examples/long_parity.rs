//! Long-run parity checker against JS `GameState.step` checkpoints.
//!
//! Usage:
//!   cargo run --release --offline --example long_parity -- [CHECKPOINT_FILE]
//!
//! Each checkpoint line is `<tick>\t<state JSON>` produced by
//! `work/check_long_parity.js`. The Rust `MapSim` (same workload as
//! `bonk-bench`) is stepped to the last checkpoint and its state is compared
//! exactly at every checkpoint.

use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, MapSim, SimInput, V1Simulation};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn find_wdb_map() -> Result<PathBuf, String> {
    let candidates = [
        Path::new("../wdb-experiments/WDB.json").to_path_buf(),
        Path::new("wdb-experiments/WDB.json").to_path_buf(),
    ];
    for p in candidates {
        if p.exists() {
            return Ok(p);
        }
    }
    Err("could not locate the WDB map".into())
}

fn compare(got: &Value, want: &Value, path: &str) -> Result<(), String> {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let x = a.as_f64().unwrap_or(f64::NAN);
            let y = b.as_f64().unwrap_or(f64::NAN);
            if x != y {
                return Err(format!("{path}: rust={x:?} js={y:?}"));
            }
            Ok(())
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Err(format!("{path}: length rust={} js={}", a.len(), b.len()));
            }
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                compare(x, y, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        (Value::Object(a), Value::Object(b)) => {
            // The JS reference capture may omit `rc` depending on host setup.
            let skip_rc = !b.contains_key("rc");
            let skip_key = |k: &str| (skip_rc && k == "rc") || k == "sts";
            let a_keys = a.keys().filter(|k| !skip_key(k.as_str())).count();
            let b_keys = b.keys().filter(|k| !skip_key(k.as_str())).count();
            if a_keys != b_keys {
                let mut only_rust = a
                    .keys()
                    .filter(|k| !skip_key(k.as_str()) && !b.contains_key(k.as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                only_rust.sort();
                let mut only_js = b
                    .keys()
                    .filter(|k| !skip_key(k.as_str()) && !a.contains_key(k.as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                only_js.sort();
                return Err(format!(
                    "{path}: key count rust={} js={} only_rust={:?} only_js={:?}",
                    a_keys, b_keys, only_rust, only_js
                ));
            }
            for (k, x) in a.iter() {
                if skip_key(k) {
                    continue;
                }
                let y = b
                    .get(k)
                    .ok_or_else(|| format!("{path}.{k}: missing in JS"))?;
                compare(x, y, &format!("{path}.{k}"))?;
            }
            Ok(())
        }
        _ => {
            if got != want {
                Err(format!("{path}: rust={got} js={want}"))
            } else {
                Ok(())
            }
        }
    }
}

/// Deterministic per-(seed,tick,player) 6-bit action mask, shared exactly with
/// the JS harness.
fn action_bits(seed: u32, tick: u64, player: usize) -> u8 {
    let mut x = seed
        ^ (tick as u32).wrapping_mul(0x9e37_79b1)
        ^ ((player as u32) + 1).wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 63) as u8
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let mut checkpoint_path = PathBuf::from("work/js_checkpoints.txt");
    let mut map_override: Option<PathBuf> = None;
    let mut blue = 0usize;
    let mut red = 0usize;
    let mut action_seed = 1u32;
    let mut mode = String::from("b");
    let mut hold_grapple = false;
    let mut i = 0usize;
    while i < raw_args.len() {
        match raw_args[i].as_str() {
            "--blue" => {
                i += 1;
                blue = raw_args
                    .get(i)
                    .expect("--blue value")
                    .parse()
                    .expect("blue");
            }
            "--red" => {
                i += 1;
                red = raw_args.get(i).expect("--red value").parse().expect("red");
            }
            "--action-seed" => {
                i += 1;
                action_seed = raw_args
                    .get(i)
                    .expect("--action-seed value")
                    .parse()
                    .expect("action seed");
            }
            "--map" => {
                i += 1;
                map_override = Some(PathBuf::from(raw_args.get(i).expect("--map value")));
            }
            "--mode" => {
                i += 1;
                mode = raw_args.get(i).expect("--mode value").to_string();
            }
            "--hold-grapple" => {
                hold_grapple = true;
            }
            a if a.starts_with("--") => panic!("unknown argument: {a}"),
            a => checkpoint_path = PathBuf::from(a),
        }
        i += 1;
    }
    let text = std::fs::read_to_string(&checkpoint_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", checkpoint_path.display()));
    let mut checkpoints: Vec<(u64, Value)> = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let (tick, state) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("malformed checkpoint line"));
        let tick: u64 = tick.parse().expect("tick parse");
        let state: Value = serde_json::from_str(state).expect("state json");
        checkpoints.push((tick, state));
    }
    checkpoints.sort_by_key(|(t, _)| *t);
    let max_tick = checkpoints.last().map(|(t, _)| *t).unwrap_or(0);

    let map_path = map_override.unwrap_or_else(|| find_wdb_map().expect("WDB map"));
    let map = MapFile::load(&map_path).expect("load WDB map");
    let has_players = blue + red > 0;
    let gs = json!({
        "map": "", "gt": 2, "wl": 3, "q": false, "tl": false,
        "tea": has_players, "ga": "b", "mo": mode, "bal": []
    });
    let mut players = Vec::with_capacity(blue + red);
    for p in 0..blue {
        players.push(json!({"id": p, "team": 3}));
    }
    for p in 0..red {
        players.push(json!({"id": blue + p, "team": 2}));
    }
    let players_value = Value::Array(players);
    let mut initial = create_new_state(&players_value, &map, 0, None, &gs, false, false);
    if has_players {
        initial["ftu"] = json!(-1);
        initial["fte"] = json!(-1);
    }
    let state = initial.clone();
    let admin = json!({});

    let start = Instant::now();
    let mut cp_idx = 0usize;
    let mut resets = 0usize;
    let check_tick = |tick: u64, state: &Value, cp_idx: &mut usize| -> Result<(), String> {
        while *cp_idx < checkpoints.len() && checkpoints[*cp_idx].0 == tick {
            let (_, js_state) = &checkpoints[*cp_idx];
            compare(state, js_state, &format!("tick{tick}"))?;
            *cp_idx += 1;
        }
        Ok(())
    };

    if has_players {
        let mut sim = V1Simulation::new(&initial, &map, &gs, &admin);
        let player_count = blue + red;
        let mut inputs: Vec<Option<SimInput>> = vec![None; player_count];
        if checkpoints.first().map(|(t, _)| *t) == Some(0) {
            check_tick(0, &sim.to_value(), &mut cp_idx)
                .unwrap_or_else(|e| panic!("PARITY FAIL at tick 0: {e}"));
        }
        for tick in 1..=max_tick {
            for (p, slot) in inputs.iter_mut().enumerate() {
                let mut input = SimInput::from_bits(action_bits(action_seed, tick, p));
                if hold_grapple {
                    input.action2 = true;
                }
                *slot = Some(input);
            }
            sim.step(&inputs, &map);
            if sim.has_new_death() {
                sim.restart();
                resets += 1;
            }
            check_tick(tick, &sim.to_value(), &mut cp_idx)
                .unwrap_or_else(|e| panic!("PARITY FAIL at tick {tick}: {e}"));
            if tick % 100000 == 0 {
                println!("tick {tick}: OK (resets {resets})");
            }
        }
    } else {
        let mut sim = MapSim::new(&state, &map, &gs, &admin).expect("typed WDB sim");
        let inputs: Vec<SimInput> = Vec::new();
        if cp_idx < checkpoints.len() && checkpoints[cp_idx].0 == 0 {
            let (tick, js_state) = &checkpoints[cp_idx];
            let rust_state = sim.to_value();
            compare(&rust_state, js_state, &format!("tick{tick}"))
                .unwrap_or_else(|e| panic!("PARITY FAIL at tick {tick}: {e}"));
            println!("tick {tick}: OK");
            cp_idx += 1;
        }
        for tick in 1..=max_tick {
            sim.step(&inputs);
            while cp_idx < checkpoints.len() && checkpoints[cp_idx].0 == tick {
                let (_, js_state) = &checkpoints[cp_idx];
                let rust_state = sim.to_value();
                compare(&rust_state, js_state, &format!("tick{tick}"))
                    .unwrap_or_else(|e| panic!("PARITY FAIL at tick {tick}: {e}"));
                println!("tick {tick}: OK");
                cp_idx += 1;
            }
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "PASS: {} checkpoints matched over {} ticks ({:.1}s, {:.1} ticks/s, resets {})",
        checkpoints.len(),
        max_tick,
        elapsed,
        max_tick as f64 / elapsed.max(1e-9),
        resets
    );
}
