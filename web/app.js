(function () {
    "use strict";

    const canvas = document.getElementById("canvas");
    const ctx = canvas.getContext("2d");
    const tpsInput = document.getElementById("tps");
    const pauseButton = document.getElementById("pause");
    const stepButton = document.getElementById("step");
    const resetButton = document.getElementById("reset");
    const statusEl = document.getElementById("status");
    const grappleEl = document.getElementById("grapple");

    let ws = null;
    let connected = false;
    let mapData = null;
    let stateData = { bodies: [], discs: [], projectiles: [] };
    let tick = 0;
    let tps = Number(tpsInput.value) || 30;
    let paused = false;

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

    function fixtureColor(value) {
        const n = Number(value);
        const rgb = Number.isFinite(n) ? (n >>> 0) & 0xffffff : 0x4f7cac;
        return "#" + rgb.toString(16).padStart(6, "0");
    }

    function strokeFor(hex) {
        const n = parseInt(hex.slice(1), 16);
        const r = (n >> 16) & 255;
        const g = (n >> 8) & 255;
        const b = n & 255;
        const lum = 0.299 * r + 0.587 * g + 0.114 * b;
        return lum > 140 ? "rgba(0,0,0,0.35)" : "rgba(255,255,255,0.25)";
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
        const player = stateData.discs.find(function (d) {
            return d;
        });
        if (player) {
            grappleEl.textContent =
                "Grapple: " + Math.round(player.stamina) + " / 1000";
        } else {
            grappleEl.textContent = "Grapple: —";
        }
    }

    function connect() {
        const proto = location.protocol === "https:" ? "wss://" : "ws://";
        ws = new WebSocket(proto + location.host + "/ws");
        ws.onopen = function () {
            connected = true;
            updateToolbar();
            sendInput();
        };
        ws.onmessage = function (event) {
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
            if (msg.bodies) stateData.bodies = msg.bodies;
            if (msg.discs) stateData.discs = msg.discs;
            if (msg.projectiles) stateData.projectiles = msg.projectiles;
            updateToolbar();
            render();
        };
        ws.onclose = function () {
            connected = false;
            updateToolbar();
            setTimeout(connect, 1000);
        };
        ws.onerror = function () {
            if (ws) ws.close();
        };
    }

    window.addEventListener("keydown", function (e) {
        if (
            e.target &&
            (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA")
        ) {
            return;
        }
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
        if (!Number.isFinite(value)) value = 30;
        value = Math.max(1, Math.min(240, value));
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

    function drawShape(shape, fill, stroke) {
        if (!shape || !shape.type) return;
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
            ctx.fillStyle = fill;
            ctx.fill();
            ctx.strokeStyle = stroke;
            ctx.lineWidth = 0.06;
            ctx.stroke();
            ctx.restore();
        } else if (shape.type === "ci" && typeof shape.r === "number") {
            const c = shape.c || [0, 0];
            ctx.beginPath();
            ctx.arc(c[0], c[1], shape.r, 0, Math.PI * 2);
            ctx.fillStyle = fill;
            ctx.fill();
            ctx.strokeStyle = stroke;
            ctx.lineWidth = 0.06;
            ctx.stroke();
        } else if (Array.isArray(shape.v) && shape.v.length >= 3) {
            ctx.beginPath();
            for (let i = 0; i < shape.v.length; i++) {
                const p = shape.v[i];
                if (i === 0) ctx.moveTo(p[0], p[1]);
                else ctx.lineTo(p[0], p[1]);
            }
            ctx.closePath();
            ctx.fillStyle = fill;
            ctx.fill();
            ctx.strokeStyle = stroke;
            ctx.lineWidth = 0.06;
            ctx.stroke();
        }
    }

    function render() {
        const W = canvas.width;
        const H = canvas.height;
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.fillStyle = "#0f172a";
        ctx.fillRect(0, 0, W, H);

        if (!mapData) {
            ctx.fillStyle = "#64748b";
            ctx.font = "16px system-ui, sans-serif";
            ctx.fillText("Waiting for server…", 20, 30);
            return;
        }

        const ppm = Number(mapData.ppm) || 15;
        // State coordinates are (map_pixels + (365, 250)) / ppm, so multiplying by
        // ppm maps directly to the 730x500 canvas in screen pixels.
        ctx.setTransform(ppm, 0, 0, ppm, 0, 0);

        const mapBodies = Array.isArray(mapData.bodies) ? mapData.bodies : [];
        const fixtures = Array.isArray(mapData.fixtures)
            ? mapData.fixtures
            : [];
        const shapes = Array.isArray(mapData.shapes) ? mapData.shapes : [];
        const bro =
            Array.isArray(mapData.bro) && mapData.bro.length > 0
                ? mapData.bro
                : mapBodies.map(function (_, i) {
                      return i;
                  });

        // The reference renderer walks bro in reverse (last entry drawn first).
        for (let k = bro.length - 1; k >= 0; k--) {
            const bi = bro[k];
            const meta = mapBodies[bi];
            const transform = stateData.bodies[bi];
            if (!meta || !transform) continue;
            const angle = transform.length > 2 ? transform[2] : meta.a || 0;
            const fx = Array.isArray(meta.fx) ? meta.fx : [];
            ctx.save();
            ctx.translate(transform[0], transform[1]);
            ctx.rotate(angle);
            for (let j = 0; j < fx.length; j++) {
                const fixture = fixtures[fx[j]];
                if (!fixture) continue;
                const shape = shapes[fixture.sh];
                if (!shape) continue;
                const fill = fixtureColor(fixture.f);
                drawShape(shape, fill, strokeFor(fill));
            }
            ctx.restore();
        }

        const discs = Array.isArray(stateData.discs) ? stateData.discs : [];
        for (let i = 0; i < discs.length; i++) {
            const d = discs[i];
            if (!d) continue;
            const x = d.x;
            const y = d.y;
            const a = d.a || 0;
            const team = d.team;
            const radius = 1.0;
            ctx.beginPath();
            ctx.arc(x, y, radius, 0, Math.PI * 2);
            ctx.fillStyle =
                team === 2 ? "#ef4444" : team === 3 ? "#3b82f6" : "#22c55e";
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

            if (d.heavy) {
                ctx.beginPath();
                ctx.arc(x, y, radius + 0.22, 0, Math.PI * 2);
                ctx.strokeStyle = "#ffffff";
                ctx.lineWidth = 0.16;
                ctx.stroke();
            }

            if (d.swing && Array.isArray(d.swing.localAnchor)) {
                const body = stateData.bodies[d.swing.mapBody];
                if (body) {
                    const ba = body.length > 2 ? body[2] : 0;
                    const cos = Math.cos(ba);
                    const sin = Math.sin(ba);
                    const la = d.swing.localAnchor;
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

        const projectiles = Array.isArray(stateData.projectiles)
            ? stateData.projectiles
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

    updateToolbar();
    render();
    connect();
})();
