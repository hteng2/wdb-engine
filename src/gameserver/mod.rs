//! bonk.io game-server client: Socket.IO v2 / Engine.IO v3 over the game
//! server's WebSocket endpoint (`wss://<server>.bonk.io/socket.io/`).
//!
//! Implements the real bonk.io lobby and live-match endpoint protocol (room
//! create/join, player list, chat, teams, ready state, game settings, map
//! messages, timesync, host `triggerStart`, join-in-progress `informInGame` /
//! `recvInGame`, 30 Hz input relay and admin frames) used by the reference
//! client, with reference-shaped PSON GameState snapshots (see
//! `src/game/netmatch.rs`).

use crate::bonk2::CLIENT_VERSION;
use crate::game::avatar::Avatar;
use crate::game::codec::encode_map_string;
use crate::game::codec::{decode_map_string, decode_state_string, encode_state_string};
use crate::game::map::MapFile;
use crate::game::netmatch::{AdminFrame, NetMatch, NetPlayerMeta};
use crate::game::session::PlayerInput;
use crate::p2p::{P2pEvent, P2pService};
use crate::ws::{WsClient, WsEvent};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod client;
mod events;
#[cfg(test)]
mod tests;

// Server -> client event ids (from builds/alpha2.readable.js).
pub const EV_GOT_PING_DATA: u32 = 1;
pub const EV_CREATED_ROOM: u32 = 2;
pub const EV_JOINED_ROOM: u32 = 3;
pub const EV_NEW_PLAYER_JOINED: u32 = 4;
pub const EV_PLAYER_LEFT: u32 = 5;
pub const EV_HOST_LEFT: u32 = 6;
pub const EV_RECV_INPUTS: u32 = 7;
pub const EV_READY_CHANGE: u32 = 8;
pub const EV_READY_RESET: u32 = 9;
pub const EV_PLAYER_MUTED: u32 = 10;
pub const EV_PLAYER_UNMUTED: u32 = 11;
pub const EV_NAME_CHANGE: u32 = 12;
pub const EV_RETURN_TO_LOBBY: u32 = 13;
pub const EV_SCHEDULE_GAME_START: u32 = 15;
pub const EV_STATUS: u32 = 16;
pub const EV_TEAM_CHANGE: u32 = 18;
pub const EV_TEAM_LOCK_CHANGE: u32 = 19;
pub const EV_CHAT_MESSAGE: u32 = 20;
pub const EV_RECV_IN_LOBBY: u32 = 21;
pub const EV_TIMESYNC: u32 = 23;
pub const EV_KICKED: u32 = 24;
pub const EV_MAP_REORDER: u32 = 25;
pub const EV_CHANGE_GAMO: u32 = 26;
pub const EV_CHANGE_WL: u32 = 27;
pub const EV_MAP_DELETE: u32 = 28;
pub const EV_MAP_ADD: u32 = 29;
pub const EV_TYPING: u32 = 30;
pub const EV_ADMIN_INPUTS: u32 = 31;
pub const EV_AFK_WARN: u32 = 32;
pub const EV_MAP_SUGGEST: u32 = 33;
pub const EV_MAP_SUGGEST_CLIENT: u32 = 34;
pub const EV_CHANGE_MODE: u32 = 35;
pub const EV_TEAM_SETTINGS_CHANGE: u32 = 39;
pub const EV_ARM_RECORD: u32 = 40;
pub const EV_COUNTDOWN: u32 = 43;
pub const EV_COUNTDOWN_ABORTED: u32 = 44;
pub const EV_HOST_CHANGE: u32 = 41;
pub const EV_RECV_IN_GAME: u32 = 48;

// Client -> server event ids.
pub const CMD_TEST_PING: u32 = 1;
pub const CMD_PING_REPLY: u32 = 2;
pub const CMD_GET_DEBUG: u32 = 3;
pub const CMD_SEND_INPUTS: u32 = 4;
pub const CMD_TRIGGER_START: u32 = 5;
pub const CMD_CHANGE_OWN_TEAM: u32 = 6;
pub const CMD_DO_TEAM_LOCK: u32 = 7;
pub const CMD_SILENCE_PLAYER: u32 = 8;
pub const CMD_BAN_PLAYER: u32 = 9;
pub const CMD_CHAT_MESSAGE: u32 = 10;
pub const CMD_INFORM_IN_LOBBY: u32 = 11;
pub const CMD_CREATE_ROOM: u32 = 12;
pub const CMD_JOIN_ROOM: u32 = 13;
pub const CMD_SEND_RETURN_TO_LOBBY: u32 = 14;
pub const CMD_SET_READY: u32 = 16;
pub const CMD_TIMESYNC: u32 = 18;
pub const CMD_ALL_READY_RESET: u32 = 17;
pub const CMD_SEND_MAP_REORDER: u32 = 19;
pub const CMD_SEND_GAMO: u32 = 20;
pub const CMD_SEND_WL: u32 = 21;
pub const CMD_SEND_MAP_DELETE: u32 = 22;
pub const CMD_SEND_MAP_ADD: u32 = 23;
pub const CMD_SEND_TYPING: u32 = 24;
pub const CMD_SEND_ADMIN_INPUTS: u32 = 25;
pub const CMD_CHANGE_OTHER_TEAM: u32 = 26;
pub const CMD_SEND_MAP_SUGGEST: u32 = 27;
pub const CMD_SEND_CHANGE_MODE: u32 = 28;
pub const CMD_SEND_BALANCE: u32 = 29;
pub const CMD_VERSION_CHECK: u32 = 30;
pub const CMD_DEBUG_WINNER: u32 = 31;
pub const CMD_TEAM_SETTINGS_CHANGE: u32 = 32;
pub const CMD_SEND_ARM_RECORD: u32 = 33;
pub const CMD_SEND_HOST_CHANGE: u32 = 34;
pub const CMD_SEND_FRIENDED: u32 = 35;
pub const CMD_SEND_START_COUNTDOWN: u32 = 36;
pub const CMD_SEND_ABORT_COUNTDOWN: u32 = 37;
pub const CMD_SEND_REQ_XP: u32 = 38;
pub const CMD_SEND_MAP_VOTE: u32 = 39;
pub const CMD_INFORM_IN_GAME: u32 = 40;
pub const CMD_GET_PRE_VOTE: u32 = 41;
pub const CMD_GET_MORE_QUICK_MAPS: u32 = 42;
pub const CMD_UPDATE_RC: u32 = 43;
pub const CMD_TABBED: u32 = 44;
pub const CMD_DESYNC_TEST: u32 = 45;
pub const CMD_SEND_DESYNC_RES: u32 = 46;
pub const CMD_SEND_ROUND_COMPLETE: u32 = 47;
pub const CMD_SEND_NO_HOST_SWAP: u32 = 50;
pub const CMD_SEND_ROOM_NAME: u32 = 52;
pub const CMD_SEND_ROOM_PASS: u32 = 53;

// ---------------------------------------------------------------------------
// Socket.IO / Engine.IO transport
// ---------------------------------------------------------------------------

pub struct GameSocket {
    ws: WsClient,
    host: String,
    connected: bool,
    ping_interval: Duration,
    ping_timeout: Duration,
    last_ping: Instant,
    awaiting_pong: Option<Instant>,
    pending_out: VecDeque<String>,
    events: VecDeque<Vec<Value>>,
    next_ack_id: u64,
    acks: HashMap<u64, Value>,
    pub closed: Option<String>,
}

impl GameSocket {
    /// Connect to `wss://<server>.bonk.io/socket.io/` (falling back to
    /// `.multiplayer.gg`, matching the reference host selection).
    pub fn connect_server(server: &str) -> Result<Self, String> {
        let hosts: Vec<String> = if server.contains('.') {
            vec![server.to_string()]
        } else {
            vec![
                format!("{}.multiplayer.gg", server),
                format!("{}.bonk.io", server),
            ]
        };
        let mut last_err = String::from("no game server host");
        for host in hosts {
            // Local 127.0.0.1 / localhost targets are used by tests and run
            // over plain ws://; everything else uses the real wss:// endpoint.
            let scheme = if host.starts_with("127.0.0.1") || host.starts_with("localhost") {
                "ws"
            } else {
                "wss"
            };
            let url = format!("{}://{}/socket.io/?EIO=3&transport=websocket", scheme, host);
            match WsClient::connect(&url) {
                Ok(ws) => {
                    let mut sock = Self {
                        ws,
                        host: host.clone(),
                        connected: false,
                        ping_interval: Duration::from_millis(25000),
                        ping_timeout: Duration::from_millis(60000),
                        last_ping: Instant::now(),
                        awaiting_pong: None,
                        pending_out: VecDeque::new(),
                        events: VecDeque::new(),
                        next_ack_id: 1,
                        acks: HashMap::new(),
                        closed: None,
                    };
                    // Wait for engine.io open + socket.io connect.
                    let deadline = Instant::now() + Duration::from_secs(8);
                    while !sock.connected && sock.closed.is_none() {
                        if Instant::now() >= deadline {
                            last_err = format!("socket.io connect timeout on {}", host);
                            break;
                        }
                        sock.pump(Duration::from_millis(20));
                    }
                    if sock.connected {
                        return Ok(sock);
                    }
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    fn send_raw(&mut self, s: &str) {
        self.ws.send_text(s.to_string());
    }

    fn queue_or_send(&mut self, socket_packet: String) {
        if self.connected {
            self.send_raw(&socket_packet);
        } else {
            self.pending_out.push_back(socket_packet);
        }
    }

    /// Emit a socket.io event with JSON arguments.
    pub fn emit(&mut self, event: u32, args: Vec<Value>) {
        let mut arr = vec![json!(event)];
        arr.extend(args);
        if let Ok(body) = serde_json::to_string(&arr) {
            self.queue_or_send(format!("42{}", body));
        }
    }

    /// Emit a socket.io event requesting an acknowledgement. Returns the ack
    /// id; the server's `43<id>[...]` reply is stored and can be read with
    /// `take_ack`.
    pub fn emit_with_ack(&mut self, event: u32, args: Vec<Value>) -> u64 {
        let id = self.next_ack_id;
        self.next_ack_id += 1;
        let mut arr = vec![json!(event)];
        arr.extend(args);
        if let Ok(body) = serde_json::to_string(&arr) {
            self.queue_or_send(format!("42{}{}", id, body));
        }
        id
    }

    pub fn take_ack(&mut self, id: u64) -> Option<Value> {
        self.acks.remove(&id)
    }

    /// Read available frames, handle Engine.IO ping/pong and collect
    /// Socket.IO event arrays.
    pub fn pump(&mut self, wait: Duration) {
        if let Some(ev) = self.ws.recv_timeout(wait) {
            self.handle_ws_event(ev);
        }
        while let Some(ev) = self.ws.try_recv() {
            self.handle_ws_event(ev);
        }
        // Engine.IO v3 heartbeat: client sends ping "2" every pingInterval.
        if self.connected {
            if self.last_ping.elapsed() >= self.ping_interval {
                if self.awaiting_pong.is_none() {
                    self.send_raw("2");
                    self.awaiting_pong = Some(Instant::now());
                }
                self.last_ping = Instant::now();
            }
            if let Some(t) = self.awaiting_pong {
                if t.elapsed() > self.ping_timeout + self.ping_interval {
                    self.closed = Some("ping timeout".into());
                    self.connected = false;
                }
            }
        }
    }

    fn handle_ws_event(&mut self, ev: WsEvent) {
        match ev {
            WsEvent::Opened => {}
            WsEvent::Text(text) => {
                for pkt in text.split('\u{1e}') {
                    if !pkt.is_empty() {
                        self.handle_engine_packet(pkt);
                    }
                }
            }
            WsEvent::Binary(_) => {}
            WsEvent::Closed(r) => {
                self.closed = Some(r);
                self.connected = false;
            }
            WsEvent::Error(e) => {
                self.closed = Some(e);
                self.connected = false;
            }
        }
    }

    fn handle_engine_packet(&mut self, pkt: &str) {
        let b = pkt.as_bytes();
        if b.is_empty() {
            return;
        }
        match b[0] {
            b'0' => {
                // Engine.IO open: {sid, upgrades, pingInterval, pingTimeout}
                if let Ok(v) = serde_json::from_str::<Value>(&pkt[1..]) {
                    if let Some(pi) = v.get("pingInterval").and_then(Value::as_u64) {
                        self.ping_interval = Duration::from_millis(pi.max(1000));
                    }
                    if let Some(pt) = v.get("pingTimeout").and_then(Value::as_u64) {
                        self.ping_timeout = Duration::from_millis(pt.max(1000));
                    }
                    self.last_ping = Instant::now();
                }
            }
            b'1' => {
                self.closed = Some("engine.io close".into());
                self.connected = false;
            }
            b'2' => self.send_raw("3"),
            b'3' => self.awaiting_pong = None,
            b'4' => {
                // Socket.IO packet
                let rest = &pkt[1..];
                let rb = rest.as_bytes();
                if rb.is_empty() {
                    return;
                }
                match rb[0] {
                    b'0' => {
                        // CONNECT (default namespace) — server sends 40[{"sid":...}]
                        self.connected = true;
                        self.last_ping = Instant::now();
                        self.awaiting_pong = None;
                        while let Some(p) = self.pending_out.pop_front() {
                            self.send_raw(&p);
                        }
                    }
                    b'1' => {
                        self.connected = false;
                        self.closed = Some("server disconnect".into());
                    }
                    b'2' => {
                        // EVENT: "42" + optional ack id + JSON array
                        let body = &rest[1..];
                        let json_part = strip_leading_digits(body);
                        if let Ok(v) = serde_json::from_str::<Value>(json_part) {
                            if let Some(arr) = v.as_array() {
                                self.events.push_back(arr.clone());
                            }
                        }
                    }
                    b'3' => {
                        // ACK: "43" + ack id digits + JSON args
                        let body = &rest[1..];
                        let digits_end = body
                            .bytes()
                            .position(|c| !c.is_ascii_digit())
                            .unwrap_or(body.len());
                        if let Ok(id) = body[..digits_end].parse::<u64>() {
                            let json_part = &body[digits_end..];
                            let val =
                                serde_json::from_str::<Value>(json_part).unwrap_or(Value::Null);
                            self.acks.insert(id, val);
                        }
                    }
                    b'4' => {
                        self.closed = Some("socket.io error".into());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn drain_events(&mut self) -> Vec<Vec<Value>> {
        self.events.drain(..).collect()
    }
}

fn strip_leading_digits(s: &str) -> &str {
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    &s[i..]
}

// ---------------------------------------------------------------------------
// Wire helpers
// ---------------------------------------------------------------------------

fn avatar_to_wire(av: &Avatar) -> Value {
    let layers: Vec<Value> = av
        .layers
        .iter()
        .map(|l| {
            json!({
                "id": l.id,
                "scale": l.scale,
                "angle": l.angle,
                "x": l.x,
                "y": l.y,
                "flipX": l.flip_x,
                "flipY": l.flip_y,
                "color": l.color,
            })
        })
        .collect();
    json!({ "bc": av.bc, "layers": layers })
}

fn avatar_from_wire(v: &Value) -> Avatar {
    let bc = v.get("bc").and_then(Value::as_u64).unwrap_or(0x448aff) as u32;
    let mut layers = Vec::new();
    if let Some(arr) = v.get("layers").and_then(Value::as_array) {
        for l in arr.iter().take(16) {
            layers.push(crate::game::avatar::AvatarLayer {
                id: l.get("id").and_then(Value::as_u64).unwrap_or(1) as u32,
                scale: l.get("scale").and_then(Value::as_f64).unwrap_or(0.25) as f32,
                angle: l.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                x: l.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                y: l.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                flip_x: l.get("flipX").and_then(Value::as_bool).unwrap_or(false),
                flip_y: l.get("flipY").and_then(Value::as_bool).unwrap_or(false),
                color: l.get("color").and_then(Value::as_u64).unwrap_or(0) as u32,
            });
        }
    }
    let mut av = Avatar { bc, layers };
    av.make_safe();
    av
}

// ---------------------------------------------------------------------------
// Lobby model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct LobbyPlayerInfo {
    pub id: usize,
    pub peer_id: String,
    pub user_name: String,
    pub guest: bool,
    pub team: u32,
    pub level: u32,
    pub ready: bool,
    pub avatar: Avatar,
    pub muted: bool,
    pub ping: u32,
}

#[derive(Clone, Debug)]
pub struct LobbySettings {
    pub ga: String,
    pub mo: String,
    pub wl: u32,
    pub q: Value,
    pub tl: bool,
    pub teams_enabled: bool,
    pub bal: Value,
    pub map: Option<MapFile>,
    pub map_raw: Value,
    pub map_name: String,
    pub map_author: String,
}

impl Default for LobbySettings {
    fn default() -> Self {
        Self {
            ga: "b".into(),
            mo: "b".into(),
            wl: 3,
            q: Value::Bool(false),
            tl: false,
            teams_enabled: false,
            bal: json!([]),
            map: None,
            map_raw: Value::Null,
            map_name: String::new(),
            map_author: String::new(),
        }
    }
}

impl LobbySettings {
    pub fn from_value(v: &Value) -> Self {
        let mut s = Self::default();
        if let Some(ga) = v.get("ga").and_then(Value::as_str) {
            s.ga = ga.to_string();
        }
        if let Some(mo) = v.get("mo").and_then(Value::as_str) {
            s.mo = mo.to_string();
        }
        if let Some(wl) = v.get("wl").and_then(Value::as_u64) {
            s.wl = (wl as u32).min(999);
        }
        if let Some(q) = v.get("q") {
            s.q = q.clone();
        }
        s.tl = v.get("tl").and_then(Value::as_bool).unwrap_or(false);
        s.teams_enabled = v.get("tea").and_then(Value::as_bool).unwrap_or(false);
        if let Some(bal) = v.get("bal") {
            s.bal = bal.clone();
        }
        if let Some(map) = v.get("map") {
            if map.is_object() {
                s.set_map_object(map.clone());
            } else if let Some(enc) = map.as_str() {
                if !enc.is_empty() {
                    if let Ok(mf) = decode_map_string(enc) {
                        s.map_name = mf.meta.name.clone();
                        s.map_author = mf.meta.author.clone();
                        s.map = Some(mf);
                        s.map_raw = map.clone();
                    }
                }
            }
        }
        s
    }

    pub fn set_map_object(&mut self, raw: Value) {
        if let Some(enc) = raw.as_str() {
            if let Ok(mf) = decode_map_string(enc) {
                self.map_name = mf.meta.name.clone();
                self.map_author = mf.meta.author.clone();
                // Lobby `informInLobby` carries the decoded database object
                // (reference `args27[2].map`), not the encoded string.
                self.map_raw = mf.to_db_json();
                self.map = Some(mf);
                return;
            }
        }
        if let Ok(mf) = serde_json::from_value::<MapFile>(raw.clone()) {
            self.map_name = mf.meta.name.clone();
            self.map_author = mf.meta.author.clone();
            self.map = Some(mf);
            self.map_raw = raw;
        } else {
            self.map_raw = raw;
        }
    }

    pub fn to_wire(&self) -> Value {
        json!({
            "map": self.map_raw,
            "gt": 2,
            "wl": self.wl,
            "q": self.q,
            "tl": self.tl,
            "tea": self.teams_enabled,
            "ga": self.ga,
            "mo": self.mo,
            "bal": self.bal,
        })
    }

    pub fn mode_label(&self) -> &'static str {
        match self.mo.as_str() {
            "b" => "Classic",
            "bs" => "Simple",
            "sp" => "Grapple",
            "ar" => "Arrows",
            "ard" => "Death Arrows",
            "v" => "VTOL",
            "f" => "Football",
            _ => "Custom",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClientIdentity {
    pub name: String,
    pub guest: bool,
    pub token: String,
    pub dbid: u64,
    pub level: u32,
    pub avatar: Avatar,
    pub latitude: f64,
    pub longitude: f64,
    pub country: String,
}

impl Default for ClientIdentity {
    fn default() -> Self {
        Self {
            name: "Player".into(),
            guest: true,
            token: String::new(),
            dbid: 0,
            level: 1,
            avatar: Avatar::default(),
            latitude: 0.0,
            longitude: 0.0,
            country: "na".into(),
        }
    }
}

pub struct RoomOptions {
    pub room_name: String,
    pub max_players: u32,
    pub password: String,
    pub min_level: u32,
    pub max_level: u32,
    pub hidden: bool,
    pub map_raw: Option<Value>,
}

impl Default for RoomOptions {
    fn default() -> Self {
        Self {
            room_name: "Bonk.io room".into(),
            max_players: 8,
            password: String::new(),
            min_level: 0,
            max_level: 999,
            hidden: false,
            map_raw: None,
        }
    }
}

fn try_start_p2p(host: &str) -> (Option<P2pService>, String) {
    if !crate::p2p::enabled() {
        return (None, String::new());
    }
    let loopback = host.starts_with("127.0.0.1") || host.starts_with("localhost");
    if loopback && std::env::var("BONK_P2P_LOCAL").ok().as_deref() != Some("1") {
        return (None, String::new());
    }
    match P2pService::start(host) {
        Ok(s) => {
            let id = s.local_id.clone();
            (Some(s), id)
        }
        Err(e) => {
            eprintln!(
                "bonk-game: P2P unavailable ({}); using server relay only",
                e
            );
            (None, String::new())
        }
    }
}

fn unix_now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

struct PendingSync {
    rpc_id: u64,
    #[allow(dead_code)]
    ack_id: u64,
    sent: Instant,
}

/// One received input message (P2P or server relay), tracked by its sequence
/// counter so duplicates and P2P-only messages can be resolved like the
/// reference wrapper's `receivedMessages`.
#[derive(Clone, Debug)]
struct P2pMsgRecord {
    frame: u32,
    time: Instant,
    p2p: bool,
    node: bool,
    p2p_ignored: bool,
    reverted: bool,
}

/// Live-match netcode state: simulation plus reconnect/revert bookkeeping.
pub struct NetSession {
    pub m: NetMatch,
    /// Server clock (unix ms) at which frame 0 started.
    pub start_time_ms: f64,
    pub local_bits: u8,
    pub last_rc: u32,
    pub last_my_score: u32,
    pub our_team: usize,
    pub finished: bool,
}

/// Live lobby connection to a bonk.io game server room.
pub struct GameClient {
    sock: GameSocket,
    pub identity: ClientIdentity,
    pub server: String,
    pub address: String,
    pub room_name: String,
    pub you: usize,
    pub host_id: usize,
    pub players: Vec<Option<LobbyPlayerInfo>>,
    pub settings: LobbySettings,
    /// (sender name, message, local time `[HH:MM:SS]`)
    pub chat: VecDeque<(String, String, String)>,
    pub status: String,
    pub in_lobby: bool,
    pub countdown: Option<u32>,
    /// Host-side start countdown: (next number to broadcast, when it is due).
    host_countdown: Option<(u32, Instant)>,
    pub game_start: Option<Vec<Value>>,
    pub updated: u64,

    // --- live match netcode ---
    pub net: Option<NetSession>,
    pub time_offset_ms: f64,
    pub time_synced: bool,
    rpc_id: u64,
    pending_sync: Vec<PendingSync>,
    last_sync: Instant,
    pub net_messages: VecDeque<String>,
    pub random: Value,
    local_bits_pending: u8,

    // --- P2P (PeerJS + WebRTC data channels) ---
    pub p2p: Option<P2pService>,
    pub our_peer_id: String,
    pub p2p_info: String,
    p2p_by_player: HashMap<usize, String>,
    player_by_peer: HashMap<String, usize>,
    p2p_messages: Vec<HashMap<u64, P2pMsgRecord>>,
    p2p_reverts: Vec<u32>,
    p2p_ban_level: Vec<u32>,
    p2p_ban_until: Vec<Option<Instant>>,
    last_p2p_sweep: Instant,
    pending_inputs: Vec<(usize, u32, u8)>,
    input_counter: u64,
}

fn current_time_hms() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return "--:--:--".into();
        }
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// Extract the boolean payload of the `teamSettingsChange` event. The server
/// sends a bare boolean; accept a numeric flag or `{t: bool}` object too for
/// robustness across server revisions.
fn parse_team_toggle(args: &[Value]) -> Option<bool> {
    fn extract(v: &Value) -> Option<bool> {
        match v {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => n.as_i64().map(|x| x != 0),
            Value::Object(m) => m.get("t").or_else(|| m.get("tea")).and_then(extract),
            _ => None,
        }
    }
    args.iter().find_map(extract)
}

fn parse_input_bits(v: Option<&Value>) -> Option<u8> {
    match v? {
        Value::Number(n) => Some(n.as_u64().unwrap_or(0) as u8),
        Value::Object(map) => {
            let b = |k: &str| map.get(k).and_then(Value::as_bool).unwrap_or(false);
            let mut bits = 0u8;
            if b("left") {
                bits |= 1;
            }
            if b("right") {
                bits |= 2;
            }
            if b("up") {
                bits |= 4;
            }
            if b("down") {
                bits |= 8;
            }
            if b("action") || b("heavy") {
                bits |= 16;
            }
            if b("action2") {
                bits |= 32;
            }
            Some(bits)
        }
        _ => None,
    }
}

fn latest_input(m: &NetMatch, lobby_id: usize, frame: u32) -> Option<u8> {
    let hist = m.inputs.get(lobby_id)?;
    if hist.is_empty() {
        return None;
    }
    let start = (frame as usize).min(hist.len() - 1);
    for f in (0..=start).rev() {
        if let Some(b) = hist[f] {
            return Some(b);
        }
    }
    None
}

fn parse_lobby_player(id: usize, p: &Value) -> Option<LobbyPlayerInfo> {
    if p.is_null() {
        return None;
    }
    Some(LobbyPlayerInfo {
        id,
        peer_id: p
            .get("peerID")
            .and_then(Value::as_str)
            .or_else(|| p.get("peerId").and_then(Value::as_str))
            .unwrap_or("")
            .to_string(),
        user_name: p
            .get("userName")
            .and_then(Value::as_str)
            .or_else(|| p.get("name").and_then(Value::as_str))
            .unwrap_or("Player")
            .to_string(),
        guest: p.get("guest").and_then(Value::as_bool).unwrap_or(false),
        team: p.get("team").and_then(Value::as_u64).unwrap_or(0) as u32,
        level: p.get("level").and_then(Value::as_u64).unwrap_or(1) as u32,
        ready: p.get("ready").and_then(Value::as_bool).unwrap_or(false),
        avatar: p.get("avatar").map(avatar_from_wire).unwrap_or_default(),
        muted: p.get("mute").and_then(Value::as_bool).unwrap_or(false),
        ping: 105,
    })
}
