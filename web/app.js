(function () {
    "use strict";

    const canvasExact = document.getElementById("canvas-exact");
    const ctxExact = canvasExact.getContext("2d");
    const canvasFast = document.getElementById("canvas-fast");
    const ctxFast = canvasFast.getContext("2d");
    const tpsInput = document.getElementById("tps");
    const pauseButton = document.getElementById("pause");
    const stepButton = document.getElementById("step");
    const resetButton = document.getElementById("reset");
    const inputLogButton = document.getElementById("input-log");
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
    let logBaseTick = null;
    let logStartState = null;
    let logBits = [];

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
        if (msg.fullState) {
            logBaseTick = tick;
            logStartState = msg.fullState;
            logBits = [];
        } else if (msg.type === "state" && logBaseTick !== null) {
            const index = msg.tick - logBaseTick - 1;
            if (index >= 0) {
                logBits[index] =
                    typeof msg.inputBits === "number" ? msg.inputBits : 0;
            }
        }
        if (msg.bodies) exactState.bodies = msg.bodies;
        if (msg.discs) exactState.discs = msg.discs;
        if (msg.projectiles) exactState.projectiles = msg.projectiles;
        updateToolbar();
        render();
    }

    function connect() {
        const proto = location.protocol === "https:" ? "wss://" : "ws://";
        ws = new WebSocket(proto + location.host + "/ws");
        ws.onopen = function () {
            connected = true;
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
    // Map-derived cache
    // -----------------------------------------------------------------------

    function fixtureColor(value) {
        const n = Number(value);
        const rgb = Number.isFinite(n) ? (n >>> 0) & 0xffffff : 0x4f7cac;
        return "#" + rgb.toString(16).padStart(6, "0");
    }

    let mapCache = null;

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

    function resetCanvas(ctx, canvas) {
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.fillStyle = "#0f172a";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        if (!mapData) {
            ctx.fillStyle = "#64748b";
            ctx.font = "16px system-ui, sans-serif";
            ctx.fillText("Waiting for server…", 20, 30);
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

    function render() {
        const cache = mapData ? getMapCache() : null;
        renderSim(ctxExact, canvasExact, exactState, cache);
        renderSim(ctxFast, canvasFast, fastState, cache);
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

    function produceInputLog() {
        const startTick = logBaseTick === null ? 0 : logBaseTick;
        const count = Math.max(0, tick - startTick);
        const bits = new Array(count);
        for (let i = 0; i < count; i++) {
            bits[i] =
                typeof logBits[i] === "number"
                    ? logBits[i]
                    : i > 0
                      ? bits[i - 1]
                      : 0;
        }
        const log = {
            tps: tps,
            startTick: startTick,
            endTick: tick,
            bits: bits,
        };
        if (logStartState !== null) log.startState = logStartState;
        const blob = new Blob([JSON.stringify(log)], {
            type: "application/json",
        });
        const url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = url;
        link.download = "input_log_" + startTick + "_" + tick + ".json";
        document.body.appendChild(link);
        link.click();
        link.remove();
        URL.revokeObjectURL(url);
    }

    inputLogButton.addEventListener("click", produceInputLog);

    updateToolbar();
    render();
    connect();
})();
