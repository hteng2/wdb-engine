// Reference JS engine replay throughput benchmark.
//
// Mirrors `benches/replay_throughput.rs`: recursively reads every `*.json`
// replay in `replays/` (or `--replays DIR`), skips byte-identical duplicates, groups
// replays by team size (blue = team 3, red = team 2; unordered buckets such as
// `2v3`), and steps each replay's full input stream through the reference JS
// `GameState.step`, reporting mean ticks/s per bucket.
//
// Usage:
//   node work/bench_js_replays.js [--replays DIR] [--iters N]
//
// V8 tiers up during the first pass, so each replay gets one untimed warmup
// pass before the timed iterations (state is rebuilt from the replay's
// startingState each pass).
"use strict";
const crypto = require("crypto");
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "../..");
const BUILD = path.join(ROOT, "better-bonk-client/builds/alpha2.test.js");
const DEFAULT_ITERS = 3;
const TEAM_BLUE = 3;
const TEAM_RED = 2;

function findWdbMap() {
    const candidates = [
        path.join(ROOT, "wdb-experiments/WDB.json"),
        path.join(__dirname, "../wdb-experiments/WDB.json"),
    ];
    for (const p of candidates) {
        if (fs.existsSync(p)) return p;
    }
    throw new Error("could not locate the WDB map (pass --map FILE.json)");
}

function findReplaysDir() {
    for (const candidate of [
        "replays",
        "../replays",
        path.join(__dirname, "../replays"),
    ]) {
        if (fs.existsSync(candidate) && fs.statSync(candidate).isDirectory()) {
            return candidate;
        }
    }
    throw new Error("could not locate replays directory (pass --replays DIR)");
}

function collectJsonFiles(dir) {
    const files = [];
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            files.push(...collectJsonFiles(p));
        } else if (entry.isFile() && entry.name.endsWith(".json")) {
            files.push(p);
        }
    }
    return files;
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
    vm.runInContext(head + tail, sandbox, { filename: "alpha2.bench.js" });
    return sandbox.__GameState;
}

function bitsToInput(bits) {
    return {
        left: (bits & 1) !== 0,
        right: (bits & 2) !== 0,
        up: (bits & 4) !== 0,
        down: (bits & 8) !== 0,
        action: (bits & 16) !== 0,
        action2: (bits & 32) !== 0,
    };
}

function decodeReplayInputs(b64, frames, slotCount) {
    if (!b64) {
        return Array.from({ length: frames }, () => new Array(slotCount));
    }
    const bytes = Buffer.from(b64, "base64");
    if (bytes.length < 2) throw new Error("inputs payload too short");
    const count = bytes.readUInt16BE(0);
    if (bytes.length !== 2 + count * 7) {
        throw new Error(
            "inputs payload length mismatch: count=" +
                count +
                " len=" +
                bytes.length,
        );
    }
    const perFrame = Array.from({ length: frames }, () => []);
    let maxPlayer = -1;
    for (let i = 0; i < count; i++) {
        const off = 2 + i * 7;
        const player = bytes.readUInt16BE(off);
        const frame = bytes.readUInt32BE(off + 2);
        const bits = bytes[off + 6];
        // Trailing state-change events may sit exactly at the exclusive frame
        // end (`frame == es`); they do not affect any simulated frame.
        if (frame >= frames) continue;
        if (player > maxPlayer) maxPlayer = player;
        perFrame[frame].push([player, bits]);
    }
    const slots = Math.max(slotCount, maxPlayer + 1);
    const current = new Array(slots);
    const dense = [];
    for (const events of perFrame) {
        for (const [player, bits] of events) {
            current[player] = bitsToInput(bits);
        }
        dense.push(current.slice());
    }
    return dense;
}

function teamSizes(replay) {
    const players =
        (replay.startingState && replay.startingState.players) ||
        replay.playerArray ||
        [];
    let blue = 0;
    let red = 0;
    for (const player of players) {
        if (!player) continue;
        if (player.team === TEAM_BLUE) blue++;
        else if (player.team === TEAM_RED) red++;
    }
    return [blue, red];
}

function bucketName(blue, red) {
    const a = Math.min(blue, red);
    const b = Math.max(blue, red);
    return a + "v" + b;
}

function loadReplay(file, map) {
    const raw = fs.readFileSync(file, "utf8");
    const replay = JSON.parse(raw);
    const startingState = replay.startingState;
    if (!startingState) throw new Error(file + ": missing startingState");
    const gameSettings = Object.assign({}, replay.gameSettings || {}, {
        map: map,
    });
    const frames = Number(replay.es) || 0;
    const discs = Array.isArray(startingState.discs)
        ? startingState.discs.length
        : 0;
    const players = Array.isArray(startingState.players)
        ? startingState.players.length
        : 0;
    const inputs = decodeReplayInputs(
        replay.inputs || "",
        frames,
        Math.max(discs, players),
    );
    const [blue, red] = teamSizes(replay);
    return {
        name: path.basename(file),
        hash: crypto.createHash("sha256").update(raw).digest("hex"),
        frames,
        startingState,
        gameSettings,
        inputs,
        blue,
        red,
    };
}

function runReplay(runtime, replay) {
    let state = replay.startingState;
    for (let i = 0; i < replay.frames; i++) {
        state = runtime.game.step(
            state,
            replay.inputs[i],
            null,
            30,
            replay.gameSettings,
            1,
            false,
            undefined,
        );
    }
    return state;
}

function main() {
    const args = process.argv.slice(2);
    let replaysDir = null;
    let iters = DEFAULT_ITERS;
    for (let i = 0; i < args.length; i++) {
        const a = args[i];
        if (a === "--replays") replaysDir = args[++i];
        else if (a === "--iters") iters = parseInt(args[++i], 10);
        else if (a === "--help" || a === "-h") {
            console.log(
                "Usage: node work/bench_js_replays.js [--replays DIR] [--iters N]",
            );
            return;
        } else {
            console.error("unknown argument: " + a);
            process.exit(2);
        }
    }
    if (!Number.isFinite(iters) || iters <= 0) {
        console.error("invalid --iters value");
        process.exit(2);
    }
    replaysDir = replaysDir || findReplaysDir();
    const mapPath = findWdbMap();
    const wdb = JSON.parse(fs.readFileSync(mapPath, "utf8"));
    const GameState = buildEngine();
    const runtime = { game: new GameState(), map: wdb };

    const files = collectJsonFiles(replaysDir).sort();
    const seen = new Set();
    const replays = [];
    let duplicates = 0;
    for (const file of files) {
        const replay = loadReplay(file, wdb);
        if (seen.has(replay.hash)) {
            duplicates++;
            continue;
        }
        seen.add(replay.hash);
        replays.push(replay);
    }
    if (replays.length === 0) {
        console.error("no replays found in " + replaysDir);
        process.exit(1);
    }

    console.log(
        "replays: " +
            replaysDir +
            " (" +
            replays.length +
            " unique, " +
            duplicates +
            " duplicate skipped)",
    );
    console.log("iterations per replay: " + iters);
    console.log("team sizes: blue = team 3, red = team 2 (buckets unordered)");

    const buckets = new Map();
    for (const replay of replays) {
        // Untimed warmup pass to let V8 tier up and warm caches.
        runReplay(runtime, replay);
        const start = process.hrtime.bigint();
        for (let it = 0; it < iters; it++) runReplay(runtime, replay);
        const secs = Number(process.hrtime.bigint() - start) / 1e9;
        const tps = (replay.frames * iters) / secs;
        const key = bucketName(replay.blue, replay.red);
        if (!buckets.has(key)) buckets.set(key, []);
        buckets.get(key).push({ replay, tps, secs });
    }

    const order = ["1v1", "1v2", "2v2", "2v3", "3v3"];
    const keys = Array.from(buckets.keys()).sort((a, b) => {
        const ai = order.indexOf(a);
        const bi = order.indexOf(b);
        if (ai !== -1 || bi !== -1)
            return (ai === -1 ? 99 : ai) - (bi === -1 ? 99 : bi);
        return a.localeCompare(b);
    });
    console.log("\nSummary (mean ticks/s across replays):");
    console.log("team size   replays   frames            js");
    for (const key of keys) {
        const rows = buckets.get(key);
        const mean = rows.reduce((sum, row) => sum + row.tps, 0) / rows.length;
        const frames = rows.reduce((sum, row) => sum + row.replay.frames, 0);
        console.log(
            key.padEnd(12) +
                String(rows.length).padStart(7) +
                String(frames).padStart(9) +
                mean.toFixed(0).padStart(14),
        );
    }
    console.log("\nPer replay:");
    for (const key of keys) {
        for (const row of buckets.get(key)) {
            console.log(
                "  " +
                    row.replay.name +
                    " (blue " +
                    row.replay.blue +
                    " vs red " +
                    row.replay.red +
                    ", " +
                    row.replay.frames +
                    " frames): js " +
                    row.tps.toFixed(0) +
                    " ticks/s",
            );
        }
    }
}

main();
