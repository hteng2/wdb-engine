// Reference physics harness using the real bonk Box2D module
// (work/ref/Box2DModuleGJMod.js) with the per-mode setup/forces
// extracted from the reference client.
//
// Usage: node work/ref_physics.js [out.json]
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.resolve(__dirname, "..");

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
    const safeTrig = fs.readFileSync(
        path.join(ROOT, "work/ref/SafeTrig.js"),
        "utf8",
    );
    vm.runInContext(safeTrig, sandbox);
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

const DT = 1 / 30;

function makeWorld(gravityY) {
    const world = new b2World(new b2Vec2(0, gravityY));
    world.SetWarmStarting(false);
    return world;
}

function addCircleBody(world, opts) {
    const def = new b2BodyDef();
    def.type = opts.static ? b2Body.b2_staticBody : b2Body.b2_dynamicBody;
    def.position.Set(opts.x, opts.y);
    def.angle = opts.angle || 0;
    def.fixedRotation = !!opts.fixedRotation;
    def.linearDamping = opts.linearDamping ?? 0;
    def.angularDamping = opts.angularDamping ?? 0;
    def.bullet = !!opts.bullet;
    if (opts.vel) def.linearVelocity.Set(opts.vel[0], opts.vel[1]);
    const body = world.CreateBody(def);
    const fd = new b2FixtureDef();
    fd.shape = new b2CircleShape(opts.r);
    fd.density = opts.density ?? 1;
    fd.friction = opts.friction ?? 0.5;
    fd.restitution = opts.restitution ?? 0.5;
    fd.filter.categoryBits = opts.categoryBits ?? 1;
    fd.filter.maskBits = opts.maskBits ?? 65535;
    fd.userData = opts.userData || null;
    const fixture = body.CreateFixture(fd);
    return { body, fixture };
}

function addFoot(world, body, sx) {
    const shape = new b2PolygonShape();
    shape.SetAsOrientedBox(0.3, 0.2, new b2Vec2(sx, 0), 0);
    const fd = new b2FixtureDef();
    fd.shape = shape;
    fd.density = 0.2;
    fd.friction = 0.2;
    fd.restitution = 0.7;
    fd.filter.categoryBits = 1;
    fd.filter.maskBits = 65535;
    return body.CreateFixture(fd);
}

// Synthetic map normalization: floor at normalized y = floorY, optional static
// circle anchor at (0,-4) r 0.5. Spawn at (0,0), ball far at (100,100).
function buildMapWorld(mode, floorY, anchor) {
    const world = makeWorld(20);
    // floor body: normalized center (0, floorY), half (50, 1)
    const floor = addCircleBody(world, {
        static: true,
        x: 0,
        y: floorY,
        r: 1,
        density: 0,
        friction: 0.2,
        restitution: 0.65,
        userData: { name: "Floor" },
    });
    // Replace the circle floor fixture with the real box (keeps helper simple).
    floor.body.DestroyFixture(floor.fixture);
    const shape = new b2PolygonShape();
    shape.SetAsBox(200, 1);
    const fd = new b2FixtureDef();
    fd.shape = shape;
    fd.density = 0;
    fd.friction = 0.2;
    fd.restitution = 0.65;
    floor.body.CreateFixture(fd);
    // far ball (dynamic circle, radius 1)
    const bfd = new b2BodyDef();
    bfd.type = b2Body.b2_dynamicBody;
    bfd.position.Set(30, 0);
    bfd.linearDamping = 0.08;
    bfd.angularDamping = 0.25;
    const ball = world.CreateBody(bfd);
    const ballShape = new b2CircleShape(1);
    const ballFd = new b2FixtureDef();
    ballFd.shape = ballShape;
    ballFd.density = 0.5 / (Math.PI * 1 * 1);
    ballFd.friction = 0.2;
    ballFd.restitution = 0.55;
    ball.CreateFixture(ballFd);
    let anchorBody = null;
    if (anchor) {
        const a = addCircleBody(world, {
            static: true,
            x: 0,
            y: -4,
            r: 0.5,
            density: 0,
            friction: 0.2,
            restitution: 0.5,
            userData: { name: "Anchor" },
        });
        anchorBody = a.body;
    }
    // Player disc per mode.
    const pdef = new b2BodyDef();
    pdef.type = b2Body.b2_dynamicBody;
    pdef.position.Set(0, 0);
    pdef.fixedRotation = mode !== "v";
    pdef.linearDamping = 0.01;
    pdef.angularDamping = 3.4;
    pdef.bullet = true;
    const pbody = world.CreateBody(pdef);
    const pshape = new b2CircleShape(1);
    const pfd = new b2FixtureDef();
    pfd.shape = pshape;
    pfd.density = 1 / (Math.PI * 1 * 1);
    pfd.friction = 0.001337;
    pfd.restitution = 0.95;
    pfd.filter.categoryBits = 1;
    const mainFixture = pbody.CreateFixture(pfd);
    if (mode === "v") {
        addFoot(world, pbody, -1);
        addFoot(world, pbody, 1);
    }
    return { world, pbody, mainFixture, anchorBody, ball };
}

function makeState(mode) {
    return {
        a1a: mode === "ar" ? 750 : mode === "ard" ? 500 : 1000,
        ds: 0,
        da: 270,
        drawing: false,
        kickReady: true,
        swing: null,
        grapple: null,
        arrows: [],
    };
}

function stepMode(ctx, state, mode, input) {
    const { world, pbody, mainFixture, anchorBody } = ctx;
    const left = !!input.left;
    const right = !!input.right;
    const up = !!input.up;
    const down = !!input.down;
    const action = !!input.action;
    const action2 = !!input.action2;
    // GameState only keeps an existing swing active while action2 is held; a
    // swing attached this step becomes active next step.
    const prevSwing = state.swing || null;
    let swingActive = mode === "sp" && !!prevSwing && action2;

    // Stamina updates.
    if (mode === "b" || mode === "v") {
        if (action) state.a1a = Math.max(0, state.a1a - 10);
        else state.a1a = Math.min(1000, state.a1a + 5);
    } else if (mode === "sp") {
        if (swingActive) {
            state.a1a = Math.max(0, state.a1a - 4);
            if (state.a1a < 500) {
                state.a1a = 0;
                swingActive = false;
            }
        } else {
            state.a1a = Math.min(1000, state.a1a + 3);
        }
    } else if (mode === "ar" || mode === "ard") {
        if (!state.drawing) state.a1a = Math.min(1000, state.a1a + 8);
    }

    // Heavy density.
    const heavyActive = action && mode !== "bs" && !(state.ds > 0);
    const baseDensity = 1 / (Math.PI * 1 * 1);
    const density = heavyActive
        ? baseDensity * (1 + 3.7 * (state.a1a / 1000))
        : baseDensity;
    mainFixture.SetDensity(density);
    pbody.ResetMassData();

    const angle = pbody.GetAngle();
    if (mode === "v") {
        const stateName = up
            ? left
                ? "right"
                : right
                  ? "left"
                  : "both"
            : down
              ? left
                  ? "downright"
                  : right
                    ? "downleft"
                    : "downboth"
              : left && right
                ? "both"
                : left
                  ? "right"
                  : right
                    ? "left"
                    : "none";
        if (stateName !== "none") {
            const rot = (v) => {
                const c = Math.cos(angle),
                    s = Math.sin(angle);
                return new b2Vec2(v.x * c - v.y * s, v.x * s + v.y * c);
            };
            const neg = stateName.startsWith("down");
            let vMain = new b2Vec2(0, -0.8);
            let vSmall = new b2Vec2(0, -0.16);
            if (neg) {
                vMain = new b2Vec2(-vMain.x, -vMain.y);
                vSmall = new b2Vec2(-vSmall.x, -vSmall.y);
            }
            vMain = rot(vMain);
            vSmall = rot(vSmall);
            const lp = pbody.GetWorldPoint(new b2Vec2(-1, 0));
            const rp = pbody.GetWorldPoint(new b2Vec2(1, 0));
            const apply = (imp, pt) => pbody.ApplyImpulse(imp, pt);
            if (stateName === "both" || stateName === "downboth") {
                apply(vMain, lp);
                apply(vMain, rp);
            } else if (stateName === "left" || stateName === "downleft") {
                apply(stateName === "left" ? vMain : vSmall, lp);
                apply(stateName === "left" ? vSmall : vMain, rp);
            } else if (stateName === "right" || stateName === "downright") {
                apply(stateName === "right" ? vSmall : vMain, lp);
                apply(stateName === "right" ? vMain : vSmall, rp);
            }
        }
    } else {
        let allowMove = true;
        if (
            (mode === "ar" || mode === "ard") &&
            (state.ds > 0 || state.drawing)
        )
            allowMove = false;
        if (allowMove) {
            let f = 12;
            if (action) f *= 0.7;
            let fx = 0,
                fy = 0;
            if (right) fx = f;
            else if (left) fx = -f;
            if (down) fy = f;
            else if (up) fy = -f;
            if (fx || fy) {
                pbody.ApplyForce(new b2Vec2(fx, fy), pbody.GetWorldCenter());
            }
        }
    }

    // Grapple (sp): mirror GameState's two-phase swing handling. A swing
    // attached this step is stored in state and only becomes a joint on the
    // following step; the joint is rebuilt from state each step like GameState
    // rebuilds its world, with frequency from the pre-step distance.
    let grappleJoint = null;
    let pendingSwing = null;
    if (mode === "sp") {
        if (!prevSwing && action2 && state.a1a > 500 && anchorBody) {
            const p = pbody.GetPosition();
            const a = anchorBody.GetPosition();
            const dx = a.x - p.x,
                dy = a.y - p.y;
            const len = Math.hypot(dx, dy);
            const d = len - 0.5;
            if (d < 10) {
                const surf = new b2Vec2(
                    p.x + dx * (d / len),
                    p.y + dy * (d / len),
                );
                const localB = anchorBody.GetLocalPoint(surf);
                pendingSwing = {
                    p: [localB.x, localB.y],
                    l: Math.hypot(p.x - surf.x, p.y - surf.y),
                };
            }
        }
        if (swingActive) {
            const localAnchor = new b2Vec2(prevSwing.p[0], prevSwing.p[1]);
            const worldPoint = anchorBody.GetWorldPoint(localAnchor);
            const p = pbody.GetPosition();
            const dist = Math.hypot(p.x - worldPoint.x, p.y - worldPoint.y);
            const jd = new b2DistanceJointDef();
            jd.bodyA = pbody;
            jd.bodyB = anchorBody;
            jd.localAnchorA.Set(0, 0);
            jd.localAnchorB.SetV(localAnchor);
            jd.length = prevSwing.l;
            jd.frequencyHz = dist < prevSwing.l ? 0.01 : 2;
            jd.dampingRatio = 0;
            jd.collideConnected = true;
            grappleJoint = world.CreateJoint(jd);
        }
    } else if (state.swing) {
        state.swing = null;
    }

    // Arrows.
    if (mode === "ar" || mode === "ard") {
        if (action2) {
            if (state.drawing || state.a1a >= 1000) {
                if (!state.drawing) {
                    state.drawing = true;
                    state.ds = 1;
                } else {
                    state.ds = Math.min(100, state.ds + 1);
                }
                if (left) state.da = (((state.da - 5) % 360) + 360) % 360;
                if (right) state.da = (((state.da + 5) % 360) + 360) % 360;
            }
        } else if (state.drawing) {
            const charge = state.ds;
            const rad = (state.da * Math.PI) / 180;
            state.drawing = false;
            state.ds = 0;
            state.a1a = 500;
            const p = pbody.GetPosition();
            const dir = new b2Vec2(Math.cos(rad), Math.sin(rad));
            const def = new b2BodyDef();
            def.type = b2Body.b2_dynamicBody;
            def.position.Set(p.x + dir.x, p.y + dir.y);
            def.angle = rad;
            def.bullet = true;
            def.angularDamping = 0;
            const ab = world.CreateBody(def);
            const shape = new b2PolygonShape();
            shape.SetAsBox(0.5, 0.25);
            const fd = new b2FixtureDef();
            fd.shape = shape;
            fd.density = 2.5;
            fd.friction = 0.5;
            fd.restitution = 0.5;
            ab.CreateFixture(fd);
            const speed = 15 + charge;
            ab.SetLinearVelocity(new b2Vec2(dir.x * speed, dir.y * speed));
            state.arrows.push(ab);
        }
    }

    world.Step(DT, 2, 6);
    world.ClearForces();
    if (grappleJoint) world.DestroyJoint(grappleJoint);
    if (mode === "sp") {
        if (pendingSwing) state.swing = pendingSwing;
        else if (!swingActive) state.swing = null;
    }
    return state;
}

function fmt(obj, key, value) {
    obj[key] = Math.round(value * 1e5) / 1e5;
}

function runGameStateMode(mode) {
    const m = {};
    const run = (floorY, anchor, steps, input, mutate) => {
        const ctx = buildMapWorld(mode, floorY, anchor);
        const st = makeState(mode);
        if (mutate) mutate(ctx, st);
        for (let i = 0; i < steps; i++) stepMode(ctx, st, mode, input || {});
        return { ctx, st };
    };

    {
        const { ctx } = run(100, false, 10, {});
        fmt(m, "gravity_vy", ctx.pbody.GetLinearVelocity().y);
        fmt(m, "gravity_y", ctx.pbody.GetPosition().y);
    }
    {
        const { ctx } = run(2, false, 60, {});
        fmt(m, "rest_y", ctx.pbody.GetPosition().y);
        fmt(m, "rest_vy", ctx.pbody.GetLinearVelocity().y);
    }
    {
        const { ctx } = run(2, false, 30, { right: true });
        fmt(m, "move_x", ctx.pbody.GetPosition().x);
        fmt(m, "move_vx", ctx.pbody.GetLinearVelocity().x);
    }
    {
        const { ctx } = run(100, false, 15, { right: true, up: true });
        fmt(m, "diag_vx", ctx.pbody.GetLinearVelocity().x);
        fmt(m, "diag_vy", ctx.pbody.GetLinearVelocity().y);
        fmt(m, "diag_x", ctx.pbody.GetPosition().x);
        fmt(m, "diag_y", ctx.pbody.GetPosition().y);
    }
    {
        const { ctx, st } = run(2, false, 60, { right: true, action: true });
        fmt(m, "heavy_x", ctx.pbody.GetPosition().x);
        fmt(m, "heavy_vx", ctx.pbody.GetLinearVelocity().x);
        fmt(m, "heavy_mass", ctx.pbody.GetMass());
        fmt(m, "heavy_stamina", st.a1a);
    }
    if (mode === "v") {
        {
            const { ctx } = run(100, false, 15, { up: true });
            fmt(m, "vtol_up_vx", ctx.pbody.GetLinearVelocity().x);
            fmt(m, "vtol_up_vy", ctx.pbody.GetLinearVelocity().y);
            fmt(m, "vtol_up_ang", ctx.pbody.GetAngle());
            fmt(m, "vtol_up_av", ctx.pbody.GetAngularVelocity());
        }
        {
            const { ctx } = run(100, false, 15, { left: true });
            fmt(m, "vtol_left_vx", ctx.pbody.GetLinearVelocity().x);
            fmt(m, "vtol_left_vy", ctx.pbody.GetLinearVelocity().y);
            fmt(m, "vtol_left_ang", ctx.pbody.GetAngle());
        }
    }
    if (mode === "sp") {
        const { ctx, st } = run(100, true, 60, { action2: true });
        const p = ctx.pbody.GetPosition();
        const a = ctx.anchorBody.GetPosition();
        fmt(m, "grapple_x", p.x);
        fmt(m, "grapple_y", p.y);
        fmt(m, "grapple_dist", Math.hypot(p.x - a.x, p.y - a.y));
        fmt(m, "grapple_stamina", st.a1a);
    }
    if (mode === "ar" || mode === "ard") {
        const ctx = buildMapWorld(mode, 100, false);
        const st = makeState(mode);
        st.a1a = 1000;
        for (let i = 0; i < 10; i++) stepMode(ctx, st, mode, { action2: true });
        fmt(m, "arrow_charge", st.ds);
        stepMode(ctx, st, mode, {});
        const arrow = st.arrows[st.arrows.length - 1];
        if (arrow) {
            fmt(m, "arrow_spawn_vx", arrow.GetLinearVelocity().x);
            fmt(m, "arrow_spawn_vy", arrow.GetLinearVelocity().y);
        }
        for (let i = 0; i < 20; i++) stepMode(ctx, st, mode, {});
        if (arrow) {
            fmt(m, "arrow_x", arrow.GetPosition().x);
            fmt(m, "arrow_y", arrow.GetPosition().y);
            fmt(m, "arrow_vx", arrow.GetLinearVelocity().x);
            fmt(m, "arrow_vy", arrow.GetLinearVelocity().y);
        }
        fmt(m, "arrow_stamina", st.a1a);
    }
    return m;
}

function runFootball() {
    const m = {};
    const make = (discX) => {
        const world = makeWorld(0);
        const d = addCircleBody(world, {
            x: discX,
            y: 0,
            r: 1,
            density: 1.05 / (Math.PI * 1 * 1),
            friction: 0,
            restitution: 0.4,
            fixedRotation: true,
            linearDamping: 2.4,
            bullet: true,
        });
        const b = addCircleBody(world, {
            x: 0,
            y: 0,
            r: 0.7,
            density: 0.6 / (Math.PI * 0.7 * 0.7),
            friction: 0,
            restitution: 0.4,
            fixedRotation: true,
            linearDamping: 0.6,
            bullet: true,
        });
        return { world, disc: d, ball: b, kickReady: true };
    };
    const step = (ctx, input) => {
        let fx = 0,
            fy = 0;
        const mag = 32;
        if (input.left) fx = -mag;
        else if (input.right) fx = mag;
        if (input.up) fy = -mag;
        else if (input.down) fy = mag;
        if (input.action) {
            fx *= 0.7;
            fy *= 0.7;
        }
        if (input.action2) {
            fx = 0;
            fy = 0;
        }
        ctx.disc.body.ApplyForce(
            new b2Vec2(fx, fy),
            ctx.disc.body.GetWorldCenter(),
        );
        if (input.action && ctx.kickReady) {
            const dp = ctx.disc.body.GetPosition();
            const bp = ctx.ball.body.GetPosition();
            const delta = new b2Vec2(dp.x - bp.x, dp.y - bp.y);
            const len = Math.hypot(delta.x, delta.y);
            if (len < 0.7 + 1 + 0.6) {
                const imp = new b2Vec2(
                    (-delta.x / len) * 15,
                    (-delta.y / len) * 15,
                );
                ctx.ball.body.ApplyImpulse(imp, ctx.ball.body.GetPosition());
                ctx.kickReady = false;
            }
        }
        if (!input.action) ctx.kickReady = true;
        ctx.world.Step(DT, 2, 6);
        ctx.world.ClearForces();
    };
    {
        const ctx = make(-10);
        for (let i = 0; i < 10; i++) step(ctx, {});
        fmt(m, "football_idle_vy", ctx.disc.body.GetLinearVelocity().y);
        fmt(m, "football_idle_y", ctx.disc.body.GetPosition().y);
    }
    {
        const ctx = make(-10);
        for (let i = 0; i < 30; i++) step(ctx, { right: true });
        fmt(m, "football_move_x", ctx.disc.body.GetPosition().x);
        fmt(m, "football_move_vx", ctx.disc.body.GetLinearVelocity().x);
    }
    {
        const ctx = make(-10);
        for (let i = 0; i < 15; i++) step(ctx, { right: true, up: true });
        fmt(m, "football_diag_vx", ctx.disc.body.GetLinearVelocity().x);
        fmt(m, "football_diag_vy", ctx.disc.body.GetLinearVelocity().y);
    }
    {
        const ctx = make(-1.5);
        for (let i = 0; i < 5; i++) step(ctx, { action: true });
        fmt(m, "football_kick_ball_vx", ctx.ball.body.GetLinearVelocity().x);
        fmt(m, "football_kick_ball_x", ctx.ball.body.GetPosition().x);
    }
    return m;
}

function main() {
    const out = {};
    for (const mode of ["b", "bs", "sp", "ar", "ard", "v"]) {
        out[mode] = runGameStateMode(mode);
    }
    out.f = runFootball();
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
module.exports = {
    runGameStateMode,
    runFootball,
    buildMapWorld,
    makeState,
    stepMode,
    Box2D,
    b2Vec2,
};
