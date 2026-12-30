//! Compare the exact dynamic-tree engine with the fast direct-detection engine.
//!
//! Usage:
//!   cargo bench --offline --bench fast_mismatch -- \
//!       [--blue N] [--red N] [--seed S] [--rounds R] [--round-ticks T] \
//!       [--frames F] [--windows W] [--horizon H] [--speed-ticks V]
//!
//! Benchmark 1: simulate rounds on the exact engine, then replay each round on
//! the fast engine and find the first mismatching frame.
//! Benchmark 2: take one exact trajectory, then for each sampled frame start the
//! fast engine from that exact state and compare the next 60 ticks.

use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, FastSimulation, SimInput, Simulation};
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
    Err("could not locate the WDB map (pass --map FILE.json)".into())
}

fn action_bits(seed: u32, tick: u64, player: usize) -> u8 {
    let mut x = seed
        ^ (tick as u32).wrapping_mul(0x9e37_79b1)
        ^ ((player as u32) + 1).wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 63) as u8
}

fn fill_inputs_for_tick(
    buf: &mut Vec<Option<SimInput>>,
    player_count: usize,
    seed: u32,
    tick: u64,
    hold_grapple: bool,
) {
    buf.clear();
    for p in 0..player_count {
        let mut input = SimInput::from_bits(action_bits(seed, tick, p));
        if hold_grapple {
            input.action2 = true;
        }
        buf.push(Some(input));
    }
}

fn inputs_for_tick(
    player_count: usize,
    seed: u32,
    tick: u64,
    hold_grapple: bool,
) -> Vec<Option<SimInput>> {
    let mut buf = Vec::with_capacity(player_count);
    fill_inputs_for_tick(&mut buf, player_count, seed, tick, hold_grapple);
    buf
}

/// First differing JSON leaf path between two states.
fn first_diff(got: &Value, want: &Value, path: &str) -> Option<String> {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let x = a.as_f64().unwrap_or(f64::NAN);
            let y = b.as_f64().unwrap_or(f64::NAN);
            if x != y {
                return Some(format!("{path}: fast={x:?} exact={y:?}"));
            }
            None
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!("{path}: len fast={} exact={}", a.len(), b.len()));
            }
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                if let Some(d) = first_diff(x, y, &format!("{path}[{i}]")) {
                    return Some(d);
                }
            }
            None
        }
        (Value::Object(a), Value::Object(b)) => {
            let skip = |k: &str| k == "sts";
            let a_keys = a.keys().filter(|k| !skip(k)).count();
            let b_keys = b.keys().filter(|k| !skip(k)).count();
            if a_keys != b_keys {
                return Some(format!(
                    "{path}: key count fast={} exact={}",
                    a_keys, b_keys
                ));
            }
            for (k, x) in a.iter() {
                if skip(k) {
                    continue;
                }
                match b.get(k) {
                    Some(y) => {
                        if let Some(d) = first_diff(x, y, &format!("{path}.{k}")) {
                            return Some(d);
                        }
                    }
                    None => return Some(format!("{path}.{k}: missing in exact")),
                }
            }
            None
        }
        _ => {
            if got != want {
                Some(format!("{path}: fast={got} exact={want}"))
            } else {
                None
            }
        }
    }
}

/// Max Euclidean position deviation (pixels/map units) between two states over
/// discs and physics map bodies.
fn max_position_deviation(fast: &Value, exact: &Value) -> f64 {
    fn pair(v: &Value) -> Option<(f64, f64)> {
        let a = v.as_array()?;
        Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
    }
    let mut max_d = 0.0f64;
    let mut compare_paths = |a: Option<&Value>, b: Option<&Value>, xy: bool| {
        let (Some(a), Some(b)) = (a, b) else { return };
        let (Value::Array(a), Value::Array(b)) = (a, b) else {
            return;
        };
        for (x, y) in a.iter().zip(b.iter()) {
            let (Some(x), Some(y)) = (x.as_object(), y.as_object()) else {
                continue;
            };
            if xy {
                let (Some(px), Some(py)) = (
                    pair(x.get("p").unwrap_or(&Value::Null)),
                    pair(y.get("p").unwrap_or(&Value::Null)),
                ) else {
                    continue;
                };
                let d = ((px.0 - py.0).powi(2) + (px.1 - py.1).powi(2)).sqrt();
                if d > max_d {
                    max_d = d;
                }
            } else {
                let (Some(xx), Some(xy_)) = (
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
                let d = ((xx - yx).powi(2) + (xy_ - yy).powi(2)).sqrt();
                if d > max_d {
                    max_d = d;
                }
            }
        }
    };
    // Discs: fast positions are x/y.
    compare_paths(fast.get("discs"), exact.get("discs"), false);
    // Physics bodies: position p = [x,y].
    let fb = fast.get("physics").and_then(|p| p.get("bodies"));
    let eb = exact.get("physics").and_then(|p| p.get("bodies"));
    compare_paths(fb, eb, true);
    max_d
}

fn make_initial(map: &MapFile, blue: usize, red: usize, gs: &Value) -> Value {
    let mut players = Vec::with_capacity(blue + red);
    for p in 0..blue {
        players.push(json!({"id": p, "team": 3}));
    }
    for p in 0..red {
        players.push(json!({"id": blue + p, "team": 2}));
    }
    let players_value = Value::Array(players);
    let mut initial = create_new_state(&players_value, map, 0, None, gs, false, false);
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    initial
}

fn new_sim(initial: &Value, map: &MapFile, gs: &Value, admin: &Value, fast: bool) -> Simulation {
    let mut sim = Simulation::new(initial, map, gs, admin);
    sim.set_fast_contacts(fast);
    sim
}

fn new_fast_sim(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> FastSimulation {
    FastSimulation::new(initial, map, gs, admin)
}

struct RoundData {
    start_state: Value,
    inputs: Vec<Vec<Option<SimInput>>>,
    states: Vec<Value>,
}

fn benchmark_rounds(
    map: &MapFile,
    initial: &Value,
    gs: &Value,
    admin: &Value,
    player_count: usize,
    seed: u32,
    rounds: usize,
    round_ticks: usize,
    deviation_tolerance: f64,
    hold_grapple: bool,
) {
    // Simulate rounds on the exact engine and record every frame.
    let mut exact = new_sim(initial, map, gs, admin, false);
    let mut tick_abs = 0u64;
    let mut round_data: Vec<RoundData> = Vec::new();
    for _ in 0..rounds {
        let start_state = exact.to_value();
        let mut inputs = Vec::new();
        let mut states = Vec::new();
        for _ in 0..round_ticks {
            let ins = inputs_for_tick(player_count, seed, tick_abs, hold_grapple);
            tick_abs += 1;
            exact.step(&ins, map);
            let state = exact.to_value();
            inputs.push(ins);
            states.push(state);
            if exact.has_new_death() {
                break;
            }
        }
        round_data.push(RoundData {
            start_state,
            inputs,
            states,
        });
        exact.restart();
    }

    let total_frames: usize = round_data.iter().map(|r| r.states.len()).sum();
    let mut round_full_match = 0usize;
    let mut total_matched_frames = 0usize;
    let mut first_mismatch_ticks = Vec::new();
    let mut round_max_deviations = Vec::new();
    let mut printed = 0usize;
    for (ri, round) in round_data.iter().enumerate() {
        let mut fast = new_fast_sim(&round.start_state, map, gs, admin);
        let mut first_mismatch: Option<(usize, String)> = None;
        let mut matched = 0usize;
        let mut round_max_dev = 0.0f64;
        for (fi, ins) in round.inputs.iter().enumerate() {
            fast.step(ins, map);
            let got = fast.to_value();
            let dev = max_position_deviation(&got, &round.states[fi]);
            if dev > round_max_dev {
                round_max_dev = dev;
            }
            match first_diff(&got, &round.states[fi], "$") {
                None => matched += 1,
                Some(diff) => {
                    first_mismatch = Some((fi + 1, diff));
                    break;
                }
            }
        }
        total_matched_frames += matched;
        round_max_deviations.push(round_max_dev);
        if first_mismatch.is_none() {
            round_full_match += 1;
        }
        if printed < 8 {
            match &first_mismatch {
                Some((tick, diff)) => {
                    println!(
                        "  round {:>2}: {} frames, matched {}, FIRST MISMATCH at frame {} ({})",
                        ri,
                        round.states.len(),
                        matched,
                        tick,
                        diff
                    );
                }
                None => println!(
                    "  round {:>2}: {} frames, matched all",
                    ri,
                    round.states.len()
                ),
            }
            printed += 1;
        }
        if let Some((t, _)) = first_mismatch {
            first_mismatch_ticks.push(t);
        }
    }
    let mean_first_mismatch = if first_mismatch_ticks.is_empty() {
        0.0
    } else {
        first_mismatch_ticks.iter().sum::<usize>() as f64 / first_mismatch_ticks.len() as f64
    };
    let min_first = first_mismatch_ticks.iter().copied().min().unwrap_or(0);
    let max_dev = round_max_deviations.iter().cloned().fold(0.0f64, f64::max);
    let mean_dev = if round_max_deviations.is_empty() {
        0.0
    } else {
        round_max_deviations.iter().sum::<f64>() / round_max_deviations.len() as f64
    };
    let rounds_within = round_max_deviations
        .iter()
        .filter(|d| **d <= deviation_tolerance)
        .count();
    println!(
        "Method 1 (round replay): {} rounds, {} exact frames; fully matching rounds {}/{}; \
         matched frames {}/{} ({:.1}%); first mismatch frame mean {:.2}, min {}",
        rounds,
        total_frames,
        round_full_match,
        rounds,
        total_matched_frames,
        total_frames,
        100.0 * total_matched_frames as f64 / total_frames.max(1) as f64,
        mean_first_mismatch,
        min_first
    );
    println!(
        "  tolerance: max deviation per round mean {:.3} max {:.3}; within {} px: {}/{}",
        mean_dev, max_dev, deviation_tolerance, rounds_within, rounds
    );
}

fn benchmark_rewind(
    map: &MapFile,
    initial: &Value,
    gs: &Value,
    admin: &Value,
    player_count: usize,
    seed: u32,
    frames: usize,
    windows: usize,
    horizon: usize,
    deviation_tolerance: f64,
    hold_grapple: bool,
) {
    let mut exact = new_sim(initial, map, gs, admin, false);
    let mut states = Vec::with_capacity(frames + 1);
    let mut inputs = Vec::with_capacity(frames);
    states.push(exact.to_value());
    for k in 0..frames {
        let ins = inputs_for_tick(player_count, seed, k as u64 + 1, hold_grapple);
        exact.step(&ins, map);
        inputs.push(ins);
        states.push(exact.to_value());
    }
    if frames < horizon {
        println!("Method 2 (per-frame rewind): trajectory too short for horizon");
        return;
    }
    let max_start = frames - horizon;
    let mut starts: Vec<usize> = Vec::new();
    if windows >= max_start + 1 {
        starts.extend(0..=max_start);
    } else if windows <= 1 {
        starts.push(0);
    } else {
        for w in 0..windows {
            starts.push((w * max_start) / (windows - 1));
        }
    }
    let mut full_matches = 0usize;
    let mut failure_steps = Vec::new();
    let mut window_max_deviations = Vec::new();
    let mut printed = 0usize;
    for &k in starts.iter() {
        let mut fast = new_fast_sim(&states[k], map, gs, admin);
        let mut failed_at = None;
        let mut matched = 0usize;
        let mut window_max_dev = 0.0f64;
        for j in 1..=horizon {
            fast.step(&inputs[k + j - 1], map);
            let got = fast.to_value();
            let dev = max_position_deviation(&got, &states[k + j]);
            if dev > window_max_dev {
                window_max_dev = dev;
            }
            match first_diff(&got, &states[k + j], "$") {
                None => matched += 1,
                Some(diff) => {
                    failed_at = Some((j, diff));
                    break;
                }
            }
        }
        window_max_deviations.push(window_max_dev);
        if failed_at.is_none() {
            full_matches += 1;
        } else if let Some((j, _)) = &failed_at {
            failure_steps.push(*j);
        }
        if printed < 8 {
            match &failed_at {
                Some((step, diff)) => println!(
                    "  window start {:>3}: matched {}/{} steps, FIRST MISMATCH at +{} ({})",
                    k, matched, horizon, step, diff
                ),
                None => println!("  window start {:>3}: matched all {} steps", k, horizon),
            }
            printed += 1;
        }
    }
    let mean_fail = if failure_steps.is_empty() {
        0.0
    } else {
        failure_steps.iter().sum::<usize>() as f64 / failure_steps.len() as f64
    };
    let max_window_dev = window_max_deviations.iter().cloned().fold(0.0f64, f64::max);
    let within = window_max_deviations
        .iter()
        .filter(|d| **d <= deviation_tolerance)
        .count();
    println!(
        "Method 2 (per-frame rewind, horizon {}): {} windows; all-{} matching {}/{}; \
         first mismatch step mean {:.2}{}",
        horizon,
        starts.len(),
        horizon,
        full_matches,
        starts.len(),
        mean_fail,
        if failure_steps.is_empty() {
            String::new()
        } else {
            format!(
                ", min {}, max {}",
                failure_steps.iter().copied().min().unwrap_or(0),
                failure_steps.iter().copied().max().unwrap_or(0)
            )
        }
    );
    println!(
        "  tolerance: max deviation over {} ticks worst {:.3} px; within {} px: {}/{} windows",
        horizon,
        max_window_dev,
        deviation_tolerance,
        within,
        starts.len()
    );
}

fn benchmark_speed(
    map: &MapFile,
    initial: &Value,
    gs: &Value,
    admin: &Value,
    player_count: usize,
    seed: u32,
    ticks: u64,
    engine: &str,
    hold_grapple: bool,
) {
    let modes: &[bool] = match engine {
        "exact" => &[false],
        "fast" => &[true],
        _ => &[false, true],
    };
    for &fast in modes {
        let mut sim = new_sim(initial, map, gs, admin, fast);
        let mut n = 0u64;
        let mut ins = Vec::with_capacity(player_count);
        let start = Instant::now();
        for tick in 1..=ticks {
            fill_inputs_for_tick(&mut ins, player_count, seed, tick, hold_grapple);
            sim.step(&ins, map);
            if sim.has_new_death() {
                sim.restart();
                n += 1;
            }
        }
        let elapsed = start.elapsed().as_secs_f64();
        println!(
            "Speed ({} engine): {} ticks in {:.3} s -> {:.0} ticks/s (resets {})",
            if fast { "fast" } else { "exact" },
            ticks,
            elapsed,
            ticks as f64 / elapsed,
            n
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut map_path: Option<PathBuf> = None;
    let mut blue = 2usize;
    let mut red = 2usize;
    let mut seed = 1u32;
    let mut rounds = 20usize;
    let mut round_ticks = 400usize;
    let mut frames = 240usize;
    let mut windows = 32usize;
    let mut horizon = 60usize;
    let mut speed_ticks = 120_000u64;
    let mut speed_engine = String::from("both");
    let mut deviation_tolerance = 10.0f64;
    let mut mode = String::from("b");
    let mut hold_grapple = false;
    let mut i = 0usize;
    while i < args.len() {
        let take = |i: &mut usize| -> &str {
            *i += 1;
            args.get(*i).map(String::as_str).unwrap_or("")
        };
        match args[i].as_str() {
            "--map" => map_path = Some(PathBuf::from(take(&mut i))),
            "--blue" => blue = take(&mut i).parse().unwrap_or(2),
            "--red" => red = take(&mut i).parse().unwrap_or(2),
            "--seed" => seed = take(&mut i).parse().unwrap_or(1),
            "--rounds" => rounds = take(&mut i).parse().unwrap_or(20),
            "--round-ticks" => round_ticks = take(&mut i).parse().unwrap_or(400),
            "--frames" => frames = take(&mut i).parse().unwrap_or(240),
            "--windows" => windows = take(&mut i).parse().unwrap_or(32),
            "--horizon" => horizon = take(&mut i).parse().unwrap_or(60),
            "--speed-ticks" => speed_ticks = take(&mut i).parse().unwrap_or(120_000),
            "--speed-engine" => speed_engine = take(&mut i).to_string(),
            "--deviation" => deviation_tolerance = take(&mut i).parse().unwrap_or(10.0),
            "--mode" => mode = take(&mut i).to_string(),
            "--hold-grapple" => hold_grapple = true,
            "--bench" => {}
            "--help" | "-h" => {
                println!("fast_mismatch [--map FILE] [--blue N] [--red N] [--seed S] [--rounds R] [--round-ticks T] [--frames F] [--windows W] [--horizon H] [--speed-ticks V]");
                return;
            }
            other => panic!("unknown argument: {other}"),
        }
        i += 1;
    }
    let map_path = map_path.unwrap_or_else(|| find_wdb_map().expect("WDB map"));
    let map = MapFile::load(&map_path).expect("load map");
    let gs = json!({
        "map": "",
        "gt": 2,
        "wl": 3,
        "q": false,
        "tl": false,
        "tea": true,
        "ga": "b",
        "mo": mode,
        "bal": []
    });
    let admin = json!({});
    let initial = make_initial(&map, blue, red, &gs);
    let player_count = blue + red;

    benchmark_rounds(
        &map,
        &initial,
        &gs,
        &admin,
        player_count,
        seed,
        rounds,
        round_ticks,
        deviation_tolerance,
        hold_grapple,
    );
    benchmark_rewind(
        &map,
        &initial,
        &gs,
        &admin,
        player_count,
        seed,
        frames,
        windows,
        horizon,
        deviation_tolerance,
        hold_grapple,
    );
    if speed_ticks > 0 {
        benchmark_speed(
            &map,
            &initial,
            &gs,
            &admin,
            player_count,
            seed,
            speed_ticks,
            &speed_engine,
            hold_grapple,
        );
    }
}
