//! Performance measurement: run the reference-shaped simulation on the WDB map
//! with no players for a fixed number of ticks (default 1,000,000) and report
//! the achieved ticks per second.
//!
//! Usage:
//!   bonk-bench [--ticks N] [--map FILE.json] [--allocs]
//!
//! Run with `--release` for meaningful numbers:
//!   cargo run --release --offline --bin bonk-bench

use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, MapSim, SimInput, Simulation};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

struct CountingAllocator;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.realloc(ptr, layout, new_size)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

const DEFAULT_TICKS: u64 = 1_000_000;

fn find_wdb_map() -> Result<PathBuf, String> {
    let candidates = [
        Path::new("../wdb-experiments/WDB.json").to_path_buf(),
        Path::new("wdb-experiments/WDB.json").to_path_buf(),
        Path::new("maps/WDB.json").to_path_buf(),
    ];
    for p in candidates {
        if p.exists() {
            return Ok(p);
        }
    }
    Err("could not locate the WDB map (pass --map FILE.json)".into())
}

fn usage() {
    println!(
        "Usage:\n\
         \x20 bonk-bench [--ticks N] [--map FILE.json] [--allocs] [--player-suite]\n\
         \n\
         Runs the game simulation on the WDB map with no players and reports ticks/second.\n\
         With --allocs, also reports steady-state heap allocations during the timed loop.\n\
         With --player-suite, runs the four player benchmarks (i=1..4 blue + i red\n\
         players, random per-tick actions, round restart on any player death) and\n\
         reports ticks/second for each (Rust simulation only, no validation)."
    );
}

/// Deterministic per-(seed,tick,player) 6-bit action mask.
fn action_bits(seed: u32, tick: u64, player: usize) -> u8 {
    let mut x = seed
        ^ (tick as u32).wrapping_mul(0x9e37_79b1)
        ^ ((player as u32) + 1).wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 63) as u8
}

fn run_player_benchmark(
    map: &MapFile,
    blue: usize,
    red: usize,
    ticks: u64,
    action_seed: u32,
    report_allocs: bool,
) {
    let gs = json!({
        "map": "",
        "gt": 2,
        "wl": 3,
        "q": false,
        "tl": false,
        "tea": true,
        "ga": "b",
        "mo": "b",
        "bal": []
    });
    let mut players = Vec::with_capacity(blue + red);
    for p in 0..blue {
        players.push(json!({"id": p, "team": 3}));
    }
    for p in 0..red {
        players.push(json!({"id": blue + p, "team": 2}));
    }
    let players_value = serde_json::Value::Array(players);
    let admin = json!({});
    let mut initial = create_new_state(&players_value, map, 0, None, &gs, false, false);
    // Benchmark rounds start immediately (no unfreeze countdown or finish timer).
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    let mut sim = Simulation::new(&initial, map, &gs, &admin);
    let player_count = blue + red;
    let mut inputs: Vec<Option<SimInput>> = vec![None; player_count];
    let mut resets: u64 = 0;
    let mut reset_allocs: u64 = 0;

    ALLOCATIONS.store(0, Ordering::Relaxed);
    let start = Instant::now();
    for tick in 1..=ticks {
        for (p, slot) in inputs.iter_mut().enumerate() {
            *slot = Some(SimInput::from_bits(action_bits(action_seed, tick, p)));
        }
        sim.step(&inputs, map);
        if sim.has_new_death() {
            let before = ALLOCATIONS.load(Ordering::Relaxed);
            sim.restart();
            reset_allocs += ALLOCATIONS.load(Ordering::Relaxed) - before;
            resets += 1;
        }
    }
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    println!(
        "{}+{} players ({} total): {} ticks in {:.3} s -> {:.2} ticks/s (resets {})",
        blue,
        red,
        player_count,
        ticks,
        elapsed.as_secs_f64(),
        ticks as f64 / elapsed.as_secs_f64(),
        resets
    );
    if report_allocs {
        println!(
            "  {} allocations over {} ticks ({:.2}/tick; resets {} = {}, engine {:.2}/tick)",
            allocations,
            ticks,
            allocations as f64 / ticks as f64,
            resets,
            reset_allocs,
            (allocations - reset_allocs) as f64 / ticks as f64
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ticks: u64 = DEFAULT_TICKS;
    let mut map_path: Option<PathBuf> = None;
    let mut report_allocs = false;
    let mut player_suite = false;
    let mut single_players: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--ticks" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u64>().ok()) {
                    Some(n) if n > 0 => ticks = n,
                    _ => {
                        eprintln!("invalid --ticks value");
                        std::process::exit(2);
                    }
                }
            }
            a if a.starts_with("--ticks=") => match a["--ticks=".len()..].parse::<u64>() {
                Ok(n) if n > 0 => ticks = n,
                _ => {
                    eprintln!("invalid --ticks value");
                    std::process::exit(2);
                }
            },
            "--allocs" => {
                report_allocs = true;
            }
            "--player-suite" => {
                player_suite = true;
            }
            "--blue" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) => {
                        let red = single_players.map(|(_, r)| r).unwrap_or(1);
                        single_players = Some((n, red));
                    }
                    _ => {
                        eprintln!("invalid --blue value");
                        std::process::exit(2);
                    }
                }
            }
            "--red" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) => {
                        let blue = single_players.map(|(b, _)| b).unwrap_or(1);
                        single_players = Some((blue, n));
                    }
                    _ => {
                        eprintln!("invalid --red value");
                        std::process::exit(2);
                    }
                }
            }
            "--map" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    map_path = Some(PathBuf::from(v));
                }
            }
            a if a.starts_with("--map=") => {
                map_path = Some(PathBuf::from(&a["--map=".len()..]));
            }
            "--help" | "-h" => {
                usage();
                return;
            }
            other => {
                eprintln!("unknown argument: {}", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let path = match map_path {
        Some(p) => p,
        None => match find_wdb_map() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        },
    };
    let map = match MapFile::load(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("failed to load map: {}", e);
            std::process::exit(1);
        }
    };
    if player_suite {
        println!(
            "Running player benchmark suite ({} ticks each) on {}",
            ticks,
            path.display()
        );
        for players_per_team in 1..=4 {
            run_player_benchmark(
                &map,
                players_per_team,
                players_per_team,
                ticks,
                1,
                report_allocs,
            );
        }
        return;
    }
    if let Some((blue, red)) = single_players {
        run_player_benchmark(&map, blue, red, ticks, 1, report_allocs);
        return;
    }
    println!("Benchmarking {} ticks on {}", ticks, path.display());

    let gs = json!({
        "map": "",
        "gt": 2,
        "wl": 3,
        "q": false,
        "tl": false,
        "tea": false,
        "ga": "b",
        "mo": "b",
        "bal": []
    });
    let no_players = json!([]);
    let state = create_new_state(&no_players, &map, 0, None, &gs, false, false);
    let admin = json!({});

    let mut typed = MapSim::new(&state, &map, &gs, &admin).expect("typed no-player sim");
    let typed_inputs: Vec<bonk_game::game::simulation::SimInput> = Vec::new();
    // Warm up past the initial countdown so one-time lazily allocated buffers
    // (including the recycled fixture-buffer pool and solver scratch) are
    // populated before measuring steady-state per-tick allocations.
    for _ in 0..128 {
        typed.step(&typed_inputs);
    }
    ALLOCATIONS.store(0, Ordering::Relaxed);
    let start = Instant::now();
    for _ in 0..ticks {
        typed.step(&typed_inputs);
    }
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    let ticks_per_second = ticks as f64 / elapsed.as_secs_f64();
    println!(
        "{} ticks in {:.3} s -> {:.2} ticks/s",
        ticks,
        elapsed.as_secs_f64(),
        ticks_per_second
    );
    if report_allocs {
        println!(
            "{} allocations over {} measured ticks ({:.2}/tick)",
            allocations,
            ticks,
            allocations as f64 / ticks as f64
        );
    }
}
