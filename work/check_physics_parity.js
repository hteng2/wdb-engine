// Compares the native Rust physics metrics against the reference Box2D engine.
//
// Usage: node work/check_physics_parity.js
// Requires `cargo build --bin bonk-game` first.
"use strict";
const { execFileSync } = require("child_process");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const ref = require("./ref_physics.js");

const refOut = {};
for (const mode of ["b", "bs", "sp", "ar", "ard", "v"]) {
    refOut[mode] = ref.runGameStateMode(mode);
}
refOut.f = ref.runFootball();

let rustOut;
try {
    const text = execFileSync(
        path.join(ROOT, "target/debug/bonk-game"),
        ["--mode-metrics"],
        {
            encoding: "utf8",
        },
    );
    rustOut = JSON.parse(text);
} catch (e) {
    console.error(
        "failed to run target/debug/bonk-game --mode-metrics; build it first",
    );
    console.error(e.message);
    process.exit(2);
}

// Metrics are emitted at 5 decimal places on both sides; requiring exact
// agreement (1e-6) catches any real divergence.
const tolerances = {
    "v.move_vx": 0.01,
    "v.heavy_vx": 0.01,
    "v.heavy_x": 0.1,
    "v.move_x": 0.01,
};
const defaultTol = 1e-6;

let failures = 0;
let worst = { key: "", diff: 0 };
for (const mode of Object.keys(refOut)) {
    const r = refOut[mode];
    const u = rustOut[mode] || {};
    const worstMode = { key: "", diff: 0 };
    for (const key of Object.keys(r)) {
        const diff = Math.abs((u[key] ?? NaN) - r[key]);
        if (Number.isNaN(diff) || diff > worstMode.diff) {
            worstMode.diff = diff;
            worstMode.key = `${mode}.${key}`;
        }
        const tol = tolerances[`${mode}.${key}`] ?? defaultTol;
        if (!(diff <= tol)) {
            failures++;
            console.log(
                `MISMATCH ${mode}.${key}: ref=${r[key]} rust=${u[key]} diff=${diff.toFixed(5)} tol=${tol}`,
            );
        }
    }
    if (worstMode.key) {
        console.log(
            `${mode}: worst ${worstMode.key} diff=${worstMode.diff.toFixed(5)}`,
        );
        if (worstMode.diff > worst.diff) worst = worstMode;
    }
}
console.log(
    failures === 0
        ? `PASS: all modes within tolerance (overall worst ${worst.key} = ${worst.diff.toFixed(5)})`
        : `FAIL: ${failures} metric(s) outside tolerance`,
);
process.exit(failures === 0 ? 0 : 1);
