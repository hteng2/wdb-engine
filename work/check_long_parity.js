// Runs the reference (readable) bonk.io GameState engine for a long workload
// and writes exact state checkpoints at a fixed interval. Used together with
// the Rust `long-parity` example to verify long-run parity.
//
// Usage:
//   node work/check_long_parity.js [--ticks N] [--interval N] [--out FILE] [--map FILE.json]
//                                    [--blue N] [--red N] [--action-seed S]
// Defaults: 8,000,000 ticks, interval 100,000, output work/js_checkpoints.txt
//
// With --blue/--red > 0, teams is enabled and every player performs a
// deterministic pseudo-random action each tick. If any player dies during a
// tick, the round is restarted from the fresh initial state (the global tick
// counter and random action stream continue).
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "../..");
const BUILD = path.join(ROOT, "better-bonk-client/builds/alpha2.test.js");

function findWdbMap() {
    const candidates = [
        path.join(ROOT, "wdb-experiments/WDB.json"),
        path.join(__dirname, "../wdb-experiments/WDB.json"),
        path.join(__dirname, "../maps/WDB.json"),
    ];
    for (const p of candidates) {
        if (fs.existsSync(p)) return p;
    }
    throw new Error("could not locate the WDB map (pass --map FILE.json)");
}

function loadBox2D(sandbox) {
    const code = fs.readFileSync(
        path.join(__dirname, "ref/Box2DModuleGJMod.js"),
        "utf8",
    );
    const trig = fs.readFileSync(
        path.join(__dirname, "ref/SafeTrig.js"),
        "utf8",
    );
    let Box2D = null;
    sandbox.define = (fn) => {
        Box2D = fn();
    };
    vm.runInContext(trig, sandbox);
    vm.runInContext(code, sandbox);
    return Box2D;
}

function buildEngine() {
    const src = fs.readFileSync(BUILD, "utf8");
    const marker = '            I["panAmount"] = 0.8;';
    const idx = src.indexOf(marker);
    if (idx < 0) throw new Error("engine marker not found in alpha2.test.js");
    let head = src.slice(0, idx);
    head = head.replace(
        "        var rt = RT;",
        "        var rt = RT;\n        function GameState() {}",
    );
    const sandbox = {
        console,
        document: new Proxy(
            {},
            {
                get() {
                    return new Proxy(
                        {},
                        {
                            get: () => () => ({}),
                        },
                    );
                },
            },
        ),
        location: { hostname: "bonk.io", href: "https://bonk.io/" },
        // UI globals normally initialized by the client's other modules.
        I: { shakeAmount: 0.012 },
    };
    sandbox.window = sandbox;
    sandbox.globalThis = sandbox;
    vm.createContext(sandbox);
    const Box2D = loadBox2D(sandbox);
    const socketStub = function () {};
    const peerStub = { peerjs: { Peer: function () {} } };
    sandbox.requirejs = function (deps, cb) {
        cb(socketStub, peerStub, Box2D);
    };
    const tail = `
            globalThis.__GameState = GameState;
        }
    },
);`;
    vm.runInContext(head + tail, sandbox, { filename: "alpha2.parity.js" });
    return sandbox.__GameState;
}

// Deterministic per-(seed,tick,player) 6-bit action mask, shared exactly with
// the Rust harness.
function actionBits(seed, tick, player) {
    let x =
        (seed ^
            Math.imul(tick >>> 0, 0x9e3779b1) ^
            Math.imul((player + 1) >>> 0, 0x85ebca77)) >>>
        0;
    x = Math.imul(x ^ (x >>> 16), 0x7feb352d) >>> 0;
    x = Math.imul(x ^ (x >>> 15), 0x846ca68b) >>> 0;
    x = (x ^ (x >>> 16)) >>> 0;
    return x & 63;
}

function hasNewDeath(state) {
    const deaths = state.discDeaths;
    if (!Array.isArray(deaths)) return false;
    for (const d of deaths) {
        if (d && d.f === 0) return true;
    }
    return false;
}

function main() {
    const args = process.argv.slice(2);
    let ticks = 8000000;
    let interval = 100000;
    let blue = 0;
    let red = 0;
    let actionSeed = 1;
    let mapPath = null;
    let mode = "b";
    let holdGrapple = false;
    let outPath = path.join(__dirname, "js_checkpoints.txt");
    for (let i = 0; i < args.length; i++) {
        const a = args[i];
        if (a === "--ticks") ticks = parseInt(args[++i], 10);
        else if (a === "--interval") interval = parseInt(args[++i], 10);
        else if (a === "--blue") blue = parseInt(args[++i], 10);
        else if (a === "--red") red = parseInt(args[++i], 10);
        else if (a === "--action-seed")
            actionSeed = parseInt(args[++i], 10) >>> 0;
        else if (a === "--out") outPath = args[++i];
        else if (a === "--map") mapPath = args[++i];
        else if (a === "--mode") mode = args[++i];
        else if (a === "--hold-grapple") holdGrapple = true;
        else if (a === "--help" || a === "-h") {
            console.log(
                "Usage: node work/check_long_parity.js [--ticks N] [--interval N] [--out FILE] [--map FILE] [--blue N] [--red N] [--action-seed S] [--mode MODE] [--hold-grapple]",
            );
            return;
        } else {
            console.error("unknown argument: " + a);
            process.exit(2);
        }
    }
    if (!Number.isFinite(ticks) || ticks < 0) {
        console.error("invalid --ticks value");
        process.exit(2);
    }
    if (!Number.isFinite(interval) || interval <= 0) {
        console.error("invalid --interval value");
        process.exit(2);
    }
    if (
        !Number.isFinite(blue) ||
        blue < 0 ||
        !Number.isFinite(red) ||
        red < 0
    ) {
        console.error("invalid --blue/--red value");
        process.exit(2);
    }
    const resolved = mapPath || findWdbMap();
    const GameState = buildEngine();
    const wdb = JSON.parse(fs.readFileSync(resolved, "utf8"));

    const players = [];
    for (let i = 0; i < blue; i++) players.push({ id: i, team: 3 });
    for (let i = 0; i < red; i++) players.push({ id: blue + i, team: 2 });
    const hasPlayers = players.length > 0;
    const gs = {
        map: "",
        gt: 2,
        wl: 3,
        q: false,
        tl: false,
        tea: hasPlayers,
        ga: "b",
        mo: mode,
        bal: [],
    };
    const game = new GameState();
    let state = GameState.createNewState(
        players,
        wdb,
        0,
        false,
        null,
        gs,
        false,
    );
    if (hasPlayers) {
        state.ftu = -1;
        state.fte = -1;
    }
    const initialJson = JSON.stringify(state);
    let resets = 0;

    const fd = fs.openSync(outPath, "w");
    const start = process.hrtime.bigint();
    let lastLog = start;
    for (let tick = 1; tick <= ticks; tick++) {
        let inputs = [];
        if (hasPlayers) {
            inputs = new Array(players.length);
            for (let p = 0; p < players.length; p++) {
                const bits = actionBits(actionSeed, tick, p);
                inputs[p] = {
                    left: (bits & 1) !== 0,
                    right: (bits & 2) !== 0,
                    up: (bits & 4) !== 0,
                    down: (bits & 8) !== 0,
                    action: (bits & 16) !== 0,
                    action2: holdGrapple ? true : (bits & 32) !== 0,
                };
            }
        }
        state = game.step(state, inputs, null, 30, gs, 1, false, undefined);
        if (hasPlayers && hasNewDeath(state)) {
            state = JSON.parse(initialJson);
            resets++;
        }
        if (tick % interval === 0) {
            fs.writeSync(fd, tick + "\t" + JSON.stringify(state) + "\n");
        }
        if (tick % 500000 === 0) {
            const now = process.hrtime.bigint();
            const dt = Number(now - lastLog) / 1e9;
            const total = Number(now - start) / 1e9;
            console.error(
                "tick " +
                    tick +
                    "/" +
                    ticks +
                    " (" +
                    (500000 / dt).toFixed(0) +
                    " ticks/s, elapsed " +
                    total.toFixed(1) +
                    "s, resets " +
                    resets +
                    ")",
            );
            lastLog = now;
        }
    }
    fs.closeSync(fd);
    const elapsed = Number(process.hrtime.bigint() - start) / 1e9;
    console.error(
        "done: " +
            ticks +
            " ticks in " +
            elapsed.toFixed(2) +
            "s -> " +
            (ticks / elapsed).toFixed(1) +
            " ticks/s; resets: " +
            resets +
            "; checkpoints: " +
            outPath,
    );
}

main();
