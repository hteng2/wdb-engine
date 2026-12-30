//! Small std-only HTTP + WebSocket server that drives a single-player red-team
//! game and streams compact state snapshots to the browser UI in `web/`.
//!
//! Usage:
//!   cargo run --release --offline --bin web_server -- [options]
//! Options:
//!   --host HOST        bind host (default 127.0.0.1)
//!   --port PORT        bind port (default 8080)
//!   --map FILE.json    map to load (default ../wdb-experiments/WDB.json)
//!   --tps N            initial ticks per second (default 30)

use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, SimInput, SimState, V1Simulation};
use bonk_game::game::v2::state::V2State;
use bonk_game::game::v2::V2Simulation;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8080;
const DEFAULT_TPS: f64 = 30.0;
const TPS_MIN: f64 = 1.0;
const TPS_MAX: f64 = 240.0;
const INPUT_BITS_MASK: u8 = 0x3f;
const MAX_WS_FRAME: u64 = 16 * 1024 * 1024;
const MAX_HTTP_HEADER: usize = 16384;

const HTTP_NOT_FOUND: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const HTTP_METHOD_NOT_ALLOWED: &[u8] =
    b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const HTTP_NO_CONTENT: &[u8] =
    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn usage() -> String {
    "Usage: web_server [--host HOST] [--port PORT] [--map FILE.json] [--tps N]".to_string()
}

fn find_default_map() -> Option<PathBuf> {
    for candidate in [
        "../wdb-experiments/WDB.json",
        "wdb-experiments/WDB.json",
        "maps/WDB.json",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

struct WorldSeed {
    initial: Value,
    gs: Value,
    admin: Value,
}

fn make_initial(map: &MapFile) -> WorldSeed {
    let gs = json!({
        "map": "",
        "gt": 2,
        "wl": 999,
        "q": false,
        "tl": false,
        "tea": false,
        "ga": "b",
        "mo": "sp",
        "bal": [],
        "maps": [1],
    });
    let admin = json!({});
    // Single player on the red team (team 2).
    let players = json!([{"id": 0, "team": 2}]);
    let mut initial = create_new_state(&players, map, 0, None, &gs, false, false);
    // Start immediately (skip the spawn freeze countdown).
    initial["ftu"] = json!(-1);
    initial["fte"] = json!(-1);
    WorldSeed { initial, gs, admin }
}

fn map_view_from_initial(initial: &Value) -> Value {
    let physics = &initial["physics"];
    let field = |name: &str| physics.get(name).cloned().unwrap_or(Value::Null);
    json!({
        "ppm": physics
            .get("ppm")
            .cloned()
            .unwrap_or_else(|| json!(15.0)),
        "shapes": field("shapes"),
        "fixtures": field("fixtures"),
        "bodies": field("bodies"),
        "bro": field("bro"),
    })
}

struct Client {
    id: u64,
    tx: Sender<String>,
}

struct Shared {
    v1: V1Simulation,
    v2: V2Simulation,
    map: Arc<MapFile>,
    initial: Value,
    gs: Value,
    admin: Value,
    tps: f64,
    paused: bool,
    tick: u64,
    input_bits: u8,
    clients: Vec<Client>,
    next_client_id: u64,
    map_view: Value,
}

impl Shared {
    fn new(map: Arc<MapFile>, seed: WorldSeed, tps: f64) -> Self {
        let v1 = V1Simulation::new(&seed.initial, &map, &seed.gs, &seed.admin);
        let v2 = V2Simulation::new(&seed.initial, &map, &seed.gs, &seed.admin);
        let map_view = map_view_from_initial(&seed.initial);
        Self {
            v1,
            v2,
            map,
            initial: seed.initial,
            gs: seed.gs,
            admin: seed.admin,
            tps,
            paused: false,
            tick: 0,
            input_bits: 0,
            clients: Vec::new(),
            next_client_id: 1,
            map_view,
        }
    }

    fn step_once(&mut self) {
        let input = SimInput::from_bits(self.input_bits);
        self.v1.step(&[Some(input)], &self.map);
        self.v2.step(&[Some(input)], &self.map);
        self.tick += 1;
    }

    fn compact_disc(
        x: f64,
        y: f64,
        a: f64,
        team: i64,
        heavy: bool,
        action2: bool,
        stamina: f64,
        swing: Option<(i64, [f64; 2], f64)>,
    ) -> Value {
        json!({
            "x": x,
            "y": y,
            "a": a,
            "team": team,
            "heavy": heavy,
            "action2": action2,
            "stamina": stamina,
            "swing": match swing {
                Some((map_body, local_anchor, rope_length)) => json!({
                    "mapBody": map_body,
                    "localAnchor": [local_anchor[0], local_anchor[1]],
                    "ropeLength": rope_length,
                }),
                None => Value::Null,
            },
        })
    }

    fn compact_state_of_v1(state: &SimState) -> Value {
        let bodies: Vec<Value> = state
            .physics
            .bodies
            .iter()
            .map(|b| match b {
                Some(b) => json!([b.p.x, b.p.y, b.a]),
                None => Value::Null,
            })
            .collect();
        let discs: Vec<Value> = state
            .discs
            .iter()
            .map(|d| match d {
                Some(d) => Self::compact_disc(
                    d.x,
                    d.y,
                    d.a,
                    d.team,
                    d.a1,
                    d.a2,
                    d.stamina,
                    d.swing
                        .as_ref()
                        .map(|s| (s.map_body, s.local_anchor, s.rope_length)),
                ),
                None => Value::Null,
            })
            .collect();
        let projectiles: Vec<Value> = state
            .projectiles
            .iter()
            .map(|p| match p {
                Some(p) => json!([p.x, p.y, p.team]),
                None => Value::Null,
            })
            .collect();
        json!({
            "bodies": bodies,
            "discs": discs,
            "projectiles": projectiles,
        })
    }

    fn compact_state_of_v2(state: &V2State) -> Value {
        let bodies: Vec<Value> = state
            .physics
            .bodies
            .iter()
            .map(|b| match b {
                Some(b) => json!([b.p.x, b.p.y, b.a]),
                None => Value::Null,
            })
            .collect();
        let discs: Vec<Value> = state
            .discs
            .iter()
            .map(|d| match d {
                Some(d) => Self::compact_disc(
                    d.x,
                    d.y,
                    d.a,
                    d.team,
                    d.a1,
                    d.a2,
                    d.stamina,
                    d.swing
                        .as_ref()
                        .map(|s| (s.map_body, s.local_anchor, s.rope_length)),
                ),
                None => Value::Null,
            })
            .collect();
        let projectiles: Vec<Value> = state
            .projectiles
            .iter()
            .map(|p| match p {
                Some(p) => json!([p.x, p.y, p.team]),
                None => Value::Null,
            })
            .collect();
        json!({
            "bodies": bodies,
            "discs": discs,
            "projectiles": projectiles,
        })
    }

    fn base_message(&self, kind: &str) -> Map<String, Value> {
        let mut msg = Map::new();
        msg.insert("type".into(), Value::from(kind));
        msg.insert("tick".into(), Value::from(self.tick));
        msg.insert("tps".into(), Value::from(self.tps));
        msg.insert("paused".into(), Value::from(self.paused));
        msg.insert("inputBits".into(), Value::from(self.input_bits));
        msg.insert("v1".into(), Self::compact_state_of_v1(self.v1.state()));
        msg.insert("v2".into(), Self::compact_state_of_v2(self.v2.state()));
        msg
    }

    fn state_message(&self, kind: &str, include_full: bool) -> String {
        let mut msg = self.base_message(kind);
        if include_full {
            msg.insert("fullState".into(), self.v1.to_value());
        }
        Value::Object(msg).to_string()
    }

    fn hello_message(&self) -> String {
        let mut msg = self.base_message("hello");
        msg.insert("map".into(), self.map_view.clone());
        msg.insert("gs".into(), self.gs.clone());
        msg.insert("fullState".into(), self.v1.to_value());
        Value::Object(msg).to_string()
    }

    fn broadcast(&mut self, text: String) {
        self.clients.retain(|c| c.tx.send(text.clone()).is_ok());
    }

    fn broadcast_state(&mut self) {
        let text = self.state_message("state", false);
        self.broadcast(text);
    }

    fn broadcast_control(&mut self) {
        let text = self.state_message("control", false);
        self.broadcast(text);
    }

    fn reset(&mut self) {
        self.v1 = V1Simulation::new(&self.initial, &self.map, &self.gs, &self.admin);
        self.v2 = V2Simulation::new(&self.initial, &self.map, &self.gs, &self.admin);
        self.tick = 0;
        let text = self.state_message("state", true);
        self.broadcast(text);
    }

    fn add_client(&mut self, tx: Sender<String>) -> u64 {
        let id = self.next_client_id;
        self.next_client_id += 1;
        let hello = self.hello_message();
        let _ = tx.send(hello);
        self.clients.push(Client { id, tx });
        id
    }

    fn remove_client(&mut self, id: u64) {
        self.clients.retain(|c| c.id != id);
    }

    fn handle_message(&mut self, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return;
        };
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "input" => {
                if let Some(bits) = v.get("bits").and_then(Value::as_u64) {
                    self.input_bits = (bits as u8) & INPUT_BITS_MASK;
                }
            }
            "set_tps" => {
                if let Some(tps) = v.get("tps").and_then(Value::as_f64) {
                    self.tps = tps.clamp(TPS_MIN, TPS_MAX);
                    self.broadcast_control();
                }
            }
            "set_paused" | "pause" => {
                if let Some(p) = v.get("paused").and_then(Value::as_bool) {
                    self.paused = p;
                } else if v.get("type").and_then(Value::as_str) == Some("pause") {
                    self.paused = !self.paused;
                }
                self.broadcast_control();
            }
            "step" => {
                self.step_once();
                self.broadcast_state();
            }
            "reset" => {
                self.reset();
            }
            _ => {}
        }
    }
}

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
}

fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    break;
                }
                if buf.len() > MAX_HTTP_HEADER {
                    return None;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let path = first.next()?.split('?').next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Some(HttpRequest {
        method,
        path,
        headers,
    })
}

struct ServerAssets {
    safe_trig: Vec<u8>,
    box2d: Vec<u8>,
    alpha2: Vec<u8>,
    map_raw: Vec<u8>,
}

impl ServerAssets {
    fn load(map_path: &std::path::Path) -> Self {
        fn read_candidates(paths: &[&str]) -> Vec<u8> {
            for p in paths {
                if let Ok(bytes) = std::fs::read(p) {
                    return bytes;
                }
            }
            eprintln!("warning: could not load reference asset (tried {paths:?})");
            Vec::new()
        }
        Self {
            safe_trig: read_candidates(&["work/ref/SafeTrig.js"]),
            box2d: read_candidates(&["work/ref/Box2DModuleGJMod.js"]),
            alpha2: read_candidates(&[
                "../client/builds/alpha2.test.js",
                "client/builds/alpha2.test.js",
                "../better-bonk-client/builds/alpha2.test.js",
                "better-bonk-client/builds/alpha2.test.js",
            ]),
            map_raw: std::fs::read(map_path).unwrap_or_default(),
        }
    }
}

fn static_asset<'a>(path: &str, assets: &'a ServerAssets) -> Option<(&'static str, &'a [u8])> {
    const JS: &str = "application/javascript; charset=utf-8";
    match path {
        "/" | "/index.html" => Some((
            "text/html; charset=utf-8",
            include_bytes!("../../web/index.html").as_slice(),
        )),
        "/app.js" => Some((JS, include_bytes!("../../web/app.js").as_slice())),
        "/style.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../../web/style.css").as_slice(),
        )),
        "/map.json" => Some(("application/json", assets.map_raw.as_slice())),
        "/js/SafeTrig.js" => Some((JS, assets.safe_trig.as_slice())),
        "/js/Box2DModuleGJMod.js" => Some((JS, assets.box2d.as_slice())),
        "/js/alpha2.test.js" => Some((JS, assets.alpha2.as_slice())),
        _ => None,
    }
}

fn write_http_response(stream: &mut TcpStream, response: &[u8]) {
    let _ = stream.write_all(response);
}

fn serve_static(mut stream: TcpStream, req: &HttpRequest, assets: &ServerAssets) {
    if req.method != "GET" && req.method != "HEAD" {
        write_http_response(&mut stream, HTTP_METHOD_NOT_ALLOWED);
        return;
    }
    if req.path == "/favicon.ico" {
        write_http_response(&mut stream, HTTP_NO_CONTENT);
        return;
    }
    let Some((content_type, body)) = static_asset(&req.path, assets) else {
        write_http_response(&mut stream, HTTP_NOT_FOUND);
        return;
    };
    if body.is_empty() {
        write_http_response(&mut stream, HTTP_NOT_FOUND);
        return;
    }
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if req.method == "GET" {
        let _ = stream.write_all(body);
    }
}

// ---------------------------------------------------------------------------
// WebSocket (RFC 6455) minimal server implementation
// ---------------------------------------------------------------------------

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xefcd_ab89;
    let mut h2: u32 = 0x98ba_dcfe;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xc3d2_e1f0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn ws_accept(key: &str) -> String {
    let mut data = Vec::with_capacity(key.len() + 36);
    data.extend_from_slice(key.as_bytes());
    data.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64_encode(&sha1(&data))
}

fn write_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    stream.flush()
}

fn read_ws_frame(stream: &mut TcpStream) -> io::Result<Option<(u8, bool, Vec<u8>)>> {
    let mut h = [0u8; 2];
    match stream.read_exact(&mut h) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let fin = (h[0] & 0x80) != 0;
    let opcode = h[0] & 0x0f;
    let masked = (h[1] & 0x80) != 0;
    let mut len = (h[1] & 0x7f) as u64;
    if len == 126 {
        let mut b = [0u8; 2];
        stream.read_exact(&mut b)?;
        len = u16::from_be_bytes(b) as u64;
    } else if len == 127 {
        let mut b = [0u8; 8];
        stream.read_exact(&mut b)?;
        len = u64::from_be_bytes(b);
    }
    if len > MAX_WS_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len as usize];
    stream.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok(Some((opcode, fin, payload)))
}

fn handle_ws(stream: TcpStream, shared: Arc<Mutex<Shared>>) {
    let writer_stream = match stream.try_clone() {
        Ok(s) => Arc::new(Mutex::new(s)),
        Err(_) => return,
    };
    let (tx, rx) = mpsc::channel::<String>();
    let client_id = {
        let mut g = shared.lock().unwrap();
        g.add_client(tx)
    };
    let writer_shared = writer_stream.clone();
    let writer = thread::spawn(move || {
        while let Ok(msg) = rx.recv() {
            let Ok(mut s) = writer_shared.lock() else {
                break;
            };
            if write_ws_frame(&mut s, 0x1, msg.as_bytes()).is_err() {
                break;
            }
        }
    });

    let mut stream = stream;
    let mut message = Vec::new();
    let mut message_opcode = 0u8;
    loop {
        let (opcode, fin, payload) = match read_ws_frame(&mut stream) {
            Ok(Some(frame)) => frame,
            _ => break,
        };
        let complete = match opcode {
            0x0 => {
                message.extend_from_slice(&payload);
                fin && message_opcode != 0
            }
            0x1 | 0x2 => {
                message.clear();
                message.extend_from_slice(&payload);
                message_opcode = opcode;
                fin
            }
            0x8 => break,
            0x9 => {
                if let Ok(mut s) = writer_stream.lock() {
                    let _ = write_ws_frame(&mut s, 0xA, &payload);
                }
                false
            }
            _ => false,
        };
        if complete {
            if message_opcode == 0x1 {
                let text = String::from_utf8_lossy(&message);
                let mut g = shared.lock().unwrap();
                g.handle_message(&text);
            }
            message.clear();
            message_opcode = 0;
        }
    }
    {
        let mut g = shared.lock().unwrap();
        g.remove_client(client_id);
    }
    let _ = writer.join();
}

fn handle_connection(mut stream: TcpStream, shared: Arc<Mutex<Shared>>, assets: Arc<ServerAssets>) {
    let Some(req) = read_http_request(&mut stream) else {
        return;
    };
    let is_ws = req
        .headers
        .get("upgrade")
        .map(|v| v.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false)
        && req.path == "/ws";
    if is_ws {
        let Some(key) = req.headers.get("sec-websocket-key") else {
            return;
        };
        let accept = ws_accept(key);
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if stream.write_all(response.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        handle_ws(stream, shared);
    } else {
        serve_static(stream, &req, &assets);
    }
}

fn parse_args() -> Result<(String, u16, PathBuf, f64), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut host = DEFAULT_HOST.to_string();
    let mut port = DEFAULT_PORT;
    let mut map_path: Option<PathBuf> = None;
    let mut tps = DEFAULT_TPS;
    let mut i = 0usize;
    while i < args.len() {
        let next = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("missing value for {}", args[*i - 1]))
        };
        match args[i].as_str() {
            "--host" => host = next(&mut i)?,
            "--port" => {
                port = next(&mut i)?
                    .parse()
                    .map_err(|_| "invalid --port".to_string())?
            }
            "--map" => map_path = Some(PathBuf::from(next(&mut i)?)),
            "--tps" => {
                tps = next(&mut i)?
                    .parse::<f64>()
                    .map_err(|_| "invalid --tps".to_string())?
                    .clamp(TPS_MIN, TPS_MAX)
            }
            "-h" | "--help" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}\n{}", usage())),
        }
        i += 1;
    }
    let map_path = match map_path {
        Some(p) => p,
        None => find_default_map()
            .ok_or_else(|| "could not locate WDB.json (pass --map FILE.json)".to_string())?,
    };
    Ok((host, port, map_path, tps))
}

fn main() {
    let (host, port, map_path, initial_tps) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let map = Arc::new(MapFile::load(&map_path).expect("load map"));
    let assets = Arc::new(ServerAssets::load(&map_path));
    let seed = make_initial(&map);
    let shared = Arc::new(Mutex::new(Shared::new(map, seed, initial_tps)));

    let loop_shared = shared.clone();
    thread::spawn(move || {
        let mut next = Instant::now();
        loop {
            let (paused, tps) = {
                let g = loop_shared.lock().unwrap();
                (g.paused, g.tps)
            };
            let now = Instant::now();
            if paused {
                thread::sleep(Duration::from_millis(5));
                next = Instant::now();
                continue;
            }
            if now < next {
                let wait = (next - now).min(Duration::from_millis(5));
                thread::sleep(wait);
                continue;
            }
            {
                let mut g = loop_shared.lock().unwrap();
                if !g.paused {
                    g.step_once();
                    g.broadcast_state();
                }
            }
            let period = Duration::from_secs_f64(1.0 / tps.max(1.0));
            next += period;
            let now = Instant::now();
            if next < now {
                next = now;
            }
        }
    });

    let addr = format!("{host}:{port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("failed to bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "web game server listening on http://{addr} (map: {})",
        map_path.display()
    );
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                let shared = shared.clone();
                let assets = assets.clone();
                thread::spawn(move || handle_connection(stream, shared, assets));
            }
            Err(e) => eprintln!("accept error: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_known_vector() {
        let digest = sha1(b"abc");
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn base64_encode_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
    }

    #[test]
    fn ws_accept_rfc_example() {
        assert_eq!(
            ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }
}
