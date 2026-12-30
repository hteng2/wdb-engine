//! Replay throughput benchmark grouped by team size.
//!
//! Usage:
//!   cargo bench --offline --bench replay_throughput -- \
//!       [--replays DIR] [--map FILE.json] [--iters N] [--engine both|exact|fast|v2|all]
//!
//! Reads every `*.json` replay in `replays/` (default), skips byte-identical
//! duplicates, classifies each replay by its team sizes from
//! `startingState.players` (blue = team 3, red = team 2), then steps the
//! replay's full input stream through the engine. Team-size buckets are
//! unordered (e.g. a 3-blue/2-red game is grouped under `2v3`); each replay's
//! actual blue/red counts are printed alongside it.
//!
//! Reported throughput is the mean of the per-replay ticks/second values in a
//! bucket, with aggregate ticks/second (total ticks / total time) as a check.

use bonk_game::game::codec::base64_decode;
use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{FastSimulation, SimInput, Simulation};
use bonk_game::game::v2::V2Simulation;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TEAM_BLUE: u64 = 3;
const TEAM_RED: u64 = 2;
const DEFAULT_ITERS: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EngineChoice {
    Both,
    Exact,
    Fast,
    V2,
    All,
}

impl EngineChoice {
    fn exact(self) -> bool {
        matches!(
            self,
            EngineChoice::Both | EngineChoice::Exact | EngineChoice::All
        )
    }

    fn fast(self) -> bool {
        matches!(
            self,
            EngineChoice::Both | EngineChoice::Fast | EngineChoice::All
        )
    }

    fn v2(self) -> bool {
        matches!(self, EngineChoice::V2 | EngineChoice::All)
    }
}

struct ReplayData {
    path: PathBuf,
    frames: usize,
    starting_state: Value,
    game_settings: Value,
    inputs: Vec<Vec<Option<SimInput>>>,
    blue: usize,
    red: usize,
}

struct ReplayMeasurement {
    name: String,
    blue: usize,
    red: usize,
    frames: usize,
    exact_tps: Option<f64>,
    fast_tps: Option<f64>,
    v2_tps: Option<f64>,
    exact_secs: Option<f64>,
    fast_secs: Option<f64>,
    v2_secs: Option<f64>,
}

#[derive(Clone, Copy)]
struct BucketStats {
    mean_tps: f64,
    min_tps: f64,
    max_tps: f64,
    aggregate_tps: f64,
    us_per_tick: f64,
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

fn find_replays_dir() -> Result<PathBuf, String> {
    for candidate in ["replays", "../replays"] {
        let p = PathBuf::from(candidate);
        if p.is_dir() {
            return Ok(p);
        }
    }
    Err("could not locate replays directory (pass --replays DIR)".into())
}

fn decode_replay_inputs(
    b64: &str,
    frames: usize,
    slot_count: usize,
) -> Result<Vec<Vec<Option<SimInput>>>, String> {
    if b64.is_empty() {
        return Ok(vec![vec![None; slot_count]; frames]);
    }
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

/// Count players per team from the replay's starting state (falling back to
/// the player list if the state has no player slots).
fn team_sizes(replay: &Value) -> (usize, usize) {
    let players = replay
        .get("startingState")
        .and_then(|s| s.get("players"))
        .and_then(Value::as_array)
        .or_else(|| replay.get("playerArray").and_then(Value::as_array));
    let mut blue = 0usize;
    let mut red = 0usize;
    if let Some(players) = players {
        for player in players {
            match player.get("team").and_then(Value::as_u64) {
                Some(TEAM_BLUE) => blue += 1,
                Some(TEAM_RED) => red += 1,
                _ => {}
            }
        }
    }
    (blue, red)
}

fn load_replay(path: &Path) -> Result<ReplayData, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("{}: failed to read: {e}", path.display()))?;
    let replay: Value =
        serde_json::from_str(&content).map_err(|e| format!("{}: parse: {e}", path.display()))?;

    let starting_state = replay
        .get("startingState")
        .cloned()
        .ok_or_else(|| format!("{}: missing startingState", path.display()))?;
    let game_settings = replay
        .get("gameSettings")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let total_frames = replay.get("es").and_then(Value::as_u64).unwrap_or(0) as usize;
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
    let inputs_b64 = replay.get("inputs").and_then(Value::as_str).unwrap_or("");
    let inputs = decode_replay_inputs(inputs_b64, total_frames, slot_count)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (blue, red) = team_sizes(&replay);

    Ok(ReplayData {
        path: path.to_path_buf(),
        frames: total_frames,
        starting_state,
        game_settings,
        inputs,
        blue,
        red,
    })
}

fn run_exact(replay: &ReplayData, map: &MapFile, admin: &Value) -> Duration {
    let mut sim = Simulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    let start = Instant::now();
    for input in &replay.inputs {
        sim.step(input, map);
    }
    start.elapsed()
}

fn run_fast(replay: &ReplayData, map: &MapFile, admin: &Value) -> Duration {
    let mut sim = FastSimulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    let start = Instant::now();
    for input in &replay.inputs {
        sim.step(input, map);
    }
    start.elapsed()
}

fn run_v2(replay: &ReplayData, map: &MapFile, admin: &Value) -> Duration {
    let mut sim = V2Simulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    let start = Instant::now();
    for input in &replay.inputs {
        sim.step(input, map);
    }
    start.elapsed()
}

fn measure_replay(
    replay: &ReplayData,
    map: &MapFile,
    admin: &Value,
    iters: usize,
    engine: EngineChoice,
) -> ReplayMeasurement {
    let mut exact_tps = None;
    let mut fast_tps = None;
    let mut v2_tps = None;
    let mut exact_secs = None;
    let mut fast_secs = None;
    let mut v2_secs = None;

    if engine.exact() {
        // One untimed pass warms process-wide allocator/cache state.
        let _ = run_exact(replay, map, admin);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_exact(replay, map, admin);
        }
        let secs = total.as_secs_f64();
        exact_secs = Some(secs);
        exact_tps = Some((replay.frames * iters) as f64 / secs);
    }

    if engine.fast() {
        let _ = run_fast(replay, map, admin);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_fast(replay, map, admin);
        }
        let secs = total.as_secs_f64();
        fast_secs = Some(secs);
        fast_tps = Some((replay.frames * iters) as f64 / secs);
    }

    if engine.v2() {
        let _ = run_v2(replay, map, admin);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_v2(replay, map, admin);
        }
        let secs = total.as_secs_f64();
        v2_secs = Some(secs);
        v2_tps = Some((replay.frames * iters) as f64 / secs);
    }

    ReplayMeasurement {
        name: replay
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| replay.path.display().to_string()),
        blue: replay.blue,
        red: replay.red,
        frames: replay.frames,
        exact_tps,
        fast_tps,
        v2_tps,
        exact_secs,
        fast_secs,
        v2_secs,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EngineKind {
    Exact,
    Fast,
    V2,
}

fn bucket_stats(
    rows: &[ReplayMeasurement],
    iters: usize,
    kind: EngineKind,
) -> Option<BucketStats> {
    let value = |row: &ReplayMeasurement| match kind {
        EngineKind::Exact => (row.exact_tps, row.exact_secs),
        EngineKind::Fast => (row.fast_tps, row.fast_secs),
        EngineKind::V2 => (row.v2_tps, row.v2_secs),
    };
    let mut values = Vec::new();
    for row in rows {
        if let (Some(tps), Some(secs)) = value(row) {
            values.push((tps, secs));
        }
    }
    if values.is_empty() {
        return None;
    }
    let mean_tps = values.iter().map(|(tps, _)| *tps).sum::<f64>() / values.len() as f64;
    let min_tps = values
        .iter()
        .map(|(tps, _)| *tps)
        .fold(f64::INFINITY, f64::min);
    let max_tps = values
        .iter()
        .map(|(tps, _)| *tps)
        .fold(f64::NEG_INFINITY, f64::max);
    let total_ticks = rows.iter().map(|r| r.frames * iters).sum::<usize>() as f64;
    let total_secs = values.iter().map(|(_, secs)| *secs).sum::<f64>();
    let aggregate_tps = total_ticks / total_secs;
    Some(BucketStats {
        mean_tps,
        min_tps,
        max_tps,
        aggregate_tps,
        us_per_tick: 1e6 / mean_tps,
    })
}

fn print_engine_stats(label: &str, stats: BucketStats) {
    println!(
        "  {label:<12} avg {:.0} ticks/s ({:.2} us/tick; min {:.0}, max {:.0}; aggregate {:.0})",
        stats.mean_tps, stats.us_per_tick, stats.min_tps, stats.max_tps, stats.aggregate_tps
    );
}

fn usage() {
    println!(
        "Usage:\n\
         \x20 replay_throughput [--replays DIR] [--map FILE.json] [--iters N]\n\
         \x20                   [--engine both|exact|fast|v2|all]\n\
         \n\
         Steps every replay's full input stream and reports average throughput\n\
         (mean ticks/s across replays) for each team-size bucket.\n\
         Blue is team 3, red is team 2. Buckets are unordered (e.g. 2v3).\n\
         Default: replays/, WDB map, {DEFAULT_ITERS} iterations, both engines."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut replays_dir: Option<PathBuf> = None;
    let mut map_path: Option<PathBuf> = None;
    let mut iters = DEFAULT_ITERS;
    let mut engine = EngineChoice::Both;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (flag, inline_value) = match arg.split_once('=') {
            Some((f, v)) => (f, Some(v.to_string())),
            None => (arg, None),
        };
        let take_value = |i: &mut usize| -> Option<String> {
            if let Some(v) = inline_value.clone() {
                return Some(v);
            }
            *i += 1;
            args.get(*i).cloned()
        };
        match flag {
            "--replays" => match take_value(&mut i) {
                Some(v) => replays_dir = Some(PathBuf::from(v)),
                None => {
                    eprintln!("missing value for --replays");
                    std::process::exit(2);
                }
            },
            "--map" => match take_value(&mut i) {
                Some(v) => map_path = Some(PathBuf::from(v)),
                None => {
                    eprintln!("missing value for --map");
                    std::process::exit(2);
                }
            },
            "--iters" => match take_value(&mut i).and_then(|v| v.parse::<usize>().ok()) {
                Some(n) if n > 0 => iters = n,
                _ => {
                    eprintln!("invalid --iters value");
                    std::process::exit(2);
                }
            },
            "--engine" => match take_value(&mut i).as_deref() {
                Some("both") => engine = EngineChoice::Both,
                Some("exact") => engine = EngineChoice::Exact,
                Some("fast") => engine = EngineChoice::Fast,
                Some("v2") => engine = EngineChoice::V2,
                Some("all") => engine = EngineChoice::All,
                _ => {
                    eprintln!("invalid --engine value (expected both|exact|fast|v2|all)");
                    std::process::exit(2);
                }
            },
            "--bench" => {}
            "--help" | "-h" => {
                usage();
                return;
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let replays_dir = match replays_dir {
        Some(p) => p,
        None => match find_replays_dir() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        },
    };
    let map_path = match map_path {
        Some(p) => p,
        None => match find_wdb_map() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        },
    };
    let map = match MapFile::load(&map_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("failed to load map {}: {e}", map_path.display());
            std::process::exit(1);
        }
    };

    let mut files: Vec<PathBuf> = match std::fs::read_dir(&replays_dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
            .collect(),
        Err(e) => {
            eprintln!("failed to read {}: {e}", replays_dir.display());
            std::process::exit(1);
        }
    };
    files.sort();

    let admin = json!({});
    let mut seen_contents: HashSet<String> = HashSet::new();
    let mut duplicate_files: Vec<String> = Vec::new();
    let mut buckets: BTreeMap<(usize, usize), Vec<ReplayMeasurement>> = BTreeMap::new();

    for path in &files {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{}: failed to read: {e}", path.display());
                std::process::exit(1);
            }
        };
        if !seen_contents.insert(content) {
            duplicate_files.push(
                path.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
            );
            continue;
        }
        let replay = match load_replay(path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        let (min_team, max_team) = if replay.blue <= replay.red {
            (replay.blue, replay.red)
        } else {
            (replay.red, replay.blue)
        };
        let measurement = measure_replay(&replay, &map, &admin, iters, engine);
        buckets
            .entry((min_team, max_team))
            .or_default()
            .push(measurement);
    }

    let measured: usize = buckets.values().map(Vec::len).sum();
    println!(
        "replays: {} ({} unique, {} duplicate skipped)",
        replays_dir.display(),
        measured,
        duplicate_files.len()
    );
    if !duplicate_files.is_empty() {
        println!("skipped duplicates: {}", duplicate_files.join(", "));
    }
    println!("map: {}", map_path.display());
    println!("iterations per replay: {iters}");
    println!("team sizes: blue = team {TEAM_BLUE}, red = team {TEAM_RED} (buckets unordered)\n");

    for ((min_team, max_team), rows) in &buckets {
        let frames: usize = rows.iter().map(|r| r.frames).sum();
        println!(
            "team size {min_team}v{max_team}: {} replay{}, {frames} frames",
            rows.len(),
            if rows.len() == 1 { "" } else { "s" }
        );
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::Exact) {
            print_engine_stats("exact", stats);
        }
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::Fast) {
            print_engine_stats("fast", stats);
        }
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::V2) {
            print_engine_stats("v2", stats);
        }
        for row in rows {
            let mut parts = Vec::new();
            if let Some(tps) = row.exact_tps {
                parts.push(format!("exact {tps:.0} ticks/s"));
            }
            if let Some(tps) = row.fast_tps {
                parts.push(format!("fast {tps:.0} ticks/s"));
            }
            if let Some(tps) = row.v2_tps {
                parts.push(format!("v2 {tps:.0} ticks/s"));
            }
            println!(
                "  - {} (blue {} vs red {}, {} frames): {}",
                row.name,
                row.blue,
                row.red,
                row.frames,
                parts.join(", ")
            );
        }
        println!();
    }

    println!("Summary (mean ticks/s across replays):");
    let mut header = format!("{:<10} {:>8} {:>8}", "team size", "replays", "frames");
    if engine.exact() {
        header.push_str(&format!(" {:>16}", "exact"));
    }
    if engine.fast() {
        header.push_str(&format!(" {:>16}", "fast"));
    }
    if engine.v2() {
        header.push_str(&format!(" {:>16}", "v2"));
    }
    println!("{header}");
    for ((min_team, max_team), rows) in &buckets {
        let mut line = format!(
            "{:<10} {:>8} {:>8}",
            format!("{min_team}v{max_team}"),
            rows.len(),
            rows.iter().map(|r| r.frames).sum::<usize>()
        );
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::Exact) {
            line.push_str(&format!(" {:>16.0}", stats.mean_tps));
        }
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::Fast) {
            line.push_str(&format!(" {:>16.0}", stats.mean_tps));
        }
        if let Some(stats) = bucket_stats(rows, iters, EngineKind::V2) {
            line.push_str(&format!(" {:>16.0}", stats.mean_tps));
        }
        println!("{line}");
    }
}
