use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

/// Minimal mock WebSocket server performing the upgrade handshake and
/// reading masked client frames.
struct MockWs {
    stream: std::net::TcpStream,
    pending: Vec<u8>,
}

impl MockWs {
    fn accept(listener: &TcpListener) -> Self {
        let (stream, _) = listener.accept().unwrap();
        let mut s = Self {
            stream,
            pending: Vec::new(),
        };
        let header = s.read_until(b"\r\n\r\n");
        assert!(String::from_utf8_lossy(&header).contains("Upgrade: websocket"));
        let resp = "HTTP/1.1 101 Switching Protocols\r\n\
                        Upgrade: websocket\r\n\
                        Connection: Upgrade\r\n\
                        Sec-WebSocket-Accept: dummy\r\n\r\n";
        s.stream.write_all(resp.as_bytes()).unwrap();
        s
    }
    fn read_until(&mut self, needle: &[u8]) -> Vec<u8> {
        loop {
            if let Some(pos) = self.pending.windows(needle.len()).position(|w| w == needle) {
                let out = self.pending[..pos + needle.len()].to_vec();
                self.pending.drain(..pos + needle.len());
                return out;
            }
            let mut buf = [0u8; 1024];
            let n = self.stream.read(&mut buf).unwrap();
            assert!(n > 0, "eof waiting for {:?}", needle);
            self.pending.extend_from_slice(&buf[..n]);
        }
    }
    fn send_text(&mut self, s: &str) {
        let payload = s.as_bytes();
        let mut frame = vec![0x81];
        if payload.len() < 126 {
            frame.push(payload.len() as u8);
        } else {
            frame.push(126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        self.stream.write_all(&frame).unwrap();
    }
    fn read_client_text(&mut self) -> String {
        loop {
            if let Some(txt) = self.try_parse() {
                return txt;
            }
            let mut buf = [0u8; 2048];
            let n = self.stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                return String::new();
            }
            self.pending.extend_from_slice(&buf[..n]);
        }
    }
    fn try_parse(&mut self) -> Option<String> {
        if self.pending.len() < 2 {
            return None;
        }
        let op = self.pending[0] & 0x0f;
        let masked = self.pending[1] & 0x80 != 0;
        let mut len = (self.pending[1] & 0x7f) as usize;
        let mut off = 2usize;
        if len == 126 {
            if self.pending.len() < 4 {
                return None;
            }
            len = u16::from_be_bytes([self.pending[2], self.pending[3]]) as usize;
            off = 4;
        } else if len == 127 {
            return None;
        }
        let mask = if masked {
            if self.pending.len() < off + 4 {
                return None;
            }
            let m = [
                self.pending[off],
                self.pending[off + 1],
                self.pending[off + 2],
                self.pending[off + 3],
            ];
            off += 4;
            Some(m)
        } else {
            None
        };
        if self.pending.len() < off + len {
            return None;
        }
        let mut payload = self.pending[off..off + len].to_vec();
        if let Some(m) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= m[i % 4];
            }
        }
        self.pending.drain(..off + len);
        if op == 1 {
            Some(String::from_utf8_lossy(&payload).into_owned())
        } else {
            self.try_parse()
        }
    }
}

#[test]
fn join_room_over_socketio() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let join_msg = ws.read_client_text();
        // Engine.IO/Socket.IO event: 42[13,{...}]
        assert!(join_msg.starts_with("42[13,"), "got {}", join_msg);
        assert!(join_msg.contains("\"joinID\":\"addr123\""));
        assert!(join_msg.contains("\"version\":49"));
        // Reply joinedRoom: event 3 with sid=0, host=1, players, ..., maps
        let joined = json!([3, 0, 1, [
                {"userName": "Host", "guest": false, "team": 1, "level": 4, "ready": false, "avatar": {"bc": 16711680, "layers": []}},
                null,
                {"userName": "Guest", "guest": true, "team": 2, "level": 1, "ready": false, "avatar": {"bc": 4489471, "layers": []}}
            ], 0, 0, 0, 0, []]);
        ws.send_text(&format!("42{}", joined));
        // Then host sends lobby settings (event 21)
        let gs = json!([21, {
            "ga": "b", "mo": "b", "wl": 5, "q": false, "tl": false, "tea": false,
            "bal": [],
            "map": {
                "v": 15, "s": {"re": false, "nc": false, "pq": 1, "gd": 25, "fl": false},
                "m": {"n": "Test Map", "a": "Tester"},
                "physics": {"ppm": 12, "shapes": [], "fixtures": [], "bodies": [], "bro": [], "joints": []},
                "spawns": []
            }
        }]);
        ws.send_text(&format!("42{}", gs));
        // Reply to chat/ready events would normally follow; just stay open.
        thread::sleep(Duration::from_millis(800));
    });

    let identity = ClientIdentity {
        name: "Guest".into(),
        guest: true,
        ..Default::default()
    };
    let mut client = GameClient::join(identity, &server_addr, "addr123", "", "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while client.settings.map_name != "Test Map" && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(client.you, 0);
    assert_eq!(client.host_id, 1);
    assert_eq!(client.players.len(), 3);
    assert_eq!(client.player(0).unwrap().user_name, "Host");
    assert_eq!(client.player(2).unwrap().user_name, "Guest");
    assert_eq!(client.player(2).unwrap().team, 2);
    assert_eq!(client.settings.wl, 5);
    assert_eq!(client.settings.map_name, "Test Map");
    assert!(client.settings.map.is_some());
    client.leave();
    handle.join().unwrap();
}

#[test]
fn team_settings_change_event_updates_lobby() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let _ = ws.read_client_text();
        let joined = json!([3, 0, 1, [
                {"userName": "Host", "guest": false, "team": 2, "level": 4, "ready": false, "avatar": {"bc": 16711680, "layers": []}},
                null,
                {"userName": "Guest", "guest": true, "team": 3, "level": 1, "ready": false, "avatar": {"bc": 4489471, "layers": []}},
                {"userName": "Spec", "guest": true, "team": 0, "level": 1, "ready": false, "avatar": {"bc": 255, "layers": []}}
            ], 0, 0, 0, 0, []]);
        ws.send_text(&format!("42{}", joined));
        let gs = json!([21, {
            "ga": "b", "mo": "b", "wl": 5, "q": false, "tl": false, "tea": true,
            "bal": [],
            "map": {
                "v": 15, "s": {"re": false, "nc": false, "pq": 1, "gd": 25, "fl": false},
                "m": {"n": "Test Map", "a": "Tester"},
                "physics": {"ppm": 12, "shapes": [], "fixtures": [], "bodies": [], "bro": [], "joints": []},
                "spawns": []
            }
        }]);
        ws.send_text(&format!("42{}", gs));
        thread::sleep(Duration::from_millis(150));
        // Server broadcasts the bare boolean for teamSettingsChange.
        ws.send_text("42[39,false]");
        thread::sleep(Duration::from_millis(200));
        ws.send_text("42[39,true]");
        thread::sleep(Duration::from_millis(600));
    });

    let identity = ClientIdentity {
        name: "Guest".into(),
        guest: true,
        ..Default::default()
    };
    let mut client = GameClient::join(identity, &server_addr, "addr123", "", "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while (client.settings.map_name != "Test Map" || !client.settings.teams_enabled)
        && Instant::now() < deadline
    {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(client.settings.teams_enabled);
    assert_eq!(client.player(0).unwrap().team, 2);
    assert_eq!(client.player(2).unwrap().team, 3);
    assert_eq!(client.player(3).unwrap().team, 0);

    let deadline = Instant::now() + Duration::from_secs(2);
    while client.settings.teams_enabled && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!client.settings.teams_enabled, "event 39 false not applied");
    assert_eq!(client.player(0).unwrap().team, 1);
    assert_eq!(client.player(2).unwrap().team, 1);
    assert_eq!(client.player(3).unwrap().team, 0, "spectator stays 0");

    let deadline = Instant::now() + Duration::from_secs(2);
    while !client.settings.teams_enabled && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(client.settings.teams_enabled, "event 39 true not applied");
    // Re-enabling teams does not move players off FFA.
    assert_eq!(client.player(0).unwrap().team, 1);
    assert_eq!(client.player(2).unwrap().team, 1);
    assert_eq!(client.player(3).unwrap().team, 0);
    client.leave();
    handle.join().unwrap();
}

/// The real game server validates `hidden` as a number (0/1); sending a
/// boolean makes it reply `42[16,"invalid_params"]`.
#[test]
fn create_room_payload() {
    fn run_create(server_reply: String) -> (GameClient, Value) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_addr = format!("127.0.0.1:{}", port);
        let handle = thread::spawn(move || {
            let mut ws = MockWs::accept(&listener);
            ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
            ws.send_text("40");
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let msg = ws.read_client_text();
                if msg.is_empty() {
                    break;
                }
                if msg == "2" {
                    ws.send_text("3");
                    continue;
                }
                let Some(ev) = parse_event(&msg) else {
                    continue;
                };
                if ev[0].as_u64() == Some(CMD_CREATE_ROOM as u64) {
                    ws.send_text(&format!("42{}", server_reply));
                    return ev[1].clone();
                }
            }
            Value::Null
        });
        let identity = ClientIdentity {
            name: "Guest".into(),
            guest: true,
            dbid: 77,
            ..Default::default()
        };
        let opts = RoomOptions {
            room_name: "probe room".into(),
            max_players: 4,
            hidden: true,
            ..Default::default()
        };
        let client = GameClient::create(identity, &server_addr, &opts).unwrap();
        let payload = handle.join().unwrap();
        (client, payload)
    }

    let (mut custom, payload) = run_create(json!([2, "sid123", 1, null]).to_string());
    assert!(custom.in_lobby);
    assert_eq!(payload["hidden"], json!(1), "hidden must be numeric");
    assert_eq!(payload["quick"], json!(false));
    assert_eq!(payload["mode"], json!("custom"));
    assert_eq!(payload["dbid"], json!(77));
    assert_eq!(payload["guestName"], json!("Guest"));
    assert_eq!(payload["maxPlayers"], json!(4));
    custom.leave();
}

#[test]
fn host_informs_joining_player_in_lobby() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        loop {
            let msg = ws.read_client_text();
            if msg.is_empty() {
                break;
            }
            if msg == "2" {
                ws.send_text("3");
                continue;
            }
            let Some(ev) = parse_event(&msg) else {
                continue;
            };
            match ev[0].as_u64().unwrap_or(0) {
                x if x == CMD_CREATE_ROOM as u64 => {
                    ws.send_text("42[2,\"sid123\",1,null]");
                    ws.send_text("42[4,1,\"peer1\",\"Bob\",false,5,1,{\"bc\":123,\"layers\":[]}]");
                }
                x if x == CMD_INFORM_IN_LOBBY as u64 => return ev[1].clone(),
                _ => {}
            }
        }
        Value::Null
    });
    let identity = ClientIdentity {
        name: "Host".into(),
        guest: true,
        ..Default::default()
    };
    let map = MapFile::load(std::path::Path::new("maps/Atlantis_Emerge_771575.json")).unwrap();
    let enc = encode_map_string(&map);
    let opts = RoomOptions {
        map_raw: Some(json!(enc)),
        ..Default::default()
    };
    let mut host = GameClient::create(identity, &server_addr, &opts).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while host.player(1).is_none() && Instant::now() < deadline {
        host.poll();
        thread::sleep(Duration::from_millis(10));
    }
    let payload = handle.join().unwrap();
    assert_eq!(payload["sid"], json!(1));
    assert!(payload["gs"].is_object(), "gs missing: {}", payload);
    assert!(
        payload["gs"]["map"].is_object(),
        "lobby gs.map must be a database object like the reference: {}",
        payload
    );
    assert_eq!(payload["gs"]["map"]["m"]["n"], json!(map.meta.name));
    let parsed: MapFile = serde_json::from_value(payload["gs"]["map"].clone())
        .expect("lobby gs.map object must deserialize as a MapFile");
    assert_eq!(parsed.physics.bodies.len(), map.physics.bodies.len());
    assert_eq!(host.player(1).unwrap().user_name, "Bob");
    host.leave();
}

#[test]
fn host_sends_match_state_to_late_joiner() {
    let fixture = build_fixture();
    let is_str = fixture.is_str.clone();
    let gs_wire = fixture.game_settings_wire.clone();
    let map_name = fixture.map.meta.name.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut started = false;
        while Instant::now() < deadline {
            let msg = ws.read_client_text();
            if msg.is_empty() {
                break;
            }
            if msg == "2" {
                ws.send_text("3");
                continue;
            }
            let Some(ev) = parse_event(&msg) else {
                continue;
            };
            match ev[0].as_u64().unwrap_or(0) {
                x if x == CMD_CREATE_ROOM as u64 => {
                    ws.send_text("42[2,\"sid123\",1,null]");
                }
                x if x == CMD_INFORM_IN_GAME as u64 => return ev[1].clone(),
                _ => {
                    if !started {
                        // Reply to timesync, then start the match and
                        // announce a late joiner.
                        if ev[0].as_u64() == Some(18) {
                            let rpc_id = ev[1]["id"].as_u64().unwrap_or(0);
                            let reply = json!([23, {"id": rpc_id, "result": seconds_now_ms()}]);
                            ws.send_text(&format!("42{}", reply));
                        }
                        if ev[0].as_u64() == Some(18) || ev[0].as_u64() == Some(16) || !started {
                            started = true;
                            let start = json!([15, seconds_now_ms(), is_str, gs_wire]);
                            ws.send_text(&format!("42{}", start));
                            ws.send_text(
                                "42[4,2,\"peer2\",\"Carol\",false,7,1,{\"bc\":255,\"layers\":[]}]",
                            );
                        }
                    }
                }
            }
        }
        Value::Null
    });
    let identity = ClientIdentity {
        name: "Host".into(),
        guest: true,
        ..Default::default()
    };
    let map = MapFile::load(std::path::Path::new("maps/Atlantis_Emerge_771575.json")).unwrap();
    let opts = RoomOptions {
        map_raw: Some(json!(encode_map_string(&map))),
        ..Default::default()
    };
    let mut host = GameClient::create(identity, &server_addr, &opts).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while host.net.is_none() && Instant::now() < deadline {
        host.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        host.net.is_some(),
        "host match did not start: {}",
        host.status
    );
    let payload = handle.join().unwrap();
    assert_eq!(payload["sid"], json!(2), "payload: {}", payload);
    let gs = &payload["allData"]["gs"];
    let map_str = gs["map"]
        .as_str()
        .expect("in-game gs.map must be an encoded string");
    let decoded = decode_map_string(map_str).expect("map string decodes");
    assert_eq!(decoded.meta.name, map_name);
    let state = decode_state_string(payload["allData"]["state"].as_str().unwrap_or(""))
        .expect("state decodes");
    assert!(state.get("physics").is_some());
    host.leave();
}

fn parse_event(msg: &str) -> Option<Vec<Value>> {
    let body = msg.strip_prefix("42")?;
    let start = body.find('[')?;
    let v: Value = serde_json::from_str(&body[start..]).ok()?;
    v.as_array().cloned()
}

struct NetFixture {
    map: MapFile,
    game_settings_wire: Value,
    is_str: String,
    host: NetMatch,
}

fn build_fixture() -> NetFixture {
    let map = MapFile::load(std::path::Path::new("maps/Atlantis_Emerge_771575.json"))
        .expect("mirrored map");
    let gs = json!({"gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let metas = vec![
        Some(NetPlayerMeta {
            id: 0,
            user_name: "Host".into(),
            team: 2,
            avatar: None,
        }),
        Some(NetPlayerMeta {
            id: 1,
            user_name: "Guest".into(),
            team: 3,
            avatar: None,
        }),
    ];
    let host = NetMatch::new_host(map.clone(), gs, metas, 42, 0).unwrap();
    let is_str = host.encode_initial_state();
    let mut gs_wire = json!({"gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    gs_wire["map"] = json!(encode_map_string(&map));
    NetFixture {
        map,
        game_settings_wire: gs_wire,
        is_str,
        host,
    }
}

fn joined_room_msg() -> String {
    let joined = json!([3, 1, 0, [
            {"userName": "Host", "guest": false, "team": 2, "level": 1, "ready": false, "avatar": {"bc": 0, "layers": []}},
            {"userName": "Guest", "guest": true, "team": 3, "level": 1, "ready": false, "avatar": {"bc": 0, "layers": []}}
        ], 0, false, 0, 0, []]);
    format!("42{}", joined)
}

fn seconds_now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as f64
}

#[test]
fn live_match_fresh_start_and_input_relay() {
    let fixture = build_fixture();
    let is_str = fixture.is_str.clone();
    let gs_wire = fixture.game_settings_wire.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let mut sent_start = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_input: Option<Value> = None;
        while Instant::now() < deadline {
            let msg = ws.read_client_text();
            if msg.is_empty() {
                break;
            }
            if msg == "2" {
                ws.send_text("3");
                continue;
            }
            let Some(ev) = parse_event(&msg) else {
                continue;
            };
            let id = ev[0].as_u64().unwrap_or(0);
            match id {
                13 => {
                    ws.send_text(&joined_room_msg());
                }
                18 => {
                    let rpc_id = ev[1]["id"].as_u64().unwrap_or(0);
                    let now = seconds_now_ms();
                    let reply = json!([23, {"id": rpc_id, "result": now}]);
                    ws.send_text(&format!("42{}", reply));
                    if !sent_start {
                        sent_start = true;
                        let start_time = seconds_now_ms() + 60.0;
                        let msg = json!([15, start_time, is_str, gs_wire]);
                        ws.send_text(&format!("42{}", msg));
                    }
                }
                4 => {
                    got_input = Some(ev[1].clone());
                    break;
                }
                _ => {}
            }
        }
        got_input
    });

    let identity = ClientIdentity {
        name: "Guest".into(),
        guest: true,
        ..Default::default()
    };
    let mut client = GameClient::join(identity, &server_addr, "addr123", "", "").unwrap();
    // Hold right from the start.
    client.set_local_input(&PlayerInput {
        right: true,
        ..Default::default()
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while client.net.is_none() && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(client.time_synced, "timesync did not complete");
    assert!(
        client.net.is_some(),
        "match did not start: {}",
        client.status
    );
    let start = Instant::now();
    while Instant::now() - start < Duration::from_millis(500) {
        client.poll();
        if client.net.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client.net.as_ref().map(|n| n.m.frame).unwrap_or(0) >= 2,
        "client did not advance frames"
    );
    let payload = handle
        .join()
        .unwrap()
        .expect("server did not receive an input packet");
    assert_eq!(payload["i"], json!(2), "expected right button bitmask");
    // The local input is sampled before stepping frame 0 (reference `w3Z`),
    // so the first input packet is tagged with frame 0, not frame 1.
    assert_eq!(payload["f"], json!(0));
    assert_eq!(payload["c"], json!(0));
    client.leave();
}

/// P2P transport parity: a direct P2P input is applied immediately, the
/// server-relayed copy deduplicates it, and an unconfirmed P2P input is
/// reverted after 800 ms (with exponential bans after 4 reverts).
#[test]
fn live_match_p2p_input_dedup_and_revert() {
    let fixture = build_fixture();
    let is_str = fixture.is_str.clone();
    let gs_wire = fixture.game_settings_wire.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let mut sent_start = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let msg = ws.read_client_text();
            if msg.is_empty() {
                break;
            }
            if msg == "2" {
                ws.send_text("3");
                continue;
            }
            let Some(ev) = parse_event(&msg) else {
                continue;
            };
            match ev[0].as_u64().unwrap_or(0) {
                13 => ws.send_text(&joined_room_msg()),
                18 => {
                    let rpc_id = ev[1]["id"].as_u64().unwrap_or(0);
                    let reply = json!([23, {"id": rpc_id, "result": seconds_now_ms()}]);
                    ws.send_text(&format!("42{}", reply));
                    if !sent_start {
                        sent_start = true;
                        let start_time = seconds_now_ms() + 60.0;
                        let msg = json!([15, start_time, is_str, gs_wire]);
                        ws.send_text(&format!("42{}", msg));
                    }
                }
                _ => {}
            }
        }
    });

    let identity = ClientIdentity {
        name: "Guest".into(),
        guest: true,
        ..Default::default()
    };
    let mut client = GameClient::join(identity, &server_addr, "addr123", "", "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while client.net.is_none() && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client.net.is_some(),
        "match did not start: {}",
        client.status
    );
    // Server player 0 (host) is reachable over P2P under this peer id.
    client.register_player_peer(0, "peer-host", false);
    let cur = client.net.as_ref().unwrap().m.frame;
    let f1 = cur + 2;
    let bits = 2u8; // right

    // 1. P2P copy arrives first and is applied directly.
    let raw = crate::binarypack::encode(&json!({"i": bits, "f": f1, "c": 10}));
    client.handle_p2p_data("peer-host", &raw);
    {
        let m = &client.net.as_ref().unwrap().m;
        assert_eq!(m.inputs[0].get(f1 as usize), Some(&Some(bits)));
    }
    assert!(client.p2p_messages[0][&10].p2p);
    assert!(!client.p2p_messages[0][&10].node);

    // 2. Server-relayed duplicate is recorded but not re-applied.
    client.handle_recv_inputs(&[json!(0), json!({"i": bits, "f": f1, "c": 10})]);
    {
        let rec = &client.p2p_messages[0][&10];
        assert!(rec.node);
        assert!(!rec.reverted);
        let m = &client.net.as_ref().unwrap().m;
        assert_eq!(m.inputs[0].get(f1 as usize), Some(&Some(bits)));
    }

    // 3. An unconfirmed P2P input (no server relay) reverts after 800 ms.
    let f2 = cur + 3;
    let raw = crate::binarypack::encode(&json!({"i": 1, "f": f2, "c": 11}));
    client.handle_p2p_data("peer-host", &raw);
    assert_eq!(
        client.net.as_ref().unwrap().m.inputs[0].get(f2 as usize),
        Some(&Some(1))
    );
    client.p2p_messages[0].get_mut(&11).unwrap().time =
        Instant::now() - Duration::from_millis(1000);
    client.last_p2p_sweep = Instant::now() - Duration::from_millis(200);
    client.p2p_sweep();
    assert_eq!(client.p2p_reverts[0], 1);
    assert!(client.p2p_messages[0][&11].reverted);
    assert_eq!(
        client.net.as_ref().unwrap().m.inputs[0].get(f2 as usize),
        Some(&None),
        "unconfirmed P2P input was not removed"
    );

    // 4. Four reverts trigger a temporary P2P ban for that player.
    for (k, c) in (12u64..16).enumerate() {
        let f = cur + 4 + k as u32;
        let raw = crate::binarypack::encode(&json!({"i": 4, "f": f, "c": c}));
        client.handle_p2p_data("peer-host", &raw);
        client.p2p_messages[0].get_mut(&c).unwrap().time =
            Instant::now() - Duration::from_millis(1000);
    }
    client.last_p2p_sweep = Instant::now() - Duration::from_millis(200);
    client.p2p_sweep();
    assert!(
        client.p2p_reverts[0] < 4,
        "revert counter should wrap after a ban"
    );
    assert_eq!(client.p2p_ban_level[0], 1);
    let until = client.p2p_ban_until[0].expect("expected a P2P ban");
    assert!(until > Instant::now());

    client.leave();
    handle.join().unwrap();
}

#[test]
fn live_match_join_in_progress_matches_host_state() {
    let mut fixture = build_fixture();
    // Advance the host 40 frames with player 0 holding right.
    for f in 0..40u32 {
        fixture.host.store_input(0, f, 2);
        fixture.host.step_from_history();
    }
    assert_eq!(fixture.host.frame, 40);
    let (state_frame, snap) = fixture.host.join_snapshot();
    let all_data = json!({
        "state": encode_state_string(&snap),
        "stateID": state_frame,
        "fc": fixture.host.frame,
        "inputs": fixture.host.inputs_since(state_frame),
        "admin": fixture.host.admin_since(state_frame),
        "gs": fixture.game_settings_wire,
        "random": [],
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_addr = format!("127.0.0.1:{}", port);
    let all_for_thread = all_data.clone();
    let handle = thread::spawn(move || {
        let mut ws = MockWs::accept(&listener);
        ws.send_text("0{\"sid\":\"s1\",\"pingInterval\":25000,\"pingTimeout\":60000}");
        ws.send_text("40");
        let mut sent = false;
        for _ in 0..30 {
            let msg = ws.read_client_text();
            if msg.is_empty() {
                break;
            }
            if msg == "2" {
                ws.send_text("3");
                continue;
            }
            let Some(ev) = parse_event(&msg) else {
                continue;
            };
            match ev[0].as_u64().unwrap_or(0) {
                13 => ws.send_text(&joined_room_msg()),
                18 => {
                    let rpc_id = ev[1]["id"].as_u64().unwrap_or(0);
                    let reply = json!([23, {"id": rpc_id, "result": seconds_now_ms()}]);
                    ws.send_text(&format!("42{}", reply));
                    if !sent {
                        sent = true;
                        ws.send_text(&format!("42{}", json!([48, all_for_thread])));
                    }
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(500));
    });

    let identity = ClientIdentity {
        name: "Guest".into(),
        guest: true,
        ..Default::default()
    };
    let mut client = GameClient::join(identity, &server_addr, "addr123", "", "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while client.net.is_none() && Instant::now() < deadline {
        client.poll();
        thread::sleep(Duration::from_millis(10));
    }
    let ns = client.net.as_ref().expect("join-in-progress did not start");
    let f = ns.m.frame;
    assert!(f >= 40, "expected frame >= 40 after replay, got {}", f);
    assert_eq!(ns.m.session.players.len(), 2);
    // Reconstruct the expected state at the same frame from the snapshot.
    let map2 = fixture.map.clone();
    let gs_obj = json!({"gt": 2, "wl": 3, "q": false, "tl": false, "tea": true, "ga": "b", "mo": "b", "bal": []});
    let metas = vec![
        Some(NetPlayerMeta {
            id: 0,
            user_name: "Host".into(),
            team: 2,
            avatar: None,
        }),
        Some(NetPlayerMeta {
            id: 1,
            user_name: "Guest".into(),
            team: 3,
            avatar: None,
        }),
    ];
    let mut expected = NetMatch::from_state(&snap, map2, gs_obj, metas, 1).unwrap();
    expected.frame = state_frame;
    if let Some(inp) = all_data.get("inputs") {
        expected.install_inputs(inp);
    }
    if let Some(ad) = all_data.get("admin") {
        expected.install_admin(ad);
    }
    expected.replay_to(f);
    assert_eq!(
        ns.m.snapshot()["discs"],
        expected.snapshot()["discs"],
        "join-in-progress discs diverge from host replay"
    );
    client.leave();
    handle.join().unwrap();
}
