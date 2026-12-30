# Simulation API

This crate exposes the reference-compatible bonk simulation through
`bonk_game::game::simulation`. The unit of simulation is one serialized
`GameState` (a `serde_json::Value`) plus one input object per player slot.
There are two equivalent drivers:

- `Simulation` / `FastSimulation` — persistent typed driver, no JSON in the hot
  loop; use this for rollouts and benchmarks.
- `V2Simulation` — persistent second-generation engine with its own compiled
  map, runtime, state, and physics modules; bit-identical to `Simulation`.
- `step_in_place_cached` — stateless JSON-state driver; use this when the
  caller already has a JSON state and wants to transform it one tick at a time.

Both advance the simulation by one tick; state is obtained with `to_value()`
(or returned directly by `step_in_place_cached`). Round resets (finish timer,
score update, next-round `createNewState`) are handled internally by the step
function, just like the reference `GameState.step`.

## Entry points

```rust
// Persistent exact engine
Simulation::new(initial: &Value, map: &MapFile, game_settings: &Value, admin: &Value) -> Simulation
sim.step(inputs: &[Option<SimInput>], map: &MapFile)
sim.to_value() -> Value
sim.state() -> &SimState
sim.has_new_death() -> bool
sim.restart()
sim.set_fast_contacts(fast: bool)
sim.is_fast_contacts() -> bool

// Persistent fast engine (same API, fast broadphase/TOI enabled)
FastSimulation::new(initial: &Value, map: &MapFile, game_settings: &Value, admin: &Value) -> FastSimulation
fast_sim.step(inputs: &[Option<SimInput>], map: &MapFile)
fast_sim.to_value() -> Value
fast_sim.state() -> &SimState
fast_sim.has_new_death() -> bool
fast_sim.restart()

// Persistent V2 engine (bit-identical to exact)
V2Simulation::new(initial: &Value, map: &MapFile, game_settings: &Value, admin: &Value) -> V2Simulation
v2_sim.step(inputs: &[Option<SimInput>], map: &MapFile)
v2_sim.to_value() -> Value
v2_sim.state() -> &V2State
v2_sim.has_new_death() -> bool
v2_sim.restart()

// Stateless JSON-state exact engine
step_in_place_cached(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
    cache: &mut StepCache,
) -> Value
```

## Parameter shapes

### `current_state` / `state` (`serde_json::Value`)

`current_state` is a serialized `GameState` object. The easiest sources of a
valid object are a replay’s `startingState`, a state received from a live
match, or the output of a previous `to_value()` / `step_in_place_cached()`.
The state must contain the full map physics definition in `physics`; the
`map` argument is not enough to reconstruct a hand-written minimal state.

Top-level shape (keys not read by the simulation are preserved from the
template when `to_value()` is called):

```json
{
    "discs": [
        null,
        {
            "x": 22.083333333333332,
            "y": 38.541666666666664,
            "xv": 0,
            "yv": 0,
            "a": 0,
            "av": 0,
            "a1a": 1000,
            "team": 3,
            "a1": false,
            "a2": false,
            "ni": false,
            "sx": 22.083333333333332,
            "sy": 38.541666666666664,
            "sxv": 0,
            "syv": 0,
            "ds": 0,
            "da": 270,
            "lhid": -1,
            "lht": 0,
            "vt": 0,
            "swing": null
        }
    ],
    "discDeaths": [],
    "physics": {
        "shapes": [
            { "type": "bx", "w": 1, "h": 750, "c": [0, 0], "a": 0, "sk": false }
        ],
        "fixtures": [
            {
                "sh": 0,
                "n": "Fixture",
                "fr": 0.3,
                "fp": null,
                "re": 0.8,
                "de": 0.3,
                "f": 5209260,
                "d": false,
                "np": false,
                "ng": false
            }
        ],
        "bodies": [
            {
                "p": [30.416666666666668, 37.083333333333336],
                "a": 0,
                "lv": [0, 0],
                "av": 0,
                "cf": { "x": 0, "y": -0.3333333333333333, "w": true, "ct": 0 },
                "fx": [6, 7, 8],
                "fz": {
                    "on": false,
                    "x": 0,
                    "y": 0,
                    "d": true,
                    "p": true,
                    "a": true,
                    "t": 0,
                    "cf": 0
                },
                "s": {
                    "type": "d",
                    "n": "Deathball",
                    "fric": -1,
                    "fricp": false,
                    "re": -1,
                    "de": 0.05,
                    "ld": 0,
                    "ad": 0,
                    "fr": false,
                    "bu": true,
                    "f_c": 1,
                    "f_p": true,
                    "f_1": true,
                    "f_2": true,
                    "f_3": true,
                    "f_4": false
                }
            }
        ],
        "joints": [
            {
                "type": "lpj",
                "d": { "cc": false, "bf": 0, "dl": true },
                "ba": 6,
                "bb": -1,
                "pax": 30.416666666666668,
                "pay": 20.833333333333332,
                "pa": 1.5707963267948966,
                "pf": 0,
                "pl": 0,
                "pu": 0,
                "plen": 0,
                "pms": 0
            }
        ],
        "bro": [0, 1, 2, 3, 4, 5, 6, 7, 8],
        "ppm": 12,
        "ss": []
    },
    "capZones": [
        { "ty": 2, "p": 0, "l": 0.3, "i": 38, "o": -1, "ot": -1, "f": -1 }
    ],
    "seed": 63,
    "fte": -1,
    "ftu": 1,
    "rl": 89,
    "rc": null,
    "players": [null, { "id": 1, "team": 3 }],
    "scores": [null, null, 8, 2, null, null],
    "lscr": 2,
    "projectiles": [],
    "ms": { "re": false, "nc": false, "pq": 1, "gd": 25, "fl": false },
    "mm": { "n": "WDB", "a": "..." },
    "shk": { "x": 0, "y": 0 }
}
```

Key types and meanings:

| Key           | Expected shape                                                 | Meaning                                                                                                                                                                                                                                                                      |
| ------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `discs`       | array of `null` or disc object, indexed by disc/player slot id | Active player discs. Holes/slots are `null`.                                                                                                                                                                                                                                 |
| `discDeaths`  | array of death objects                                         | Recent deaths: `{ "i": disc_slot, "x": n, "y": n, "xv": n, "yv": n, "f": ticks_since_death, "m": reason }`.                                                                                                                                                                  |
| `physics`     | object (see below)                                             | Map physics definition plus runtime body/joint state.                                                                                                                                                                                                                        |
| `capZones`    | array of cap-zone objects                                      | `{ "ty": int, "p": number, "l": number, "i": fixture_index, "o": owner, "ot": owner_team, "f": completion_timer }`. `ty` is the map cap-zone type: `1` is a timed capture zone; `2..=5` are instant team-win zones compared against disc team ids (see `docs/MAPFORMAT.md`). |
| `seed`        | integer                                                        | RNG seed used for spawn selection/priority.                                                                                                                                                                                                                                  |
| `fte`         | integer                                                        | Finish countdown; `-1` means no finish countdown.                                                                                                                                                                                                                            |
| `ftu`         | integer                                                        | Unfreeze/countdown timer; `-1` means physics is running.                                                                                                                                                                                                                     |
| `rl`          | integer                                                        | Round elapsed ticks / frame counter.                                                                                                                                                                                                                                         |
| `rc`          | integer or `null`                                              | Round count / map index.                                                                                                                                                                                                                                                     |
| `players`     | sparse array of `null` or `{ "id": int, "team": int }`         | Player roster indexed by player id.                                                                                                                                                                                                                                          |
| `scores`      | array of `null` or integer/float                               | Per-player score (non-team modes) or per-team score (agents indexed by team id).                                                                                                                                                                                             |
| `lscr`        | integer                                                        | Last scoring event/team marker.                                                                                                                                                                                                                                              |
| `projectiles` | array of `null` or projectile object                           | Arrow state: `{ "x", "y", "a", "av", "xv", "yv", "fte", "did", "team", "type" }`.                                                                                                                                                                                            |
| `ms`          | object                                                         | Map settings: `re` (respawn bool), `nc` (no-collide bool), `pq` (physics quality int; `2` = 15/15 solver iterations), `gd` (grid size), `fl` (disc force boost bool).                                                                                                        |
| `mm`          | object                                                         | Map metadata (preserved/pass-through).                                                                                                                                                                                                                                       |
| `shk`         | `{ "x": number, "y": number }`                                 | Visual shake offset.                                                                                                                                                                                                                                                         |

Disc object fields (all numeric unless noted; missing scalar keys default to
`false`/`0`/`-1` as parsed by `SimState::from_value`, but use values from a real
state):

| Field                    | Type             | Meaning                                                                                                         |
| ------------------------ | ---------------- | --------------------------------------------------------------------------------------------------------------- |
| `x`, `y`                 | numbers          | Position in meters (divide map pixels by `ppm`; see `docs/MAPFORMAT.md`).                                       |
| `xv`, `yv`               | numbers          | Linear velocity in m/s.                                                                                         |
| `a`, `av`                | numbers          | Angle (radians) and angular velocity.                                                                           |
| `a1a`                    | number           | Stamina resource (1000 default; drains in Grapple/heavy; ammo for arrows).                                      |
| `team`                   | integer          | `1` FFA, `2` red, `3` blue, `4` green, `5` yellow.                                                              |
| `a1`, `a2`               | booleans         | Last input echo for `action` (heavy) and `action2` (special/grapple).                                           |
| `ni`                     | boolean          | No-interpolation/respawn flag.                                                                                  |
| `sx`, `sy`, `sxv`, `syv` | numbers          | Spawn position/velocity (used on respawn).                                                                      |
| `ds`, `da`               | numbers          | Arrow draw strength (`0..100`) and aim angle (degrees).                                                         |
| `lhid`, `lht`            | integers         | Last hit disc id and timer (ticks remaining; `-1`/`0` when none).                                               |
| `vt`                     | integer          | VTOL visual/thruster state code.                                                                                |
| `swing`                  | object or `null` | Current grapple: `{ "b": map_body_index (int), "p": [local_anchor_x, local_anchor_y], "l": rope_length }`.      |
| `spawnTeamInfo`          | object, optional | Present when the disc has spawn-team info flags: `{ "f": bool, "r": bool, "b": bool, "gr": bool, "ye": bool }`. |

`physics` shape:

- `shapes`, `fixtures`, `bodies`, `joints` are the map definition arrays in
  normalized state form. `bodies[i]` contains both runtime fields
  `p`, `a`, `lv`, `av` (read every tick) and the map body definition
  (`s`, `cf`, `fx`, `fz`, ... consumed by `StepCache`). `joints[i]` contains
  the map joint definition (`type`, `d`, `ba`, `bb`, ...) plus runtime fields
  (for example `pms`, `cs`, `ms`/`d.ms`, `d.bf`). See `docs/MAPFORMAT.md` for
  the map shape/fixture/body/joint field meanings.
- `ppm`: number, map pixels-per-meter scale (WDB uses `12`; do not assume 15).
- `bro`: array of body indices in draw order.
- `ss`: shrinking-shape state array (empty if no shrink shapes are active).

### `map` / `map_path` (`MapFile`)

- `map_path` is a path to a JSON map file accepted by `MapFile::load(path)`
  (`MapFile::load_str` parses from a string). It is the map definition format
  described in `docs/MAPFORMAT.md`: top-level `v` (version), `s` (map
  settings), `physics` (`shapes`, `fixtures`, `bodies`, `joints`, `bro`, `ppm`),
  `spawns`, `capZones`, and `m` (metadata). Map JSON files and
  `wdb-experiments/WDB.json` are examples.
- The loaded `MapFile` must match the map embedded in `current_state`’s
  `physics` definition. It is used at round resets (`create_new_state`) and
  for map metadata/spawns/cap zones.
- Reuse the same `MapFile` value across the rollout; `StepCache` tracks the
  map by identity.

### `game_settings` (`serde_json::Value`)

Match/game settings object; the replay’s `gameSettings` is a valid example:

```json
{
    "mo": "sp",
    "tea": true,
    "bal": [],
    "gt": 2,
    "maps": [0, 1, 2]
}
```

| Key    | Expected shape            | Behavior                                                                                                                                                                                      |
| ------ | ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `mo`   | string, default `"b"`     | Mode: `"b"` Bonk, `"bs"` Simple, `"sp"` Grapple, `"ar"` Arrows, `"ard"` Death Arrows, `"v"` VTOL; unknown is `Other`.                                                                         |
| `tea`  | boolean, default `false`  | Teams enabled. Truthy non-bool values (non-zero number) are accepted by the parser; use a boolean.                                                                                            |
| `bal`  | optional array of numbers | Per-disc balance values indexed by disc id. Each non-zero value is a percent radius offset: `radius = 1.0 + clamp(bal[id] / 100.0, -0.95, 1.0)`. Missing/short/zero entries use radius `1.0`. |
| `gt`   | integer, default `0`      | Game type. `gt == 1` enables end-of-map-rotation `safe_ids` selection during round reset (uses `maps` length); `gt == 2` is the normal online match shape.                                    |
| `maps` | optional array            | Map rotation list. Only its length (`maps_len`) is used by the step/reset logic.                                                                                                              |

Other keys in the real `gameSettings` object (`map`, `wl`, `q`, `tl`, `ga`,
etc.) are match metadata; the simulation step does not read them, so pass the
whole object through untouched. `create_new_state` reads `mo` and `tea` from
this object when creating a fresh round.

### `admin` (`serde_json::Value`)

Admin/player-membership update object. `{}` is the normal empty value.

```json
{
    "playersLeft": [1, 4],
    "playersJoined": [{ "id": 2, "t": 3 }],
    "pc": 4
}
```

| Key             | Expected shape                                              | Behavior                                                                                                                                                                                                                            |
| --------------- | ----------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `playersLeft`   | optional array of integers                                  | Player ids that left. Those player entries in `state.players` are cleared, and in non-team modes their existing FFA scores are excluded.                                                                                            |
| `playersJoined` | optional array of objects `{ "id": integer, "t": integer }` | `id` is the player id; `t` is the **team id** (1 FFA, 2 red, 3 blue, 4 green, 5 yellow), not a timestamp. Each matching entry sets `state.players[id] = { "id": id, "team": t }` and resizes `scores` with a `0` entry for that id. |
| `pc`            | optional integer                                            | Player count hint. `pc == 2` selects the reference special round-reset branch even if the finish timer is not zero.                                                                                                                 |

`admin` is applied on **every** step. `Simulation::new`/`FastSimulation::new`
capture `admin` at construction, so each tick sees the same admin object. If
you have per-tick admin events, use `step_in_place_cached` (which takes
`admin` per call) or construct a fresh simulation handle per change.

### `inputs` (`&[Option<SimInput>]` per tick)

`SimInput` is a struct with one entry per disc/player slot:

```rust
pub struct SimInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub action: bool,  // action/heavy button, state field `a1`
    pub action2: bool, // special/grapple button, state field `a2`
}
```

`SimInput::from_bits(bits)` uses the reference input bit encoding:

| bit | mask | field     |
| --- | ---- | --------- |
| 0   | `1`  | `left`    |
| 1   | `2`  | `right`   |
| 2   | `4`  | `up`      |
| 3   | `8`  | `down`    |
| 4   | `16` | `action`  |
| 5   | `32` | `action2` |

Shape for a single tick:

```rust
let tick_inputs: Vec<Option<SimInput>> = vec![
    None,                              // slot 0: no input object
    Some(SimInput::default()),        // slot 1: neutral (all buttons up)
    Some(SimInput::from_bits(0b010100)), // slot 2: hold up + action
    None,                              // slot 3: unused
];
```

- The slice is indexed by disc/player slot id (the same index as
  `state["discs"]`). It may be shorter than the number of disc slots; missing
  slots behave as `None`.
- `None` means “no input object for this disc this tick”: movement/action
  processing for that disc is skipped, and an existing grapple is not
  maintained (the swing is cancelled). Use `Some(SimInput::default())` for a
  disc that is present with all buttons released.
- Inputs are not implicitly sticky in the engine. A caller that wants a key
  held must pass the same `SimInput` on each tick (the replay decoder does this
  by keeping the latest bit state for each slot).
- For a 60-tick rollout, use a 60-element collection of tick slices, for
  example `Vec<Vec<Option<SimInput>>>` or `[&[Option<SimInput>]; 60]`.

Important gameplay semantics:

- **Grapple mode (`mo = "sp"`)**: `action2` is the grapple/special button.
  A swing is attached when a disc has no swing, `action2` is held, and the
  stamina checkpoint is met. The swing only stays attached while `action2`
  remains held; releasing it cancels the swing on the next tick. `action` is
  the heavy action in Bonk/VTOL modes.
- **Modes**: `"b"` Bonk, `"bs"` Simple, `"sp"` Grapple, `"ar"` Arrows,
  `"ard"` Death Arrows, `"v"` VTOL; anything else is `Other`.
- **Movement**: in Grapple/Bonk/Simple, `left/right/up/down` apply the
  player's movement force; `action` scales movement force in Bonk/VTOL and
  controls heavy/charge behavior according to the mode.

## Running the next 60 steps from a current state

```rust
use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{SimInput, Simulation};
use serde_json::Value;
use std::path::Path;

/// Roll `current_state` forward 60 ticks.
/// `inputs[tick]` is indexed by disc/player slot id (`None` = no input for
/// that slot this tick).
fn rollout_60(
    current_state: &Value,
    map_path: &Path,
    game_settings: &Value, // e.g. replay.gameSettings or the match settings
    admin: &Value,         // usually `serde_json::json!({})`
    inputs: &[Vec<Option<SimInput>>],
) -> Vec<Value> {
    let map = MapFile::load(map_path).expect("load map");
    let mut sim = Simulation::new(current_state, &map, game_settings, admin);

    let mut states = Vec::with_capacity(60);
    for tick in 0..60 {
        // `step` advances exactly one 1/30 s tick.
        sim.step(&inputs[tick], &map);
        states.push(sim.to_value());
    }
    states
}
```

If you only need the final state, keep only the last `sim.to_value()`. If you
need the typed state without converting the whole state to JSON, use
`sim.state()` (`&SimState`).

### Fast engine (accuracy/speed tradeoff)

```rust
use bonk_game::game::simulation::FastSimulation;

let mut sim = FastSimulation::new(&current_state, &map, &game_settings, &admin);
for tick in 0..60 {
    sim.step(&inputs[tick], &map);
}
let final_state = sim.to_value();
```

`Simulation::new(...)` followed by `sim.set_fast_contacts(true)` is equivalent.
`FastSimulation` uses the WDB-oriented fast broadphase, fast TOI rotation lock
and a fast-only trig tolerance. It is still the same simulation API and still
handles round resets, but it is not bit-identical to the reference (currently
about 0.1 px max position drift on the WDB replay, with matching death timing
and all 60-tick rewind windows well inside 10 px). Use `Simulation` when
bit-exact reference parity is required.

### Stateless JSON-state driver (exact engine)

If you are stepping a `Value` state and do not want to hold a `Simulation`
handle, use `step_in_place_cached` with a reusable `StepCache`. This is the
same exact engine as `Simulation`, just with JSON state at the boundary.

```rust
use bonk_game::game::simulation::{step_in_place_cached, StepCache};

let mut state = current_state.clone(); // `Value`
let mut cache = StepCache::default();

for tick in 0..60 {
    state = step_in_place_cached(
        &mut state,
        &inputs[tick],
        &admin,
        &map,
        &game_settings,
        &mut cache,
    );
}
// `state` is now the state after 60 ticks.
```

Notes:

- `StepCache` is an opaque, default-constructible cache (`StepCache::default()`),
  not serialized JSON. Keep one per map (and do not share it across concurrent
  simulations of different states while stepping).
- `step_in_place_cached` consumes/replaces the `state_slot` and returns the
  next state; always assign the return value back (a round reset returns a
  newly built round state).
- Reuse the same `StepCache` for a given map across ticks. It caches the
  compiled map bodies/fixtures/joints and is invalidated automatically if the
  `MapFile` identity used to build it changes.
- `step(&Value, ...)` is a convenience wrapper that clones the state;
  `step_in_place(&mut Value, ...)` allocates a fresh cache every call. Prefer
  `step_in_place_cached` or the persistent `Simulation` driver.
- `step_in_place_cached` always runs the exact engine (its underlying step
  call uses `fast_contacts = false`). Use `FastSimulation` or
  `Simulation::set_fast_contacts(true)` when you want the fast engine.

## Starting from a fresh round

To build a state from a map and player list, use `create_new_state`:

```rust
use bonk_game::game::simulation::create_new_state;
use serde_json::json;

let players = json!([
    null,
    { "id": 1, "team": 3 }, // team 3 = blue
    { "id": 2, "team": 2 }, // team 2 = red
]);
let state = create_new_state(
    &players,        // sparse/compact array of null or {id, team}
    &map,            // matching MapFile
    1,               // seed
    None,            // safe_ids: optional player-id filter
    &game_settings,  // game settings object (mo, tea, ...)
    false,           // s7q
    false,           // o1f
);
```

Parameter shapes for `create_new_state`:

| Parameter  | Type                                                       | Meaning                                                                                                                                 |
| ---------- | ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `players`  | `&Value` — array of `null` or `{ "id": int, "team": int }` | Players to spawn. The array can be compact or sparse; each object requires `id` and `team`. `id` is used as the disc slot index.        |
| `map`      | `&MapFile`                                                 | Loaded map supplying spawns/cap zones and normalized physics.                                                                           |
| `seed_in`  | `i64`                                                      | Initial RNG seed; local values derive spawn priorities and spawn selection.                                                             |
| `safe_ids` | `Option<&[usize]>`                                         | If `Some`, only players whose `id` is in this slice are retained for spawn assignment. This is a player-id filter, not a spawn-id list. |
| `gs`       | `&Value`                                                   | Game settings object (reads `mo` and `tea`; see `game_settings` above).                                                                 |
| `s7q`      | `bool`                                                     | If true, initial `ftu` is `60` instead of the default `90` ticks.                                                                       |
| `o1f`      | `bool`                                                     | If true, initial `ftu` is `5` ticks (takes precedence over `s7q`).                                                                      |

Team ids used by the reference: `1` FFA (also used for individual players in
non-team modes), `2` red, `3` blue, `4` green, `5` yellow. With `tea = true`,
`create_new_state` only retains players with teams `2..=5`; FFA players use
team `1`. Spawn selection matches spawn flags `f/r/b/gr/ye` in the map.

## State fields relevant to callers

Serialized state (`Value`) keys:

- `discs`: sparse array indexed by player/disc slot. Each disc has position
  `x,y` and velocity `xv,yv` (meters / m/s), angle `a`, angular velocity `av`,
  stamina `a1a`, `team`, input-echo flags `a1`/`a2`, spawn state
  `sx,sy,sxv,syv`, `ni` (no-interpolation), `ds`/`da` (arrow draw/aim),
  `lhid`/`lht` (last hit id/timer), `vt`, and optional `swing`
  (`b`, `p`, `l` = map body, local anchor, rope length).
- `discDeaths`: recent death entries (`i`, `x,y`, `xv,yv`, `f` frame counter,
  `m` reason). Death reasons: `1` death fixture/arrow, `3` cap-zone/team-goal
  kill, `4` out of bounds.
- `physics`: map body state and fixed map data. `bodies[i]` is
  `{ p:[x,y], a, lv:[x,y], av, ... }` (or `null`), `joints[i]` carries joint
  runtime state (`pms`, `ms`, `cs`, `break_force`, etc.), plus map definition
  arrays `shapes`, `fixtures`, `bodies`, `joints`, `ppm`.
- `ftu`: unfreeze countdown (`-1` means running); `fte`: finish countdown
  (`-1` means no finish countdown); `rl`: rounds/ticks counter; `rc`: round
  count / map index; `scores`, `lscr`: score state; `players`, `capZones`,
  `projectiles`, `ms` (map settings), `mm` (map meta), `seed`, `shk` (visual
  shake).

`Simulation::has_new_death()` is true when a new death was produced on the
most recent tick (`discDeaths` contains an entry with `f == 0`). It is not the
same as a round reset; check `rl`/state contents or use `to_value()` when you
need to detect round transitions.

## Branching and rewind

`Simulation` and `FastSimulation` are stateful and create their own internal
`StepCache`; they cannot be cloned cheaply. To explore multiple continuations
from the same current state:

- For separate persistent handles, construct one `Simulation`/`FastSimulation`
  per branch from the same cloned `Value` state.
- For the JSON API, clone the `Value` state per branch and reuse one
  `StepCache` sequentially for the same map.
- For a 60-tick accuracy check from an exact trajectory, the repository’s
  `benches/replay_bench.rs` does exactly this: it constructs a fresh
  `FastSimulation` from each exact state and steps forward 60 ticks.

## Minimal checklist for a 60-step rollout

1. Load the matching `MapFile`.
2. Have the current state JSON (from replay, network, or previous step).
3. Provide `game_settings` JSON and an `admin` JSON object (usually `{}`).
4. Build `inputs` for 60 ticks: one `Vec<Option<SimInput>>` per tick, indexed
   by disc/player slot.
5. Choose `Simulation` (exact reference parity) or `FastSimulation` (fast).
6. Loop `sim.step(&inputs[tick], &map)` 60 times; call `sim.to_value()` after
   each tick or once at the end as needed.
