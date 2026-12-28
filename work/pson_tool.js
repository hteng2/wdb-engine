// Reference PSON / LZString / state-string tooling for parity tests.
// Usage:
//   node work/pson_tool.js decode-state <string>
//   node work/pson_tool.js encode-state <json-file>
//   node work/pson_tool.js vectors           (writes work/pson_vectors.json)
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "..");
const sandbox = {
    console,
    Math,
    Object,
    Array,
    Number,
    Boolean,
    String,
    Infinity,
    NaN,
    isNaN,
    parseInt,
    parseFloat,
    Date,
    RegExp,
    Error,
    TypeError,
    RangeError,
    JSON,
    define: () => {},
};
vm.createContext(sandbox);
vm.runInContext(
    fs.readFileSync(path.join(ROOT, "work/ref/bytebuffer.min.js"), "utf8"),
    sandbox,
);
vm.runInContext(
    fs.readFileSync(path.join(ROOT, "work/ref/lz-string.min.js"), "utf8"),
    sandbox,
);
vm.runInContext(
    fs.readFileSync(path.join(ROOT, "work/ref/PSON.min.js"), "utf8"),
    sandbox,
);
const { dcodeIO, LZString } = sandbox;

// Static string dictionary from alpha2.readable.js (`local11["dict"]`).
const PSON_DICT = [
    "physics",
    "shapes",
    "fixtures",
    "bodies",
    "bro",
    "joints",
    "ppm",
    "lights",
    "spawns",
    "lasers",
    "capZones",
    "type",
    "w",
    "h",
    "c",
    "a",
    "v",
    "l",
    "s",
    "sh",
    "fr",
    "re",
    "de",
    "sn",
    "fc",
    "fm",
    "f",
    "d",
    "n",
    "bg",
    "lv",
    "av",
    "ld",
    "ad",
    "fr",
    "bu",
    "cf",
    "rv",
    "p",
    "d",
    "bf",
    "ba",
    "bb",
    "aa",
    "ab",
    "axa",
    "dr",
    "em",
    "mmt",
    "mms",
    "ms",
    "ut",
    "lt",
    "New body",
    "Box Shape",
    "Circle Shape",
    "Polygon Shape",
    "EdgeChain Shape",
    "priority",
    "Light",
    "Laser",
    "Cap Zone",
    "BG Shape",
    "Background Layer",
    "Rotate Joint",
    "Slider Joint",
    "Rod Joint",
    "Gear Joint",
    65535,
    16777215,
];

function newPair() {
    return new dcodeIO.PSON.StaticPair(PSON_DICT);
}

function swap100(s) {
    let o = "";
    for (let i = 0; i < s.length; i++) {
        const c = s.charAt(i);
        if (i <= 100 && c === c.toLowerCase()) {
            o += c.toUpperCase();
        } else if (i <= 100 && c === c.toUpperCase()) {
            o += c.toLowerCase();
        } else {
            o += c;
        }
    }
    return o;
}

function encodeState(obj) {
    const pson = newPair();
    const bb = pson.encode(obj);
    const b64 = bb.toBase64();
    const lz = LZString.compressToEncodedURIComponent(b64);
    return swap100(lz);
}

function decodeState(str) {
    const b64 = LZString.decompressFromEncodedURIComponent(swap100(str));
    const bb = dcodeIO.ByteBuffer.fromBase64(b64);
    const pson = newPair();
    return pson.decode(bb);
}

function encodePSONBase64(obj) {
    const pson = newPair();
    return pson.encode(obj).toBase64();
}

function decodePSONBase64(b64) {
    const pson = newPair();
    return pson.decode(dcodeIO.ByteBuffer.fromBase64(b64));
}

module.exports = {
    dcodeIO,
    LZString,
    PSON_DICT,
    swap100,
    encodeState,
    decodeState,
    encodePSONBase64,
    decodePSONBase64,
};

if (require.main === module) {
    const [cmd, arg] = process.argv.slice(2);
    if (cmd === "decode-state") {
        console.log(JSON.stringify(decodeState(arg), null, 1));
    } else if (cmd === "encode-state") {
        console.log(encodeState(JSON.parse(fs.readFileSync(arg, "utf8"))));
    } else if (cmd === "vectors") {
        const vectors = [
            null,
            true,
            false,
            0,
            1,
            -1,
            127,
            128,
            239,
            240,
            -240,
            100000,
            -100000,
            1.5,
            0.1,
            -0.0,
            Math.PI,
            "",
            "hello",
            "x".repeat(300),
            "unicode: \u00e9\u4e2d\u6587",
            [],
            [1, 2, 3],
            [null, true, false, "a", 1.25],
            {},
            { a: 1 },
            {
                discs: [
                    null,
                    {
                        x: 1.5,
                        y: -2.25,
                        xv: 0.1,
                        yv: 0,
                        sx: 1,
                        sy: 2,
                        sxv: 0.5,
                        syv: 0,
                        a: 0,
                        av: 0,
                        a1a: 1000,
                        team: 1,
                        a1: false,
                        lhid: -1,
                        lht: 0,
                        ds: 0,
                        da: 270,
                        vt: 0,
                    },
                ],
                seed: 42,
                fte: -1,
                ftu: 90,
                players: [{ id: 1, team: 1 }],
                scores: [0, 0],
                lscr: -1,
                rl: 0,
                projectiles: [],
                rc: 0,
                name: "name",
                longString: "hello world hello world hello world",
                nested: { a: { b: { c: [1, 2, { d: "d" }] } } },
            },
        ];
        const out = vectors.map((v) => ({
            json: v,
            pson_base64: encodePSONBase64(v),
        }));
        fs.writeFileSync(
            path.join(ROOT, "work/pson_vectors.json"),
            JSON.stringify(out, null, 1),
        );
        console.log("wrote", out.length, "vectors");
    } else {
        console.error(
            "usage: node work/pson_tool.js decode-state <str> | encode-state <json> | vectors",
        );
        process.exit(2);
    }
}
