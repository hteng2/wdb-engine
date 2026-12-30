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
    ├── physics/              rigid-body engine + map conversion
    │   ├── mod.rs            world API, solver driver, dynamic tree
    │   ├── world.rs          bodies/fixtures/joints/contacts/TOI
    │   ├── geometry.rs       shapes, clipping, GJK/TOI
    │   └── map_build.rs      map → Box2D world translation
    └── simulation/           direct port of reference GameState
        ├── mod.rs            state schema, inputs, dispatch
        ├── init.rs           createNewState
        ├── state.rs          typed SimState + JSON boundary conversion
        ├── step_core.rs      typed per-tick simulation (no JSON in hot path)
        ├── runtime.rs        persistent Simulation + round reset driver
        ├── step.rs           shared runtime structs + serialized-state adapter
        ├── rays.rs           ray helpers
        ├── typed.rs          typed persistent map-only simulator (MapSim)
        └── map_json.rs       map → reference JSON normalization helpers
benches/
├── bonk_bench.rs             WDB simulation benchmark
├── fast_mismatch.rs          exact vs fast accuracy/throughput comparison
├── replay_bench.rs           replay accuracy + throughput check
└── replay_throughput.rs      replay throughput grouped by team size
tests/
├── physics.rs                physics engine integration tests
├── refcheck.rs               reference metric assertions
└── simulation.rs             simulation parity / scenario tests
examples/
└── long_parity.rs            checkpoint parity checker
work/                         JS reference harnesses, checkpoints, map fixtures
docs/                         map format / parity notes
API.md                        simulation API and 60-step rollout examples
NOTES.md                      engine/physics findings and optimization notes
```

## Run

### Browser game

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

```sh
cargo bench --offline --bench bonk_bench -- --player-suite

# single benchmark
cargo bench --offline --bench bonk_bench -- --blue 2 --red 2 --ticks 120000 --allocs

# replay accuracy and throughput grouped by team size (reads replays/)
cargo bench --offline --bench replay_bench
cargo bench --offline --bench replay_throughput

cargo test --offline
```

Parity against the reference JS engine:

```sh
node work/check_long_parity.js --blue 2 --red 2 --ticks 200000 --interval 20000 \
    --action-seed 1 --out /tmp/js_2_2.txt
cargo build --release --offline --example long_parity
./target/release/examples/long_parity /tmp/js_2_2.txt --blue 2 --red 2 --action-seed 1
```
