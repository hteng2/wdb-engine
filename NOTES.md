# Engine and physics notes

Reference notes for future work on `wdb-engine`. This file collects the
architecture, behavioral findings, bit-exactness constraints, fast-engine
tradeoffs, and reproducible benchmarks.

## What this project is

- A Rust port of the bonk.io `GameState` simulation (`createNewState` + `step`)
  and the Box2D-style `PhysicsEngine` behavior it relies on.
- The canonical simulation state is the serialized `GameState` JSON (`Value`).
  `SimState` is a typed mirror used internally; JSON is only converted at the
  API boundary.
- `Simulation` is the **exact** engine: output JSON is bit-identical to the
  generic reference port (`step_in_place_cached`), and matches the reference JS
  behavior for the tested scenarios.
- `FastSimulation` is the **fast** engine: same API and state, but it swaps in
  WDB-oriented broadphase/TOI optimizations and intentionally allows tiny
  floating-point divergence. It is validated primarily on the WDB map in
  teams-enabled grapple mode (`mo = "sp"`).

## Reference architecture and how it is mirrored

- The original `GameState.step` rebuilds bodies, fixtures and joints from the
  serialized state every tick (it does not keep a Box2D world across frames).
  The engine mirrors that contract so any serialized state can be resumed.
- Internally, `Simulation` keeps a persistent `World` and `StepCache` and
  reuses body/fixture storage for speed, but resets per-tick state and rebuilds
  the logical world in the same order as the reference. `MapSim` is the more
  restricted typed driver for map-physics-only rollouts (no discs/players,
  no shrink shapes, only LPJ joints); it returns `None` when the state is
  outside that subset.
- `StepOutcome::Reset` models a round transition. When a finish countdown
  reaches zero (or admin forces a reset), the simulation builds a new state
  with `create_new_state`, carries scores/`lscr`/`rc`, and sets
  `dontInterpolate = true`. This happens inside the normal step call; callers
  do not need a separate reset API.
- `Simulation::to_value()` returns a clone of the original template when the
  state is still fresh/after a reset, otherwise serializes `SimState`. Keep
  this in mind when mutating or comparing returned values. `to_value()` is a
  full serialization; for hot loops use `sim.state()` when JSON is not needed.

## State, units, and lifecycle

- Physics units are meters; map/display pixels are converted using the state’s
  `physics.ppm`. WDB has `ppm = 12` (do not hardcode 15 for all maps). Map
  spawn conversion is `x = (spawn.x + 365) / ppm`, `y = (spawn.y + 250) / ppm`.
- Tick rate is fixed: `dt = 1 / 30` second.
- Gravity is `(0, 20)` m/s² downward. (`gd` in map settings is grid size, not
  gravity.)
- WDB map structure (useful for optimization assumptions):
    - 9 bodies / 40 shapes / 40 fixtures; 20 fixtures are `no_physics`.
    - Bodies: `Barriers`, `Walls + Ceiling`, `Deathball`, `Bouncers`,
      `Background`, `Signature`, `Blue Floor`, `Red Floor`, `Cap Zones`.
    - `Deathball` is dynamic + bullet + constant world force `(0, -10)`.
    - `Blue Floor` and `Red Floor` are dynamic + bullet with constant world force
      `(0, -99999)` and are attached to the ground by two `lpj` prismatic joints.
      Their `fixed_rotation` is cleared because the joints reference them. They
      move/rotate slightly and their joint constraints matter: freezing them or
      dropping the joints causes large drift.
    - `capZones` reference fixtures 38/39 (`Blue` type 2, `Red` type 3, length
      0.01). `ms = {re:false, nc:false, pq:1, gd:25, fl:false}`.
- State keys that matter most:
    - `discs`: sparse per-player-slot state (`x,y,xv,yv,a,av`, stamina `a1a`,
      `team`, `a1/a2`, `sx/sy/sxv/syv`, `ni`, `ds/da`, `lhid/lht`, `vt`, `swing`).
    - `physics`: `bodies` (`p, a, lv, av` or null), `joints` (`pms`, `ms`, `cs`,
      `break_force`, …), plus map definitions (`shapes`, `fixtures`, `joints`,
      `ppm`).
    - `ftu` (unfreeze countdown; `-1` running), `fte` (finish countdown; `-1`
      none), `rl` (tick/round length), `rc` (round count/map index), `scores`,
      `lscr`, `discDeaths`, `players`, `capZones`, `projectiles`, `ms`, `mm`,
      `seed`, `shk`.
- Round start defaults: `ftu = 90` ticks (`60` when `s7q`, `5` when `o1f`),
  `fte = -1`, `rl = 0`, `lscr = -1`. Physics is not stepped while
  `ftu != -1`. Finish countdown starts at `90` ticks.
- Deaths and respawn:
    - `death_reason` 1 = death fixture/death arrow, 3 = cap-zone/team-goal kill,
      4 = out-of-bounds (`y > 500/ppm` or distance from `(365,250)/ppm` greater
      than `850/ppm`).
    - If map `ms.re` (respawn) is enabled, dead discs respawn except for reason 3. `discDeaths` entries are retained for 90 ticks (`f` counts up).
    - `Simulation::has_new_death()` is true only when a fresh entry (`f == 0`)
      appears this tick; it is not synonymous with a round reset.
- Serialization parity details:
    - `serde_json` is built with `preserve_order`; `Num` preserves integer vs
      float number kind so round-tripped states compare equal to the reference.
    - State templates preserve unknown keys and key order. Values that the
      simulation does not touch are carried through from the previous state.

## Modes, teams, and input semantics

- Mode codes: `"b"` Bonk, `"bs"` Simple, `"sp"` Grapple, `"ar"` Arrows,
  `"ard"` Death Arrows, `"v"` VTOL; unknown maps to `Other`.
- Team ids: `1` FFA (also individual-owner team in team scoring), `2` red,
  `3` blue, `4` green, `5` yellow. Spawn selection matches map spawn flags
  `f/r/b/gr/ye`. When teams are disabled, FFA (`1`) is used.
- `SimInput` fields: `left`, `right`, `up`, `down`, `action` (`a1`, heavy /
  primary action), `action2` (`a2`, special / grapple).
  `from_bits` mapping: left=1, right=2, up=4, down=8, action=16, action2=32.
  `inputs` is indexed by player/disc slot; a shorter slice or `None` means no
  input for that slot.
- Movement: `left/right/up/down` apply movement force in Grapple/Bonk/Simple.
  Grapple mode (`"sp"`) stamina resource `a1a`:
    - starts at 1000; grappling drains 4/tick (clamped at 0; if it falls below
      500 it is set to 0), otherwise regenerates 3/tick up to 1000;
    - attach requires no existing swing, `action2`, and stamina > 500;
    - the swing is only kept while `action2` is held; releasing cancels the
      swing on the next tick;
    - rope distance joint frequency is `0.01` when slack (anchor closer than
      rope length), else `2.0`; swings are cancelled when the swing is
      destroyed or accumulated normal impulse >= 300;
    - discs have `fixed_rotation` in non-VTOL modes (so their angle stays
      constant), subject to the physics details below.
- Bonk/VTOL action heavy: consumes 10 stamina/tick while held; regenerates
  5/tick when not held; VTOL is the only mode where disc rotation is not
  fixed.

## Physics constants and solver behavior

From `src/game/physics/mod.rs`:

| Constant                    | Value                 |
| --------------------------- | --------------------- |
| `TICK_DT`                   | `1/30` s              |
| default velocity iterations | `2`                   |
| default position iterations | `6`                   |
| `LINEAR_SLOP`               | `0.005` m             |
| `ANGULAR_SLOP`              | 2° in radians         |
| `MAX_ANGULAR_CORRECTION`    | 8° in radians         |
| `POLY_RADIUS`               | `LINEAR_SLOP` (0.005) |
| `PENETRATION_PERCENT`       | `0.2` (Baumgarte)     |
| `MAX_LINEAR_CORRECTION`     | `0.2` m               |
| `RESTITUTION_THRESHOLD`     | `0.0001` m/s          |

- `pq == 2` (high physics quality) overrides the solver to 15 velocity /
  15 position iterations. Default maps use 2 / 6.
- Position integration clamps per-tick translation: if `(dt * v)² > 4`, speed
  is clamped to `2 / dt`; rotation similarly clamps to `(π/2) / dt`.
- Linear damping and angular damping are applied with `(1 - dt * damping)`
  clamped to `[0, 1]`.
- Contact solver ordering matters: newest contacts first, joints in creation
  order (reversed in island traversal to match the reference newest-first
  adjacency), islands seeded by body index in reverse.
- Reference warm starting is effectively disabled: per-step solver impulses are
  zeroed at the start of the solve for contacts; manifold persistence is still
  used for contact feature ids and impulse matching.
- Bodies rebuilt each tick in state order: ground body first, disc bodies
  next, then map bodies. Fixture order inside bodies is reversed/newest-first
  where the reference does so (e.g. `SynchronizeFixtures` loops fixtures
  newest-first).
- Collision filters:
    - Players on the same team never collide when teams are enabled; FFA uses
      per-player handling.
    - Arrows have owner/team special cases.
    - Fixture flags: `no_physics`, `no_grapple`, `death`, `cap_zone`,
      `collide_players`, group bits (`group`, `group_mask`); joints can disable
      collision between connected bodies.
    - WDB fast path adds a floor-slab team rule: discs do not collide with the
      opposing team's floor slab (their own team floor is the only floor they
      can touch/grapple).
- Shapes: boxes, polygons and circles. Boxes are stored as 4 precomputed
  vertices in the reference vertex order; polygon radius is `POLY_RADIUS`.
  Mass data follows Box2D density/mass/inertia/centroid rules, and fixed
  rotation zeroes inverse inertia.
- Joints: distance, revolute, prismatic, gear plus map-specific gameplay
  variants (`lpj`, `lsj`, auto-reverse prismatic, etc.). `lpj` map joints
  compute anchor/axis/endpoint from the map definition and body angle, and
  reverse their motor at rail ends. `solve_joint_position` and
  `solve_joint_velocity` enforce linear/angular limits with Box2D-style
  correction and clamping.

## Bit-exactness findings

Exact parity is achievable because the port reproduces the reference’s
operation order, not just its formulas:

- **SafeTrig rounding**: the reference rounds every `sin`, `cos`, `tan` and
  related trig value to 1e-7 with JavaScript `Math.round` semantics (ties
  toward +infinity). This is implemented in `js_round`, `safe_sin`,
  `safe_cos`, `safe_tan`, `safe_atan2`, and `Trig`. Negative zeros and
  rounding ties matter; do not replace these with raw Rust trig or with
  `sin_cos()` on the exact path.
- **`Rot::from_angle` vs `Trig::from_angle`** produce the same cos/sin bits;
  the engine reuses `Body::trig` where valid to avoid repeated trig work.
- **Evaluation order** matters for absorbed floating-point error: preserve the
  reference’s left-to-right expression order and don’t reassociate or use FMA
  approximations in the exact path.
- **Map normalization**: map JSON shapes/fixtures/bodies/joints are normalized
  to the reference serialized physics payload once (`StepCache`), including
  defaults and static AABBs. Static fixture AABBs are cached at the body’s
  static transform.
- **Contact order and identities**: the canonical fixture-pair key orders by
  `(body, fixture)` in a specific direction to preserve the reference’s contact
  list order. Contact records are created in broadphase discovery order;
  `finish_detect` reverses found contacts to get newest-first solver order.
- **Angle/rotation details**: physics rotations use the SafeTrig-rounded
  trig table; some game-side visuals use full-precision trig. Body angle changes
  are bit-sensitive: a tiny numeric angle change triggers trig recomputation.
- **System libm**: `f64::sin`/`f64::cos`/`sqrt` etc. are used with the same
  argument/order as the reference; parity is validated on the test machine.
  Re-run parity tests when changing platforms/compilers.

## Collision detection, broadphase, and TOI findings

- Reference broadphase is a dynamic AABB tree rebuilt every tick, with
  fixtures created/inserted in fixture-creation order; `FindNewContacts`
  queries moved proxies. Ordering of tree queries affects contact creation
  order and therefore solver results.
- The exact engine keeps the dynamic-tree path and a cached-topology fast path
  for map-only worlds (no discs/arrows), where minute body motion cannot change
  the tree topology decision margin.
- The fast engine uses a flat linear scan over proxy fat AABBs (0.1 margin)
  instead of the tree, plus precomputed candidate groups (`FixedPairs` /
  `map_fixed`) for map fixtures. This changes discovery internals but keeps the
  ascending proxy order where it matters.
- Dense contact lookup: `contact_index` was replaced with a
  generation-stamped fixture-pair matrix. Its lookup is exact and removes
  hashing from hot contact paths.
- Pair deduplication: the same canonical proxy pair can appear from both
  directions when both proxies move. Processing only the first occurrence
  preserves contact creation order and is behaviorally identical (the later
  occurrence would have found the contact record already).
- **TOI is the most sensitive area**:
    - The reference solves continuous collisions with a GJK distance proxy +
      separation-function root find (Box2D `b2TimeOfImpact`), up to 1000 outer
      iterations / 50 root iterations, target tolerance based on linear slop.
    - `solve_toi` / `solve_fast_toi` advance sweeps to the time of impact,
      re-evaluate the winning contact manifold at the advanced transforms, keep
      already-touching contacts from re-firing BeginContact, and continue the
      loop. Cached per-contact TOI values are invalidated after events as in the
      reference.
    - Before the TOI loop, the broadphase must be synchronized for all bodies and
      `find_new_contacts` run. Removing this pre-loop pass caused ~40 px drift
      and wrong death timing on the replay.
    - Skipping already-touching TOI contacts or short-circuiting when shapes
      overlap at sweep start caused large drift (40–97 px) and was removed.
    - `BeginContact` effects are applied after initial contact detection and for
      contacts made touching during TOI (`toi_begin_contacts`); death-fixture
      contacts are recorded at detection even if game rules later disable them.
    - Post-solve impulses drive cam shake, grapple cancellation, and death
      effects; they must be emitted in solver call order.

## Fast-engine optimizations currently in place

All of these are validated against the exact engine; the exact engine keeps
bit-identical behavior (except the fast-only `fast_mode` fields).

1. **Persistent typed state and body/fixture reuse** — no JSON parsing or
   allocation per tick; reusable `StepScratch`/`StepCache`.
2. **Broadphase specialization** — flat fat-AABB proxies, precomputed map
   candidate pairs, and pair dedup.
3. **Dense contact index** — generation-stamped fixture-pair matrix instead of
   `FastHashMap`.
4. **TOI trig reduction**:
    - `compute_toi_pair_fast` locks a non-rotating sweep’s rotation to the start
      rotation for the whole root find (`sweep_transform_step::<true>`), instead
      of recomputing `Rot::from_angle` for each interpolated alpha.
    - `compute_toi_pair` also reuses `Body::trig` when the sweep start angle bits
      match the current body angle (bit-identical even on the exact path).
5. **Cached `lpj` joint trig** — local axis and endpoint depend only on map
   joint angle and body angle; cached per joint with bitwise input keys.
6. **Cached trig in game/physics helpers** — `compute_aabb`,
   `fixture_test_point_trig`, grapple anchor transforms and local-anchor
   inverse rotations reuse `Body::trig` instead of recomputing SafeTrig.
7. **Fast-mode angle tolerance** — `Body::sync_from_center` skips re-running
   `Trig::from_angle` for negligible angle deltas (`1e-6` rad) in fast mode
   only. Floors and prismatic joints repeatedly make sub-micro-radian angle
   corrections during solver iterations; skipping those trig calls was a
   measurable win.
8. **Fast-mode `synchronize_body` sweep trig** — uses `Body::trig` for the
   sweep-start rotation in fast mode (floors’ angular motion is tiny).
9. **Goal-cap prefilter** — impossible static-static/mask-mismatch goal-cap
   pairs are excluded when building the cache, avoiding per-tick overlap tests.
10. **Joint structs are `Copy`** — removed unnecessary `.clone()` calls in joint
    setup/solve paths.
11. **Benchmark harness** — input slices are filled in place rather than
    allocating a `Vec` per tick.

### Current measured accuracy and speed

Environment: this machine, `taskset -c 0`, release build, 120k-tick synthetic
benchmark and WDB replay. Wall-clock throughput varies with thermal state;
`perf stat -e cpu_core/cycles/u` is more stable for A/B.

- Replay `bonkverse-replay-6-390742.json` (WDB, 2v2 grapple, 370 frames):
    - exact vs generic reference: **370/370 frames bit-identical**
    - fast vs exact max position deviation: **0.111 px**
    - deaths: exact frame 273, fast frame 273
    - 60-tick rewind windows: **370/370 within 10 px**, worst **0.006 px**
- Synthetic side-by-side throughput:
    - 2v2 grapple: exact ~158k ticks/s, fast ~294k ticks/s (~1.87×)
    - 1v1 grapple: exact ~263k ticks/s, fast ~409k ticks/s (~1.56×)
- Starting accurate fast configuration was ~251k ticks/s on the 2v2 benchmark;
  current fast configuration is ~17% faster with the same order of accuracy.

### Optimization pitfalls (do not repeat blindly)

- Do not freeze WDB floors or drop the map joints; the constant-force floors
  move/rotate and joint reaction forces affect contacts and grapples.
- Do not lower the fast position iteration count below 6: `5` gave ~35 px
  replay drift and shifted the death frame from 273 to 286 (and `4`/`1` are
  worse).
- Do not remove the pre-loop `solve_fast_toi` broadphase synchronize /
  `find_new_contacts` pass.
- Do not skip TOI contacts that are already touching, or overlap-at-sweep-start
  short-circuits; both caused large divergence.
- The fast-mode trig skip threshold is sensitive: `1e-6` is safe (0.111 px
  replay drift); `1e-4` caused ~35 px drift and extra deaths.
- Removing or freezing dynamic map bodies/joints for speed breaks both
  accuracy and gameplay (grapple force transfer).
- Wall-clock benchmarks have significant noise; take several runs/min and use
  cycle counts for optimization A/B. For JS reference timings in Node/V8, always
  warm up before timing (the first pass is ~1.5–1.7× slower; `work/bench_js.js`
  runs 5,000 warmup ticks by default, and short replay runs should use 5–10
  full passes before measuring). `perf_event_paranoid=2` blocks call-graph
  collection; use `perf record -e cpu_core/cycles/u -F 4000`, and build with
  `CARGO_PROFILE_RELEASE_DEBUG=1` when source-line profiling is needed. Inlined
  line attribution can point at surprising lines; prefer symbol-level profiles
  for decisions.

## Testing and replay tooling

```sh
# Warning-free build and unit tests
cargo build --offline --release --all-targets
cargo test --offline

# Reference replay accuracy (WDB)
cargo bench --offline --bench replay_bench -- \
    --replay replays/bonkverse-replay-6-392871.json

# Synthetic accuracy + throughput, both engines side by side
taskset -c 0 cargo bench --offline --bench fast_mismatch -- \
    --blue 2 --red 2 --rounds 5 --round-ticks 80 --frames 80 \
    --windows 16 --horizon 60 --speed-ticks 120000 \
    --speed-engine both --mode sp --hold-grapple
```

- `benches/replay_bench.rs` decodes replay inputs, runs the generic reference
  (`step_in_place_cached`), exact `Simulation`, and `FastSimulation`, and
  reports deviation, death frames, reset counts, and 60-tick rewind windows.
- Replay input payload format: base64-decoded stream of big-endian
  `u16 count`, then `count` records of `u16 player_slot`, `u32 frame`,
  `u8 bits`. Records are state-change events: each event updates the player’s
  held input bits for that frame and all following frames until that player’s
  next event. `es` is the number of frames. Input bits are the `SimInput`
  encoding above (`left=1,right=2,up=4,down=8,action=16,action2=32`).
- `benches/replay_throughput.rs` deduplicates and groups `replays/*.json` by
  team size (blue = team 3, red = team 2; unordered buckets such as `2v3`),
  steps each replay's full input stream `--iters` times, and reports mean and
  aggregate ticks/s per bucket for both the exact and fast engines.
- `benches/fast_mismatch.rs` generates deterministic random-input rounds,
  compares exact vs fast over 60-tick rewind windows, and benchmarks both
  engines.
- Existing unit tests cover: exact vs generic round resets and admin changes,
  WDB 2v2 Bonk/Grapple, arrows, cap zones, WDB ball collision/grapple/
  ramp/wall corner cases, spawn/team assignment, map codec roundtrip, physics
  circles/boxes/joints/mass/TOI.
- `work/` contains JS reference harnesses (`check_long_parity.js`,
  `decode_replay.py`, etc.) for cross-checking against the original JS.

## Known caveats / scope limits

- The fast engine is tuned and validated for WDB, teams enabled, grapple mode;
  do not assume its tolerances on arbitrary maps/modes. Use `Simulation`
  (exact) for bit-exact or untested scenarios.
- `FastSimulation` still shares most code with the exact engine, but its
  fast-only trig tolerance and flat broadphase intentionally trade tiny
  floating-point differences for speed. If a task requires strict reference
  parity, do not enable `fast_contacts`.
- `StepCache` is tied to a map’s compiled layout; do not reuse one cache
  concurrently across maps/threads. Reuse it sequentially for the same map or
  let the cache rebuild on `MapFile` identity change.
- `Simulation`/`FastSimulation` capture `game_settings` and `admin` at
  construction; changing them mid-rollout requires constructing a new handle
  from the current state.
- `Simulation::restart()` resets to the state passed at construction, not to
  the most recent round-reset state.
