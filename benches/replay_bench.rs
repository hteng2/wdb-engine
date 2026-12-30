//! Replay parity check for a recorded replay.
//!
//! Usage:
//!   cargo bench --offline --bench replay_bench -- \
//!       [--replay FILE.json] [--map FILE.json] [--max-frames N] \
//!       [--check all|generic|v1-v2]
//!
//! Decodes the replay's base64 sparse input stream, reconstructs dense
//! per-frame input bitmasks, then steps:
//!   * the V1 engine (`V1Simulation`),
//!   * the generic reference port (`step_in_place_cached`) when requested,
//!   * the V2 engine (`V2Simulation`) when requested.
//!
//! It reports V1-vs-generic parity (ignoring top-level `mm` metadata and the
//! visual-only `shk` screen-shake field) and V1-vs-V2 state equality on every
//! frame (ignoring `shk`).

use bonk_game::game::codec::base64_decode;
use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{step_in_place_cached, SimInput, StepCache, V1Simulation};
use bonk_game::game::v2::V2Simulation;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckMode {
    All,
    Generic,
    V1V2,
}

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

fn collect_replay_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    fn visit(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                visit(&path, files)?;
            } else if path.extension().is_some_and(|ext| ext == "json") {
                files.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    visit(dir, &mut files)?;
    files.sort();
    Ok(files)
}

fn first_replay() -> PathBuf {
    for dir in ["replays", "../replays"] {
        let Ok(files) = collect_replay_files(Path::new(dir)) else {
            continue;
        };
        if let Some(path) = files.into_iter().next() {
            return path;
        }
    }
    panic!("no replay files found under replays/");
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
        // Trailing state-change events may sit exactly at the exclusive frame
        // end (`frame == es`); they do not affect any simulated frame.
        if frame >= frames {
            continue;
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

fn is_skipped(key: &str, skip: &[&str]) -> bool {
    skip.iter().any(|s| *s == key)
}

/// Compare two state objects ignoring selected top-level keys.
fn equal_ignoring_top_keys(a: &Value, b: &Value, skip: &[&str]) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let a_keys = a.keys().filter(|k| !is_skipped(k, skip)).count();
            let b_keys = b.keys().filter(|k| !is_skipped(k, skip)).count();
            if a_keys != b_keys {
                return false;
            }
            a.iter()
                .filter(|(k, _)| !is_skipped(k, skip))
                .all(|(k, v)| b.get(k).is_some_and(|w| equal_semantic(v, w)))
        }
        _ => equal_semantic(a, b),
    }
}

/// Exact JSON equality ignoring selected top-level keys.
fn exact_ignoring_top_keys(a: &Value, b: &Value, skip: &[&str]) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let a_keys = a.keys().filter(|k| !is_skipped(k, skip)).count();
            let b_keys = b.keys().filter(|k| !is_skipped(k, skip)).count();
            if a_keys != b_keys {
                return false;
            }
            a.iter()
                .filter(|(k, _)| !is_skipped(k, skip))
                .all(|(k, v)| b.get(k) == Some(v))
        }
        _ => a == b,
    }
}

fn first_diff_ignoring_top_keys(got: &Value, want: &Value, skip: &[&str]) -> Option<String> {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            let a_keys = a.keys().filter(|k| !is_skipped(k, skip)).count();
            let b_keys = b.keys().filter(|k| !is_skipped(k, skip)).count();
            if a_keys != b_keys {
                return Some(format!("$: key count got={a_keys} want={b_keys}"));
            }
            for (k, v) in a.iter().filter(|(k, _)| !is_skipped(k, skip)) {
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

fn usage() {
    println!(
        "Usage:\n\
         \x20 replay_bench [--replay FILE.json] [--map FILE.json] [--max-frames N]\n\
         \x20              [--check all|generic|v1-v2]"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut replay_path: Option<PathBuf> = None;
    let mut map_path: Option<PathBuf> = None;
    let mut max_frames: Option<usize> = None;
    let mut check = CheckMode::All;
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
            "--check" => {
                i += 1;
                check = match args.get(i).map(String::as_str) {
                    Some("all") => CheckMode::All,
                    Some("generic") => CheckMode::Generic,
                    Some("v1-v2") | Some("v1_v2") => CheckMode::V1V2,
                    other => {
                        eprintln!("invalid --check value: {other:?}");
                        std::process::exit(2);
                    }
                };
            }
            "--bench" => {}
            "--help" | "-h" => {
                usage();
                return;
            }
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
    let mut v1 = V1Simulation::new(&starting_state, &map, &game_settings, &admin);
    let want_v2 = check != CheckMode::Generic;
    let want_generic = check != CheckMode::V1V2;
    let mut v2 = want_v2.then(|| V2Simulation::new(&starting_state, &map, &game_settings, &admin));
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

    let mut generic_parity_frames = 0usize;
    let mut generic_parity_no_meta_frames = 0usize;
    let mut generic_first_diff: Option<(usize, String)> = None;
    let mut generic_first_diff_no_meta: Option<(usize, String)> = None;
    let mut v2_matching_frames = 0usize;
    let mut v2_first_diff: Option<(usize, String)> = None;
    let mut v1_time = 0.0f64;
    let mut v2_time = 0.0f64;
    let mut generic_time = 0.0f64;

    for frame in 0..frames {
        let input = &dense[frame];

        let t = Instant::now();
        v1.step(input, &map);
        v1_time += t.elapsed().as_secs_f64();
        let v1_state = (want_v2 || want_generic).then(|| v1.to_value());

        if want_generic {
            let t = Instant::now();
            generic = step_in_place_cached(
                &mut generic,
                input,
                &admin,
                &map,
                &game_settings,
                &mut generic_cache,
            );
            generic_time += t.elapsed().as_secs_f64();
            let v1_state = v1_state.as_ref().expect("v1 state");
            if *v1_state == generic {
                generic_parity_frames += 1;
                generic_parity_no_meta_frames += 1;
            } else {
                if generic_first_diff.is_none() {
                    let d = first_diff(&generic, v1_state, "$").unwrap_or_default();
                    generic_first_diff = Some((frame + 1, d));
                }
                if equal_ignoring_top_keys(&generic, v1_state, &["mm", "shk"]) {
                    generic_parity_no_meta_frames += 1;
                } else if generic_first_diff_no_meta.is_none() {
                    let d = first_diff_ignoring_top_keys(&generic, v1_state, &["mm", "shk"])
                        .unwrap_or_default();
                    generic_first_diff_no_meta = Some((frame + 1, d));
                }
            }
        }

        if want_v2 {
            let sim = v2.as_mut().expect("v2 engine");
            let t = Instant::now();
            sim.step(input, &map);
            v2_time += t.elapsed().as_secs_f64();
            let v2_state = sim.to_value();
            let v1_state = v1_state.as_ref().expect("v1 state");
            if exact_ignoring_top_keys(&v2_state, v1_state, &["shk"]) {
                v2_matching_frames += 1;
            } else if v2_first_diff.is_none() {
                let d =
                    first_diff_ignoring_top_keys(&v2_state, v1_state, &["shk"]).unwrap_or_default();
                v2_first_diff = Some((frame + 1, d));
            }
        }
    }

    if want_generic {
        println!("v1 vs generic-reference: {generic_parity_frames}/{frames} frames identical");
        if let Some((f, d)) = &generic_first_diff {
            println!("  first diff at frame {f}: {d}");
        }
        println!(
            "v1 vs generic-reference (ignoring mm metadata and shk): {generic_parity_no_meta_frames}/{frames} frames identical"
        );
        if let Some((f, d)) = &generic_first_diff_no_meta {
            println!("  first non-mm/shk diff at frame {f}: {d}");
        }
    }
    if want_v2 {
        println!("v1 vs v2 (ignoring shk): {v2_matching_frames}/{frames} frames identical");
        if let Some((f, d)) = &v2_first_diff {
            println!("  first non-shk diff at frame {f}: {d}");
        }
    }
    if frames > 0 {
        let mut parts = Vec::new();
        parts.push(format!(
            "v1 {:.1} us/tick ({:.0} ticks/s)",
            v1_time / frames as f64 * 1e6,
            frames as f64 / v1_time
        ));
        if want_v2 {
            parts.push(format!(
                "v2 {:.1} us/tick ({:.0} ticks/s)",
                v2_time / frames as f64 * 1e6,
                frames as f64 / v2_time
            ));
        }
        if want_generic {
            parts.push(format!(
                "generic {:.1} us/tick ({:.0} ticks/s)",
                generic_time / frames as f64 * 1e6,
                frames as f64 / generic_time
            ));
        }
        println!("step time: {}", parts.join(", "));
    }
}
