# wdb-engine Architecture

`wdb-engine` is a Rust reimplementation of the bonk.io `GameState` simulation
(`createNewState` + `step`) and the Box2D-style physics engine it depends on.
It exposes two simulation engines with the same state format and API:

- **V1 engine** (`V1Simulation`, plus the stateless `step_in_place_cached`):
  reproduces the reference engine's operation order and floating-point behavior,
  aiming for bit-identical states and matching the reference JS engine in the
  parity harnesses.
- **V2 engine** (`V2Simulation`): independent second-generation engine with its
  own compiled map, typed state, physics core, and tick pipeline. It is
  bit-identical to V1 and replaces the former fast engine.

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
3. **V1 simulation** (`simulation/`) ports the reference `GameState`: player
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

V1 and V2 implement the same reference tick contract from state decoding
through solver write-back. V1 uses the shared `physics`/`simulation` modules;
V2 has an independent compiled-map/state/physics pipeline under `src/game/v2/`.
Both must preserve discovery order, solver ordering, and arithmetic order.

```mermaid
flowchart TD
    A[Input state + inputs] --> B[step_typed orchestrates the tick]
    B --> B1[Decode typed state / discs / cap marks]
    B1 --> C[Reuse map bodies or rebuild bodies in reference order]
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
2. **World construction** — both rebuild or reuse map/disc bodies with the
   same body ordering, fixture layout and compiled map data.
3. **Broadphase + narrowphase** — both preserve reference dynamic-tree query
   discovery order and Box2D narrowphase manifold semantics.
4. **Velocity solve** — identical islands, contact ordering, joints and
   iteration logic.
5. **Position integration + correction** — identical Box2D clamps, Baumgarte
   correction and early exit.
6. **TOI** — both preserve the reference GJK/TOI event loop, including the
   broadphase synchronization and `find_new_contacts` pass before the loop.
7. **Write-back and reset** — identical gameplay events and state write-back;
   round resets rebuild reference state from the map defaults.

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

`V1Simulation` owns `SimState`, `StepCache`, the current JSON `template`,
captured `game_settings`/`admin`, and a `Fresh` marker so `to_value()` can
return the unmodified template before any step or after a round reset. It also
allows `to_value()` to keep unknown JSON keys and key order from the template.

`MapSim` (`typed.rs`) is a narrower typed driver for map-physics-only rollouts
(no discs/projectiles/shrink shapes/`fte`, only LPJ joints); it returns `None`
for unsupported states so callers fall back to the generic simulator.

## V1 engine

The V1 engine is defined by reproducing **how** the reference computes, not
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
`UpdatePairs`/`FindNewContacts` queries. The V1 engine reproduces that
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

## V2 engine

`V2Simulation` is the independent second-generation engine under `src/game/v2/`.
It owns its compiled map, typed state, physics core, gameplay pipeline, and
reset lifecycle, while observing the same reference semantics and ordering
rules as V1. Map physics is compiled from the initial serialized state payload
so states whose fixture flags differ from the local map file still match V1.

V2 is bit-identical to V1 on the checked replay corpus, excluding the
visual-only `shk` screen-shake field in replay databases. Design invariants and
the optimization plan live in `docs/V2_ENGINE.md` and
`.agents/optimization.md`.

## V1 vs V2 summary

| Aspect       | V1 (`V1Simulation`)                        | V2 (`V2Simulation`)                            |
| ------------ | ------------------------------------------ | ---------------------------------------------- |
| Goal         | Reference bit-parity                       | Independent clean-room bit-parity engine       |
| Map/physics  | Cached reference-order world + `StepCache` | Compiled map + independent physics core        |
| State        | `SimState` typed overlay                   | `V2State` typed state + wire template          |
| Parity       | Matches generic reference and JS harnesses | Bit-identical to V1 on replay/input-log parity |
| Optimization | Shared reference pipeline                  | Own profile-driven optimizations               |

V2 replaces the former fast engine: tolerance-based divergence is not part of
V2. Both engines preserve bit-identical canonical state output; replay parity
checks ignore only the visual-only `shk` field. Benchmark and machine details
are in `README.md`; optimization findings are in `.agents/optimization.md`.
