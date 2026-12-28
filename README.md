# wdb-engine

Rust game engine for bonk-style levels: map loading/decoding, a Box2D-compatible
rigid-body physics engine, and a direct port of the reference `GameState`
create-new-state / step simulation.

## Layout

```
src/
├── lib.rs                    crate exports (`game`)
├── bin/bonk_bench.rs         WDB simulation benchmark
└── game/
    ├── mod.rs
    ├── map.rs                map model (JSON + decoded maps)
    ├── codec.rs              database map codec (LZString/base64/binary)
    ├── physics/              rigid-body engine + map conversion
    │   ├── mod.rs            world API, solver driver, dynamic tree
    │   ├── world.rs          bodies/fixtures/joints/contacts/TOI
    │   ├── geometry.rs       shapes, clipping, GJK/TOI
    │   ├── map_build.rs      map → Box2D world translation
    │   └── tests.rs
    └── simulation/           direct port of reference GameState
        ├── mod.rs            state schema, inputs, dispatch
        ├── init.rs           createNewState
        ├── state.rs          typed SimState + JSON boundary conversion
        ├── step_core.rs      typed per-tick simulation (no JSON in hot path)
        ├── runtime.rs        persistent Simulation + round reset driver
        ├── step.rs           shared runtime structs + serialized-state adapter
        ├── football.rs       reference football PhysicsEngine
        ├── rays.rs           ray helpers
        ├── typed.rs          typed persistent map-only simulator (MapSim)
        ├── map_json.rs       map → reference JSON normalization helpers
        ├── refcheck.rs       reference metric assertions
        └── tests.rs
examples/
└── long_parity.rs            checkpoint parity checker
work/                         JS reference harnesses, checkpoints, map fixtures
maps/                         official map JSON files
docs/                         map format / parity notes
```

## Run

```sh
cargo build --release --offline --bin bonk-bench
./target/release/bonk-bench --player-suite

# single benchmark
./target/release/bonk-bench --blue 2 --red 2 --ticks 120000 --allocs

cargo test --offline --lib
```

Parity against the reference JS engine:

```sh
node work/check_long_parity.js --blue 2 --red 2 --ticks 200000 --interval 20000 \
    --action-seed 1 --out /tmp/js_2_2.txt
cargo build --release --offline --example long_parity
./target/release/examples/long_parity /tmp/js_2_2.txt --blue 2 --red 2 --action-seed 1
```
