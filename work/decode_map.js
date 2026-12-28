#!/usr/bin/env node
// Decode a bonk.io database map string (the `m` field from a sendMapAdd packet)
// back into the full map JSON object.
//
// Usage:
//   node work/decode_map.js packet.txt            # pretty JSON to stdout
//   node work/decode_map.js --summary packet.txt  # compact summary
//   node work/decode_map.js --out map.json packet.txt
//   node work/decode_map.js < packet.txt          # read stdin
//
// Accepted inputs:
//   - a Socket.IO event frame such as 42[23,{"m":"ILAc..."}]
//   - a JSON object/array containing {"m": "ILAc..."}
//   - the bare map string
//   - a file containing any of the above
//
// The map format mirrors the reference `decodeFromDatabase` decoder.

"use strict";

const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "..");
const MAP_VERSION = 15;

function loadLZString() {
    const code = fs.readFileSync(
        path.join(ROOT, "work", "ref", "lz-string.min.js"),
        "utf8",
    );
    const ctx = {};
    vm.createContext(ctx);
    vm.runInContext(code + "\nthis.__LZString = LZString;", ctx);
    return ctx.__LZString;
}

class Reader {
    constructor(buf) {
        this.buf = buf;
        this.pos = 0;
    }
    need(n) {
        if (this.pos + n > this.buf.length)
            throw new Error(
                `unexpected end of map data at byte ${this.pos} (need ${n})`,
            );
    }
    readByte() {
        this.need(1);
        return this.buf[this.pos++];
    }
    readBoolean() {
        return this.readByte() === 1;
    }
    readShort() {
        this.need(2);
        const v = this.buf.readInt16BE(this.pos);
        this.pos += 2;
        return v;
    }
    readUShort() {
        this.need(2);
        const v = this.buf.readUInt16BE(this.pos);
        this.pos += 2;
        return v;
    }
    readInt() {
        this.need(4);
        const v = this.buf.readInt32BE(this.pos);
        this.pos += 4;
        return v;
    }
    readUint() {
        this.need(4);
        const v = this.buf.readUInt32BE(this.pos);
        this.pos += 4;
        return v;
    }
    readFloat() {
        this.need(4);
        const v = this.buf.readFloatBE(this.pos);
        this.pos += 4;
        return v;
    }
    readDouble() {
        this.need(8);
        const v = this.buf.readDoubleBE(this.pos);
        this.pos += 8;
        return v;
    }
    readUTF() {
        const len = this.readUShort();
        this.need(len);
        const s = this.buf
            .subarray(this.pos, this.pos + len)
            .toString("utf8");
        this.pos += len;
        return s;
    }
}

function blankMap() {
    return {
        v: 1,
        s: { re: false, nc: false, pq: 1, gd: 25, fl: false },
        physics: {
            shapes: [],
            fixtures: [],
            bodies: [],
            bro: [],
            joints: [],
            ppm: 12,
        },
        spawns: [],
        capZones: [],
        m: {
            a: "noauthor",
            n: "noname",
            dbv: 2,
            dbid: -1,
            authid: -1,
            date: "",
            rxid: 0,
            rxn: "",
            rxa: "",
            rxdb: 1,
            cr: [],
            pub: false,
            mo: "",
        },
    };
}

const newBoxShape = () => ({
    type: "bx",
    w: 10,
    h: 40,
    c: [0, 0],
    a: 0,
    sk: false,
});
const newCircleShape = () => ({ type: "ci", r: 25, c: [0, 0], sk: false });
const newPolyShape = () => ({ type: "po", v: [], s: 1, a: 0, c: [0, 0] });

const newFixture = () => ({
    sh: undefined,
    n: "Def Fix",
    fr: 0.3,
    fp: null,
    re: 0.8,
    de: 0.3,
    f: 0x4f7cac,
    d: false,
    np: false,
    ng: false,
});

const newBody = () => ({
    p: [0, 0],
    a: 0,
    lv: [0, 0],
    av: 0,
    cf: { x: 0, y: 0, w: true, ct: 0 },
    fx: [],
    fz: {
        on: false,
        x: 0,
        y: 0,
        d: true,
        p: true,
        a: true,
        t: 0,
        cf: 0,
    },
    s: {
        type: "s",
        n: "Unnamed",
        fric: 0.3,
        fricp: false,
        re: 0.8,
        de: 0.3,
        ld: 0,
        ad: 0,
        fr: false,
        bu: false,
        f_c: 1,
        f_p: true,
        f_1: true,
        f_2: true,
        f_3: true,
        f_4: true,
    },
});

const newSpawn = () => ({
    x: 400,
    y: 300,
    xv: 0,
    yv: 0,
    priority: 5,
    r: true,
    f: true,
    b: true,
    gr: false,
    ye: false,
    n: "Spawn",
});
const newCapZone = () => ({ n: "Cap Zone", ty: 1, l: 10, i: -1 });
const newRevoluteJoint = () => ({
    type: "rv",
    d: {
        la: 0,
        ua: 0,
        mmt: 0,
        ms: 0,
        el: false,
        em: false,
        cc: false,
        bf: 0,
        dl: true,
    },
    ba: undefined,
    bb: undefined,
    aa: [0, 0],
});
const newDistanceJoint = () => ({
    type: "d",
    d: { fh: 0, dr: 0, cc: false, bf: 0, dl: true },
    ba: undefined,
    bb: undefined,
    aa: [0, 0],
    ab: [0, 0],
});
const newLPJJoint = () => ({
    type: "lpj",
    d: { cc: false, bf: 0, dl: true },
    ba: undefined,
    bb: undefined,
    pax: 0,
    pay: 0,
    pa: 0,
    pf: 0,
    pl: 0,
    pu: 0,
    plen: 0,
    pms: 0,
});
const newLSJJoint = () => ({
    type: "lsj",
    d: { cc: false, bf: 0, dl: true },
    ba: undefined,
    bb: undefined,
    sax: 0,
    say: 0,
    sf: 0,
    slen: 0,
});
const newGearJoint = () => ({
    type: "g",
    n: "Gear Joint",
    ja: -1,
    jb: -1,
    r: 1,
});

function decodeMapString(encoded, LZString) {
    if (typeof encoded !== "string" || !encoded.trim())
        throw new Error("empty map string");
    const b64 = LZString.decompressFromEncodedURIComponent(encoded.trim());
    if (!b64) throw new Error("LZString decompression failed");
    const r = new Reader(Buffer.from(b64, "base64"));
    const map = blankMap();
    const ph = map.physics;

    map.v = r.readShort();
    if (map.v > MAP_VERSION)
        throw new Error(`future map version ${map.v} (max ${MAP_VERSION})`);
    map.s.re = r.readBoolean();
    map.s.nc = r.readBoolean();
    if (map.v >= 3) map.s.pq = r.readShort();
    if (map.v >= 4 && map.v <= 12) map.s.gd = r.readShort();
    else if (map.v >= 13) map.s.gd = r.readFloat();
    if (map.v >= 9) map.s.fl = r.readBoolean();

    map.m.rxn = r.readUTF();
    map.m.rxa = r.readUTF();
    map.m.rxid = r.readUint();
    map.m.rxdb = r.readShort();
    map.m.n = r.readUTF();
    map.m.a = r.readUTF();
    if (map.v >= 10) {
        map.m.vu = r.readUint();
        map.m.vd = r.readUint();
    }
    if (map.v >= 4) {
        const count = r.readShort();
        for (let i = 0; i < count; i++) map.m.cr.push(r.readUTF());
    }
    if (map.v >= 5) {
        map.m.mo = r.readUTF();
        map.m.dbid = r.readInt();
    }
    if (map.v >= 7) map.m.pub = r.readBoolean();
    if (map.v >= 8) map.m.dbv = r.readInt();

    ph.ppm = r.readShort();
    const broCount = r.readShort();
    for (let i = 0; i < broCount; i++) ph.bro[i] = r.readShort();

    const shapeCount = r.readShort();
    for (let i = 0; i < shapeCount; i++) {
        const type = r.readShort();
        if (type === 1) {
            const s = newBoxShape();
            s.w = r.readDouble();
            s.h = r.readDouble();
            s.c = [r.readDouble(), r.readDouble()];
            s.a = r.readDouble();
            s.sk = r.readBoolean();
            ph.shapes[i] = s;
        } else if (type === 2) {
            const s = newCircleShape();
            s.r = r.readDouble();
            s.c = [r.readDouble(), r.readDouble()];
            s.sk = r.readBoolean();
            ph.shapes[i] = s;
        } else if (type === 3) {
            const s = newPolyShape();
            s.s = r.readDouble();
            s.a = r.readDouble();
            s.c = [r.readDouble(), r.readDouble()];
            const pointCount = r.readShort();
            s.v = [];
            for (let j = 0; j < pointCount; j++)
                s.v.push([r.readDouble(), r.readDouble()]);
            ph.shapes[i] = s;
        } else {
            throw new Error(`unknown shape type ${type} at index ${i}`);
        }
    }

    const fixtureCount = r.readShort();
    for (let i = 0; i < fixtureCount; i++) {
        const f = newFixture();
        f.sh = r.readShort();
        f.n = r.readUTF();
        f.fr = r.readDouble();
        if (f.fr === Number.MAX_VALUE) f.fr = null;
        const fp = r.readShort();
        if (fp === 0) f.fp = null;
        else if (fp === 1) f.fp = false;
        else if (fp === 2) f.fp = true;
        f.re = r.readDouble();
        if (f.re === Number.MAX_VALUE) f.re = null;
        f.de = r.readDouble();
        if (f.de === Number.MAX_VALUE) f.de = null;
        f.f = r.readUint();
        f.d = r.readBoolean();
        f.np = r.readBoolean();
        if (map.v >= 11) f.ng = r.readBoolean();
        if (map.v >= 12) f.ig = r.readBoolean();
        ph.fixtures[i] = f;
    }

    const bodyCount = r.readShort();
    for (let i = 0; i < bodyCount; i++) {
        const b = newBody();
        b.s.type = r.readUTF();
        b.s.n = r.readUTF();
        b.p = [r.readDouble(), r.readDouble()];
        b.a = r.readDouble();
        b.s.fric = r.readDouble();
        b.s.fricp = r.readBoolean();
        b.s.re = r.readDouble();
        b.s.de = r.readDouble();
        b.lv = [r.readDouble(), r.readDouble()];
        b.av = r.readDouble();
        b.s.ld = r.readDouble();
        b.s.ad = r.readDouble();
        b.s.fr = r.readBoolean();
        b.s.bu = r.readBoolean();
        b.cf.x = r.readDouble();
        b.cf.y = r.readDouble();
        b.cf.ct = r.readDouble();
        b.cf.w = r.readBoolean();
        b.s.f_c = r.readShort();
        b.s.f_1 = r.readBoolean();
        b.s.f_2 = r.readBoolean();
        b.s.f_3 = r.readBoolean();
        b.s.f_4 = r.readBoolean();
        if (map.v >= 2) b.s.f_p = r.readBoolean();
        if (map.v >= 14) {
            b.fz.on = r.readBoolean();
            if (b.fz.on) {
                b.fz.x = r.readDouble();
                b.fz.y = r.readDouble();
                b.fz.d = r.readBoolean();
                b.fz.p = r.readBoolean();
                b.fz.a = r.readBoolean();
                if (map.v >= 15) {
                    b.fz.t = r.readShort();
                    b.fz.cf = r.readDouble();
                }
            }
        }
        const fxCount = r.readShort();
        for (let j = 0; j < fxCount; j++) b.fx.push(r.readShort());
        ph.bodies[i] = b;
    }

    const spawnCount = r.readShort();
    for (let i = 0; i < spawnCount; i++) {
        const s = newSpawn();
        s.x = r.readDouble();
        s.y = r.readDouble();
        s.xv = r.readDouble();
        s.yv = r.readDouble();
        s.priority = r.readShort();
        s.r = r.readBoolean();
        s.f = r.readBoolean();
        s.b = r.readBoolean();
        s.gr = r.readBoolean();
        s.ye = r.readBoolean();
        s.n = r.readUTF();
        map.spawns[i] = s;
    }

    const capCount = r.readShort();
    for (let i = 0; i < capCount; i++) {
        const c = newCapZone();
        c.n = r.readUTF();
        c.l = r.readDouble();
        c.i = r.readShort();
        if (map.v >= 6) c.ty = r.readShort();
        map.capZones[i] = c;
    }

    const jointCount = r.readShort();
    for (let i = 0; i < jointCount; i++) {
        const type = r.readShort();
        let j;
        if (type === 1) {
            j = newRevoluteJoint();
            j.d.la = r.readDouble();
            j.d.ua = r.readDouble();
            j.d.mmt = r.readDouble();
            j.d.ms = r.readDouble();
            j.d.el = r.readBoolean();
            j.d.em = r.readBoolean();
            j.aa = [r.readDouble(), r.readDouble()];
        } else if (type === 2) {
            j = newDistanceJoint();
            j.d.fh = r.readDouble();
            j.d.dr = r.readDouble();
            j.aa = [r.readDouble(), r.readDouble()];
            j.ab = [r.readDouble(), r.readDouble()];
        } else if (type === 3) {
            j = newLPJJoint();
            j.pax = r.readDouble();
            j.pay = r.readDouble();
            j.pa = r.readDouble();
            j.pf = r.readDouble();
            j.pl = r.readDouble();
            j.pu = r.readDouble();
            j.plen = r.readDouble();
            j.pms = r.readDouble();
        } else if (type === 4) {
            j = newLSJJoint();
            j.sax = r.readDouble();
            j.say = r.readDouble();
            j.sf = r.readDouble();
            j.slen = r.readDouble();
        } else if (type === 5) {
            j = newGearJoint();
            j.n = r.readUTF();
            j.ja = r.readShort();
            j.jb = r.readShort();
            j.r = r.readDouble();
        } else {
            throw new Error(`unknown joint type ${type} at index ${i}`);
        }
        if (type !== 5) {
            j.ba = r.readShort();
            j.bb = r.readShort();
            j.d.cc = r.readBoolean();
            j.d.bf = r.readDouble();
            j.d.dl = r.readBoolean();
        }
        ph.joints[i] = j;
    }

    return map;
}

function findMapString(value) {
    if (typeof value === "string") {
        if (value.length >= 20 && /^[A-Za-z0-9+\-$]+$/.test(value))
            return value;
        return null;
    }
    if (Array.isArray(value)) {
        for (const item of value) {
            const found = findMapString(item);
            if (found) return found;
        }
        return null;
    }
    if (value && typeof value === "object") {
        if (typeof value.m === "string" && value.m.length >= 20)
            return value.m;
        for (const k of Object.keys(value)) {
            if (k === "m") continue;
            const found = findMapString(value[k]);
            if (found) return found;
        }
    }
    return null;
}

function extractMapString(input) {
    let s = String(input || "").trim();
    if (!s) throw new Error("no input");
    // Strip Socket.IO/Engine.IO frame prefix (e.g. 42[23,{...}]).
    const bracket = s.indexOf("[");
    if (bracket > 0 && /^\d+$/.test(s.slice(0, bracket))) s = s.slice(bracket);
    try {
        const parsed = JSON.parse(s);
        const found = findMapString(parsed);
        if (found) return found;
    } catch (e) {}
    const m = s.match(/"m"\s*:\s*"((?:[^"\\]|\\.)*)"/);
    if (m) {
        try {
            return JSON.parse('"' + m[1] + '"');
        } catch (e) {
            return m[1];
        }
    }
    return s;
}

function summary(map) {
    const ph = map.physics;
    const types = { s: 0, d: 0, k: 0 };
    for (const b of ph.bodies)
        if (b && b.s && b.s.type in types) types[b.s.type]++;
    return {
        name: map.m.n,
        author: map.m.a,
        mapVersion: map.v,
        dbid: map.m.dbid,
        dbv: map.m.dbv,
        mode: map.m.mo,
        published: map.m.pub,
        reactions: {
            up: map.m.vu,
            down: map.m.vd,
            reactionMapName: map.m.rxn,
            reactionMapAuthor: map.m.rxa,
        },
        settings: map.s,
        physics: {
            ppm: ph.ppm,
            shapes: ph.shapes.length,
            fixtures: ph.fixtures.length,
            bodies: ph.bodies.length,
            bodiesByType: types,
            joints: ph.joints.length,
            bro: ph.bro.length,
        },
        spawns: map.spawns.length,
        capZones: map.capZones.length,
    };
}

function usage() {
    console.log(
        [
            "Usage: node work/decode_map.js [options] [file-or-string]",
            "Options:",
            "  --summary         print a compact summary instead of full JSON",
            "  --out <file>      write full map JSON to a file",
            "  --help            show this help",
            "Input may be a Socket.IO packet (42[23,{\"m\":\"...\"}]), JSON, or a raw map string; stdin is used when no input is given.",
        ].join("\n"),
    );
}

function main() {
    const argv = process.argv.slice(2);
    let wantSummary = false;
    let outFile = null;
    let inputArg = null;
    for (let i = 0; i < argv.length; i++) {
        const a = argv[i];
        if (a === "--help" || a === "-h") {
            usage();
            return;
        } else if (a === "--summary" || a === "-s") {
            wantSummary = true;
        } else if (a === "--out" || a === "-o") {
            outFile = argv[++i];
            if (!outFile) throw new Error("--out needs a file name");
        } else if (a.startsWith("--out=")) {
            outFile = a.slice("--out=".length);
        } else if (!inputArg) {
            inputArg = a;
        } else {
            inputArg += " " + a;
        }
    }

    let input;
    if (inputArg && fs.existsSync(inputArg) && fs.statSync(inputArg).isFile()) {
        input = fs.readFileSync(inputArg, "utf8");
    } else if (inputArg) {
        input = inputArg;
    } else {
        input = fs.readFileSync(0, "utf8");
    }

    const LZString = loadLZString();
    const encoded = extractMapString(input);
    const map = decodeMapString(encoded, LZString);

    if (outFile) {
        fs.writeFileSync(outFile, JSON.stringify(map, null, 2) + "\n");
        console.log(
            `decoded "${map.m.n}" by ${map.m.a} -> ${outFile} (${map.physics.bodies.length} bodies, ${map.physics.shapes.length} shapes)`,
        );
        return;
    }
    if (wantSummary) {
        console.log(JSON.stringify(summary(map), null, 2));
    } else {
        console.log(JSON.stringify(map, null, 2));
    }
}

if (require.main === module) {
    try {
        main();
    } catch (e) {
        console.error("decode_map:", (e && e.message) || e);
        process.exit(1);
    }
}

module.exports = {
    decodeMapString,
    extractMapString,
    summary,
    loadLZString,
    Reader,
};
