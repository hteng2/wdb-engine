# Running the readable build in your browser

## Quick start

From the project root:

```sh
cargo run --release        # serves http://localhost:8080/
# or pick a port:
cargo run --release -- 9000
```

Then open **http://localhost:8080/** in Chrome/Firefox/Safari.

There's a small badge in the bottom-right showing `RT`, loaded element count and
error count, and the page logs `[game errors]` to the DevTools console.

## What the client does

- `bonk-native` (the Rust server in `src/`) is a small static server for the project root. It serves `test.html` at
  `/`, maps **`/js/alpha2s.js` → `builds/alpha2.test.js`** (the game's RequireJS main
  module), and **proxies missing CSS/font/image/audio assets from
  `https://bonk.io`** (same-origin for the browser, so web-font CORS is fine and
  it also covers assets loaded dynamically by the game).
- `test.html` provides the parent-page ids the game reaches for
  (`maingameframe`, `adbox*`, `header_*_playercount`), a `window.lngtd` stub, and
  frames `gameframe-harness.html` (the real game page plus error capture).
  It also handles invite links (`/<6-digit id><optional 5-char bypass>`): it
  resolves the room via `/__bonk2/scripts/autojoin.php` and sets `autoJoin` on
  the game frame; `bonk-native` serves `test.html` for those paths so the URL
  stays intact.
- `builds/alpha2.test.js` = `builds/alpha2.readable.js` with:
    - all 16 location/integrity guards forced to `true` (they wrap _real_ code and
      evaluate to `true` on the genuine host, `false` on `localhost`) so it runs
      locally;
    - network `.fail/.error` throws turned into `return;`;
    - every `https://bonk2.io/...` API URL rewritten to `/__bonk2/...`;
    - the game-server socket URL rewritten to the local origin with
      `query:{__upstream:<host>}`; socket.io keeps its normal
      polling→WebSocket upgrade, and `bonk-native` proxies both the polling
      requests and the WebSocket upgrade to the real host;
    - the PeerJS config (`host/port/path/secure`) rewritten to the local origin
      with the real host in the path (`/__peer/<host>/myapp`) so both the
      signaling HTTP call and WebSocket are proxied.
      Everything else is the fully deobfuscated build.
      Regenerate with: `node work/make_test.js`.

## Notes

- **API calls:** the game's `https://bonk2.io/scripts/*` requests are rewritten to
  `/__bonk2/scripts/*` and proxied by `bonk-native` to `https://bonk2.io` with a
  `bonk.io` Origin/Referer and rewritten cookies, so they are same-origin for the
  browser (no CORS block) and sessions work on localhost. You'll see `api 200 POST
/scripts/...` lines in the terminal. Login/room list should work.
- **Multiplayer:** joining a game uses a separate game server over socket.io
  (`https://<server>.multiplayer.gg/`). The client connects to the local origin
  instead and passes the real host as `?__upstream=<host>`; `bonk-native` proxies
  `/socket.io/*` to that host. The connection starts on the polling transport
  and upgrades to a WebSocket, just like on the real site: the polling requests
  are forwarded over HTTPS and the upgrade over a raw TLS pipe. You'll see
  `socket 200 POST/GET <host>/socket.io/...` and then `socket-ws ...` lines in
  the terminal.
- **P2P (PeerJS):** after connecting, the game registers a PeerJS peer for
  WebRTC signaling against the same game host (`/myapp/peerjs/id`, then a
  WebSocket). PeerJS is pointed at the local origin with the real host in the
  path (`/__peer/<host>/myapp/...`); `bonk-native` proxies both the HTTP ID fetch
  and the WebSocket upgrade to `https://<host>:443`. Look for `peer 200 ...` /
  `peer-ws ...` lines. This is what makes "P2P ready" stop waiting.
- **Styling/assets:** missing `css/`, `fonts/`, `graphics/` and audio are fetched
  from `https://bonk.io` through the local server automatically (you'll see
  `asset 200 /css/...` lines in the terminal). If you change the Rust server, stop
  it and start it again.
- To test the **unmodified** readable build (with the real integrity guard), use
  the headless harness, which serves it on a `bonk.io` origin:

    ```sh
    node work/run_harness.js builds/alpha2.readable.js
    ```

- The harness can also verify the localhost client path:

    ```sh
    node work/run_harness.js builds/alpha2.test.js --localhost
    ```

Both print a `SUMMARY {...}` line with the element/canvas counts.

## Body tracker panel

The **Body tracker** is the `bodytracker` plugin, opened from the **B** button
on the right-edge sidebar rail. It shows live map-body state from the running
game and lets you watch a few bodies at a time.

- Type a body index and click **add** (or press Enter) to add a folder.
- **+ dynamic** adds every dynamic/kinematic map body at once.
- **paths off / paths on** (or **Alt+A**) toggles predicted paths for the
  tracked bodies, simulated from gravity plus the map's Apply X/Y Force/drag.
- Each body is a collapsible `<details>` folder; **×** removes it. The list is
  persisted in `localStorage` (`bonkProbeBodies`).
- Each folder shows: type (static/dynamic/kinematic), name (`bodies[i].s.n`),
  position in meters and in arena pixels, angle (rad + deg), linear velocity,
  speed (m/s and px/s), angular velocity, fixtures (with shape type and color),
  and flags (frozen / continuous-force).
- Header shows the round count (`rc`) / body count, and the engine/state age.

How it gets the data: `work/make_test.js` injects a tiny, test-only hook just
before the `return` of `GameState.prototype.step` and
`PhysicsEngine.prototype.step`, publishing the produced state to
`window.__bonkLastState` (plus `__bonkLastStateEngine` / `__bonkLastStateAt`).
The panel (in the parent page) reads those globals from the game iframe (same
origin). You can also inspect them from the console.

Caveats:

- Bodies are indexed by their position in `state.physics.bodies[]`; after a round
  change the same index may refer to a different body.
- In **Football** mode the engine is `PhysicsEngine`, whose state has no map-body
  data (fixed arena + ball + discs only), so the panel reports "no map physics".
- Static bodies never move; only dynamic/kinematic ones change.
