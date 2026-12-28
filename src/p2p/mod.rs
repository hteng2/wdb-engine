//! PeerJS signalling + WebRTC data channels for bonk.io P2P input transport.
//!
//! Mirrors the reference client (`js/peer.min.js` + the `D` network wrapper):
//! - fetch a peer id from `https://<server>/myapp/peerjs/id`
//! - open the PeerJS signalling WebSocket at `wss://<server>/myapp/peerjs`
//! - exchange OFFER/ANSWER/CANDIDATE messages with other room members
//! - run WebRTC (ICE/DTLS/SCTP) through `str0m` over a local UDP socket
//! - carry `{i, f, c}` input messages encoded with BinaryPack
//!
//! The game server's node relay remains the authoritative fallback: input
//! packets are always sent to both, and the game client deduplicates by the
//! sequence counter `c` (see `gameserver.rs`).

use crate::ws::{WsClient, WsEvent};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::net::Protocol;
use str0m::{Candidate, Event, Input, Output, Rtc};

const PEER_PATH: &str = "/myapp";
const PEER_KEY: &str = "peerjs";

static RNG_STATE: AtomicU64 = AtomicU64::new(0x9e3779b97f4a7c15);

fn rand_u64() -> u64 {
    let mut x = RNG_STATE.load(Ordering::Relaxed);
    loop {
        let next = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        match RNG_STATE.compare_exchange_weak(x, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => {
                // Mix with the clock so separate processes don't repeat.
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                return next ^ t.rotate_left(17);
            }
            Err(cur) => x = cur,
        }
    }
}

/// PeerJS `util.randomToken()`-style token.
fn random_token() -> String {
    const CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = String::new();
    for _ in 0..16 {
        let r = rand_u64();
        out.push(CHARS[(r % CHARS.len() as u64) as usize] as char);
    }
    out
}

fn is_loopback_host(host: &str) -> bool {
    host.starts_with("127.0.0.1") || host.starts_with("localhost")
}

/// Pick a local interface address for the ICE host candidate. Falls back to
/// loopback when no route is available (e.g. offline sandbox).
fn local_ip() -> IpAddr {
    for target in ["8.8.8.8:80", "1.1.1.1:80", "10.255.255.255:80"] {
        if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
            if s.connect(target).is_ok() {
                if let Ok(a) = s.local_addr() {
                    if !a.ip().is_unspecified() && !a.ip().is_loopback() {
                        return a.ip();
                    }
                }
            }
        }
    }
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn fetch_peer_id(host: &str, scheme: &str) -> Result<String, String> {
    let url = format!(
        "{}://{}{}/{}/id?ts={}",
        scheme,
        host,
        PEER_PATH,
        PEER_KEY,
        rand_u64()
    );
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(4))
        .timeout_write(Duration::from_secs(4))
        .redirects(0)
        .build();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("peer id request failed: {}", e))?;
    let text = resp
        .into_string()
        .map_err(|e| format!("peer id read failed: {}", e))?;
    let id = text.trim().to_string();
    if id.is_empty() {
        return Err("peer server returned an empty id".into());
    }
    Ok(id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum P2pEvent {
    /// A data channel to `peer` opened and is ready for binary messages.
    Open { peer: String },
    /// Binary data arrived from `peer` (a BinaryPack-encoded input message).
    Data { peer: String, data: Vec<u8> },
    /// The connection to `peer` closed or failed.
    Closed { peer: String },
}

struct PeerConn {
    peer: String,
    connection_id: String,
    rtc: Rtc,
    socket: UdpSocket,
    channel: Option<str0m::channel::ChannelId>,
    pending_offer: Option<SdpPendingOffer>,
    open: bool,
    created: Instant,
    closing: bool,
}

impl PeerConn {
    fn bind_socket(loopback: bool) -> Result<UdpSocket, String> {
        let ip = if loopback {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            local_ip()
        };
        let socket = UdpSocket::bind(SocketAddr::new(ip, 0))
            .or_else(|_| UdpSocket::bind("0.0.0.0:0"))
            .map_err(|e| format!("bind udp: {}", e))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("nonblocking udp: {}", e))?;
        Ok(socket)
    }

    fn new_offer(
        peer: &str,
        connection_id: &str,
        loopback: bool,
    ) -> Result<(Self, String), String> {
        let socket = Self::bind_socket(loopback)?;
        let addr = socket.local_addr().map_err(|e| e.to_string())?;
        let mut rtc = Rtc::builder().build(Instant::now());
        let cand = Candidate::host(addr, "udp").map_err(|e| e.to_string())?;
        rtc.add_local_candidate(cand);
        let mut change = rtc.sdp_api();
        let cid = change.add_channel(connection_id.to_string());
        let (offer, pending) = change
            .apply()
            .ok_or_else(|| "failed to create SDP offer".to_string())?;
        let sdp = offer.to_sdp_string();
        let conn = Self {
            peer: peer.to_string(),
            connection_id: connection_id.to_string(),
            rtc,
            socket,
            channel: Some(cid),
            pending_offer: Some(pending),
            open: false,
            created: Instant::now(),
            closing: false,
        };
        Ok((conn, sdp))
    }

    fn new_answer(
        peer: &str,
        connection_id: &str,
        remote_sdp: &str,
        loopback: bool,
    ) -> Result<(Self, String), String> {
        let offer = SdpOffer::from_sdp_string(remote_sdp)
            .map_err(|e| format!("bad remote offer: {}", e))?;
        let socket = Self::bind_socket(loopback)?;
        let addr = socket.local_addr().map_err(|e| e.to_string())?;
        let mut rtc = Rtc::builder().build(Instant::now());
        let cand = Candidate::host(addr, "udp").map_err(|e| e.to_string())?;
        rtc.add_local_candidate(cand);
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|e| format!("accept offer: {}", e))?;
        let sdp = answer.to_sdp_string();
        let conn = Self {
            peer: peer.to_string(),
            connection_id: connection_id.to_string(),
            rtc,
            socket,
            channel: None,
            pending_offer: None,
            open: false,
            created: Instant::now(),
            closing: false,
        };
        Ok((conn, sdp))
    }

    fn send(&mut self, data: &[u8]) -> bool {
        if !self.open {
            return false;
        }
        let Some(cid) = self.channel else {
            return false;
        };
        match self.rtc.channel(cid) {
            Some(mut ch) => ch.write(true, data).unwrap_or(false),
            None => false,
        }
    }

    /// Read UDP datagrams, advance timers and process str0m outputs/events.
    /// Returns false when the connection should be removed.
    fn drive(&mut self, events: &mut VecDeque<P2pEvent>) -> bool {
        // str0m initialises DTLS only once the remote SDP is known; polling the
        // offerer before the answer arrives would drive uninitialised DTLS.
        if self.pending_offer.is_some() {
            if self.created.elapsed() > Duration::from_secs(25) {
                events.push_back(P2pEvent::Closed {
                    peer: self.peer.clone(),
                });
                return false;
            }
            return true;
        }
        let mut buf = [0u8; 2048];
        let local = self.socket.local_addr().ok();
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((n, src)) => {
                    let dst = local.unwrap_or(src);
                    if let Ok(recv) = str0m::net::Receive::new(Protocol::Udp, src, dst, &buf[..n]) {
                        let _ = self.rtc.handle_input(Input::Receive(Instant::now(), recv));
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(_)) => break,
                Ok(Output::Transmit(t)) => {
                    let data: Vec<u8> = t.contents.into();
                    let _ = self.socket.send_to(&data, t.destination);
                }
                Ok(Output::Event(ev)) => match ev {
                    Event::ChannelOpen(cid, _label) => {
                        self.channel = Some(cid);
                        self.open = true;
                        events.push_back(P2pEvent::Open {
                            peer: self.peer.clone(),
                        });
                    }
                    Event::ChannelData(d) => {
                        events.push_back(P2pEvent::Data {
                            peer: self.peer.clone(),
                            data: d.data,
                        });
                    }
                    Event::ChannelClose(_) => {
                        self.open = false;
                        self.closing = true;
                    }
                    _ => {}
                },
                Err(_) => {
                    self.closing = true;
                    break;
                }
            }
        }
        if !self.open && self.created.elapsed() > Duration::from_secs(25) {
            self.closing = true;
        }
        if self.closing {
            events.push_back(P2pEvent::Closed {
                peer: self.peer.clone(),
            });
            return false;
        }
        true
    }
}

/// PeerJS client + WebRTC mesh for one game-server room.
pub struct P2pService {
    pub local_id: String,
    signaling: Option<WsClient>,
    pub ws_open: bool,
    pub ws_closed: Option<String>,
    conns: HashMap<String, PeerConn>,
    events: VecDeque<P2pEvent>,
    pub errors: Vec<String>,
    loopback: bool,
}

impl P2pService {
    /// Start the PeerJS side for a game server host (for example
    /// `b2seattle1.multiplayer.gg`). Fetches an id and opens the signalling
    /// WebSocket, waiting for the server's `OPEN` message.
    pub fn start(host: &str) -> Result<Self, String> {
        let loopback = is_loopback_host(host);
        let http_scheme = if loopback { "http" } else { "https" };
        let ws_scheme = if loopback { "ws" } else { "wss" };
        let id = fetch_peer_id(host, http_scheme)?;
        let token = random_token();
        let url = format!(
            "{}://{}{}/{}?key={}&id={}&token={}",
            ws_scheme, host, PEER_PATH, PEER_KEY, PEER_KEY, id, token
        );
        let ws = WsClient::connect(&url)?;
        // Wait for {"type":"OPEN"} (PeerJS sends it right after the socket opens).
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut opened = false;
        while Instant::now() < deadline {
            match ws.recv_timeout(Duration::from_millis(100)) {
                Some(WsEvent::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        match v.get("type").and_then(Value::as_str) {
                            Some("OPEN") => {
                                opened = true;
                                break;
                            }
                            Some("ID-TAKEN") => {
                                return Err("peer id already taken".into());
                            }
                            Some("INVALID-KEY") => {
                                return Err("peer key invalid".into());
                            }
                            Some("ERROR") => {
                                let msg = v
                                    .get("payload")
                                    .and_then(|p| p.get("msg"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("peer server error");
                                return Err(msg.to_string());
                            }
                            _ => {}
                        }
                    }
                }
                Some(WsEvent::Closed(r)) | Some(WsEvent::Error(r)) => {
                    return Err(format!("peer signalling closed: {}", r));
                }
                _ => {}
            }
        }
        if !opened {
            return Err("timed out waiting for peer server OPEN".into());
        }
        Ok(Self {
            local_id: id,
            signaling: Some(ws),
            ws_open: true,
            ws_closed: None,
            conns: HashMap::new(),
            events: VecDeque::new(),
            errors: Vec::new(),
            loopback,
        })
    }

    /// Create a service without a signalling connection (used by tests and as
    /// a fallback shell).
    pub fn manual(local_id: &str, loopback: bool) -> Self {
        Self {
            local_id: local_id.to_string(),
            signaling: None,
            ws_open: false,
            ws_closed: None,
            conns: HashMap::new(),
            events: VecDeque::new(),
            errors: Vec::new(),
            loopback,
        }
    }

    fn send_signal(&self, msg: Value) {
        if let Some(ws) = &self.signaling {
            if let Ok(s) = serde_json::to_string(&msg) {
                ws.send_text(s);
            }
        }
    }

    /// Initiate a PeerJS data connection to `peer_id` (the joining client
    /// connects to players already in the room, like the reference).
    pub fn connect_peer(&mut self, peer_id: &str) {
        if peer_id.is_empty() || peer_id == self.local_id {
            return;
        }
        if self.conns.get(peer_id).map(|c| !c.closing).unwrap_or(false) {
            return;
        }
        let connection_id = format!("dc_{:016x}", rand_u64());
        match PeerConn::new_offer(peer_id, &connection_id, self.loopback) {
            Ok((conn, sdp)) => {
                self.conns.insert(peer_id.to_string(), conn);
                self.send_signal(json!({
                    "type": "OFFER",
                    "payload": {
                        "sdp": {"type": "offer", "sdp": sdp},
                        "type": "data",
                        "connectionId": connection_id,
                        "metadata": Value::Null,
                        "browser": "chrome",
                        "label": connection_id,
                        "reliable": false,
                        "serialization": "binary",
                    },
                    "dst": peer_id,
                }));
            }
            Err(e) => self.errors.push(format!("offer {}: {}", peer_id, e)),
        }
    }

    fn handle_signal(&mut self, msg: Value) {
        let ty = msg.get("type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "OPEN" => self.ws_open = true,
            "OFFER" => {
                let src = msg
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if src.is_empty() {
                    return;
                }
                let payload = msg.get("payload").cloned().unwrap_or(Value::Null);
                let conn_id = payload
                    .get("connectionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sdp = payload
                    .get("sdp")
                    .and_then(|s| s.get("sdp"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if sdp.is_empty() {
                    return;
                }
                // If we already initiated a connection to this peer, keep it;
                // the remote's `dataConnection` gets replaced by our offer, so
                // both sides converge on that single channel.
                if self.conns.get(&src).map(|c| !c.closing).unwrap_or(false) {
                    return;
                }
                match PeerConn::new_answer(&src, &conn_id, sdp, self.loopback) {
                    Ok((conn, answer_sdp)) => {
                        self.conns.insert(src.clone(), conn);
                        self.send_signal(json!({
                            "type": "ANSWER",
                            "payload": {
                                "sdp": {"type": "answer", "sdp": answer_sdp},
                                "type": "data",
                                "connectionId": conn_id,
                                "browser": "chrome",
                            },
                            "dst": src,
                        }));
                    }
                    Err(e) => self.errors.push(format!("answer {}: {}", src, e)),
                }
            }
            "ANSWER" => {
                let src = msg
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let payload = msg.get("payload").cloned().unwrap_or(Value::Null);
                let conn_id = payload
                    .get("connectionId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let sdp = payload
                    .get("sdp")
                    .and_then(|s| s.get("sdp"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if sdp.is_empty() {
                    return;
                }
                let Some(conn) = self.conns.get_mut(&src) else {
                    return;
                };
                if !conn_id.is_empty()
                    && !conn.connection_id.is_empty()
                    && conn_id != conn.connection_id
                {
                    return;
                }
                let Some(pending) = conn.pending_offer.take() else {
                    return;
                };
                match SdpAnswer::from_sdp_string(sdp) {
                    Ok(answer) => {
                        if let Err(e) = conn.rtc.sdp_api().accept_answer(pending, answer) {
                            self.errors.push(format!("accept answer {}: {}", src, e));
                        }
                    }
                    Err(e) => self.errors.push(format!("bad answer {}: {}", src, e)),
                }
            }
            "CANDIDATE" => {
                let src = msg
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let payload = msg.get("payload").cloned().unwrap_or(Value::Null);
                let cand_val = payload.get("candidate").cloned().unwrap_or(Value::Null);
                let cand_str = cand_val
                    .get("candidate")
                    .and_then(Value::as_str)
                    .or_else(|| cand_val.as_str())
                    .unwrap_or("");
                if cand_str.is_empty() {
                    return; // end-of-candidates
                }
                if let Some(conn) = self.conns.get_mut(&src) {
                    match Candidate::from_sdp_string(cand_str) {
                        Ok(c) => conn.rtc.add_remote_candidate(c),
                        Err(e) => {
                            self.errors
                                .push(format!("candidate {}: {} ({})", src, cand_str, e));
                        }
                    }
                }
            }
            "LEAVE" => {
                if let Some(src) = msg.get("src").and_then(Value::as_str) {
                    self.remove_conn(src);
                }
            }
            "EXPIRE" => {
                if let Some(src) = msg.get("src").and_then(Value::as_str) {
                    self.remove_conn(src);
                }
            }
            "ID-TAKEN" => self.errors.push("peer id taken".into()),
            "ERROR" => self
                .errors
                .push(format!("peer server error: {:?}", msg.get("payload"))),
            _ => {}
        }
    }

    fn remove_conn(&mut self, peer: &str) {
        if let Some(mut c) = self.conns.remove(peer) {
            c.closing = true;
            self.events.push_back(P2pEvent::Closed {
                peer: peer.to_string(),
            });
        }
    }

    /// Close the P2P connection to a specific peer (e.g. when they leave).
    pub fn close_peer(&mut self, peer_id: &str) {
        if peer_id.is_empty() {
            return;
        }
        self.remove_conn(peer_id);
    }

    /// Drive the signalling socket and all WebRTC connections. Call once per
    /// client poll; drain `take_events()` for incoming data.
    pub fn poll(&mut self) {
        let mut texts: Vec<String> = Vec::new();
        let mut closed: Option<String> = None;
        if let Some(ws) = &self.signaling {
            while let Some(ev) = ws.try_recv() {
                match ev {
                    WsEvent::Text(t) => texts.push(t),
                    WsEvent::Closed(r) | WsEvent::Error(r) => {
                        closed = Some(r);
                        break;
                    }
                    _ => {}
                }
            }
        }
        if let Some(r) = closed {
            self.ws_open = false;
            self.ws_closed = Some(r);
        }
        for t in texts {
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                self.handle_signal(v);
            }
        }
        let mut events = VecDeque::new();
        let mut dead = Vec::new();
        for (peer, conn) in self.conns.iter_mut() {
            if !conn.drive(&mut events) {
                dead.push(peer.clone());
            }
        }
        for p in dead {
            self.conns.remove(&p);
        }
        self.events.extend(events);
    }

    pub fn take_events(&mut self) -> Vec<P2pEvent> {
        self.events.drain(..).collect()
    }

    /// Send binary data to one peer if its channel is open.
    pub fn send_to(&mut self, peer_id: &str, data: &[u8]) -> bool {
        match self.conns.get_mut(peer_id) {
            Some(c) => c.send(data),
            None => false,
        }
    }

    /// Send binary data to every open peer; returns the number of channels
    /// that accepted the message.
    pub fn broadcast(&mut self, data: &[u8]) -> usize {
        let mut n = 0;
        for conn in self.conns.values_mut() {
            if conn.send(data) {
                n += 1;
            }
        }
        n
    }

    pub fn is_open(&self, peer_id: &str) -> bool {
        self.conns.get(peer_id).map(|c| c.open).unwrap_or(false)
    }

    pub fn open_peers(&self) -> Vec<String> {
        self.conns
            .iter()
            .filter(|(_, c)| c.open)
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Close signalling + all peer connections.
    pub fn close(&mut self) {
        if let Some(ws) = &self.signaling {
            ws.close();
        }
        self.signaling = None;
        self.ws_open = false;
        self.conns.clear();
    }
}

/// Whether P2P should be attempted (can be disabled with `BONK_P2P=0`).
pub fn enabled() -> bool {
    std::env::var("BONK_P2P").map(|v| v != "0").unwrap_or(true)
}
