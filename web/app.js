(function () {
    "use strict";

    const canvas = document.getElementById("canvas");
    const ctx = canvas.getContext("2d");
    const tpsInput = document.getElementById("tps");
    const pauseButton = document.getElementById("pause");
    const stepButton = document.getElementById("step");
    const resetButton = document.getElementById("reset");
    const statusEl = document.getElementById("status");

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

        for (let i = 0; i < mapBodies.length; i++) {
            const meta = mapBodies[i];
            const transform = stateData.bodies[i];
            if (!meta || !transform) continue;
            const name = (meta.s && meta.s.n) || "";
            if (/background/i.test(name)) continue;
            const type = meta.s && meta.s.type;
            const pos = transform;
            const angle = transform.length > 2 ? transform[2] : meta.a || 0;

            let fill = "#334155";
            let stroke = "#64748b";
            if (/blue/i.test(name)) {
                fill = "#3b82f6";
                stroke = "#93c5fd";
            } else if (/red/i.test(name)) {
                fill = "#ef4444";
                stroke = "#fca5a5";
            } else if (type === "d") {
                fill = "#f97316";
                stroke = "#fdba74";
            } else if (type === "k") {
                fill = "#8b5cf6";
                stroke = "#c4b5fd";
            }

            const fx = Array.isArray(meta.fx) ? meta.fx : [];
            ctx.save();
            ctx.translate(pos[0], pos[1]);
            ctx.rotate(angle);
            for (let j = 0; j < fx.length; j++) {
                const fixture = fixtures[fx[j]];
                if (!fixture) continue;
                const shape = shapes[fixture.sh];
                drawShape(shape, fill, stroke);
            }
            ctx.restore();
        }

        const discs = Array.isArray(stateData.discs) ? stateData.discs : [];
        for (let i = 0; i < discs.length; i++) {
            const d = discs[i];
            if (!d) continue;
            const x = d[0];
            const y = d[1];
            const a = d[2] || 0;
            const team = d[3];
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
