// Football mode reference harness: mirrors `PhysicsEngine` from
// builds/alpha2.readable.js on the real bonk Box2D module.
"use strict";
const fs = require("fs");
const path = require("path");
const ref = require("./ref_physics.js");

const Box2D = ref.Box2D;
const b2Vec2 = Box2D.Common.Math.b2Vec2;
const b2BodyDef = Box2D.Dynamics.b2BodyDef;
const b2Body = Box2D.Dynamics.b2Body;
const b2FixtureDef = Box2D.Dynamics.b2FixtureDef;
const b2CircleShape = Box2D.Collision.Shapes.b2CircleShape;
const b2PolygonShape = Box2D.Collision.Shapes.b2PolygonShape;
const b2World = Box2D.Dynamics.b2World;

const DT = 1 / 30;

function createNewState(players, seed) {
    const state = {
        scores: [0, 0, 0, 0],
        goalHeight: 13,
        borderThickness: 5,
        borderThicknessXInner: 25,
        borderThicknessYInner: 70,
        ppm: 11,
        fte: -1,
        ftu: 120,
        lscr: -1,
        ni: true,
        ball: {},
    };
    const ppm = state.ppm;
    state.ball.x = 730 / 2 / ppm;
    state.ball.y = 500 / 2 / ppm;
    state.ball.xv = 0;
    state.ball.yv = 0;
    state.players = players;
    state.seed = seed;
    state.discs = [];
    state.sts = [];
    const counts = [0, 0, 0, 0];
    for (let i = 0; i < players.length; i++) {
        if (!players[i]) continue;
        const p = players[i];
        const team = p.team;
        if (team !== 2 && team !== 3) continue;
        const xoff = team === 3 ? -250 : 250;
        const x = 730 / 2 + xoff;
        const yoffBase = 80;
        let yoff = Math.ceil(counts[team] / 2) * yoffBase;
        if (team === 2) {
            if (counts[team] % 2 === 0) yoff = -yoff;
        } else {
            if (counts[team] % 2 === 1) yoff = -yoff;
        }
        const y = 500 / 2 + yoff;
        state.discs[i] = {
            x: x / ppm,
            y: y / ppm,
            xv: 0,
            yv: 0,
            team,
            kickReady: true,
        };
        counts[team]++;
    }
    return state;
}

function buildArena(world, state) {
    const ppm = state.ppm;
    const w = (730 - state.borderThickness * 2 - state.borderThicknessXInner * 2) / ppm;
    const h = (500 - state.borderThickness * 2 - state.borderThicknessYInner * 2) / ppm;
    const t = state.borderThickness / ppm;
    const gh = state.goalHeight;
    const r = 8 / ppm;
    const hw = w / 2;
    const hh = h / 2;
    const P = (x, y) => new b2Vec2(x, y);
    const polys = [
        [P(hw + t, -hh), P(-hw - t, -hh), P(-hw - t, -hh - t), P(hw + t, -hh - t)],
        [
            P(hw + t, hh + t),
            P(-hw - t, hh + t),
            P(-hw - t, hh),
            P(hw + t, hh),
        ],
        [
            P(-hw, -hh + (h - gh) / 2),
            P(-hw - t, -hh + (h - gh) / 2),
            P(-hw - t, -hh),
            P(-hw, -hh),
        ],
        [
            P(hw, -hh),
            P(hw + t, -hh),
            P(hw + t, -hh + (h - gh) / 2),
            P(hw, -hh + (h - gh) / 2),
        ],
        [
            P(-hw, hh),
            P(-hw - t, hh),
            P(-hw - t, hh - (h - gh) / 2),
            P(-hw, hh - (h - gh) / 2),
        ],
        [
            P(hw, hh - (h - gh) / 2),
            P(hw + t, hh - (h - gh) / 2),
            P(hw + t, hh),
            P(hw, hh),
        ],
    ];
    const corners = [
        P(-hw, -hh + (h - gh) / 2),
        P(hw, -hh + (h - gh) / 2),
        P(-hw, hh - (h - gh) / 2),
        P(hw, hh - (h - gh) / 2),
    ];
    const bd = new b2BodyDef();
    bd.type = b2Body.b2_staticBody;
    bd.position.Set(730 / 2 / ppm, 500 / 2 / ppm);
    const body = world.CreateBody(bd);
    for (const poly of polys) {
        const shape = new b2PolygonShape();
        shape.SetAsArray(poly);
        const fd = new b2FixtureDef();
        fd.shape = shape;
        fd.friction = 0;
        fd.restitution = 0.8;
        fd.filter.maskBits = 4;
        fd.filter.categoryBits = 1;
        body.CreateFixture(fd);
    }
    for (const c of corners) {
        const shape = new b2CircleShape(r);
        shape.SetLocalPosition(c);
        const fd = new b2FixtureDef();
        fd.shape = shape;
        fd.friction = 0;
        fd.restitution = 0.9;
        fd.filter.maskBits = 6;
        fd.filter.categoryBits = 1;
        body.CreateFixture(fd);
    }
    return body;
}

function step(state, inputs, admin) {
    const world = new b2World(new b2Vec2(0, 0));
    world.SetWarmStarting(false);
    buildArena(world, state);
    // Ball
    const bd = new b2BodyDef();
    bd.type = b2Body.b2_dynamicBody;
    bd.position.Set(state.ball.x, state.ball.y);
    const ball = world.CreateBody(bd);
    const bshape = new b2CircleShape(0.7);
    const bfd = new b2FixtureDef();
    bfd.shape = bshape;
    bfd.restitution = 0.4;
    bfd.density = 0.6 / (Math.PI * 0.7 * 0.7);
    bfd.friction = 0;
    bfd.filter.categoryBits = 4;
    bfd.filter.maskBits = 65535;
    ball.CreateFixture(bfd);
    ball.SetLinearVelocity(new b2Vec2(state.ball.xv, state.ball.yv));
    ball.SetFixedRotation(true);
    ball.SetLinearDamping(0.6);
    ball.SetBullet(true);
    // Discs
    const discs = [];
    const left = (admin && admin.playersLeft) || [];
    const isLeft = (i) => left.indexOf(i) !== -1;
    for (let i = 0; i < state.discs.length; i++) {
        if (!state.discs[i] || isLeft(i)) continue;
        const d = state.discs[i];
        const dd = new b2BodyDef();
        dd.type = b2Body.b2_dynamicBody;
        dd.position.Set(d.x, d.y);
        dd.fixedRotation = true;
        dd.linearDamping = 2.4;
        dd.linearVelocity.x = d.xv;
        dd.linearVelocity.y = d.yv;
        dd.bullet = true;
        const body = world.CreateBody(dd);
        const shape = new b2CircleShape(1);
        const fd = new b2FixtureDef();
        fd.shape = shape;
        fd.friction = 0;
        fd.restitution = 0.4;
        fd.density = 1.05 / (Math.PI * 1 * 1);
        fd.filter.categoryBits = 2;
        fd.filter.maskBits = 65535;
        body.CreateFixture(fd);
        discs[i] = { body, kickReady: d.kickReady, team: d.team, input: d };
    }
    const sounds = [];
    if (state.ftu === -1) {
        for (let i = 0; i < discs.length; i++) {
            const d = discs[i];
            if (!d || !inputs[i]) continue;
            const inp = inputs[i];
            const f = new b2Vec2(0, 0);
            const mag = 32.0;
            if (inp.left) f.x = -mag;
            else if (inp.right) f.x = mag;
            if (inp.up) f.y = -mag;
            else if (inp.down) f.y = mag;
            if (inp.action) {
                f.x *= 0.7;
                f.y *= 0.7;
            }
            if (inp.action2) {
                f.x = 0;
                f.y = 0;
            }
            d.body.ApplyForce(f, d.body.GetWorldCenter());
            if (inp.action && d.kickReady) {
                const dp = d.body.GetPosition().Copy();
                dp.Subtract(ball.GetPosition());
                if (Math.abs(dp.Length()) < 0.7 + 1 + 0.6) {
                    let imp = dp.Copy();
                    imp = imp.GetNegative();
                    const len = dp.Length();
                    const l4 = len / 15;
                    imp.x = imp.x / l4;
                    imp.y = imp.y / l4;
                    ball.ApplyImpulse(imp, ball.GetPosition());
                    d.kickReady = false;
                    sounds.push({ i: "footKick", v: 1, f: 10 });
                }
            }
            if (!inp.action) d.kickReady = true;
        }
        world.Step(DT, 2, 6);
    }
    world.ClearForces();
    for (let i = 0; i < discs.length; i++) {
        const d = discs[i];
        if (!d) continue;
        const pos = d.body.GetPosition();
        if (pos.x < 1) {
            pos.x = 1;
            d.body.GetLinearVelocity().x = 0;
        }
        if (pos.x > 730 / state.ppm - 1) {
            pos.x = 730 / state.ppm - 1;
            d.body.GetLinearVelocity().x = 0;
        }
        if (pos.y < 1) {
            pos.y = 1;
            d.body.GetLinearVelocity().y = 0;
        }
        if (pos.y > 500 / state.ppm - 1) {
            pos.y = 500 / state.ppm - 1;
            d.body.GetLinearVelocity().y = 0;
        }
    }
    const scores = state.scores.slice();
    let lscr = state.lscr;
    let goal = false;
    let side = null;
    if (state.ftu === -1 && state.fte === -1) {
        const bx = ball.GetPosition().x;
        if (bx < (state.borderThickness + state.borderThicknessXInner) / state.ppm) {
            scores[2]++;
            lscr = 2;
            goal = true;
            side = "l";
            sounds.push({ i: "footGoal", v: 1, p: "l", f: 5 });
        }
        if (bx > (730 - state.borderThickness - state.borderThicknessXInner) / state.ppm) {
            scores[3]++;
            lscr = 3;
            goal = true;
            side = "r";
            sounds.push({ i: "footGoal", v: 1, p: "r", f: 5 });
        }
    }
    const out = {};
    out.scores = scores;
    out.goalHeight = state.goalHeight;
    out.borderThickness = state.borderThickness;
    out.borderThicknessXInner = state.borderThicknessXInner;
    out.borderThicknessYInner = state.borderThicknessYInner;
    out.ppm = state.ppm;
    out.lscr = lscr;
    out.seed = state.seed;
    out.ni = false;
    out.sts = [];
    out.players = [];
    for (let i = 0; i < state.players.length; i++) {
        if (state.players[i] && !isLeft(state.players[i].id)) out.players[i] = state.players[i];
    }
    for (let i = 0; i < state.sts.length; i++) {
        if (state.sts[i] && state.sts[i].f > 0) {
            out.sts.push({
                i: state.sts[i].i,
                f: state.sts[i].f - 1,
                v: state.sts[i].v,
                p: state.sts[i].p,
                pl: state.sts[i].pl,
            });
        }
    }
    for (const s of sounds) out.sts.push(s);
    out.fte = goal ? 90 : Math.max(-1, state.fte - 1);
    out.ftu = Math.max(-1, state.ftu - 1);
    out.ball = {
        x: ball.GetPosition().x,
        y: ball.GetPosition().y,
        xv: ball.GetLinearVelocity().x,
        yv: ball.GetLinearVelocity().y,
    };
    out.discs = [];
    for (let i = 0; i < discs.length; i++) {
        const d = discs[i];
        if (!d) continue;
        out.discs[i] = {
            x: d.body.GetPosition().x,
            y: d.body.GetPosition().y,
            xv: d.body.GetLinearVelocity().x,
            yv: d.body.GetLinearVelocity().y,
            team: d.team,
            kickReady: d.kickReady,
        };
    }
    if (state.fte === 0) {
        const fresh = createNewState(out.players, state.seed);
        fresh.scores = scores;
        return fresh;
    }
    return out;
}

function main() {
    const players = [
        { id: 0, team: 2 },
        { id: 1, team: 3 },
        { id: 2, team: 2 },
        { id: 3, team: 3 },
    ];
    let state = createNewState(players, 42);
    const frames = {};
    const inputLog = [];
    for (let f = 0; f < 460; f++) {
        const inputs = [null, null, null, null];
        const active = state.ftu === -1;
        if (active) {
            // Disc 0: move right then up; disc 1: chase the ball and kick it.
            if (f < 150) inputs[0] = { right: true };
            else if (f < 190) inputs[0] = { right: true, up: true };
            else inputs[0] = { left: true, action: true };
            const d1 = state.discs[1];
            if (d1 && d1.x < 30.5) inputs[1] = { right: true };
            else if (f < 230) inputs[1] = { action: true };
            else inputs[1] = { left: true };
        }
        const bits = inputs.map((inp) => {
            if (!inp) return null;
            let b = 0;
            if (inp.left) b |= 1;
            if (inp.right) b |= 2;
            if (inp.up) b |= 4;
            if (inp.down) b |= 8;
            if (inp.action) b |= 16;
            if (inp.action2) b |= 32;
            return b;
        });
        inputLog.push(bits);
        state = step(state, inputs, {});
        if (f % 10 === 9 || f === 121 || f === 122 || f === 199 || f === 200 || f === 220 || f === 230) frames[f + 1] = state;
    }
    fs.writeFileSync(
        path.join(__dirname, "football_ref.json"),
        JSON.stringify({ players, seed: 42, inputs: inputLog, frames }, null, 1),
    );
    console.log("wrote football_ref.json frames", Object.keys(frames).length);
}

if (require.main === module) main();
