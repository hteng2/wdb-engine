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
    │   ├── runtime.rs        persistent V1Simulation + round reset driver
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
├── replay_bench.rs           replay V1/V2 and generic parity check
├── replay_throughput.rs      replay throughput grouped by team size
└── state_roundtrip.rs        state Value translation/step/output throughput
tests/
├── physics.rs                physics engine integration tests
├── refcheck.rs               reference metric assertions
├── simulation.rs             simulation parity / scenario tests
└── v2.rs                     V2 differential tests against V1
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

The server runs V1 and V2 in lockstep and the page overlays V2 on V1 at 50%
opacity for visual parity checks.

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

Replays are organized under `replays/<x>v<y>/` by unordered team size
(blue = team 3, red = team 2), e.g. `replays/2v3/`. Replay benchmarks and
parity scripts scan these folders recursively.

```sh
# parity (V1 vs V2, optionally V1 vs generic reference) on one replay
cargo bench --offline --bench replay_bench -- \
    --replay replays/2v2/bonkverse-replay-5-620409.json --check all

# throughput grouped by team size for V1 and V2
cargo bench --offline --bench replay_throughput -- --engine all --iters 10
cargo bench --offline --bench replay_throughput -- --engine v2 --iters 10

# full state round-trip: JS-style state Value -> translation -> ticks -> native final state
cargo bench --offline --bench state_roundtrip -- --engine all --iters 10

# optional Value serialization: final state or every tick
cargo bench --offline --bench state_roundtrip -- --engine all --output final --iters 5
cargo bench --offline --bench state_roundtrip -- --engine all --output each --iters 5
```

Reference JS engine benchmarks (Node; warmup is built in because V8 tiers up):

```sh
# single-map workload (same as bonk_bench base workload)
node work/bench_js.js --ticks 1000000 --warmup-ticks 5000

# replay throughput grouped by team size (mirrors replay_throughput)
node work/bench_js_replays.js --iters 10
```

## Performance

Current V1/V2 throughput on the 21-replay subset used by the historical JS
comparison below, measured with `replay_throughput --engine all --iters 10` on
the machine above:

| Team size | Replays | Frames | V1 (ticks/s) | V2 (ticks/s) | V2 vs V1 |
| --------- | ------: | -----: | -----------: | -----------: | -------: |
| 1v1       |       1 |    450 |      338,874 |      358,569 |    1.06× |
| 1v2       |       1 |    437 |      320,133 |      332,947 |    1.04× |
| 2v2       |       2 |    900 |      259,735 |      273,076 |    1.05× |
| 2v3       |       8 |  3,354 |      219,917 |      227,884 |    1.04× |
| 3v3       |       9 |  3,683 |      165,498 |      173,443 |    1.05× |

V2 is consistently ~4–6% faster than V1 while remaining bit-identical. The
table below is retained from the earlier 21-replay JS reference run;
`replays/` now contains the filtered 9,647-replay dataset.

| Team size | Replays | Frames | JS (ticks/s) | Historical V1 (ticks/s) | V1 vs JS |
| --------- | ------: | -----: | -----------: | ----------------------: | -------: |
| 1v1       |       1 |    450 |        3,746 |                 303,033 |      81× |
| 1v2       |       1 |    437 |        3,689 |                 292,966 |      79× |
| 2v2       |       2 |    900 |        3,428 |                 240,333 |      70× |
| 2v3       |       8 |  3,354 |        3,139 |                 195,133 |      62× |
| 3v3       |       9 |  3,683 |        2,810 |                 150,989 |      54× |

- **JS** is the reference `GameState.step` running in Node/V8.
- **V1** (`V1Simulation`) is the reference-compatible engine, bit-identical to
  the generic reference port and matching the reference JS engine in the parity
  harnesses.
- **V2** (`V2Simulation`) is the independent second-generation engine with its
  own compiled-map/runtime/state/physics modules. It replaces the old fast
  engine, is bit-identical to V1 on every checked replay frame (excluding the
  visual-only `shk` screen-shake field), and optimization work is tracked in
  `.agents/optimization.md`.

Throughput decreases with player count in every engine.

## Parity

Run the full test suite (unit, physics, simulation, reference parity):

```sh
cargo test --offline
```

Replay parity uses the latest 20 replays per team-size folder against the
generic reference port (ignoring top-level `mm` metadata and visual-only `shk`),
and the full replay set for bit-identical V1 vs V2 comparisons (ignoring `shk`):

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
