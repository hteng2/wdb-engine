# wdb-engine Architecture

`wdb-engine` is a Rust reimplementation of the bonk.io `GameState` simulation
(`createNewState` + `step`) and the Box2D-style physics engine it depends on.
It exposes two simulation engines with the same state format and API:

- **Exact engine** (`Simulation`, plus the stateless `step_in_place_cached`):
  reproduces the reference engine's operation order and floating-point behavior,
  aiming for bit-identical states and matching the reference JS engine in the
  parity harnesses.
- **Fast engine** (`FastSimulation`, or `Simulation::set_fast_contacts(true)`):
  shares the same simulation core but swaps in WDB-oriented broadphase and
  continuous-collision (TOI) fast paths and a few tolerance-based shortcuts.
  This intentionally trades tiny floating-point differences for throughput.

## Layering

There are three layers, each usable on its own:

1. **Map loading** (`map.rs`, `codec.rs`, `physics/map_build.rs`) decodes a map
   database blob or JSON file into a `MapFile`, including spawns, cap zones and
   the normalized physics payload (shapes, fixtures, bodies, joints, `ppm`).
2. **Physics** (`physics/`) is a Box2D-compatible rigid-body engine: shapes
   (boxes, polygons, circles), bodies, fixtures with collision filters, joints
   (`distance`, `revolute`, `prismatic`, `gear`, plus map gameplay variants
   such as `lpj`/`lsj`), broadphase, narrowphase manifolds, island solver and
   continuous collision (TOI).
3. **Simulation** (`simulation/`) ports the reference `GameState`: player
   discs, inputs, stamina, grapple swings, arrows/projectiles, cap zones, deaths,
   rounds, scores and the per-tick physics world rebuild contract.

The canonical external state is the serialized `GameState` JSON
(`serde_json::Value`). Internally the simulation uses a typed `SimState` and a
persistent `World` + `StepCache`; JSON conversion happens only at the API
boundary (`SimState::from_value` / `to_value`).

## The tick contract

The reference `GameState.step` does not keep a Box2D world across ticks: every
tick it reconstructs bodies, fixtures and joints from the serialized state,
runs at most one physics `Step`, and writes the next serialized state. The Rust
engine mirrors that contract so any serialized state can be resumed, while
reusing buffers internally.

One tick (`step_typed` in `step_core.rs`) roughly does:

1. **Decode/validate runtime state** — read `discs`, inputs, stamina and
   grapple state, cap-zone marks, `ftu`/`fte`/`rl`/`rc`, map settings.
2. **Reuse or rebuild the world** — keep the persistent `World` and its body /
   fixture storage if the map body layout and cap marks are unchanged; otherwise
   rebuild. Ground body is first, then live disc bodies, then map bodies, in
   the same order as the reference.
3. **Apply gameplay inputs and create map joints/anchors** before stepping.
4. **Run the physics step** (`World::step_with_begin`) only while the match is
   running (`ftu == -1`):
    - broadphase + contact detection / narrowphase,
    - `BeginContact` effects (death fixtures, disc-disc hit ids, grapple breaks),
    - apply gravity, constant forces, damping and zero contact warm-start
      impulses (the reference has warm starting effectively disabled),
    - island construction and velocity iterations (joints, then contacts),
    - integrate positions with Box2D speed clamps,
    - positional correction (contacts then joints, Baumgarte 0.2, early exit),
    - continuous collision (TOI).
5. **Apply solver outputs** — death/grapple/cap-zone events, accumulated
   impulses, shake, projectile updates.
6. **Write back state and handle round transitions** — increment counters,
   respawn or retire discs, expire `discDeaths`, and if the finish countdown
   reaches zero emit a `StepOutcome::Reset` that builds a fresh round state with
   `create_new_state`, carrying scores/`lscr`/`rc` and `dontInterpolate = true`.

`dt` is fixed at `1/30` s. Units are meters; pixel conversion uses
`state.physics.ppm` (WDB uses 12, not a global constant). Gravity is
`(0, 20)` m/s².

## Engine pipelines

Both engines are the same simulation code from state decoding through solver
write-back; they diverge only in how the physics step selects contacts and
solves TOI, plus a few fast-only numeric shortcuts.

```mermaid
flowchart TD
    A[Input state + inputs] --> B[step_typed orchestrates the tick]
    B --> B1[Decode SimState / discs / cap marks]
    B1 --> C[Reuse persistent World or rebuild bodies in reference order]
    C --> D[Apply gameplay inputs, forces, joints]
    D --> E[Broadphase + contact detection / narrowphase]
    E --> F[BeginContact effects]
    F --> G[Island velocity solve: joints then contacts]
    G --> H[Integrate positions]
    H --> I[Positional correction]
    I --> J[Continuous collision TOI]
    J --> K[Apply solver outputs / deaths / cap zones]
    K --> L[Write back state or build reset state]
```

Shared pipeline stages:

1. **State decode** — both read the typed state, inputs, stamina, grapple and
   cap-zone marks identically.
2. **World construction** — both rebuild or reuse the persistent `World` with
   the same body ordering, fixture layout and cached map data.
3. **Broadphase + narrowphase** — the exact engine rebuilds or reuses the
   reference dynamic tree and queries it in DFS order. The fast engine uses a
   flat fat-AABB scan and precomputed `FixedPairs`/`map_fixed` candidate groups,
   falling back to a tree query only when multiple candidates overlap to keep
   discovery order.
4. **Velocity solve** — identical islands, contact ordering, joints and
   iteration logic, except fast mode forces `2`/`6` iterations and may skip
   negligible-angle trig refreshes.
5. **Position integration + correction** — identical Box2D clamps, Baumgarte
   correction and early exit.
6. **TOI** — the exact engine runs the full GJK/TOI root find for every
   continuous candidate. The fast engine first applies a swept-distance reject
   and locks rotation for non-rotating sweeps, then runs the same event loop.
   Both synchronize the broadphase and call `find_new_contacts` before the TOI
   loop.
7. **Write-back and reset** — identical gameplay events and state write-back;
   fast mode preserves the persistent `World` across round resets while exact
   mode starts with a fresh world.

## Persistent simulation and caching

`StepCache` is the key performance structure shared by both engines:

- **Compiled map physics**: map shapes/fixtures/body properties/joint
  definitions are parsed once and reused. Only fields the simulation mutates
  (body transforms `p`/`a`/`lv`/`av`, joint `cs`/`ms`/`pms`, shrinking shapes,
  cap-zone marks) are read back from the state each tick.
- **Goal-cap prefilter**: impossible cap-zone candidate pairs (static/static
  or mask mismatch) are dropped when the cache is built and rebuilt only when
  `capZones`/cap marks change.
- **Persistent `World`** (`cache.world`): body and fixture buffers survive
  across ticks and are reset in reference order rather than reallocated.
- **Reusable `StepScratch`**: disc slots, map-body index maps, joint handles,
  event buffers, candidate lists and pair buffers.
- **Dense contact table**: fixture pairs map to per-tick `ContactRecord`s via a
  generation-stamped matrix (`fixture_offsets`, `contact_cells`, `contact_gen`)
  instead of per-tick hash maps. This replaces the reference's contact-order,
  manifold-memory and factory-orientation maps while preserving ordering.
- **`goal_cap_pairs`** and `map_fixed` candidate lists built once per map
  layout.

`Simulation` owns `SimState`, `StepCache`, the original JSON `template`,
captured `game_settings`/`admin`, and a `Fresh` marker so `to_value()` can
return the unmodified template before any step or after a round reset. It also
allows `to_value()` to keep unknown JSON keys and key order from the template.

`MapSim` (`typed.rs`) is a narrower typed driver for map-physics-only rollouts
(no discs/projectiles/shrink shapes/`fte`, only LPJ joints); it returns `None`
for unsupported states so callers fall back to the generic simulator.

## Exact engine

The exact engine is defined by reproducing **how** the reference computes, not
just what it computes.

### Operation-order parity

- **SafeTrig** (`js_round`, `safe_sin`, `safe_cos`, `safe_tan`, `safe_atan2`):
  every physics trig result is rounded to 1e-7 with JavaScript `Math.round`
  semantics (ties toward +infinity). Negative zeros and tie behavior matter;
  raw Rust trig or `sin_cos()` would break parity.
- Expressions preserve the reference's left-to-right evaluation order and do
  not reassociate or introduce FMA approximations.
- Bodies are built each tick in reference order: ground, discs, then map
  bodies; fixture order is newest-first where the reference does so.
- Contact creation order is preserved: broadphase discovery order, canonical
  fixture-pair keys, factory orientation (polygon before circle), and
  newest-first solver ordering. `finish_detect` reverses discovered contacts to
  match the reference's prepended contact list.
- Joint creation order and island traversal order match the reference
  (newest-first adjacency, islands seeded in reverse body order).
- `serde_json` is built with `preserve_order` and preserves integer vs float
  number kind, so round-tripped states compare equal to the reference.

### Broadphase and narrowphase

The reference uses a dynamic AABB tree rebuilt each tick, with fixtures
inserted in creation order and moved proxies causing the usual
`UpdatePairs`/`FindNewContacts` queries. The exact engine reproduces that
tree, including:

- a topology cache (`TreeCache`) that reuses the last tree when a perturbation
  bound proves every insertion decision is unchanged (used for map-only
  worlds),
- move-buffer ordering and tree DFS query order, because query order determines
  contact creation order,
- pair deduplication when both proxies move, keeping the first occurrence,
- a per-step broadphase state preserved across end-of-solve and TOI
  `FindNewContacts` calls.

Narrowphase produces Box2D-style manifolds (box/polygon/circle) with persistent
manifold memory (feature ids/impulse matching within a tick) while impulses
are zeroed at the start of each solve.

### TOI

Continuous collision is the most parity-sensitive subsystem:

- `compute_toi_pair` runs a Box2D `b2TimeOfImpact`-style GJK distance proxy and
  separation root find, up to 1000 outer iterations / 50 root iterations, with
  tolerance derived from `LINEAR_SLOP`.
- Before the TOI loop the broadphase synchronizes all bodies and runs
  `find_new_contacts`; this pre-loop pass is required for correct results.
- Each loop walks contacts newest-first, finds the minimum TOI, advances
  sweeps and sweeps the island, re-evaluates the winning manifold, keeps
  already-touching contacts from firing `BeginContact` again, and continues.
- Contacts that become touching during TOI are exposed as `toi_begin_contacts`.
- Post-solve impulses are emitted in solver call order because they drive cam
  shake, grapple cancellation and death effects.

## Fast engine

The fast engine is the same simulation and physics code with `fast_contacts`
enabled (`FastSimulation` or `Simulation::set_fast_contacts(true)`). It shares
state handling, narrowphase formulas, solver, joints, gameplay rules and round
resets; it changes only performance-sensitive selection and a few numeric
shortcuts.

### Where the mode is plumbed

- `step_core::step_typed` sets `world.fast_contacts`, `Body::fast_mode`, and
  selects fast-path behavior at several points. It also resets solver
  iterations to the reference defaults (`2` velocity / `6` position), even if
  `pq == 2` requested 15/15.
- `FastSimulation` is a thin wrapper that calls
  `Simulation::set_fast_contacts(true)`.
- On a round reset, the fast path keeps the `World` in the cache so its
  reusable buffers survive; the exact path replaces it with a fresh default
  world.

### Broadphase

Instead of the dynamic tree query during the per-tick contact pass:

- **Flat fat-AABB linear scan** — `StepBroadphase` enters `flat` mode. Queries
  iterate a flat array of proxy fat AABBs in ascending proxy order rather than
  DFS-traversing the tree. Fat AABBs are kept tight (0.1 m margin) instead of
  using the tree's displacement-expanded boxes, which keeps candidate sets
  small for fast-moving discs.
- **Precomputed candidate groups** — for a fixed map, `FixedPairs` enumerates
  all physically possible fixture pairs whose bodies could collide (skipping
  same-body, static-static, joint-disabled and filter-mismatched pairs) and
  stores friction/restitution/death/allowed flags and factory orientation.
  `map_fixed` does the same for the contiguous map-body block when discs are
  present, fingerprinted so it is rebuilt if the layout changes.
- **Direct candidate testing** — `detect_contacts_fixed` / the map-block path
  test the candidate partners directly. Only when more than one partner
  overlaps does it fall back to a broadphase query to reproduce reference
  discovery order; the common zero/one-overlap cases avoid the query entirely.
- **Cache-side prefiltering** — cap-zone and `FixedPairs`/`map_fixed`
  candidate lists exclude impossible pairs (static/static, mask mismatch,
  joint-disabled, filter-disallowed) when the cache is built, avoiding
  per-tick overlap and filter work.

Contact records, ordering and the dense fixture-pair matrix are still used, so
filtering and manifold behavior remain aligned with the exact engine.

### TOI accelerations

- `solve_fast_toi` skips non-dynamic contacts early, adds a conservative
  `fast_toi_swept_reject` test for centered circles against circles, static
  boxes and other static shapes (swept-segment vs expanded AABB/circle), and
  avoids the full GJK TOI query when the sweep cannot reach.
- `compute_toi_pair_fast` uses `LOCK = true`: for non-rotating sweeps the start
  rotation is reused for the whole root find instead of recomputing
  `Rot::from_angle` per interpolated alpha, and cached body trig is accepted
  within a small angle tolerance.
- `synchronize_body` reuses `Body::trig` for the sweep-start rotation in fast
  mode.
- Even on the exact path, `compute_toi_pair` reuses `Body::trig` when the sweep
  start angle bits match the current angle (bit-identical).

### Trig and solver tolerances

- `Body::sync_from_center` (and map-disc body refresh) skips recomputing
  `Trig::from_angle` when the angle delta is below `1e-6` rad in fast mode.
  Dynamic map floors and prismatic joints produce repeated sub-micro-radian
  corrections; skipping those trig calls is measurable. The threshold is
  sensitive: `1e-4` caused large drift and extra deaths.
- Cached `lpj` joint trig (`LpjTrigCache`) reuses local axis/endpoint when the
  input angle bits match, or within `1e-6` in fast mode.
- Fast mode simplifies some per-contact work that gameplay does not consume
  (`ContactInfo` carries only ids/death flags, `PostImpulse` omits normal/point
  for visual effects, and disc mass updates use a simple density-ratio scaling
  when the disc is a fixed-rotation centered circle).
- Fast mode skips some per-contact game-side computations that only feed visual
  shake when a disc is involved.

These shortcuts are why the fast engine is not bit-exact: small angle changes
may be absorbed without recomputing trig, and broadphase discovery internals
differ, so floating-point trajectories can diverge slightly while staying
within tolerance.

## Exact vs fast summary

| Aspect            | Exact (`Simulation`)                           | Fast (`FastSimulation`)                           |
| ----------------- | ---------------------------------------------- | ------------------------------------------------- |
| Goal              | Reference bit-parity                           | WDB throughput/accuracy tradeoff                  |
| Broadphase        | Reference dynamic tree + cached topology       | Flat fat-AABB scan + precomputed candidate groups |
| Contact table     | Dense fixture-pair matrix, ordered             | Same, with fast selection paths                   |
| TOI root find     | Full GJK/TOI, exact trig                       | Swept-distance rejection + rotation lock          |
| Trig updates      | Recompute on any angle change                  | Skip below `1e-6` rad                             |
| Solver iterations | Map default `2`/`6`; `pq == 2` gives `15`/`15` | Forced `2`/`6`                                    |
| Round reset       | Fresh `World`                                  | Reuse persistent `World` buffers                  |
| Validation scope  | Reference parity tests/replays                 | Tuned for WDB, teams, grapple (`mo = "sp"`)       |

Measured on the replay set, the exact engine is ~54–81× faster than the JS
reference and fast is ~74–127× faster; fast is roughly 1.4–1.6× faster than
exact overall. Accuracy on the WDB replay is roughly 0.1 px maximum position
drift for fast vs exact with matching death timing, while all 60-tick rewind
windows stay well within 10 px. Benchmark and machine details are in the
`README.md`; optimization findings and pitfalls are in `.agents/NOTES.md`.
