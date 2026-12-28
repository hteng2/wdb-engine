// Performance comparison against the reference JS engine (the readable
// bonk.io client build) running the same workload as `bonk-bench`: the WDB map,
// zero players, N ticks (default 1,000,000), measuring ticks per second at the
// end. Runs directly in Node (no browser/harness overhead).
//
// Usage:
//   node work/bench_js.js [--ticks N] [--map FILE.json]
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

// Load the reference GameState createNewState/step from the readable build
// without executing the UI/DOM parts of the client.
function buildEngine() {
    const src = fs.readFileSync(BUILD, "utf8");
    // Everything through the end of the GameState.step assignment is pure
    // engine setup; the next statement is the first UI module constant.
    const marker = '            I["panAmount"] = 0.8;';
    const idx = src.indexOf(marker);
    if (idx < 0) throw new Error("engine marker not found in alpha2.test.js");
    let head = src.slice(0, idx);
    // The constructor is declared much later in the bundle (hoisted in the
    // browser). Re-declare it for the extracted slice.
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
    vm.runInContext(head + tail, sandbox, { filename: "alpha2.bench.js" });
    return sandbox.__GameState;
}

function main() {
    const args = process.argv.slice(2);
    let ticks = 1000000;
    let mapPath = null;
    for (let i = 0; i < args.length; i++) {
        const a = args[i];
        if (a === "--ticks") {
            ticks = parseInt(args[++i], 10);
        } else if (a.startsWith("--ticks=")) {
            ticks = parseInt(a.slice("--ticks=".length), 10);
        } else if (a === "--map") {
            mapPath = args[++i];
        } else if (a.startsWith("--map=")) {
            mapPath = a.slice("--map=".length);
        } else if (a === "--help" || a === "-h") {
            console.log(
                "Usage:\n  node work/bench_js.js [--ticks N] [--map FILE.json]",
            );
            return;
        } else {
            console.error("unknown argument: " + a);
            process.exit(2);
        }
    }
    if (!Number.isFinite(ticks) || ticks <= 0) {
        console.error("invalid --ticks value");
        process.exit(2);
    }
    let resolved;
    try {
        resolved = mapPath || findWdbMap();
    } catch (e) {
        console.error(e.message);
        process.exit(1);
    }

    const GameState = buildEngine();
    const wdb = JSON.parse(fs.readFileSync(resolved, "utf8"));
    console.log("Benchmarking " + ticks + " ticks on " + resolved);

    const gs = {
        map: "",
        gt: 2,
        wl: 3,
        q: false,
        tl: false,
        tea: false,
        ga: "b",
        mo: "b",
        bal: [],
    };
    const game = new GameState();
    let state = GameState.createNewState([], wdb, 0, false, null, gs, false);
    const inputs = [];

    const start = process.hrtime.bigint();
    for (let i = 0; i < ticks; i++) {
        state = game.step(state, inputs, null, 30, gs, 1, false, undefined);
    }
    const elapsed = Number(process.hrtime.bigint() - start) / 1e9;
    console.log(
        ticks +
            " ticks in " +
            elapsed.toFixed(3) +
            " s -> " +
            (ticks / elapsed).toFixed(2) +
            " ticks/s",
    );
}

main();
