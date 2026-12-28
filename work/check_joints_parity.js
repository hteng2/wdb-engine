// Compares native Rust joint simulation against the reference Box2D engine
// (work/ref_joints.js + work/joint_maps/*.json).
//
// Usage: node work/check_joints_parity.js
// Requires `cargo build --bin bonk-game` first.
"use strict";
const { execFileSync } = require("child_process");
const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const ref = require("./ref_joints.js");

const refOut = {};
for (const [name, steps] of Object.entries(ref.SCENARIOS)) {
    const raw = JSON.parse(
        fs.readFileSync(path.join(ROOT, "work/joint_maps", `${name}.json`), "utf8"),
    );
    refOut[name] = ref.runScenario(ref.normalizeMap(raw), steps);
}

let rustOut;
try {
    rustOut = JSON.parse(
        execFileSync(path.join(ROOT, "target/debug/bonk-game"), ["--joint-metrics"], {
            encoding: "utf8",
        }),
    );
} catch (e) {
    console.error("failed to run target/debug/bonk-game --joint-metrics; build it first");
    console.error(e.message);
    process.exit(2);
}

const TOL = 1e-3;
let failures = 0;
let worst = { key: "", diff: 0 };
for (const name of Object.keys(refOut)) {
    let modeWorst = { key: "", diff: 0 };
    for (const key of Object.keys(refOut[name])) {
        const diff = Math.abs((rustOut[name]?.[key] ?? NaN) - refOut[name][key]);
        if (Number.isNaN(diff) || diff > modeWorst.diff) {
            modeWorst = { key: `${name}.${key}`, diff };
        }
        if (!(diff <= TOL)) {
            failures++;
            console.log(
                `MISMATCH ${name}.${key}: ref=${refOut[name][key]} rust=${rustOut[name]?.[key]} diff=${diff}`,
            );
        }
    }
    console.log(`${name}: worst ${modeWorst.key} diff=${modeWorst.diff.toExponential(3)}`);
    if (modeWorst.diff > worst.diff) worst = modeWorst;
}
console.log(
    failures === 0
        ? `PASS: all joints within tolerance (overall worst ${worst.key} = ${worst.diff.toExponential(3)})`
        : `FAIL: ${failures} joint metric(s) outside tolerance`,
);
process.exit(failures === 0 ? 0 : 1);
