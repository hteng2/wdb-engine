# V2 Engine Design

## Goal

Build a second-generation simulation engine (`V2`) that replaces the current
fast engine while matching the current exact engine's behavior.

The existing fast engine was an experiment in changing contact handling while
keeping the exact engine's representation and data flow. That made accuracy
hard to reason about: small shortcuts (contact ordering, trig caching, and
post-hoc static resolution) produced rare but large divergences when
grappling, spinning bodies, or floor seams amplified them.

V2 is allowed to change:

- Internal state representation
- World / body / fixture / joint storage
- Broadphase and contact-cache layout
- Execution scheduling and scratch-buffer management
- Public Rust API shape, as long as a compatibility adapter is provided

V2 is **not** allowed to change:

- Gameplay rules or physics semantics
- Observable state (`to_value()` / JSON state) at any tick
- Floating-point operation order where it affects results
- Reference behavior on maps or modes the exact engine supports

Correctness target: **bit-identical canonical state and outputs to the current
exact engine** for every supported map, replay, and tick. "Within tolerance"
is not sufficient for V2; tolerance-based fast paths belong in a separate
experiment, not in V2.

## Why a new architecture

The exact engine is organized around the reference JavaScript contract:

- Serialized `GameState` JSON is treated as the wire state.
- Every tick reconstructs or resets a `World` in reference order.
- Solver correctness depends on discovery order, fixture orientation,
  joint ordering, and exact arithmetic order.
- Existing optimization caches are tightly coupled to that reconstruction
  pipeline.

That is good for proving parity, but it leaves performance gains on the table
because static map data, gameplay state, and physics state are re-decoded and
re-modeled every tick. It also makes optimizations risky: any change that
reorders a contact or skips a trig refresh can silently change the result.

V2 separates **semantics** from **execution layout**:

1. A canonical semantic pipeline defines exactly what happens each tick.
2. A compiled map/runtime representation makes that pipeline cache-friendly.
3. A wire adapter converts between the canonical JSON state and V2 state only
   at the API boundary.

Optimizations are allowed only when they preserve the semantic pipeline's
operation order. If an optimization cannot be proven equivalent, it does not
go into V2; it can be tested later as an opt-in fast mode.

## Architecture overview

```mermaid
flowchart TD
    A[Wire JSON state + inputs] --> B[WireAdapter]
    B --> C[V2State typed gameplay state]
    M[MapFile] --> D[CompiledMap]
    D --> E[Reference-ordered map layout + static caches]
    C --> F[Step pipeline]
    E --> F
    F --> G[Physics arena: bodies/fixtures/joints]
    G --> H[Deterministic broadphase + narrowphase]
    H --> I[Contact table + island solver + TOI]
    I --> J[Gameplay event resolution]
    J --> K[Next V2State]
    K --> L[WireAdapter -> canonical JSON]
```

### Module layout

Proposed layout under `src/game/v2/`:

- `wire/`
    - `value.rs`: canonical `serde_json::Value` reader/writer
    - `template.rs`: preserves unknown keys, key order, and number kind
    - `compat.rs`: adapters matching `Simulation`/`FastSimulation` API
- `state/`
    - `game_state.rs`: typed gameplay state (discs, projectiles, cap zones,
      scores, round state, settings, admin state)
    - `scratch.rs`: reusable per-tick scratch buffers
    - `ids.rs`: stable dense ids for map bodies, dynamic bodies, fixtures,
      joints, contacts
- `map/`
    - `compiled.rs`: immutable compiled map data
    - `layout.rs`: reference-order body/fixture/joint layout
    - `queries.rs`: precomputed grapple targets, floor tags, cap-zone
      candidates, static geometry
- `physics/`
    - `world.rs`: runtime physics arena
    - `broadphase.rs`: deterministic proxy/tree or ordered candidate scan
    - `narrowphase.rs`: exact manifold generation
    - `solver.rs`: islands, velocity/position iterations, TOI
    - `contact_table.rs`: dense persistent contact records
- `gameplay/`
    - `step.rs`: input handling, stamina, grapple attachment, projectiles
    - `events.rs`: death, cap-zone, team-goal, shake, round transitions
- `engine.rs`: owns `V2State`, `CompiledMap`, `World`, scratch, and implements
  the tick pipeline.

## Representation design

### Wire state vs runtime state

The canonical external state remains `serde_json::Value` for compatibility and
testing. Internally V2 uses typed arenas:

- **Gameplay state**: discs, projectiles, cap zones, players, scores, round
  counters, timers, game/admin settings.
- **Physics state**: body transforms/velocities, angular velocities and
  velocities, fixture/joint metadata, contact cache, solver scratch.
- **Compiled map data**: immutable shapes, filters, static AABBs, local
  transforms, joint definitions, and map-body metadata.

No JSON is touched during `step()`. The compatibility adapter encodes/decodes
only at the API boundary. To keep `to_value()` parity with unknown key
preservation, V2 stores the original wire template separately and overlays
known dynamic fields on a cloned template in reference key order.

### Arena and storage

- Use dense arenas with small integer ids (`BodyId`, `FixtureId`, `JointId`,
  `ContactKey`) rather than `serde_json::Value`.
- Keep reference construction order in index arrays; do not sort or reorder
  bodies, fixtures, joints, or contacts unless the reference does.
- Store hot body fields together for solver locality, with side arrays for
  rarely touched metadata (`is_disc`, `disc_id`, `team`, `grapple_target`,
  `floor_team`, map metadata). Separate arrays make it cheap to iterate only
  active solver bodies while preserving deterministic order.
- Contacts use a dense generation-stamped table keyed by fixture-pair ids, like
  the current cache, with a small stable contact list for solver ordering.
- Static map fixtures/bodies are compiled once per map and never rebuilt in
  the hot path. Dynamic bodies are reset in place in reference order.

### Semantic pipeline

Every tick executes these phases in order:

1. Decode inputs and validate state/round timers.
2. Apply gameplay inputs and pre-physics disc actions.
3. Reset/reuse the physics arena with reference body/fixture/joint layout.
4. Broadphase + narrowphase contact discovery in reference discovery order.
5. `BeginContact` effects (deaths, disc hits, grapple breaks).
6. Apply gravity, forces, damping; initialize joints and contacts.
7. Island velocity iterations: joints first, then contacts, exact order.
8. Integrate positions with reference speed clamps.
9. Positional correction: contacts then joints, Baumgarte and early exit.
10. Continuous collision (TOI), including contact/event ordering.
11. Apply solver/gameplay events: cap zones, deaths, respawns, projectiles,
    shake, round reset.
12. Write next typed gameplay state.

The pipeline is explicit and phase boundaries are testable; caching is allowed
inside a phase only when it does not change observable ordering.

### Deterministic broadphase and contact order

Ordering is a first-class invariant, not an implementation detail. V2 will:

- Keep a deterministic proxy order matching the reference's body/fixture
  construction order.
- Use a deterministic spatial index (or ordered candidate lists) whose query
  traversal reproduces the reference DFS discovery order.
- Avoid flat ascending scans when a reference tree query would visit
  candidates in a different order; if a flat index is used, it must preserve
  the exact discovery sequence (for example by replaying a precomputed order
  list or falling back for multi-overlap queries).
- Store a per-step contact creation sequence number and use it for solver
  ordering, matching the reference's newest-first contact list.

Any broadphase optimization must be validated with differential trace tests
that compare discovered contact order, manifold points, island membership, and
final state — not just final positions.

## Correctness strategy

The current exact engine is the oracle. V2 development is test-driven against
it.

### Differential oracle

Add a test-only `DifferentialRunner` that steps both `Simulation` (exact) and
`V2Simulation` from the same wire state and checks after every tick:

- Canonical JSON equality (including float bit patterns via JSON number text
  where relevant).
- Contact discovery order and count.
- Island membership and contact/joint solve order.
- Event streams (deaths, cap-zone, team goals, shake, projectiles, resets).
- `StepOutcome::Reset` equality.

In debug builds, expose a phase-trace hook so failures identify the first
diverging phase rather than requiring bisecting over ticks.

### Test suites

V2 must pass:

- All existing `tests/simulation.rs` parity tests.
- `tests/refcheck.rs` reference checks.
- All WDB replay parity tests (exact vs V2, bit-identical per tick).
- The input-log regression fixtures (`tests/data/*_bits.txt`), but with exact
  equality rather than fast-engine tolerances.
- Synthetic edge cases: wall corners, spinning ball with grapple entry,
  floor-seam rolling, cap zones, arrows, round resets, multi-player collisions,
  zero/negative values, and unknown-key template round trips.

### Floating-point discipline

To preserve bit identity:

- Keep `SafeTrig` rounding and exact expression evaluation order.
- Do not introduce `sin_cos()`, FMA, reassociation, or Rust `f64` operations
  where the reference uses explicit sequences.
- Keep `to_bits` equality shortcuts only when proven to produce identical
  downstream results; do not skip trig/state updates based on approximate
  deltas.
- Keep map-shape geometry compiled from the normalized reference payload
  without re-centering or re-scaling operations.

### Serialization

The wire adapter must preserve:

- Unknown keys and key insertion order in the template.
- Integer vs floating JSON number representation where the reference preserves
  it.
- Null fields and omitted optional fields exactly as the exact engine does.

## Performance plan

Correctness is the gate; performance work starts only after the V2 semantic
pipeline passes differential tests.

Planned equivalence-preserving wins:

1. **Compiled map**: parse shapes/fixtures/filters/AABBs/joint definitions once
   per map; per tick read only mutable transforms and state.
2. **Arena reuse**: reuse bodies, fixtures, joints, contacts, islands, and
   solver buffers in place; no per-tick allocations.
3. **Dense typed state**: remove JSON parsing/serialization from the hot path;
   keep gameplay state as plain structs.
4. **Static candidate tables**: precompute map/map candidate pairs and grapple
   target metadata. Dynamic-vs-map queries can use compiled static geometry,
   but must preserve reference discovery order.
5. **Ordered broadphase**: use a flat or spatial hash with a deterministic order
   plan that matches reference tree traversal. Prefer precomputed order arrays
   and small candidate groups over rebuilding a dynamic tree when equivalent.
6. **No-op elision**: skip work only when inputs are bitwise unchanged and the
   skipped operation has no observable effect; never approximate updates.

Target: beat the current exact engine substantially while remaining bit-identical
to it. Benchmarking uses the existing `replay_throughput` harness grouped by
team size, plus `fast_mismatch`-style differential checks now upgraded to exact
equality.

## Migration plan

1. **Design + skeleton** (done): document invariants, create module layout,
   add wire adapter types and id/arena scaffolding.
2. **Map compiler + state model** (done): port `MapFile`/normalized physics
   into immutable `CompiledMap`; implement `V2State` and canonical JSON
   round-trip tests.
3. **Physics core** (in progress): V2 now owns compiled map runtime, typed
   state, and the ported tick pipeline driving the persistent world/contact
   solver; next is replacing the shared physics core with V2-owned arena
   storage and adding the phase-order trace harness.
4. **Gameplay layer**: port discs/inputs/stamina/swings/arrows/cap zones/
   deaths/rounds and reset semantics.
5. **Full parity gate**: run all existing tests, all replays, and every input
   log fixture with exact equality. Fix ordering/rounding divergences before
   optimizing.
6. **Public API + adapters**: add `V2Simulation` and compatibility wrappers;
   keep the exact engine available as oracle.
7. **Optimize with profile-driven changes**: add compiled map caches, arena
   reuse, ordered broadphase, and scratch reuse one at a time, checking exact
   differential parity after each change.
8. **Switch consumers**: web server, benches, and examples can opt into V2
   after parity is locked; keep a compatibility flag until confidence is high.

## Non-goals for V2

- No tolerance-based "fast engine" shortcuts in the core implementation.
- No new gameplay modes or map-format changes.
- No change to external JSON state semantics.
- No implicit nondeterminism from hash iteration, memory layout, or floating
  point reassociation.
- No requirement to preserve the exact engine's internal structs or cache
  layout — only its observable behavior.

## Open design decisions to confirm during implementation

- Whether `V2Simulation` exposes only the persistent typed API or also the
  `serde_json::Value` stateless functions through an adapter.
- Whether the deterministic broadphase should use a persistent reference-order
  tree or a precomputed ordered candidate index for WDB plus a tree fallback
  for arbitrary maps.
- How much of the exact engine's wire adapter (`fresh` template handling) can be
  shared rather than reimplemented.
- Whether debug phase traces should be always compiled in under a feature flag
  or only under `cfg(test)`/debug assertions.
