# work — parity harnesses and codec tools

Reference/validation tooling for the native Rust client. These scripts are not
used at runtime; they cross-check the Rust port against the reference bonk.io
algorithms.

- `ref/` — the reference JavaScript modules used by the harnesses
  (`Box2DModuleGJMod.js`, `SafeTrig.js`, and PSON/LZString/ByteBuffer for
  `pson_tool.js`).
- `check_replays.sh` — runs two parity phases: the latest 20 replays per
  team-size folder against the generic reference port (ignoring top-level `mm`
  metadata and visual-only `shk`), then the full replay set for bit-identical
  V1 vs V2 state (ignoring `shk`). Run after every task.
- `ref_physics.js`, `check_physics_parity.js` — per-mode physics/rules parity
  against the reference Box2D engine (`cargo build --bin bonk-game` first).
- `ref_joints.js`, `check_joints_parity.js`, `joint_maps/` — joint-type parity
  maps and harness.
- `ref_states_wdb.json` — full `GameState.step` snapshots captured from the
  reference client on WDB (frames 62/121/136/151/161); read by the
  `wdb_reference_state_exact` Rust regression test.
- `dyn_map.json`, `dyn2_map.json`, `dyn3_map.json` — synthetic maps with
  dynamic shapes (box/circle/poly bodies and a player disc) used to validate
  dynamic-contact and TOI parity. Reference snapshots live in
  `dyn_bundle_ref.json` (dyn/dyn2, frames 0–180) and `dyn3_ref.json` (dyn3,
  frames 0–240); read by the `dyn_reference_state_exact` Rust regression test.
- `move_ref.json` — reference `GameState.step` snapshots on WDB with a scripted
  movement/heavy/special input timeline across all non-football modes (`b`,
  `bs`, `sp`, `ar`, `ard`, `v`); read by the
  `wdb_movement_reference_state_exact` Rust regression test.
- `grapple_map.json`, `grapple_ref.json` — synthetic grapple scenario (static
  anchor/floor, taut swing, release and re-attach) with reference
  `GameState.step` snapshots; read by the `grapple_reference_state_exact`
  (netcode `GameState`) and `local_grapple_matches_reference` (local `Session`)
  Rust regression tests.
- `death_tunnel.json`, `death_fz.json`, `death_cap.json`, `death_ref.json` —
  death-fixture scenarios (fast TOI hit through a thin wall, death fixture on a
  force-zone body, death fixture that is also a cap zone) with reference
  snapshots; read by the `death_fixture_reference_state_exact` Rust test.
- `round_ref.json` — reference `GameState.step` snapshots on WDB across a round
  transition (round 1 death → reset state + 60 round-2 frames with movement);
  read by the `round_two_reference_state_exact` Rust test, which drives the map
  through the live wire path (map encode/decode + state PSON round trip).
- `state_vectors.json`, `pson_vectors.json` — PSON/state codec vectors read by
  `cargo test`.
- `pson_tool.js` — reference PSON/LZString/state-string encode/decode CLI.
- `decode_map.js` — standalone bonk.io database-map string decoder.
- `bench_js.js` — pure engine performance comparison: runs the reference JS
  `GameState` createNewState/step from `better-bonk-client/builds/alpha2.test.js`
  in Node on the WDB map with no players and reports ticks/second (same
  workload as `bonk-bench`; usage:
  `node work/bench_js.js [--ticks N] [--warmup-ticks N] [--warmup-passes N]`).
  It runs 5,000 untimed warmup ticks by default (state is reset before timing)
  because V8's first pass is ~1.5-1.7x slower while tiering up. For short
  replay-like workloads, use e.g. `--warmup-passes 5` or 5-10 full warmup
  passes before measuring steady-state throughput.
- `bench_js_replays.js` — reference JS engine replay throughput grouped by
  team size. Mirrors `benches/replay_throughput.rs` by recursively decoding
  each replay's input stream, skipping duplicate replays, and timing
  `GameState.step` over each replay's frames after a warmup pass (usage:
  `node work/bench_js_replays.js [--replays DIR] [--iters N]`).
- `demystify/` — protocol/map-format notes from the DemystifyBonk reference.
