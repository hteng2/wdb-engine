//! Benchmark engine accuracy on a recorded replay.
//!
//! Usage:
//!   cargo bench --offline --bench replay_bench -- \
//!       [--replay FILE.json] [--map FILE.json] [--max-frames N]
//!
//! Decodes the replay's base64 sparse input stream, reconstructs dense
//! per-frame input bitmasks, then runs every frame through:
//!   * the generic reference port (`step_in_place_cached`),
//!   * the exact engine (`Simulation`),
//!   * the fast engine (`FastSimulation`),
//!   * the V2 engine (`V2Simulation`).
//! It reports exact-vs-generic and exact-vs-v2 parity and fast-vs-exact
//! position deviation.

use bonk_game::game::codec::base64_decode;
use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{
    step_in_place_cached, FastSimulation, SimInput, Simulation, StepCache,
};
use bonk_game::game::v2::V2Simulation;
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
    Err("could not locate WDB map (pass --map FILE.json)".into())
}

fn first_replay() -> PathBuf {
    for dir in ["replays", "../replays"] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
            .collect();
        files.sort();
        if let Some(path) = files.into_iter().next() {
            return path;
        }
    }
    PathBuf::from("replays/bonkverse-replay-6-392871.json")
}

fn decode_replay_inputs(
    b64: &str,
    frames: usize,
    slot_count: usize,
) -> Result<Vec<Vec<Option<SimInput>>>, String> {
    let bytes = base64_decode(b64.as_bytes())?;
    if bytes.len() < 2 {
        return Err("inputs payload too short".into());
    }
    let count = u16::from_be_bytes([bytes[0], bytes[1]]) as usize;
    if bytes.len() != 2 + count * 7 {
        return Err(format!(
            "inputs payload length mismatch: count={count} len={}",
            bytes.len()
        ));
    }
    let mut per_frame: Vec<Vec<(usize, u8)>> = vec![Vec::new(); frames];
    let mut max_player: Option<usize> = None;
    for i in 0..count {
        let off = 2 + i * 7;
        let player = u16::from_be_bytes([bytes[off], bytes[off + 1]]) as usize;
        let frame = u32::from_be_bytes([
            bytes[off + 2],
            bytes[off + 3],
            bytes[off + 4],
            bytes[off + 5],
        ]) as usize;
        let bits = bytes[off + 6];
        if frame >= frames {
            return Err(format!("input frame {frame} >= frame count {frames}"));
        }
        max_player = Some(max_player.map_or(player, |m| m.max(player)));
        per_frame[frame].push((player, bits));
    }
    // Replays can carry input events for slots beyond the starting state's
    // array length (e.g. a player who joined later); step ignores out-of-range
    // slots, so widen the dense input table to decode them faithfully.
    let slot_count = slot_count.max(max_player.map_or(0, |m| m + 1));
    let mut current = vec![None::<u8>; slot_count];
    let mut dense = Vec::with_capacity(frames);
    for frame_events in per_frame {
        for (player, bits) in frame_events {
            current[player] = Some(bits);
        }
        dense.push(
            current
                .iter()
                .map(|bits| bits.map(SimInput::from_bits))
                .collect(),
        );
    }
    Ok(dense)
}

/// Structural equality treating numbers by f64 value, so integer/float JSON
/// spelling differences (`0` vs `0.0`) don't count as mismatches.
fn equal_semantic(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            a.as_f64().unwrap_or(f64::NAN) == b.as_f64().unwrap_or(f64::NAN)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equal_semantic(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|w| equal_semantic(v, w)))
        }
        _ => a == b,
    }
}

/// Compare two state objects ignoring one top-level key (e.g. map metadata).
fn equal_ignoring_top_key(a: &Value, b: &Value, skip: &str) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let a_keys = a.keys().filter(|k| k.as_str() != skip).count();
            let b_keys = b.keys().filter(|k| k.as_str() != skip).count();
            if a_keys != b_keys {
                return false;
            }
            a.iter()
                .filter(|(k, _)| k.as_str() != skip)
                .all(|(k, v)| b.get(k).is_some_and(|w| equal_semantic(v, w)))
        }
        _ => equal_semantic(a, b),
    }
}

fn first_diff_ignoring_top_key(got: &Value, want: &Value, skip: &str) -> Option<String> {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            let a_keys = a.keys().filter(|k| k.as_str() != skip).count();
            let b_keys = b.keys().filter(|k| k.as_str() != skip).count();
            if a_keys != b_keys {
                return Some(format!("$: key count got={a_keys} want={b_keys}"));
            }
            for (k, v) in a.iter().filter(|(k, _)| k.as_str() != skip) {
                match b.get(k) {
                    Some(w) => {
                        if let Some(d) = first_diff(v, w, &format!("$.{k}")) {
                            return Some(d);
                        }
                    }
                    None => return Some(format!("$.{k}: missing in want")),
                }
            }
            None
        }
        _ => first_diff(got, want, "$"),
    }
}

fn first_diff(got: &Value, want: &Value, path: &str) -> Option<String> {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let x = a.as_f64().unwrap_or(f64::NAN);
            let y = b.as_f64().unwrap_or(f64::NAN);
            if x != y {
                return Some(format!("{path}: got={x:?} want={y:?}"));
            }
            None
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!("{path}: len got={} want={}", a.len(), b.len()));
            }
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                if let Some(d) = first_diff(x, y, &format!("{path}[{i}]")) {
                    return Some(d);
                }
            }
            None
        }
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in a {
                match b.get(k) {
                    Some(w) => {
                        if let Some(d) = first_diff(v, w, &format!("{path}.{k}")) {
                            return Some(d);
                        }
                    }
                    None => return Some(format!("{path}.{k}: missing in want")),
                }
            }
            for k in b.keys() {
                if !a.contains_key(k) {
                    return Some(format!("{path}.{k}: missing in got"));
                }
            }
            None
        }
        (Value::Bool(a), Value::Bool(b)) => {
            if a != b {
                Some(format!("{path}: got={a} want={b}"))
            } else {
                None
            }
        }
        (Value::Null, Value::Null) => None,
        (a, b) => {
            if a == b {
                None
            } else {
                Some(format!("{path}: got={a:?} want={b:?}"))
            }
        }
    }
}

fn max_position_deviation(a: &Value, b: &Value) -> f64 {
    fn pair(v: &Value) -> Option<(f64, f64)> {
        let arr = v.as_array()?;
        Some((arr.first()?.as_f64()?, arr.get(1)?.as_f64()?))
    }
    let mut max_d = 0.0f64;
    let mut compare_paths = |a: Option<&Value>, b: Option<&Value>, is_body: bool| {
        let (Some(a), Some(b)) = (a, b) else { return };
        let (Value::Array(a), Value::Array(b)) = (a, b) else {
            return;
        };
        for (x, y) in a.iter().zip(b.iter()) {
            let (Some(x), Some(y)) = (x.as_object(), y.as_object()) else {
                continue;
            };
            if is_body {
                let (Some(px), Some(py)) = (x.get("p").and_then(pair), y.get("p").and_then(pair))
                else {
                    continue;
                };
                let d = ((px.0 - py.0).powi(2) + (px.1 - py.1).powi(2)).sqrt();
                if d > max_d {
                    max_d = d;
                }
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
                if d > max_d {
                    max_d = d;
                }
            }
        }
    };
    compare_paths(a.get("discs"), b.get("discs"), false);
    compare_paths(
        a.get("physics").and_then(|p| p.get("bodies")),
        b.get("physics").and_then(|p| p.get("bodies")),
        true,
    );
    max_d
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut replay_path: Option<PathBuf> = None;
    let mut map_path: Option<PathBuf> = None;
    let mut max_frames: Option<usize> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--replay" => {
                i += 1;
                replay_path = args.get(i).map(PathBuf::from);
            }
            "--map" => {
                i += 1;
                map_path = args.get(i).map(PathBuf::from);
            }
            "--max-frames" => {
                i += 1;
                max_frames = args.get(i).and_then(|s| s.parse().ok());
            }
            "--bench" => {}
            other => {
                if replay_path.is_none() {
                    replay_path = Some(PathBuf::from(other));
                } else {
                    eprintln!("unknown argument: {other}");
                    std::process::exit(2);
                }
            }
        }
        i += 1;
    }
    let replay_path = replay_path.unwrap_or_else(first_replay);
    let map_path = map_path
        .or_else(|| find_wdb_map().ok())
        .expect("WDB map path");

    let replay: Value =
        serde_json::from_str(&std::fs::read_to_string(&replay_path).expect("read replay"))
            .expect("parse replay");
    let map = MapFile::load(&map_path).expect("load map");

    let starting_state = replay["startingState"].clone();
    let game_settings = replay["gameSettings"].clone();
    let total_frames = replay["es"].as_u64().unwrap_or(0) as usize;
    let frames = max_frames.map_or(total_frames, |m| m.min(total_frames));
    let slot_count = starting_state["discs"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0)
        .max(
            starting_state["players"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0),
        );
    let inputs_b64 = replay["inputs"].as_str().unwrap_or("");
    let dense = decode_replay_inputs(inputs_b64, total_frames, slot_count).expect("decode inputs");

    let admin = json!({});
    let mut exact = Simulation::new(&starting_state, &map, &game_settings, &admin);
    let mut fast = FastSimulation::new(&starting_state, &map, &game_settings, &admin);
    let mut v2 = V2Simulation::new(&starting_state, &map, &game_settings, &admin);
    let mut generic = starting_state.clone();
    let mut generic_cache = StepCache::default();

    println!(
        "replay: {} map={} frames={} (running {}) slots={}",
        replay_path.display(),
        map_path.display(),
        total_frames,
        frames,
        slot_count
    );
    println!(
        "settings: mo={} tea={} gt={} wl={} bal_len={}",
        replay["gameSettings"]["mo"],
        replay["gameSettings"]["tea"],
        replay["gameSettings"]["gt"],
        replay["gameSettings"]["wl"],
        replay["gameSettings"]["bal"]
            .as_array()
            .map_or(0, |a| a.len())
    );

    let mut exact_parity_frames = 0usize;
    let mut exact_parity_no_meta_frames = 0usize;
    let mut exact_first_diff: Option<(usize, String)> = None;
    let mut exact_first_diff_no_meta: Option<(usize, String)> = None;
    let mut fast_max_dev = 0.0f64;
    let mut fast_max_dev_frame = 0usize;
    let mut first_dev_gt_001: Option<usize> = None;
    let mut first_dev_gt_1: Option<usize> = None;
    let mut first_dev_gt_10: Option<usize> = None;
    let mut fast_first_diff: Option<(usize, String)> = None;
    let mut fast_matching_frames = 0usize;
    let mut v2_matching_frames = 0usize;
    let mut v2_first_diff: Option<(usize, String)> = None;
    let mut exact_deaths = 0usize;
    let mut fast_deaths = 0usize;
    let mut exact_death_frames = Vec::new();
    let mut fast_death_frames = Vec::new();
    let mut exact_resets = 0usize;
    let mut fast_resets = 0usize;
    let mut exact_last_rl = starting_state["rl"].as_i64().unwrap_or(0);
    let mut fast_last_rl = exact_last_rl;
    let mut exact_time = 0.0f64;
    let mut fast_time = 0.0f64;
    let mut v2_time = 0.0f64;
    let mut exact_states = Vec::with_capacity(frames + 1);
    exact_states.push(starting_state.clone());

    for frame in 0..frames {
        let input = &dense[frame];

        let t = Instant::now();
        exact.step(input, &map);
        exact_time += t.elapsed().as_secs_f64();
        let exact_new_death = exact.has_new_death();
        if exact_new_death {
            exact_deaths += 1;
            exact_death_frames.push(frame + 1);
        }
        let exact_state = exact.to_value();
        exact_states.push(exact_state.clone());
        let exact_rl = exact_state["rl"].as_i64().unwrap_or(0);
        if exact_rl < exact_last_rl {
            exact_resets += 1;
        }
        exact_last_rl = exact_rl;

        let t = Instant::now();
        fast.step(input, &map);
        fast_time += t.elapsed().as_secs_f64();
        let fast_new_death = fast.has_new_death();
        if fast_new_death {
            fast_deaths += 1;
            fast_death_frames.push(frame + 1);
        }
        let fast_state = fast.to_value();
        let t = Instant::now();
        v2.step(input, &map);
        v2_time += t.elapsed().as_secs_f64();
        let v2_state = v2.to_value();
        let fast_rl = fast_state["rl"].as_i64().unwrap_or(0);
        if fast_rl < fast_last_rl {
            fast_resets += 1;
        }
        fast_last_rl = fast_rl;

        // Generic reference port parity (exact engine should match bit-for-bit).
        generic = step_in_place_cached(
            &mut generic,
            input,
            &admin,
            &map,
            &game_settings,
            &mut generic_cache,
        );
        if exact_state == generic {
            exact_parity_frames += 1;
            exact_parity_no_meta_frames += 1;
        } else {
            if exact_first_diff.is_none() {
                let d = first_diff(&generic, &exact_state, "$").unwrap_or_default();
                exact_first_diff = Some((frame + 1, d));
            }
            if equal_ignoring_top_key(&generic, &exact_state, "mm") {
                exact_parity_no_meta_frames += 1;
            } else if exact_first_diff_no_meta.is_none() {
                let d =
                    first_diff_ignoring_top_key(&generic, &exact_state, "mm").unwrap_or_default();
                exact_first_diff_no_meta = Some((frame + 1, d));
            }
        }

        // V2 vs exact (must be bit-identical).
        if v2_state == exact_state {
            v2_matching_frames += 1;
        } else if v2_first_diff.is_none() {
            let d = first_diff(&v2_state, &exact_state, "$").unwrap_or_default();
            v2_first_diff = Some((frame + 1, d));
        }

        // Fast vs exact.
        if fast_state == exact_state {
            fast_matching_frames += 1;
        } else if fast_first_diff.is_none() {
            let d = first_diff(&fast_state, &exact_state, "$").unwrap_or_default();
            fast_first_diff = Some((frame + 1, d));
        }
        let dev = max_position_deviation(&fast_state, &exact_state);
        if dev > 0.01 && first_dev_gt_001.is_none() {
            first_dev_gt_001 = Some(frame + 1);
        }
        if dev > 1.0 && first_dev_gt_1.is_none() {
            first_dev_gt_1 = Some(frame + 1);
        }
        if dev > 10.0 && first_dev_gt_10.is_none() {
            first_dev_gt_10 = Some(frame + 1);
        }
        if dev > fast_max_dev {
            fast_max_dev = dev;
            fast_max_dev_frame = frame + 1;
        }
    }

    println!("exact vs generic-reference: {exact_parity_frames}/{frames} frames identical");
    if let Some((f, d)) = &exact_first_diff {
        println!("  first diff at frame {f}: {d}");
    }
    println!(
        "exact vs generic-reference (ignoring mm metadata): {exact_parity_no_meta_frames}/{frames} frames identical"
    );
    if let Some((f, d)) = &exact_first_diff_no_meta {
        println!("  first non-mm diff at frame {f}: {d}");
    }
    println!("exact vs v2: {v2_matching_frames}/{frames} frames identical");
    if let Some((f, d)) = &v2_first_diff {
        println!("  first diff at frame {f}: {d}");
    }
    println!("fast vs exact: {fast_matching_frames}/{frames} frames identical");
    if let Some((f, d)) = &fast_first_diff {
        println!("  first diff at frame {f}: {d}");
    }
    println!("  max position deviation: {fast_max_dev:.3} px (frame {fast_max_dev_frame})");
    println!(
        "  first dev > 0.01 px: {:?}, > 1 px: {:?}, > 10 px: {:?}",
        first_dev_gt_001, first_dev_gt_1, first_dev_gt_10
    );
    println!(
        "deaths: exact={exact_deaths} {exact_death_frames:?}, fast={fast_deaths} {fast_death_frames:?}"
    );
    println!("round resets: exact={exact_resets}, fast={fast_resets}");
    if exact_time > 0.0 {
        println!(
            "step time: exact {:.1} us/tick ({:.0} ticks/s), fast {:.1} us/tick ({:.0} ticks/s), v2 {:.1} us/tick ({:.0} ticks/s)",
            exact_time / frames as f64 * 1e6,
            frames as f64 / exact_time,
            fast_time / frames as f64 * 1e6,
            frames as f64 / fast_time,
            v2_time / frames as f64 * 1e6,
            frames as f64 / v2_time
        );
    }

    // Sliding 60-tick windows: start the fast engine from each exact frame and
    // replay the remaining inputs, matching the per-frame rewind benchmark.
    let horizon = 60usize.min(frames.max(1));
    let mut windows = 0usize;
    let mut within_10 = 0usize;
    let mut structural_mismatch_windows = 0usize;
    let mut worst_window = (0.0f64, 0usize);
    let mut sum_window_dev = 0.0f64;
    let presence = |s: &Value| -> Vec<bool> {
        s["discs"]
            .as_array()
            .map(|a| a.iter().map(|d| !d.is_null()).collect())
            .unwrap_or_default()
    };
    for start in 0..frames {
        let h = horizon.min(frames - start);
        let mut sim = FastSimulation::new(&exact_states[start], &map, &game_settings, &admin);
        let mut max_dev = 0.0f64;
        let mut presence_mismatch = false;
        for j in 0..h {
            sim.step(&dense[start + j], &map);
            let got = sim.to_value();
            let want = &exact_states[start + j + 1];
            let dev = max_position_deviation(&got, want);
            if dev > max_dev {
                max_dev = dev;
            }
            if presence(&got) != presence(want) {
                presence_mismatch = true;
            }
        }
        windows += 1;
        if max_dev <= 10.0 {
            within_10 += 1;
        }
        if presence_mismatch {
            structural_mismatch_windows += 1;
        }
        if max_dev > worst_window.0 {
            worst_window = (max_dev, start + 1);
        }
        sum_window_dev += max_dev;
    }
    if windows > 0 {
        println!(
            "60-tick rewind windows: {within_10}/{windows} within 10 px; mean max dev {:.3} px; worst {:.3} px (start frame {})",
            sum_window_dev / windows as f64,
            worst_window.0,
            worst_window.1
        );
        println!(
            "  windows with disc alive/dead presence mismatch vs exact: {structural_mismatch_windows}/{windows}"
        );
    }
}
