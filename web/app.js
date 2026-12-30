(function () {
    "use strict";

    const canvasExact = document.getElementById("canvas-exact");
    const ctxExact = canvasExact.getContext("2d");
    const canvasFast = document.getElementById("canvas-fast");
    const ctxFast = canvasFast.getContext("2d");
    const canvasJs = document.getElementById("canvas-js");
    const ctxJs = canvasJs.getContext("2d");
    const tpsInput = document.getElementById("tps");
    const pauseButton = document.getElementById("pause");
    const stepButton = document.getElementById("step");
    const resetButton = document.getElementById("reset");
    const statusEl = document.getElementById("status");
    const grappleEl = document.getElementById("grapple");

    const DEFAULT_TPS = 30;
    const MIN_TPS = 1;
    const MAX_TPS = 240;

    let ws = null;
    let connected = false;
    let mapData = null;
    let exactState = { bodies: [], discs: [], projectiles: [] };
    let fastState = { bodies: [], discs: [], projectiles: [] };
    let tick = 0;
    let tps = Number(tpsInput.value) || DEFAULT_TPS;
    let paused = false;

    // JS reference-engine overlay state.
    let jsEngine = null;
    let jsGame = null;
    let jsState = null;
    let jsTick = null;
    let jsGs = null;
    let jsQueue = [];

    const KEY_BITS = {
        KeyI: 4, // up
        KeyJ: 1, // left
        KeyK: 8, // down
        KeyL: 2, // right
        KeyF: 16, // action1
        KeyD: 32, // action2
    };
    const pressed = new Set();
    let sentBits = 0;

    // -----------------------------------------------------------------------
    // Input / protocol
    // -----------------------------------------------------------------------

    function computeBits() {
        let bits = 0;
        for (const code of pressed) bits |= KEY_BITS[code] || 0;
        return bits;
    }

    function send(message) {
        if (ws && ws.readyState === WebSocket.OPEN) {
            ws.send(JSON.stringify(message));
        }
    }

    function sendInput() {
        const bits = computeBits();
        if (bits !== sentBits) {
            sentBits = bits;
            send({ type: "input", bits });
        }
    }

    function updateToolbar() {
        if (document.activeElement !== tpsInput) {
            tpsInput.value = String(Math.round(tps));
        }
        pauseButton.textContent = paused ? "Continue" : "Pause";
        statusEl.textContent =
            (connected ? "Connected" : "Disconnected") +
            " · tick " +
            tick +
            " · " +
            tps.toFixed(tps % 1 === 0 ? 0 : 1) +
            " tps" +
            (paused ? " · paused" : " · running");
        const player = exactState.discs.find(function (d) {
            return d;
        });
        grappleEl.textContent = player
            ? "Grapple: " + Math.round(player.stamina) + " / 1000"
            : "Grapple: —";
    }

    function handleServerMessage(event) {
        let msg;
        try {
            msg = JSON.parse(event.data);
        } catch (_) {
            return;
        }
        if (typeof msg.tick === "number") tick = msg.tick;
        if (typeof msg.tps === "number") tps = msg.tps;
        if (typeof msg.paused === "boolean") paused = msg.paused;
        if (msg.map) mapData = msg.map;
        if (msg.exact) exactState = msg.exact;
        if (msg.fast) fastState = msg.fast;
        if (msg.bodies) exactState.bodies = msg.bodies;
        if (msg.discs) exactState.discs = msg.discs;
        if (msg.projectiles) exactState.projectiles = msg.projectiles;
        applyJsMessage(msg);
        updateToolbar();
        render();
    }

    function connect() {
        const proto = location.protocol === "https:" ? "wss://" : "ws://";
        ws = new WebSocket(proto + location.host + "/ws");
        ws.onopen = function () {
            connected = true;
            jsQueue = [];
            sentBits = 0;
            updateToolbar();
            sendInput();
        };
        ws.onmessage = handleServerMessage;
        ws.onclose = function () {
            connected = false;
            updateToolbar();
            setTimeout(connect, 1000);
        };
        ws.onerror = function () {
            if (ws) ws.close();
        };
    }

    // -----------------------------------------------------------------------
    // JS reference-engine overlay
    // -----------------------------------------------------------------------

    function applyJsMessage(msg) {
        if (!jsEngine) {
            jsQueue.push(msg);
            return;
        }
        if (!jsGame) {
            jsGame = new jsEngine.GameState();
        }
        if (msg.gs) {
            jsGs = Object.assign({}, msg.gs, { map: jsEngine.map });
        }
        if (msg.fullState) {
            jsState = JSON.parse(JSON.stringify(msg.fullState));
            jsTick = typeof msg.tick === "number" ? msg.tick : 0;
            return;
        }
        if (msg.type !== "state" || !jsState || typeof msg.tick !== "number") {
            return;
        }
        if (jsTick !== null && msg.tick === jsTick + 1) {
            stepJs(msg.inputBits || 0);
            jsTick = msg.tick;
        } else if (jsTick !== null && msg.tick !== jsTick) {
            // Lost lockstep with the server; wait for the next full state/reset.
            jsState = null;
            jsTick = null;
        }
    }

    function stepJs(bits) {
        if (!jsGame || !jsState || !jsGs) return;
        const input = {
            left: (bits & 1) !== 0,
            right: (bits & 2) !== 0,
            up: (bits & 4) !== 0,
            down: (bits & 8) !== 0,
            action: (bits & 16) !== 0,
            action2: (bits & 32) !== 0,
        };
        try {
            jsState = jsGame.step(
                jsState,
                [input],
                null,
                30,
                jsGs,
                1,
                false,
                undefined,
            );
        } catch (err) {
            console.warn("JS overlay step failed", err);
            jsState = null;
            jsTick = null;
        }
    }

    async function fetchText(url, label) {
        const response = await fetch(url);
        if (!response.ok) throw new Error(label + " fetch failed");
        return response.text();
    }

    function buildEngineModule(alphaSrc, Box2D, SafeTrig) {
        const marker = '            I["panAmount"] = 0.8;';
        const idx = alphaSrc.indexOf(marker);
        if (idx < 0) throw new Error("engine marker not found");
        let head = alphaSrc.slice(0, idx);
        const needle = "        var rt = RT;";
        if (!head.includes(needle)) {
            throw new Error("engine rt marker not found");
        }
        head = head.replace(
            needle,
            needle + "\n        function GameState() {}",
        );
        const tail =
            "\n            __scope.__GameState = GameState;\n        }\n    },\n);";
        const scope = {};
        const I = { shakeAmount: 0.012 };
        const documentProxy = new Proxy(
            {},
            {
                get: function () {
                    return new Proxy(
                        {},
                        {
                            get: function () {
                                return function () {
                                    return {};
                                };
                            },
                        },
                    );
                },
            },
        );
        const locationStub = { hostname: "bonk.io", href: "https://bonk.io/" };
        const socketStub = function () {};
        const peerStub = { peerjs: { Peer: function () {} } };
        const requirejs = function (deps, cb) {
            cb(socketStub, peerStub, Box2D);
        };
        const fn = new Function(
            "console",
            "document",
            "location",
            "I",
            "window",
            "globalThis",
            "requirejs",
            "SafeTrig",
            "__scope",
            head + tail,
        );
        fn(
            console,
            documentProxy,
            locationStub,
            I,
            scope,
            scope,
            requirejs,
            SafeTrig,
            scope,
        );
        if (typeof scope.__GameState !== "function") {
            throw new Error("GameState was not created");
        }
        return scope.__GameState;
    }

    async function loadJsEngine() {
        const [safeTrigSrc, box2dSrc, alphaSrc, mapText] = await Promise.all([
            fetchText("/js/SafeTrig.js", "SafeTrig"),
            fetchText("/js/Box2DModuleGJMod.js", "Box2D"),
            fetchText("/js/alpha2.test.js", "alpha2"),
            fetchText("/map.json", "map"),
        ]);
        const SafeTrig = new Function(safeTrigSrc + "\nreturn SafeTrig;")();
        let Box2D = null;
        new Function("define", "SafeTrig", box2dSrc)(function (fn) {
            Box2D = fn();
        }, SafeTrig);
        const GameState = buildEngineModule(alphaSrc, Box2D, SafeTrig);
        return { GameState: GameState, map: JSON.parse(mapText) };
    }

    loadJsEngine()
        .then(function (engine) {
            jsEngine = engine;
            jsGame = new engine.GameState();
            const queued = jsQueue;
            jsQueue = [];
            for (const msg of queued) applyJsMessage(msg);
            render();
        })
        .catch(function (err) {
            console.warn("JS reference overlay unavailable:", err);
        });

    // -----------------------------------------------------------------------
    // Map-derived cache
    // -----------------------------------------------------------------------

    function fixtureColor(value) {
        const n = Number(value);
        const rgb = Number.isFinite(n) ? (n >>> 0) & 0xffffff : 0x4f7cac;
        return "#" + rgb.toString(16).padStart(6, "0");
    }

    let mapCache = null;

    function findDeathball(bodies, fixtures, shapes) {
        for (let i = 0; i < bodies.length; i++) {
            const meta = bodies[i];
            const name = (meta && meta.s && meta.s.n) || "";
            if (!/deathball|ball/i.test(name)) continue;
            let radius = 1.0;
            let color = "#f97316";
            let center = [0, 0];
            const fx = Array.isArray(meta.fx) ? meta.fx : [];
            if (fx.length > 0) {
                const fixture = fixtures[fx[0]];
                if (fixture) {
                    color = fixtureColor(fixture.f);
                    const shape = shapes[fixture.sh];
                    if (
                        shape &&
                        shape.type === "ci" &&
                        typeof shape.r === "number"
                    ) {
                        radius = shape.r;
                        center = shape.c || [0, 0];
                    }
                }
            }
            return { index: i, radius: radius, color: color, center: center };
        }
        return null;
    }

    function getMapCache() {
        if (mapCache && mapCache.source === mapData) return mapCache;
        const bodies = Array.isArray(mapData.bodies) ? mapData.bodies : [];
        const fixtures = Array.isArray(mapData.fixtures)
            ? mapData.fixtures
            : [];
        const shapes = Array.isArray(mapData.shapes) ? mapData.shapes : [];
        const bro =
            Array.isArray(mapData.bro) && mapData.bro.length > 0
                ? mapData.bro
                : bodies.map(function (_, i) {
                      return i;
                  });
        const colors = fixtures.map(function (fixture) {
            return fixtureColor(fixture && fixture.f);
        });
        mapCache = {
            source: mapData,
            ppm: Number(mapData.ppm) || 15,
            bodies: bodies,
            fixtures: fixtures,
            shapes: shapes,
            bro: bro,
            colors: colors,
            ball: findDeathball(bodies, fixtures, shapes),
        };
        return mapCache;
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    function teamColor(team) {
        return team === 2 ? "#ef4444" : team === 3 ? "#3b82f6" : "#22c55e";
    }

    function drawShape(ctx, shape, fill) {
        if (!shape || !shape.type) return;
        ctx.fillStyle = fill;
        if (
            shape.type === "bx" &&
            typeof shape.w === "number" &&
            typeof shape.h === "number"
        ) {
            const c = shape.c || [0, 0];
            ctx.save();
            ctx.translate(c[0], c[1]);
            ctx.rotate(shape.a || 0);
            ctx.beginPath();
            ctx.rect(-shape.w / 2, -shape.h / 2, shape.w, shape.h);
            ctx.fill();
            ctx.restore();
        } else if (shape.type === "ci" && typeof shape.r === "number") {
            const c = shape.c || [0, 0];
            ctx.beginPath();
            ctx.arc(c[0], c[1], shape.r, 0, Math.PI * 2);
            ctx.fill();
        } else if (Array.isArray(shape.v) && shape.v.length >= 3) {
            ctx.beginPath();
            for (let i = 0; i < shape.v.length; i++) {
                const p = shape.v[i];
                if (i === 0) ctx.moveTo(p[0], p[1]);
                else ctx.lineTo(p[0], p[1]);
            }
            ctx.closePath();
            ctx.fill();
        }
    }

    function drawMap(ctx, cache, bodies) {
        // The reference renderer walks bro in reverse (last entry drawn first).
        for (let k = cache.bro.length - 1; k >= 0; k--) {
            const bi = cache.bro[k];
            const meta = cache.bodies[bi];
            const transform = bodies[bi];
            if (!meta || !transform) continue;
            const angle = transform.length > 2 ? transform[2] : meta.a || 0;
            const fx = Array.isArray(meta.fx) ? meta.fx : [];
            ctx.save();
            ctx.translate(transform[0], transform[1]);
            ctx.rotate(angle);
            for (let j = 0; j < fx.length; j++) {
                const fixtureIndex = fx[j];
                const fixture = cache.fixtures[fixtureIndex];
                if (!fixture) continue;
                const shape = cache.shapes[fixture.sh];
                if (!shape) continue;
                drawShape(
                    ctx,
                    shape,
                    cache.colors[fixtureIndex] || fixtureColor(fixture.f),
                );
            }
            ctx.restore();
        }
    }

    function drawDisc(ctx, disc, bodies) {
        const x = disc.x;
        const y = disc.y;
        const a = disc.a || 0;
        const radius = 1.0;

        ctx.beginPath();
        ctx.arc(x, y, radius, 0, Math.PI * 2);
        ctx.fillStyle = teamColor(disc.team);
        ctx.fill();
        ctx.strokeStyle = "#f8fafc";
        ctx.lineWidth = 0.12;
        ctx.stroke();

        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(
            x + Math.cos(a) * radius * 0.85,
            y + Math.sin(a) * radius * 0.85,
        );
        ctx.strokeStyle = "#f8fafc";
        ctx.lineWidth = 0.1;
        ctx.stroke();

        if (disc.heavy) {
            ctx.beginPath();
            ctx.arc(x, y, radius + 0.22, 0, Math.PI * 2);
            ctx.strokeStyle = "#ffffff";
            ctx.lineWidth = 0.16;
            ctx.stroke();
        }

        if (disc.swing && Array.isArray(disc.swing.localAnchor)) {
            const body = bodies[disc.swing.mapBody];
            if (body) {
                const ba = body.length > 2 ? body[2] : 0;
                const cos = Math.cos(ba);
                const sin = Math.sin(ba);
                const la = disc.swing.localAnchor;
                const gx = body[0] + la[0] * cos - la[1] * sin;
                const gy = body[1] + la[0] * sin + la[1] * cos;
                ctx.beginPath();
                ctx.moveTo(x, y);
                ctx.lineTo(gx, gy);
                ctx.strokeStyle = "#e2e8f0";
                ctx.lineWidth = 0.1;
                ctx.stroke();
                ctx.beginPath();
                ctx.arc(gx, gy, 0.18, 0, Math.PI * 2);
                ctx.fillStyle = "#e2e8f0";
                ctx.fill();
            }
        }
    }

    function drawDiscs(ctx, state) {
        const discs = Array.isArray(state.discs) ? state.discs : [];
        const bodies = Array.isArray(state.bodies) ? state.bodies : [];
        for (let i = 0; i < discs.length; i++) {
            if (discs[i]) drawDisc(ctx, discs[i], bodies);
        }
    }

    function drawProjectiles(ctx, state) {
        const projectiles = Array.isArray(state.projectiles)
            ? state.projectiles
            : [];
        for (let i = 0; i < projectiles.length; i++) {
            const p = projectiles[i];
            if (!p) continue;
            ctx.beginPath();
            ctx.arc(p[0], p[1], 0.35, 0, Math.PI * 2);
            ctx.fillStyle = p[2] === 2 ? "#fca5a5" : "#93c5fd";
            ctx.fill();
        }
    }

    function drawJsDisc(ctx, d) {
        if (!d || typeof d.x !== "number" || typeof d.y !== "number") {
            return;
        }
        ctx.beginPath();
        ctx.arc(d.x, d.y, 1.0, 0, Math.PI * 2);
        ctx.fillStyle = teamColor(d.team);
        ctx.fill();
        ctx.strokeStyle = "#f8fafc";
        ctx.lineWidth = 0.12;
        ctx.stroke();
    }

    function drawJsScene(ctx, cache) {
        if (
            !jsState ||
            !jsState.physics ||
            !Array.isArray(jsState.physics.bodies)
        ) {
            return false;
        }
        const transforms = jsState.physics.bodies.map(function (body) {
            if (!body || !body.p) return null;
            const p = Array.isArray(body.p) ? body.p : [body.p.x, body.p.y];
            return [p[0], p[1], typeof body.a === "number" ? body.a : 0];
        });
        drawMap(ctx, cache, transforms);

        const discs = Array.isArray(jsState.discs) ? jsState.discs : [];
        for (let i = 0; i < discs.length; i++) {
            drawJsDisc(ctx, discs[i]);
        }

        const projectiles = Array.isArray(jsState.projectiles)
            ? jsState.projectiles
            : [];
        for (let i = 0; i < projectiles.length; i++) {
            const p = projectiles[i];
            if (!p || typeof p.x !== "number" || typeof p.y !== "number") {
                continue;
            }
            ctx.beginPath();
            ctx.arc(p.x, p.y, 0.35, 0, Math.PI * 2);
            ctx.fillStyle = p.team === 2 ? "#fca5a5" : "#93c5fd";
            ctx.fill();
        }
        return true;
    }

    function resetCanvas(ctx, canvas, label) {
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.fillStyle = "#0f172a";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        if (!mapData) {
            ctx.fillStyle = "#64748b";
            ctx.font = "16px system-ui, sans-serif";
            ctx.fillText("Waiting for server…", 20, 30);
            return false;
        }
        if (label) {
            ctx.fillStyle = "#64748b";
            ctx.font = "16px system-ui, sans-serif";
            ctx.fillText(label, 20, 30);
            return false;
        }
        return true;
    }

    function renderSim(ctx, canvas, state, cache) {
        if (!resetCanvas(ctx, canvas)) return;
        // State coordinates are (map_pixels + (365, 250)) / ppm, so multiplying by
        // ppm maps directly to the 730x500 canvas in screen pixels.
        ctx.setTransform(cache.ppm, 0, 0, cache.ppm, 0, 0);
        drawMap(ctx, cache, state.bodies);
        drawDiscs(ctx, state);
        drawProjectiles(ctx, state);
    }

    function renderJs(ctx, canvas, cache) {
        if (!resetCanvas(ctx, canvas)) return;
        ctx.setTransform(cache.ppm, 0, 0, cache.ppm, 0, 0);
        if (!drawJsScene(ctx, cache)) {
            resetCanvas(
                ctx,
                canvas,
                jsEngine ? "Waiting for JS engine…" : "Loading JS engine…",
            );
        }
    }

    function render() {
        const cache = mapData ? getMapCache() : null;
        renderSim(ctxExact, canvasExact, exactState, cache);
        renderSim(ctxFast, canvasFast, fastState, cache);
        renderJs(ctxJs, canvasJs, cache);
    }

    // -----------------------------------------------------------------------
    // Events
    // -----------------------------------------------------------------------

    function isEditableTarget(target) {
        return (
            target &&
            (target.tagName === "INPUT" || target.tagName === "TEXTAREA")
        );
    }

    window.addEventListener("keydown", function (e) {
        if (isEditableTarget(e.target)) return;
        if (KEY_BITS[e.code] !== undefined) {
            e.preventDefault();
            pressed.add(e.code);
            sendInput();
        }
    });

    window.addEventListener("keyup", function (e) {
        if (KEY_BITS[e.code] !== undefined) {
            e.preventDefault();
            pressed.delete(e.code);
            sendInput();
        }
    });

    window.addEventListener("blur", function () {
        if (pressed.size !== 0) {
            pressed.clear();
            sendInput();
        }
    });

    tpsInput.addEventListener("change", function () {
        let value = Number(tpsInput.value);
        if (!Number.isFinite(value)) value = DEFAULT_TPS;
        value = Math.max(MIN_TPS, Math.min(MAX_TPS, value));
        tps = value;
        tpsInput.value = String(value);
        send({ type: "set_tps", tps: value });
    });

    pauseButton.addEventListener("click", function () {
        send({ type: "set_paused", paused: !paused });
    });

    stepButton.addEventListener("click", function () {
        send({ type: "step" });
    });

    resetButton.addEventListener("click", function () {
        send({ type: "reset" });
    });

    updateToolbar();
    render();
    connect();
})();
