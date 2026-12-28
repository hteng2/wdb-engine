// Reference joint harness using the real bonk Box2D module.
//
// Reads the synthetic maps in work/joint_maps/*.json, applies the same
// normalization as the reference map loader, and
// simulates each step like GameState.step (fresh world rebuilt from map state
// each tick, with lpj/lsj/p joint gameplay logic).
//
// Usage: node work/ref_joints.js [out.json]
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "..");
const DT = 1 / 30;

function loadBox2D() {
    const code = fs.readFileSync(
        path.join(ROOT, "work/ref/Box2DModuleGJMod.js"),
        "utf8",
    );
    let result = null;
    const sandbox = {
        define: (fn) => {
            result = fn();
        },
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
    };
    vm.createContext(sandbox);
    vm.runInContext(
        fs.readFileSync(path.join(ROOT, "work/ref/SafeTrig.js"), "utf8"),
        sandbox,
    );
    vm.runInContext(code, sandbox);
    return result;
}

const Box2D = loadBox2D();
const b2Vec2 = Box2D.Common.Math.b2Vec2;
const b2BodyDef = Box2D.Dynamics.b2BodyDef;
const b2Body = Box2D.Dynamics.b2Body;
const b2FixtureDef = Box2D.Dynamics.b2FixtureDef;
const b2CircleShape = Box2D.Collision.Shapes.b2CircleShape;
const b2PolygonShape = Box2D.Collision.Shapes.b2PolygonShape;
const b2World = Box2D.Dynamics.b2World;
const b2DistanceJointDef = Box2D.Dynamics.Joints.b2DistanceJointDef;
const b2RevoluteJointDef = Box2D.Dynamics.Joints.b2RevoluteJointDef;
const b2PrismaticJointDef = Box2D.Dynamics.Joints.b2PrismaticJointDef;
const b2GearJointDef = Box2D.Dynamics.Joints.b2GearJointDef;

function clone(v) {
    return JSON.parse(JSON.stringify(v));
}

// Mirror of the reference map normalization (bodies/shapes/fixtures/joints).
function normalizeMap(raw) {
    const map = clone(raw);
    const ph = map.physics;
    let ppm = ph.ppm;
    if (!(ppm >= 2 && ppm <= 300)) ppm = 15;
    ph.ppm = ppm;
    for (const b of ph.bodies) {
        b.p[0] = (b.p[0] + 365) / ppm;
        b.p[1] = (b.p[1] + 250) / ppm;
        if (b.s.type === "s") {
            b.lv = [0, 0];
            b.av = 0;
            if (b.cf) {
                b.cf.x = 0;
                b.cf.y = 0;
                b.cf.ct = 0;
            }
        } else if (b.cf) {
            b.cf.x /= 30;
            b.cf.y /= 30;
            b.cf.ct /= 30;
        }
    }
    for (const sh of ph.shapes) {
        sh.c[0] /= ppm;
        sh.c[1] /= ppm;
        if (sh.type === "bx") {
            sh.w /= ppm;
            sh.h /= ppm;
        } else if (sh.type === "ci") {
            sh.r /= ppm;
        }
    }
    for (const fx of ph.fixtures) {
        // no coordinate fields
    }
    for (const j of ph.joints) {
        if (!j) continue;
        if (j.type === "rv") {
            j.aa[0] /= ppm;
            j.aa[1] /= ppm;
        }
        if (j.type === "p") {
            j.aa[0] /= ppm;
            j.aa[1] /= ppm;
            j.ab[0] /= ppm;
            j.ab[1] /= ppm;
            j.d.ut /= ppm;
            j.d.lt /= ppm;
            j.d.mmf = (j.d.mmf / (ppm * ppm * ppm)) * 17280;
            j.d.ms = (j.d.ms / ppm) * 12;
        }
        if (j.type === "d") {
            j.aa[0] /= ppm;
            j.aa[1] /= ppm;
            j.ab[0] /= ppm;
            j.ab[1] /= ppm;
        }
    }
    for (const j of ph.joints) {
        if (!j || j.type === "g") continue;
        if (j.ba === -2) j.ba = -1;
        if (j.bb === -2) j.bb = -1;
        if (j.type === "lpj") {
            const ba = ph.bodies[j.ba];
            j.pax = ba.p[0];
            j.pay = ba.p[1];
            j.plen /= ppm;
            j.pms /= ppm;
            j.pf /= ppm * ppm;
        }
        if (j.type === "lsj") {
            const ba = ph.bodies[j.ba];
            j.sax = ba.p[0];
            j.say = ba.p[1];
            j.slen /= ppm;
            j.sf /= ppm * ppm;
        }
        if (j.type === "rv") {
            const bodyA = ph.bodies[j.ba];
            let world = { x: 0, y: 0 };
            let localA;
            if (j.ba === -1) {
                world = { x: j.aa[0], y: j.aa[1] };
                localA = [j.aa[0], j.aa[1]];
            } else {
                world = { x: j.aa[0] + bodyA.p[0], y: j.aa[1] + bodyA.p[1] };
                // rotate by -bodyA.a
                const c = Math.cos(-bodyA.a),
                    s = Math.sin(-bodyA.a);
                localA = [j.aa[0] * c - j.aa[1] * s, j.aa[0] * s + j.aa[1] * c];
            }
            j.aa = localA;
            if (j.bb === -1) {
                j.ab = [world.x, world.y];
            } else {
                const bodyB = ph.bodies[j.bb];
                const dx = world.x - bodyB.p[0];
                const dy = world.y - bodyB.p[1];
                const c = Math.cos(-bodyB.a),
                    s = Math.sin(-bodyB.a);
                j.ab = [dx * c - dy * s, dx * s + dy * c];
            }
            const aA = j.ba === -1 ? 0 : bodyA.a;
            const aB = j.bb === -1 ? 0 : ph.bodies[j.bb].a;
            j.ra = aB - aA;
            j.d.la = -j.d.la;
            j.d.ua = -j.d.ua;
            j.d.ms = -j.d.ms;
            if (j.d.la > j.d.ua) {
                const t = j.d.la;
                j.d.la = j.d.ua;
                j.d.ua = t;
            }
        }
        if (j.type === "p") {
            const aA = j.ba === -1 ? 0 : ph.bodies[j.ba].a;
            const aB = j.bb === -1 ? 0 : ph.bodies[j.bb].a;
            if (j.ba !== -1) {
                let ang = Math.atan2(j.axa[1], j.axa[0]) - aA;
                j.axa = [1, Math.tan(ang)];
            }
            j.ra = aB - aA;
            j.cs = 0;
        }
        if (j.type === "d") {
            if (j.bb === -1) {
                j.ab[0] += 365 / ppm;
                j.ab[1] += 250 / ppm;
            }
            const pA = j.ba === -1 ? [0, 0] : ph.bodies[j.ba].p;
            const aA = j.ba === -1 ? 0 : ph.bodies[j.ba].a;
            const pB = j.bb === -1 ? [0, 0] : ph.bodies[j.bb].p;
            const aB = j.bb === -1 ? 0 : ph.bodies[j.bb].a;
            const rot = (p, a) => ({
                x: p[0] * Math.cos(a) - p[1] * Math.sin(a),
                y: p[0] * Math.sin(a) + p[1] * Math.cos(a),
            });
            const wa = rot(j.aa, aA);
            const wb = rot(j.ab, aB);
            const dx = pA[0] + wa.x - (pB[0] + wb.x);
            const dy = pA[1] + wa.y - (pB[1] + wb.y);
            j.len = Math.hypot(dx, dy) || 0.01;
            if (j.d.fh === 0) j.d.fh = 0.0001;
            j.d.fh = 1 / j.d.fh;
        }
    }
    return map;
}

function buildWorld(map) {
    const ph = map.physics;
    const world = new b2World(new b2Vec2(0, 20));
    world.SetWarmStarting(false);
    // shapes
    const shapes = [];
    for (const sh of ph.shapes) {
        if (sh.type === "bx") {
            const poly = new b2PolygonShape();
            if (sh.c[0] !== 0 || sh.c[1] !== 0 || (sh.a || 0) !== 0) {
                poly.SetAsOrientedBox(
                    sh.w / 2,
                    sh.h / 2,
                    new b2Vec2(sh.c[0], sh.c[1]),
                    sh.a || 0,
                );
            } else {
                poly.SetAsBox(sh.w / 2, sh.h / 2);
            }
            shapes.push(poly);
        } else if (sh.type === "ci") {
            const c = new b2CircleShape(sh.r);
            if (sh.c[0] !== 0 || sh.c[1] !== 0) {
                c.SetLocalPosition(new b2Vec2(sh.c[0], sh.c[1]));
            }
            shapes.push(c);
        } else {
            shapes.push(null);
        }
    }
    // bodies
    const bodies = [];
    const bodyHasJoint = new Set();
    for (const j of ph.joints) {
        if (!j || j.type === "g") continue;
        if (j.ba >= 0) bodyHasJoint.add(j.ba);
        if (j.bb >= 0) bodyHasJoint.add(j.bb);
    }
    for (let bi = 0; bi < ph.bodies.length; bi++) {
        const bd = ph.bodies[bi];
        const def = new b2BodyDef();
        let hasPhysics = bd.fx.some((fi) => !ph.fixtures[fi].np);
        if (bd.s.type === "s" || !hasPhysics) def.type = b2Body.b2_staticBody;
        else if (bd.s.type === "d") def.type = b2Body.b2_dynamicBody;
        else if (bd.s.type === "k") def.type = b2Body.b2_kinematicBody;
        def.position.Set(bd.p[0], bd.p[1]);
        def.angle = bd.a;
        def.linearVelocity.Set(bd.lv[0], bd.lv[1]);
        def.angularVelocity = bd.av;
        def.linearDamping = bd.s.ld;
        def.angularDamping = bd.s.ad;
        def.fixedRotation = bd.s.fr && !bodyHasJoint.has(bi);
        def.bullet = !!bd.s.bu;
        def.userData = { type: "phys", arrayID: bi };
        const body = world.CreateBody(def);
        for (const fi of bd.fx) {
            const fx = ph.fixtures[fi];
            if (fx.np) continue;
            const fd = new b2FixtureDef();
            fd.friction = fx.fr != null ? fx.fr : bd.s.fric;
            const fricp = fx.fp != null ? fx.fp : bd.s.fricp;
            if (fricp) fd.friction = -fd.friction;
            fd.restitution = fx.re != null ? fx.re : bd.s.re;
            let density = fx.de != null ? fx.de : bd.s.de;
            if (density <= 0) density = 0.0001;
            fd.density = density;
            fd.shape = shapes[fx.sh];
            const fcs = bd.s.f_c !== undefined ? bd.s.f_c : 1;
            fd.filter.categoryBits = Math.pow(2, fcs) * 2;
            let mask = 65535;
            if (bd.s.f_p === false) mask -= 1;
            if (bd.s.f_1 === false) mask -= 4;
            if (bd.s.f_2 === false) mask -= 8;
            if (bd.s.f_3 === false) mask -= 16;
            if (bd.s.f_4 === false) mask -= 32;
            fd.filter.maskBits = mask;
            fd.userData = {
                arrayID: fi,
                death: fx.d,
                noPhysics: fx.np,
                noGrapple: fx.ng,
            };
            body.CreateFixture(fd);
        }
        bodies.push(body);
    }
    // Joints pass 1
    const joints = [];
    const ground = world.GetGroundBody();
    const bodyOf = (i) => (i === -1 || i === undefined ? ground : bodies[i]);
    for (let ji = 0; ji < ph.joints.length; ji++) {
        const j = ph.joints[ji];
        if (!j || j.type === "g") {
            joints[ji] = null;
            continue;
        }
        const bA = bodyOf(j.ba);
        const bB = bodyOf(j.bb);
        if (j.type === "lpj") {
            const ang = j.pa - bA.GetAngle();
            const def = new b2PrismaticJointDef();
            def.bodyA = bA;
            def.localAnchorA = new b2Vec2(0, 0);
            def.bodyB = bB;
            def.localAnchorB = new b2Vec2(j.pax, j.pay);
            def.referenceAngle = -bA.GetAngle();
            def.upperTranslation = j.plen;
            def.lowerTranslation = -j.plen;
            def.enableLimit = true;
            def.localAxisA = new b2Vec2(Math.cos(ang), Math.sin(ang));
            def.enableMotor = true;
            def.maxMotorForce = j.pf;
            def.motorSpeed = j.pms;
            const p1 = new b2Vec2(
                j.pax + Math.cos(j.pa) * -j.plen,
                j.pay + Math.sin(j.pa) * -j.plen,
            );
            const d = bA.GetPosition();
            const len = Math.hypot(d.x - p1.x, d.y - p1.y);
            let l554 = len / (j.plen * 2);
            l554 -= 0.5;
            l554 *= 2;
            if ((j.pms < 0 && l554 > 0.99) || (j.pms > 0 && l554 < -0.99)) {
                def.motorSpeed = -def.motorSpeed;
                bA.SetLinearVelocity(new b2Vec2(0, 0));
            }
            joints[ji] = world.CreateJoint(def);
        } else if (j.type === "lsj") {
            const def = new b2PrismaticJointDef();
            def.bodyA = bA;
            def.localAnchorA = new b2Vec2(0, 0);
            def.bodyB = bB;
            def.localAnchorB = new b2Vec2(j.sax, j.say);
            def.referenceAngle = -bA.GetAngle();
            def.upperTranslation = j.slen;
            def.lowerTranslation = -j.slen;
            def.enableLimit = false;
            def.localAxisA = new b2Vec2(0, 1);
            def.enableMotor = true;
            def.maxMotorForce = j.sf;
            def.motorSpeed = 300;
            const local559 = bA.GetAngle() - Math.PI / 2;
            const p1 = new b2Vec2(
                j.sax + Math.cos(local559) * -j.slen,
                j.say + Math.sin(local559) * -j.slen,
            );
            const pos = bA.GetPosition();
            const dx = pos.x - p1.x;
            const dy = pos.y - p1.y;
            let len = Math.hypot(dx, dy);
            let local570 = (Math.atan2(dy, dx) - bA.GetAngle()) % (2 * Math.PI);
            if (!(
                (local570 < 0 && local570 >= -Math.PI) ||
                local570 > Math.PI
            )) {
                len = -len;
            }
            let l575 = len / (j.slen * 2);
            l575 -= 0.5;
            l575 *= 2;
            def.maxMotorForce = j.sf * Math.abs(l575);
            if (l575 > 0) def.motorSpeed = -300;
            joints[ji] = world.CreateJoint(def);
        } else if (j.type === "rv") {
            const def = new b2RevoluteJointDef();
            def.bodyA = bA;
            def.bodyB = bB;
            def.localAnchorA = new b2Vec2(j.aa[0], j.aa[1]);
            def.localAnchorB = new b2Vec2(j.ab[0], j.ab[1]);
            def.enableLimit = j.d.el;
            def.lowerAngle = j.d.la;
            def.upperAngle = j.d.ua;
            def.enableMotor = j.d.em;
            def.motorSpeed = j.d.ms;
            def.maxMotorTorque = j.d.mmt;
            def.collideConnected = j.d.cc === true;
            joints[ji] = world.CreateJoint(def);
        } else if (j.type === "p") {
            const def = new b2PrismaticJointDef();
            def.bodyA = bA;
            def.bodyB = bB;
            def.localAnchorA = new b2Vec2(j.aa[0], j.aa[1]);
            def.localAnchorB = new b2Vec2(j.ab[0], j.ab[1]);
            def.localAxisA = new b2Vec2(j.axa[0], j.axa[1]);
            def.enableLimit = j.d.el;
            def.lowerTranslation = j.d.lt;
            def.upperTranslation = j.d.ut;
            def.enableMotor = j.d.em;
            def.motorSpeed = j.d.ms;
            def.maxMotorForce = j.d.mmf;
            def.collideConnected = j.d.cc === true;
            const jt = world.CreateJoint(def);
            const translation = jt.GetJointTranslation();
            const ud = { changeSide: j.cs };
            if (j.d.cd && j.d.el) {
                if (
                    (j.cs === 0 || j.cs === 1) &&
                    translation > 0 &&
                    translation / j.d.ut > 0.99
                ) {
                    jt.SetMotorSpeed(-jt.GetMotorSpeed());
                    ud.changeSide = 2;
                } else if (
                    (j.cs === 0 || j.cs === 2) &&
                    translation < 0 &&
                    translation / j.d.lt > 0.99
                ) {
                    jt.SetMotorSpeed(-jt.GetMotorSpeed());
                    ud.changeSide = 1;
                }
            }
            jt.SetUserData(ud);
            joints[ji] = jt;
        } else if (j.type === "d") {
            const def = new b2DistanceJointDef();
            def.bodyA = bA;
            def.bodyB = bB;
            def.localAnchorA = new b2Vec2(j.aa[0], j.aa[1]);
            def.localAnchorB = new b2Vec2(j.ab[0], j.ab[1]);
            def.length = j.len;
            def.frequencyHz = j.d.fh;
            def.dampingRatio = j.d.dr;
            def.collideConnected = j.d.cc === true;
            joints[ji] = world.CreateJoint(def);
        }
    }
    // Joints pass 2 (gear)
    for (let ji = 0; ji < ph.joints.length; ji++) {
        const j = ph.joints[ji];
        if (!j || j.type !== "g") continue;
        const j1 = joints[j.ja];
        const j2 = joints[j.jb];
        if (!j1 || !j2) continue;
        const def = new b2GearJointDef();
        def.joint1 = j1;
        def.joint2 = j2;
        def.bodyA = j1.GetBodyA();
        def.bodyB = j2.GetBodyB();
        def.ratio = j.r;
        joints[ji] = world.CreateJoint(def);
    }
    return { world, bodies, joints };
}

function runScenario(map, steps) {
    const out = {};
    for (let i = 0; i < steps; i++) {
        const { world, bodies, joints } = buildWorld(map);
        world.Step(DT, 2, 6);
        world.ClearForces();
        for (let bi = 0; bi < bodies.length; bi++) {
            const b = bodies[bi];
            map.physics.bodies[bi].p = [b.GetPosition().x, b.GetPosition().y];
            map.physics.bodies[bi].a = b.GetAngle();
            map.physics.bodies[bi].lv = [
                b.GetLinearVelocity().x,
                b.GetLinearVelocity().y,
            ];
            map.physics.bodies[bi].av = b.GetAngularVelocity();
        }
        for (let ji = 0; ji < map.physics.joints.length; ji++) {
            const j = map.physics.joints[ji];
            const jt = joints[ji];
            if (!j || !jt) continue;
            if (j.type === "p") {
                if (jt.GetUserData()) {
                    j.cs = jt.GetUserData().changeSide;
                    j.d.ms = jt.GetMotorSpeed();
                }
            }
            if (j.type === "lpj") {
                j.pms = jt.GetMotorSpeed();
            }
        }
    }
    for (let bi = 0; bi < map.physics.bodies.length; bi++) {
        const b = map.physics.bodies[bi];
        out[`b${bi}_x`] = b.p[0];
        out[`b${bi}_y`] = b.p[1];
        out[`b${bi}_angle`] = b.a;
        out[`b${bi}_vx`] = b.lv[0];
        out[`b${bi}_vy`] = b.lv[1];
        out[`b${bi}_av`] = b.av;
    }
    for (let ji = 0; ji < map.physics.joints.length; ji++) {
        const j = map.physics.joints[ji];
        if (!j) continue;
        if (j.type === "p") {
            out[`j${ji}_cs`] = j.cs;
            out[`j${ji}_ms`] = j.d.ms;
        }
        if (j.type === "lpj") {
            out[`j${ji}_ms`] = j.pms;
        }
    }
    return out;
}

const SCENARIOS = {
    d: 40,
    rv: 45,
    lpj: 60,
    lsj: 60,
    p: 90,
    g: 45,
};

function main() {
    const out = {};
    for (const [name, steps] of Object.entries(SCENARIOS)) {
        const file = path.join(ROOT, "work/joint_maps", `${name}.json`);
        const raw = JSON.parse(fs.readFileSync(file, "utf8"));
        const map = normalizeMap(raw);
        out[name] = runScenario(map, steps);
    }
    const text = JSON.stringify(out, null, 2);
    const arg = process.argv[2];
    if (arg) {
        fs.writeFileSync(arg, text + "\n");
        console.log("wrote", arg);
    } else {
        process.stdout.write(text + "\n");
    }
}

if (require.main === module) main();
module.exports = { normalizeMap, runScenario, SCENARIOS, Box2D };
