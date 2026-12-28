# bonk-game — native Rust bonk client

A native Rust rewrite of the bonk.io client: map loader, rigid-body physics
engine matching the reference Box2D module, per-mode rules, macroquad UI,
headless harness, and direct clients for the real bonk.io network endpoints:

- **bonk2.io HTTP API** (`src/bonk2/`) — accounts, skins, room list, room
  addresses, player counts, friends, maps, main-menu replays.
- **bonk.io game servers** (`src/gameserver/`, `src/ws.rs`) — Socket.IO v2 /
  Engine.IO v3 over WebSocket/TLS to `wss://<server>.bonk.io/socket.io/`:
  room create/join, lobby players, chat, teams, ready, game settings, map
  messages and live-match netcode.
- **P2P mesh** (`src/p2p/`) — PeerJS signalling + WebRTC data channels
  (`str0m`, BinaryPack) for direct player-to-player input transport.

There is **no custom server or custom online protocol**: online play uses the
same endpoints as the web client. The earlier browser-server binary has been
removed; `bonk-game` is the main (and only) program.

## Layout

```
.
├── Cargo.toml                Rust crate (bonk-game)
├── src/
│   ├── lib.rs                crate exports (binarypack, bonk2, game, gameserver, p2p, pson, ws)
│   ├── bin/bonk_game.rs      main binary: menus, CLI, headless
│   ├── bin/bonk_bench.rs     performance benchmark (WDB, 1M ticks, ticks/s)
│   ├── bonk2/                bonk2.io HTTP API client (login, rooms, skins, replays…)
│   │   ├── client.rs         HTTP requests (form POSTs, version 49)
│   │   ├── types.rs          response/request types
│   │   └── tests.rs
│   ├── gameserver/           bonk.io game-server Socket.IO client: lobby + live match
│   │   ├── mod.rs            connection, lobby state, host flows
│   │   ├── client.rs         event dispatch, in-match netcode plumbing
│   │   ├── events.rs         event id constants / helpers
│   │   └── tests.rs
│   ├── p2p/                  PeerJS signalling + WebRTC data channels
│   │   ├── mod.rs
│   │   └── tests.rs          mock PeerJS broker round-trip
│   ├── binarypack.rs         BinaryPack serialization (WebRTC data channel payloads)
│   ├── pson.rs               PSON + ByteBuffer codec with the bonk string dictionary
│   ├── ws.rs                 WebSocket/TLS client
│   └── game/
│       ├── avatar.rs         bonk.io avatar/skin binary codec + validation
│       ├── codec.rs          LZString (compress+decompress), map DB codec, state framing
│       ├── countries.rs      country codes/names for the room browser
│       ├── map.rs            map model (JSON + decoded maps)
│       ├── parity.rs         parity metrics used by the JS harnesses
│       ├── replay.rs         database replay decoder + ReplaySim (menu background)
│       ├── simulation/        direct port of reference GameState createNewState/step
│       │   ├── mod.rs        state schema, createNewState, dispatch
│       │   ├── init.rs       initial state construction
│       │   ├── step.rs       per-tick simulation
│       │   ├── football.rs   reference football PhysicsEngine port
│       │   ├── rays.rs       ray/line-of-sight helpers
│       │   ├── refcheck.rs   reference-metric assertions
│       │   └── *_tests.rs
│       ├── netmatch/         reference-shaped snapshots + 30 Hz net match
│       │   ├── mod.rs        NetMatch, rollback/replay, input storage
│       │   ├── wire.rs       encode/decode state packets
│       │   └── *_tests.rs
│       ├── physics/          rigid-body engine + map conversion
│       │   ├── mod.rs        world API, solver driver
│       │   ├── world.rs      bodies/fixtures/joints/contacts
│       │   ├── geometry.rs   shapes, clipping, TOI
│       │   ├── map_build.rs  map → Box2D world translation
│       │   └── tests.rs
│       ├── session/          game modes, input helpers, render-mirror Session
│       │   ├── mod.rs        Session (legacy local/headless harness + mirror)
│       │   ├── step.rs       rule tick
│       │   └── *_tests.rs
│       └── render/           macroquad UI
│           ├── mod.rs        screen dispatch + shared helpers
│           ├── app.rs        App state, screen persistence, controls
│           ├── app_types.rs  screen/control enums
│           ├── widgets.rs    buttons, inputs, text helpers
│           ├── menu.rs       main menu, settings, controls config, profile
│           ├── login.rs      guest / log in / register screens
│           ├── skins.rs      skin slots + editor
│           ├── skin_textures.rs skin layer PNG loading (masked to disc)
│           ├── rooms.rs      room browser, create/join popups
│           ├── lobby.rs      lobby layout, players, settings, chat
│           ├── map_picker.rs map picker popup (local + online maps)
│           ├── preview.rs    map rendering/preview helpers
│           ├── game_view.rs  live match HUD, controls, top bar, stats
│           └── replay_view.rs main-menu background replay renderer
├── maps/                     175 official maps (JSON)
├── graphics/skins/           115 skin-layer PNG/SVG pairs + manifest
├── fonts/fptmed.otf          UI font
├── work/                     reference/parity harnesses, codec tools, fixtures
├── docs/                     MAPFORMAT.md, TESTING.md (legacy web notes)
└── bonk2_session.json        saved remember token / skin slots (local)
```

## Run

```sh
cargo run --release                                              # sign in (account or guest)
cargo run --release -- --map maps/banana_889813.json --headless 3  # no window (validation)
cargo run --release --offline --bin bonk-bench                   # performance: WDB, 1M ticks
```

The interactive client is **online-only** (offline local play and the built-in
arena have been removed). It opens full screen on a **sign-in screen** with
three choices: **Guest**, **Log in** or **Register**, plus **Quit** and
**Back**. Guest sign-in uses an empty bonk2 token (which fetches the room
browser correctly); login supports the saved _Remember me_ token and stores
local skin slots in `bonk2_session.json`. The latest replays from
`scripts/replay_get.php` are stepped and drawn in the background of the sign-in
screen, main menu, skins and settings.

The main menu (only reachable after signing in) shows the title **Bonk.io**, a
player profile box (skin, name, level/guest) and buttons: **Rooms**, **Account /
Sign in**, **Skins**, **Settings**, **Quit**. Its buttons fade out while the
mouse hovers the replay controls.

## Online play (real bonk.io endpoints)

Open **Rooms** from the main menu. The screen talks directly to `bonk2.io` and
then to the game server the API points at:

- `getrooms.php` fills the room browser (room, players, mode, level, pass,
  distance, full country name); friends in a room highlight the row in yellow
  and list next to the cursor. Rooms are sorted by friend presence, then
  distance from the user. The **Search** field filters by substring and the
  mode checkboxes filter by mode.
- `getroomaddress.php` resolves a room id to `(server, address)`. **Join**
  prompts for a password (hidden input) when the room is password-protected.
  Joining connects to `wss://<server>.bonk.io/socket.io/?EIO=3&transport=websocket`
  (with `.multiplayer.gg` fallback), sends the game-server `joinRoom` event
  with the same payload as the web client (guest name/token, version 49,
  avatar), and opens the lobby.
- **Create room** opens a 480 px popup (room name, password, max players 1–8,
  min/max level 0–999, unlisted Yes/No toggle). A newly created room picks a
  random local map automatically.
- The **Lobby** mirrors the game-server protocol: left side has the player
  list (name, ping coloured green/yellow/red, click for friend/mute/move/kick/
  ban/make-host), team buttons (**FFA**/Red/Blue/Green/Yellow/Spec when teams
  are on; FFA/Spec when off), Ready, and a game settings box (mode, rounds to
  win 0–999, teams, team lock, Map button, Start match) with a small map
  preview showing spawn positions. Right side is the scrollable chat
  (`Name: message` left, `[HH:MM:SS]` right, Enter to focus/send). The top bar
  shows server, server name and Leave. Packet-driven system chat
  announces host changes, kicks/bans, map recording, etc. Host transfer is
  handled.
- **Host map picker**: 480 px popup with a category menu in place of search,
  tabs for the 175 mirrored local maps or bonk2.io online maps, and previews
  (730×500 visible area) labelled name — author. **Map** button in the lobby
  opens it; choosing a map encodes it with `encode_map_string` and sends
  game-server `map_add` (23).
- The whole UI is mouse-driven (buttons/inputs); gameplay keys are only for
  movement/actions and typing (see Controls).

### Live-match netcode

- **State framing** (`src/pson.rs`, `src/game/codec.rs`): PSON with the reference
  static string dictionary, little-endian ByteBuffer subset, standard base64,
  LZString `compressToEncodedURIComponent` and the first-100-character case
  swap — byte-identical to the web client (`work/pson_vectors.json`,
  `work/state_vectors.json`). Database maps can also be encoded
  (`encodeToDatabase`, map version 15).
- **Direct GameState port** (`src/game/simulation/`): `createNewState` and
  `step` are translated from the reference `GameState` rather than approximated.
  Every tick rebuilds the Box2D world from the serialized state (discs, map
  bodies/fixtures, joints, swing ropes, projectiles), runs the reference
  contact/`BeginContact`/`PostSolve` rules, and emits the next state:
  `discs`/`discDeaths`/`projectiles`, normalized `physics` (with `ss` shrinking
  shapes and joint break-force removal), `capZones` capture/team-goal logic,
  freeze/force zones (`fz`), arrows (charge/aim/spawn/lifetime, death arrows),
  stamina/heavy density, VTOL impulses, grapple swing attach/destruction,
  respawn (`ms.re`) and last-team-standing / FFA scoring (`fte`/`lscr`/`rc`),
  spawn assignment with the reference seed shuffle (team spawn sides match the
  reference), `ftu` countdown and `pq == 2` 15/15 solver iterations.
  `netmatch::NetMatch` drives this state directly and mirrors it into
  `session::Session` for rendering. `work/check_physics_parity.js` /
  `check_joints_parity.js` still verify the underlying physics engine, and
  `simulation::refcheck` asserts the ported rules against the reference Box2D
  metrics.
- **Modes**: `b`, `bs`, `sp`, `ar`, `ard`, `v` and football (`f`, via the
  reference `PhysicsEngine` port in `simulation/football.rs`, pitched arena,
  ball, goals and Blue/Red scoreboard).
- **Host**: the Start button builds the initial state with `createNewState`
  semantics and sends `triggerStart` (event 5) with the encoded state and
  DB-encoded map.
- **Fresh start**: `scheduleGameStart` (15) decodes the state + settings and runs
  the match at 30 Hz on the server-clock timeline, after a 3-2-1 countdown.
- **Join in progress**: the host answers `newPlayerJoined` with `informInGame`
  (40) carrying a snapshot from `fc-120`, the inputs and admin frames since
  then, settings and random order; the joiner handles `recvInGame` (48),
  installs the inputs/admin and replays to the host frame. In quick play the
  host also records `playersJoined` via `adminInputs` (25).
- **Inputs**: local input bitmask (`left=1 right=2 up=4 down=8 heavy=16
special=32`) is sent with `sendInputs` (4) `{i, f, c}` whenever it changes,
  stored per player/frame and fed to the simulation using the reference's
  `M8O` latest-input-at-or-before-frame rule; received inputs go through
  `recvInputs` (7). A newly stored remote input for an already-simulated frame
  rewinds the net match to that frame and replays.
- **P2P mesh (PeerJS + WebRTC)**: on joining a room the client obtains a peer
  id from the game server's PeerJS endpoint (`/myapp/peerjs/id`), opens the
  signalling WebSocket (`/myapp/peerjs?key=peerjs`), and connects a WebRTC data
  channel (`str0m`, BinaryPack serialization) to every player that advertises a
  `peerID` in `joinedRoom`, exactly like the reference. Each input packet is
  sent over both the P2P mesh and the socket.io relay. Incoming packets are
  deduplicated by their sequence counter `c`, applied immediately when fresh
  (within 12 frames), and reverted via `recvRevert` (re-simulating from that
  frame) if the authoritative server-relayed copy has not arrived within
  800 ms; 4 reverts temporarily ban P2P input from that peer with exponential
  backoff. `BONK_P2P=0` disables P2P (relay only), `BONK_P2P_LOCAL=1` enables
  it against loopback mock servers in tests.
- **Admin / sync**: `adminInputs` (31) frames (players leaving/joining) are
  applied immediately or by rewinding to the nearest 30-frame snapshot and
  replaying; `playerLeft` (5) / `hostLeft` (6) during a match record admin
  frames; `returnToLobby` (13) ends the match on all clients.
- **Round/match completion**: round transitions bump `rc`; the host sends
  `updateRC` (43) for quick play or `roundComplete` (47) for published maps, and
  logged-in players send `reqXP` (38) when their team scores. A team reaching
  `wl` ends the match and returns to the lobby.
- **Teams on/off**: event 39 (`EV_TEAM_SETTINGS_CHANGE`) and event 18
  (`EV_TEAM_CHANGE`) update team state; late joiners display the correct team
  when teams are currently off (players previously on a colour team show FFA)
  via `lobby_effective_team`.
- **Timesync**: Socket.IO acknowledgements (`42<id>[...]` / `43<id>[...]`) are
  supported; the client emits the reference timesync RPC (event 18) on connect
  and every 10 s and applies the `{id, result}` reply from event 23 to align
  frame timing with the host's `startTime`. `gotPingData` (1) pings are echoed
  back with event 1.

Known netcode limitations: `session::Session` remains the legacy approximation
used by the headless validation harness (online matches use the GameState port);
desync test/revert packets (45/46/44) are not implemented; arbitrary
multi-contact maps may still differ in solver contact ordering because the
native engine approximates Box2D's broad-phase contact insertion order.

## bonk2.io connections (login, skins, rooms, friends, replays)

`src/bonk2/` uses form-encoded POSTs with bonk.io Origin/Referer and client
version 49, matching the reference client:

- **Account / Log in** (sign-in screen or main menu → Account): log in, create
  an account, or auto-login with the saved remember token (`login_legacy.php`,
  `register_legacy.php`, `login_auto.php`). Shows username, id, level/XP,
  friends (`friends.php`) and log out.
- **Skins** (main menu → Skins): loads the five skin slots (`avatar1..avatar5`,
  `activeAvatarNumber`), selects the active slot (`avatar_update.php`
  `updateslot`) and opens the editor (shape 1–115, X/Y, scale, angle, flip X/Y,
  layer and background colours, add/remove layers). Layer art is masked to the
  disc so shapes outside the circle are clipped. Saving syncs via
  `avatar_update.php` `updateavatar`. Layer art lives in `graphics/skins/`
  (PNG/SVG + `manifest.json`).
- **Replays**: `get_replays` posts to `scripts/replay_get.php` (`version`,
  `offset`) for the main-menu background replays.
- **Maps** API methods are available on `Bonk2Client`: `map_search`,
  `map_fresh` (`map_getfresh.php`), `map_favorites`, `map_own`,
  `map_set_favorite`, `map_save_public`.

## What it implements

- **Complete map codec** (`src/game/codec.rs`): LZString URI-safe compression and
  decompression → base64 → big-endian binary decoder/encoder for database maps
  (map version 1–15), plus JSON maps (`src/game/map.rs`).
- **PSON state codec** (`src/pson.rs`): reference PSON + ByteBuffer subset with
  the static string dictionary, used for live-match GameStates and snapshots.
- **Map library** (`maps/`): 175 official maps; the host picks the room map
  through the map picker.
- **Rigid-body physics engine** (`src/game/physics/`): static/dynamic/
  kinematic bodies, circle/box/polygon fixtures, mass/inertia, damping, fixed
  rotation, collision masks, death fixtures, distance/revolute/prismatic/gear
  joints, restitution/friction, sequential-impulse solver, Box2D-style
  positional correction, contact clipping and TOI sub-stepping at 30 Hz.
- **Game modes/rules** (`src/game/session/`, `src/game/simulation/`): teams and spawns,
  bot AI, heavy/kick, grapple, death/respawn, goal scoring (used by the
  live-match netcode and the headless/parity harnesses).
- **Native UI** (`src/game/render/`): sign-in, main menu with background
  replay, rooms, create/join popups, lobby (players, settings, chat, map
  picker), online match HUD (top bar with map name/author, stats overlay,
  leave match), account, skin manager/editor, settings with configurable keys.
- **Network endpoints** (`src/bonk2/`, `src/gameserver/`, `src/p2p/`,
  `src/ws.rs`): bonk2.io HTTP API, game-server Socket.IO/Engine.IO WebSocket
  client, PeerJS/WebRTC mesh, lobby protocol and live-match netcode.

### Controls

Default binds are configurable in the **Settings** screen (click a bind, then
press a key; **Restore defaults** resets them).

| Input                              | Action                                                |
| ---------------------------------- | ----------------------------------------------------- |
| Gameplay: I / J / K / L            | move                                                  |
| Gameplay: F                        | heavy / kick                                          |
| Gameplay: D                        | special / grapple                                     |
| In-game top bar: Leave             | leave match                                           |
| Menus / rooms / lobby / map picker | click the on-screen buttons                           |
| Text fields / chat / search        | click field, type, Backspace; Enter sends chat/search |
| Skin editor                        | click layers/properties, +/- buttons, Save/Cancel     |

### Validation

```sh
cargo build --offline --bins         # zero warnings
cargo test --offline                 # unit + protocol + parity tests
node work/check_physics_parity.js    # per-mode rules/physics
node work/check_joints_parity.js     # all map joint types
cargo run --release --offline --bin bonk-bench  # performance: WDB, 1M ticks
node work/bench_js.js                          # same workload, reference JS engine
```

The native physics and per-mode rules are checked against the real bonk Box2D
module (`work/ref/Box2DModuleGJMod.js`) through `work/ref_physics.js` (and
`work/ref_football.js` for football), which replicate `GameState.step` per
mode.

Matched behaviors (all within 1e-3 unless noted):

- Map normalization/filter setup, gravity `(0, 20)`, 30 Hz tick, multiplicative
  damping, mass/inertia and heavy density scaling, modified friction/restitution
  mixing, contact skin/radius, 2 velocity – 6 position iterations, TOI.
- Per-mode rules for `b`, `bs`, `sp`, `ar`, `ard`, `v`, `f`.
- Map joint types `d`, `rv`, `lpj`, `lsj`, `p`, `g` (~1e-5).
- Grapple transfer on force-applied fixtures, release timing, death fixture
  contacts and collision-group behavior across rounds.

Remaining parity notes:

- VTOL on the floor (`v.*`) approximates Box2D's two-point box manifold
  (`heavy_x` ~0.06 after 2 s).
- Arbitrary multi-contact contact ordering may still differ from Box2D's
  broad-phase insertion order.

### Known gaps (vs the web client)

- **Gameplay parity for live matches**: see the netcode limitations above
  (desync test/revert packets 45/46/44).
- No level editor, or chat/emotes outside the lobby.
- MP3 sounds are bundled locally but not wired into the native client.
