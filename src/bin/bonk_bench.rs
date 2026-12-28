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
use bonk_game::game::simulation::{create_new_state, step_in_place_cached, MapSim, StepCache};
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
         \x20 bonk-bench [--ticks N] [--map FILE.json] [--allocs]\n\
         \n\
         Runs the game simulation on the WDB map with no players and reports ticks/second.\n\
         With --allocs, also reports steady-state heap allocations during the timed loop."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ticks: u64 = DEFAULT_TICKS;
    let mut map_path: Option<PathBuf> = None;
    let mut report_allocs = false;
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
    let mut state = create_new_state(&no_players, &map, 0, None, &gs, false, false);
    let admin = json!({});
    let inputs: Vec<Option<bonk_game::game::simulation::SimInput>> = Vec::new();

    let mut typed = MapSim::new(&state, &map, &gs, &admin);
    let mut cache = StepCache::default();
    let typed_inputs: Vec<bonk_game::game::simulation::SimInput> = Vec::new();
    // Warm up past the initial countdown so one-time lazily allocated buffers
    // (including the recycled fixture-buffer pool and solver scratch) are
    // populated before measuring steady-state per-tick allocations.
    if let Some(sim) = &mut typed {
        for _ in 0..128 {
            sim.step(&typed_inputs);
        }
    } else {
        for _ in 0..128 {
            state = step_in_place_cached(&mut state, &inputs, &admin, &map, &gs, &mut cache);
        }
    }
    ALLOCATIONS.store(0, Ordering::Relaxed);
    let start = Instant::now();
    if let Some(sim) = &mut typed {
        for _ in 0..ticks {
            sim.step(&typed_inputs);
        }
    } else {
        for _ in 0..ticks {
            state = step_in_place_cached(&mut state, &inputs, &admin, &map, &gs, &mut cache);
        }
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
