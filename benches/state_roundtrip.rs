//! State round-trip throughput benchmark grouped by team size.
//!
//! Measures the full path from a serialized original-engine-style state
//! (`Value`) through engine translation, tick simulation, and serialization
//! back to a state `Value`.
//!
//! Usage:
//!   cargo bench --offline --bench state_roundtrip -- \
//!       [--replays DIR] [--map FILE.json] [--iters N] \
//!       [--engine exact|fast|v2|all] [--output each|final]

use bonk_game::game::codec::base64_decode;
use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{FastSimulation, SimInput, Simulation};
use bonk_game::game::v2::V2Simulation;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TEAM_BLUE: u64 = 3;
const TEAM_RED: u64 = 2;
const DEFAULT_ITERS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Each,
    Final,
    Native,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EngineChoice {
    Exact,
    Fast,
    V2,
    All,
}

impl EngineChoice {
    fn exact(self) -> bool {
        matches!(self, EngineChoice::Exact | EngineChoice::All)
    }
    fn fast(self) -> bool {
        matches!(self, EngineChoice::Fast | EngineChoice::All)
    }
    fn v2(self) -> bool {
        matches!(self, EngineChoice::V2 | EngineChoice::All)
    }
}

struct ReplayData {
    frames: usize,
    starting_state: Value,
    game_settings: Value,
    inputs: Vec<Vec<Option<SimInput>>>,
    blue: usize,
    red: usize,
}

struct Measurement {
    frames: usize,
    exact_tps: Option<f64>,
    fast_tps: Option<f64>,
    v2_tps: Option<f64>,
}

fn find_wdb_map() -> Result<PathBuf, String> {
    for p in [
        Path::new("../wdb-experiments/WDB.json").to_path_buf(),
        Path::new("wdb-experiments/WDB.json").to_path_buf(),
    ] {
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
        frames: total_frames,
        starting_state,
        game_settings,
        inputs,
        blue,
        red,
    })
}

fn run_exact(replay: &ReplayData, map: &MapFile, admin: &Value, output: OutputMode) -> Duration {
    let start = Instant::now();
    let mut sim = Simulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    for input in &replay.inputs {
        sim.step(input, map);
        if output == OutputMode::Each {
            black_box(sim.to_value());
        }
    }
    match output {
        OutputMode::Each => {}
        OutputMode::Final => {
            black_box(sim.to_value());
        }
        OutputMode::Native => {
            black_box(sim.state());
        }
    }
    start.elapsed()
}

fn run_fast(replay: &ReplayData, map: &MapFile, admin: &Value, output: OutputMode) -> Duration {
    let start = Instant::now();
    let mut sim = FastSimulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    for input in &replay.inputs {
        sim.step(input, map);
        if output == OutputMode::Each {
            black_box(sim.to_value());
        }
    }
    match output {
        OutputMode::Each => {}
        OutputMode::Final => {
            black_box(sim.to_value());
        }
        OutputMode::Native => {
            black_box(sim.state());
        }
    }
    start.elapsed()
}

fn run_v2(replay: &ReplayData, map: &MapFile, admin: &Value, output: OutputMode) -> Duration {
    let start = Instant::now();
    let mut sim = V2Simulation::new(&replay.starting_state, map, &replay.game_settings, admin);
    for input in &replay.inputs {
        sim.step(input, map);
        if output == OutputMode::Each {
            black_box(sim.to_value());
        }
    }
    match output {
        OutputMode::Each => {}
        OutputMode::Final => {
            black_box(sim.to_value());
        }
        OutputMode::Native => {
            black_box(sim.state());
        }
    }
    start.elapsed()
}

fn measure_replay(
    replay: &ReplayData,
    map: &MapFile,
    admin: &Value,
    iters: usize,
    engine: EngineChoice,
    output: OutputMode,
) -> Measurement {
    let mut exact_tps = None;
    let mut fast_tps = None;
    let mut v2_tps = None;
    if engine.exact() {
        let _ = run_exact(replay, map, admin, output);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_exact(replay, map, admin, output);
        }
        exact_tps = Some((replay.frames * iters) as f64 / total.as_secs_f64());
    }
    if engine.fast() {
        let _ = run_fast(replay, map, admin, output);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_fast(replay, map, admin, output);
        }
        fast_tps = Some((replay.frames * iters) as f64 / total.as_secs_f64());
    }
    if engine.v2() {
        let _ = run_v2(replay, map, admin, output);
        let mut total = Duration::ZERO;
        for _ in 0..iters {
            total += run_v2(replay, map, admin, output);
        }
        v2_tps = Some((replay.frames * iters) as f64 / total.as_secs_f64());
    }
    Measurement {
        frames: replay.frames,
        exact_tps,
        fast_tps,
        v2_tps,
    }
}

fn bucket_mean(rows: &[Measurement], engine: EngineChoice) -> Option<f64> {
    let values: Vec<f64> = rows
        .iter()
        .filter_map(|r| {
            if engine == EngineChoice::Exact {
                r.exact_tps
            } else if engine == EngineChoice::Fast {
                r.fast_tps
            } else {
                r.v2_tps
            }
        })
        .collect();
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f64>() / values.len() as f64)
}

fn usage() {
    println!(
        "Usage:\n\
         \x20 state_roundtrip [--replays DIR] [--map FILE.json] [--iters N]\n\
         \x20                 [--engine exact|fast|v2|all] [--output native|each|final]\n\
         \n\
         Measures state Value translation -> ticks -> final state throughput,\n\
         grouped by team size. With --output native (default), output is the\n\
         engine's native final state; with --output final, the final state is\n\
         serialized back to a Value; with --output each, every tick is serialized.\n\
         Default: replays/, WDB map, {DEFAULT_ITERS} iterations, all engines, native."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut replays_dir: Option<PathBuf> = None;
    let mut map_path: Option<PathBuf> = None;
    let mut iters = DEFAULT_ITERS;
    let mut engine = EngineChoice::All;
    let mut output = OutputMode::Native;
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
                Some("exact") => engine = EngineChoice::Exact,
                Some("fast") => engine = EngineChoice::Fast,
                Some("v2") => engine = EngineChoice::V2,
                Some("all") => engine = EngineChoice::All,
                _ => {
                    eprintln!("invalid --engine value (expected exact|fast|v2|all)");
                    std::process::exit(2);
                }
            },
            "--output" => match take_value(&mut i).as_deref() {
                Some("each") => output = OutputMode::Each,
                Some("final") => output = OutputMode::Final,
                Some("native") => output = OutputMode::Native,
                _ => {
                    eprintln!("invalid --output value (expected native|each|final)");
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

    let replays_dir = replays_dir
        .or_else(|| find_replays_dir().ok())
        .unwrap_or_else(|| {
            eprintln!("could not locate replays directory (pass --replays DIR)");
            std::process::exit(1);
        });
    let map_path = map_path.or_else(|| find_wdb_map().ok()).unwrap_or_else(|| {
        eprintln!("could not locate WDB map (pass --map FILE.json)");
        std::process::exit(1);
    });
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
    let mut buckets: BTreeMap<(usize, usize), Vec<Measurement>> = BTreeMap::new();

    for path in &files {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{}: failed to read: {e}", path.display());
                std::process::exit(1);
            }
        };
        if !seen_contents.insert(content) {
            continue;
        }
        let replay = match load_replay(path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        let key = if replay.blue <= replay.red {
            (replay.blue, replay.red)
        } else {
            (replay.red, replay.blue)
        };
        buckets
            .entry(key)
            .or_default()
            .push(measure_replay(&replay, &map, &admin, iters, engine, output));
    }

    let output_label = match output {
        OutputMode::Each => "each tick (Value)",
        OutputMode::Final => "final state (Value)",
        OutputMode::Native => "native final state",
    };
    println!("replays: {}", replays_dir.display());
    println!("map: {}", map_path.display());
    println!("iterations per replay: {iters}");
    println!("output mode: {output_label}");
    println!("team sizes: blue = team {TEAM_BLUE}, red = team {TEAM_RED} (buckets unordered)\n");

    for ((min_team, max_team), rows) in &buckets {
        let frames: usize = rows.iter().map(|r| r.frames).sum();
        println!(
            "team size {min_team}v{max_team}: {} replay{}, {frames} frames",
            rows.len(),
            if rows.len() == 1 { "" } else { "s" }
        );
        for (name, choice) in [
            ("exact", EngineChoice::Exact),
            ("fast", EngineChoice::Fast),
            ("v2", EngineChoice::V2),
        ] {
            if let Some(tps) = bucket_mean(rows, choice) {
                println!(
                    "  {name:<12} avg {:.0} ticks/s ({:.2} us/tick); {:.0} ticks per 0.01s",
                    tps,
                    1e6 / tps,
                    tps * 0.01
                );
            }
        }
        println!();
    }

    println!("Summary (mean ticks/s across replays; ticks per 0.01s):");
    let mut header = format!("{:<10} {:>8} {:>8}", "team size", "replays", "frames");
    if engine.exact() {
        header.push_str(&format!(" {:>24}", "exact"));
    }
    if engine.fast() {
        header.push_str(&format!(" {:>24}", "fast"));
    }
    if engine.v2() {
        header.push_str(&format!(" {:>24}", "v2"));
    }
    println!("{header}");
    for ((min_team, max_team), rows) in &buckets {
        let mut line = format!(
            "{:<10} {:>8} {:>8}",
            format!("{min_team}v{max_team}"),
            rows.len(),
            rows.iter().map(|r| r.frames).sum::<usize>()
        );
        for (choice, enabled) in [
            (EngineChoice::Exact, engine.exact()),
            (EngineChoice::Fast, engine.fast()),
            (EngineChoice::V2, engine.v2()),
        ] {
            if enabled {
                if let Some(tps) = bucket_mean(rows, choice) {
                    line.push_str(&format!(" {:>10.0} ({:.0}/0.01s)", tps, tps * 0.01));
                }
            }
        }
        println!("{line}");
    }
}
