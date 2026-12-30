# wdb-engine

Rust game engine for bonk-style levels: map loading/decoding, a Box2D-compatible
rigid-body physics engine, and a direct port of the reference `GameState`
create-new-state / step simulation.

## Layout

```
src/
├── lib.rs                    crate exports (`game`)
└── game/
    ├── mod.rs
    ├── map.rs                map model (JSON + decoded maps)
    ├── codec.rs              database map codec (LZString/base64/binary)
    ├── input.rs              shared input bitfield
    ├── physics/              rigid-body engine + map conversion
    │   ├── mod.rs            world API, solver driver, dynamic tree
    │   ├── world.rs          bodies/fixtures/joints/contacts/TOI
    │   ├── geometry.rs       shapes, clipping, GJK/TOI
    │   └── map_build.rs      map → Box2D world translation
    ├── simulation/           direct port of reference GameState
    │   ├── mod.rs            state schema, inputs, dispatch
    │   ├── init.rs           createNewState
    │   ├── state.rs          typed SimState + JSON boundary conversion
    │   ├── step_core.rs      typed per-tick simulation (no JSON in hot path)
    │   ├── runtime.rs        persistent Simulation + round reset driver
    │   ├── step.rs           shared runtime structs + serialized-state adapter
    │   ├── rays.rs           ray helpers
    │   ├── typed.rs          typed persistent map-only simulator (MapSim)
    │   └── map_json.rs       map → reference JSON normalization helpers
    └── v2/                   bit-identical second-generation engine
        ├── engine.rs         V2 tick driver + reset lifecycle
        ├── wire/             canonical JSON state/template adapter
        ├── state/            typed V2State + dense ids/arenas
        ├── map/              compiled immutable map + runtime caches
        ├── gameplay/         V2 step pipeline, init, rays, events
        └── physics/          independent copy of physics core + scaffolding
benches/
├── bonk_bench.rs             WDB simulation benchmark
├── fast_mismatch.rs          exact vs fast accuracy/throughput comparison
├── replay_bench.rs           replay accuracy + throughput check
├── replay_throughput.rs      replay throughput grouped by team size
└── state_roundtrip.rs        state Value translation/step/output throughput
tests/
├── physics.rs                physics engine integration tests
├── refcheck.rs               reference metric assertions
├── simulation.rs             simulation parity / scenario tests
└── v2.rs                     V2 differential tests against exact
examples/
└── long_parity.rs            checkpoint parity checker
work/                         JS reference harnesses, checkpoints, map fixtures
docs/                         map format / parity notes
API.md                        simulation API and 60-step rollout examples
.agents/NOTES.md              engine/physics findings and optimization notes
.agents/optimization.md        optimization task log
```

## Browser game

```sh
cargo run --release --offline --bin web_server
# open http://127.0.0.1:8080
```

The server loads `../wdb-experiments/WDB.json` by default (override with
`--map FILE.json`, `--port`, `--host`, `--tps`) and runs a single red-team
player. The browser talks to the engine over `/ws` (WebSocket):

- Move: **I / J / K / L** (up / left / down / right)
- **F** action 1, **D** action 2
- Toolbar: ticks/sec, pause/continue, step forward, reset state

The page also runs the JS reference engine in lockstep with the Rust engine and
overlays its player and Deathball at 50% opacity for visual parity checks.

Starts at 30 ticks/sec.

## Benchmarking

### Environment

The throughput numbers below were measured on:

- **Machine:** Intel Core Ultra 9 185H (22 logical CPUs, up to 5.1 GHz), 62 GiB RAM
- **OS:** Linux 7.3.11-200.fc44.x86_64 (Fedora 44 kernel), CPU governor `performance`
- **Toolchain:** `rustc`/`cargo` 1.97.1, Node.js v26.15.1
- **Build:** `--offline` release/bench builds with Cargo profile `opt-level = 2`
- **Measurement:** wall-clock timing in a single process, 10 timed iterations
  per replay after warmup, no CPU pinning

Wall-clock throughput is sensitive to CPU power/thermal state and scheduler
noise; use the same machine and configuration for A/B comparisons, and consider
pinning to one core (`taskset -c 0`) plus `perf stat -e cpu_core/cycles/u` for
more stable optimization measurements.

### Commands

Synthetic and WDB map benchmarks:

```sh
cargo bench --offline --bench bonk_bench -- --player-suite

# single benchmark
cargo bench --offline --bench bonk_bench -- --blue 2 --red 2 --ticks 120000 --allocs
```

Replay benchmarks read the replays in `replays/`:

```sh
# accuracy (exact vs generic reference, fast vs exact) on one replay
cargo bench --offline --bench replay_bench -- \
    --replay replays/bonkverse-replay-6-392871.json

# throughput grouped by team size for exact, fast, and V2
cargo bench --offline --bench replay_throughput -- --engine all --iters 10
cargo bench --offline --bench replay_throughput -- --engine v2 --iters 10

# full state round-trip: JS-style state Value -> translation -> ticks -> native final state
cargo bench --offline --bench state_roundtrip -- --engine all --iters 10

# optional Value serialization: final state or every tick
cargo bench --offline --bench state_roundtrip -- --engine all --output final --iters 5
cargo bench --offline --bench state_roundtrip -- --engine all --output each --iters 5

# exact vs fast accuracy and throughput on synthetic rounds
cargo bench --offline --bench fast_mismatch -- \
    --blue 2 --red 2 --rounds 5 --round-ticks 80 --frames 80 \
    --windows 16 --horizon 60 --speed-ticks 120000 --speed-engine both \
    --mode sp --hold-grapple
```

Reference JS engine benchmarks (Node; warmup is built in because V8 tiers up):

```sh
# single-map workload (same as bonk_bench base workload)
node work/bench_js.js --ticks 1000000 --warmup-ticks 5000

# replay throughput grouped by team size (mirrors replay_throughput)
node work/bench_js_replays.js --iters 10
```

## Performance

Replay throughput on the 21 unique replays in `replays/`, measured with 10
timed iterations per replay after warmup (`replay_throughput --iters 10` and
`bench_js_replays.js --iters 10`) on the development machine. Wall-clock
throughput varies with hardware and thermal state; use these numbers for
relative comparisons rather than absolute guarantees.

| Team size | Replays | Frames | JS (ticks/s) | Exact (ticks/s) | Fast (ticks/s) | Exact vs JS | Fast vs JS |
| --------- | ------: | -----: | -----------: | --------------: | -------------: | ----------: | ---------: |
| 1v1       |       1 |    450 |        3,746 |         303,033 |        475,444 |         81× |       127× |
| 1v2       |       1 |    437 |        3,689 |         292,966 |        438,180 |         79× |       119× |
| 2v2       |       2 |    900 |        3,428 |         240,333 |        381,560 |         70× |       111× |
| 2v3       |       8 |  3,354 |        3,139 |         195,133 |        275,946 |         62× |        88× |
| 3v3       |       9 |  3,683 |        2,810 |         150,989 |        207,559 |         54× |        74× |

- **JS** is the reference `GameState.step` running in Node/V8.
- **Exact** (`Simulation`) is bit-identical to the generic reference port and
  matches the reference JS engine in the parity harnesses.
- **Fast** (`FastSimulation`) trades small floating-point differences for
  speed (roughly 1.4–1.6× faster than exact on these replays) and is tuned for
  WDB teams/grapple; see `.agents/NOTES.md` for accuracy details and caveats.
- **V2** (`V2Simulation`) is the independent second-generation engine with its
  own compiled-map/runtime/state/physics modules. It is bit-identical to exact
  on every replay frame; its baseline throughput currently matches exact, with
  optimization work tracked separately in `.agents/optimization.md`.

Throughput decreases with player count in every engine, and the JS reference
is roughly 50–130× slower than the Rust engines on these short replay
workloads.

## Parity

Run the full test suite (unit, physics, simulation, reference parity):

```sh
cargo test --offline
```

Replay parity across all unique replays in `replays/` (exact vs generic
reference, plus exact vs V2 bit-identical every frame; generic ignores
top-level `mm` map metadata):

```sh
work/check_replays.sh
```

Long-run checkpoint parity against the reference JS engine:

```sh
node work/check_long_parity.js --blue 2 --red 2 --ticks 200000 --interval 20000 \
    --action-seed 1 --out /tmp/js_2_2.txt
cargo build --release --offline --example long_parity
./target/release/examples/long_parity /tmp/js_2_2.txt --blue 2 --red 2 --action-seed 1
```

Additional physics/joint parity harnesses live in `work/` (see `work/README.md`).

## License

MIT — see [`LICENSE`](LICENSE).
