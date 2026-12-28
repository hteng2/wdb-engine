use super::*;

impl GameClient {
    pub(super) fn handle_event(&mut self, arr: &[Value]) {
        if arr.is_empty() {
            return;
        }
        let ev = match &arr[0] {
            Value::Number(n) => n.as_u64().unwrap_or(0) as u32,
            Value::String(s) => s.parse::<u32>().unwrap_or(0),
            _ => 0,
        };
        let args = &arr[1..];
        match ev {
            EV_GOT_PING_DATA => {
                // Reference `gotPingData(pings, id)`: update every player's ping
                // from the first argument, then reply to the server probe.
                if let Some(pings) = args.get(0) {
                    if let Some(obj) = pings.as_object() {
                        for (k, v) in obj {
                            if let (Ok(id), Some(ms)) = (k.parse::<usize>(), v.as_u64()) {
                                if let Some(Some(p)) = self.players.get_mut(id) {
                                    p.ping = ms as u32;
                                }
                            }
                        }
                    } else if let Some(arr) = pings.as_array() {
                        for (id, v) in arr.iter().enumerate() {
                            if let Some(ms) = v.as_u64() {
                                if let Some(Some(p)) = self.players.get_mut(id) {
                                    p.ping = ms as u32;
                                }
                            }
                        }
                    }
                }
                if let Some(idx) = args.get(1) {
                    self.sock.emit(CMD_TEST_PING, vec![json!({"id": idx})]);
                }
            }
            EV_TIMESYNC => {
                if let Some(payload) = args.get(0) {
                    self.handle_timesync(payload);
                }
            }
            EV_CREATED_ROOM => {
                self.you = 0;
                self.host_id = 0;
                self.in_lobby = true;
                self.net = None;
                // Reference: handler(sid?, team, maps?)
                let team = args
                    .get(1)
                    .and_then(Value::as_u64)
                    .or_else(|| args.get(0).and_then(Value::as_u64))
                    .unwrap_or(0) as u32;
                self.players = vec![Some(LobbyPlayerInfo {
                    id: 0,
                    peer_id: self.our_peer_id.clone(),
                    user_name: self.identity.name.clone(),
                    guest: self.identity.guest,
                    team,
                    level: self.identity.level,
                    ready: false,
                    avatar: self.identity.avatar.clone(),
                    muted: false,
                    ping: 105,
                })];
                if let Some(maps) = args.get(2).or_else(|| args.get(1)) {
                    self.add_maps(maps);
                }
            }
            EV_JOINED_ROOM => {
                if let Some(sid) = args.get(0).and_then(Value::as_u64) {
                    self.you = sid as usize;
                }
                if let Some(h) = args.get(1).and_then(Value::as_u64) {
                    self.host_id = h as usize;
                }
                if let Some(players) = args.get(2).and_then(Value::as_array) {
                    self.players = players
                        .iter()
                        .enumerate()
                        .map(|(i, p)| parse_lobby_player(i, p))
                        .collect();
                }
                if let Some(maps) = args.get(7) {
                    self.add_maps(maps);
                }
                self.net = None;
                self.pending_inputs.clear();
                self.p2p_by_player.clear();
                self.player_by_peer.clear();
                self.p2p_messages.clear();
                self.p2p_reverts.clear();
                self.p2p_ban_level.clear();
                self.p2p_ban_until.clear();
                // Connect to every other player that already advertises a peer
                // id (the reference does this in its joinedRoom handler).
                let peers: Vec<(usize, String)> = self
                    .players
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| {
                        p.as_ref()
                            .map(|p| (i, p.peer_id.clone()))
                            .filter(|(_, pid)| !pid.is_empty())
                    })
                    .collect();
                for (i, pid) in peers {
                    let connect = i != self.you;
                    self.register_player_peer(i, &pid, connect);
                }
                self.in_lobby = true;
            }
            EV_NEW_PLAYER_JOINED => {
                // (id, peerID, userName, guest, level, team, avatar)
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let id = id as usize;
                    let peer_id = args
                        .get(1)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let p = LobbyPlayerInfo {
                        id,
                        peer_id: peer_id.clone(),
                        user_name: args
                            .get(2)
                            .and_then(Value::as_str)
                            .unwrap_or("Player")
                            .to_string(),
                        guest: args.get(3).and_then(Value::as_bool).unwrap_or(false),
                        level: args.get(4).and_then(Value::as_u64).unwrap_or(1) as u32,
                        team: args.get(5).and_then(Value::as_u64).unwrap_or(0) as u32,
                        ready: false,
                        avatar: args.get(6).map(avatar_from_wire).unwrap_or_default(),
                        muted: false,
                        ping: 105,
                    };
                    if self.players.len() <= id {
                        self.players.resize(id + 1, None);
                    }
                    let joined_name = p.user_name.clone();
                    self.players[id] = Some(p);
                    self.push_system(format!("{} has joined the game", joined_name));
                    self.reset_p2p_player(id);
                    // Existing players do not initiate; the newcomer offers to
                    // them (see joinedRoom above).
                    self.register_player_peer(id, &peer_id, false);
                    self.updated += 1;
                    if self.net.is_some() {
                        self.merge_lobby_metas();
                        if self.is_host() {
                            // Send the joiner a state snapshot.
                            self.send_new_player_state(id);
                        }
                    } else if self.you == self.host_id {
                        let gs = self.settings.to_wire();
                        self.sock
                            .emit(CMD_INFORM_IN_LOBBY, vec![json!({"sid": id, "gs": gs})]);
                    }
                }
            }
            EV_PLAYER_LEFT => {
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let id = id as usize;
                    let left_name = self
                        .players
                        .get(id)
                        .and_then(|p| p.as_ref())
                        .map(|p| p.user_name.clone());
                    if let Some(slot) = self.players.get_mut(id) {
                        *slot = None;
                    }
                    if let Some(name) = left_name {
                        self.push_system(format!("{} has left the game", name));
                    }
                    self.unregister_player_peer(id);
                    if self.net.is_some() {
                        let frame = args
                            .get(1)
                            .and_then(Value::as_u64)
                            .map(|x| x as u32)
                            .unwrap_or_else(|| self.net.as_ref().map(|n| n.m.frame).unwrap_or(0));
                        let af = AdminFrame {
                            players_left: vec![id],
                            ..Default::default()
                        };
                        if let Some(ns) = self.net.as_mut() {
                            ns.m.apply_late_admin(frame, af);
                        }
                    }
                    self.updated += 1;
                }
            }
            EV_HOST_LEFT => {
                self.host_countdown = None;
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let id = id as usize;
                    let old_name = self.player_name(id);
                    if let Some(slot) = self.players.get_mut(id) {
                        *slot = None;
                    }
                    let new_host = args.get(1).and_then(Value::as_i64);
                    match new_host {
                        Some(nh) if nh < 0 => {
                            self.push_system(format!(
                                "{} has left the game and closed the room.",
                                old_name
                            ));
                        }
                        Some(nh) => {
                            let new_name = self.player_name(nh as usize);
                            self.push_system(format!(
                                "{} has left the game and {} is now the game host.",
                                old_name, new_name
                            ));
                            if nh as usize == self.you {
                                self.push_system("You are now the host of this game.");
                            }
                        }
                        None => {}
                    }
                    self.unregister_player_peer(id);
                    if self.net.is_some() {
                        let frame = args
                            .get(2)
                            .and_then(Value::as_u64)
                            .map(|x| x as u32)
                            .unwrap_or_else(|| self.net.as_ref().map(|n| n.m.frame).unwrap_or(0));
                        let af = AdminFrame {
                            players_left: vec![id],
                            ..Default::default()
                        };
                        if let Some(ns) = self.net.as_mut() {
                            ns.m.apply_late_admin(frame, af);
                        }
                    }
                }
                if let Some(nh) = args.get(1).and_then(Value::as_i64) {
                    if nh < 0 {
                        self.net = None;
                        if let Some(p2p) = self.p2p.as_mut() {
                            p2p.close();
                        }
                        self.p2p = None;
                        self.status = "Host closed the room".into();
                    } else {
                        self.host_id = nh as usize;
                    }
                }
                self.updated += 1;
            }
            EV_READY_CHANGE => {
                if let (Some(id), Some(ready)) = (
                    args.get(0).and_then(Value::as_u64),
                    args.get(1).and_then(Value::as_bool),
                ) {
                    if let Some(Some(p)) = self.players.get_mut(id as usize) {
                        p.ready = ready;
                    }
                    self.updated += 1;
                }
            }
            EV_READY_RESET => {
                for p in self.players.iter_mut().flatten() {
                    p.ready = false;
                }
                self.updated += 1;
            }
            EV_PLAYER_MUTED => {
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let name = self.player_name(id as usize);
                    if let Some(Some(p)) = self.players.get_mut(id as usize) {
                        p.muted = true;
                    }
                    self.push_system(format!("{} has been muted", name));
                }
            }
            EV_HOST_CHANGE => {
                // Reference event 41 `hostChange`: payload `{oldHost, newHost}`.
                let parse_id = |v: &Value| -> Option<i64> {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                };
                let field = |name: &str| -> Option<i64> {
                    args.get(0).and_then(|v| {
                        v.as_object()
                            .and_then(|obj| obj.get(name))
                            .and_then(parse_id)
                    })
                };
                let new_host = field("newHost")
                    .or_else(|| args.get(0).filter(|v| !v.is_object()).and_then(parse_id));
                let old_host = field("oldHost");
                self.host_countdown = None;
                if let Some(nh) = new_host {
                    if nh >= 0 {
                        let old_name = old_host
                            .map(|id| self.player_name(id.max(0) as usize))
                            .unwrap_or_else(|| "unknown".to_string());
                        let new_name = self.player_name(nh as usize);
                        self.push_system(format!(
                            "{} has given host privileges to {}, who is now the game host.",
                            old_name, new_name
                        ));
                        if nh as usize == self.you {
                            self.push_system("You are now the host of this game");
                        }
                        self.host_id = nh as usize;
                        self.updated += 1;
                    }
                }
            }
            EV_PLAYER_UNMUTED => {
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let name = self.player_name(id as usize);
                    if let Some(Some(p)) = self.players.get_mut(id as usize) {
                        p.muted = false;
                    }
                    self.push_system(format!("{} has been unmuted", name));
                }
            }
            EV_NAME_CHANGE => {
                if let (Some(id), Some(name)) = (
                    args.get(0).and_then(Value::as_u64),
                    args.get(1).and_then(Value::as_str),
                ) {
                    if let Some(Some(p)) = self.players.get_mut(id as usize) {
                        p.user_name = name.to_string();
                    }
                    self.updated += 1;
                }
            }
            EV_RETURN_TO_LOBBY => {
                self.net = None;
                self.pending_inputs.clear();
                self.in_lobby = true;
                self.countdown = None;
                self.host_countdown = None;
                self.game_start = None;
                for p in self.players.iter_mut().flatten() {
                    p.ready = false;
                }
                self.updated += 1;
            }
            EV_SCHEDULE_GAME_START => {
                self.in_lobby = false;
                self.host_countdown = None;
                self.game_start = Some(args.to_vec());
                self.handle_schedule_game_start(args);
                self.updated += 1;
            }
            EV_STATUS => {
                if let Some(s) = args.get(0).and_then(Value::as_str) {
                    self.status = s.to_string();
                    if s == "chat_rate_limit" {
                        self.push_system("You're doing that too much!");
                    }
                }
            }
            EV_TEAM_CHANGE => {
                if let (Some(id), Some(team)) = (
                    args.get(0).and_then(Value::as_u64),
                    args.get(1).and_then(Value::as_u64),
                ) {
                    if let Some(Some(p)) = self.players.get_mut(id as usize) {
                        p.team = team as u32;
                    }
                    self.updated += 1;
                }
            }
            EV_TEAM_LOCK_CHANGE => {
                self.settings.tl = args.get(0).and_then(Value::as_bool).unwrap_or(false);
                self.updated += 1;
            }
            EV_TEAM_SETTINGS_CHANGE => {
                if let Some(tea) = parse_team_toggle(args) {
                    self.apply_team_settings_change(tea);
                }
            }
            EV_CHAT_MESSAGE => {
                let id = args.get(0).and_then(Value::as_u64).unwrap_or(0) as usize;
                let msg = args
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = self
                    .players
                    .get(id)
                    .and_then(|p| p.as_ref())
                    .map(|p| p.user_name.clone())
                    .unwrap_or_else(|| format!("#{}", id));
                self.chat.push_back((name, msg, current_time_hms()));
                while self.chat.len() > 200 {
                    self.chat.pop_front();
                }
                self.updated += 1;
            }
            EV_RECV_IN_LOBBY => {
                if let Some(gs) = args.get(0) {
                    self.settings = LobbySettings::from_value(gs);
                    self.in_lobby = true;
                    self.updated += 1;
                }
            }
            EV_COUNTDOWN => {
                let n = args.get(0).and_then(Value::as_u64).map(|n| n as u32);
                self.countdown = n;
                if let Some(n) = n {
                    self.push_system(format!("Game starting in {}", n));
                }
                self.updated += 1;
            }
            EV_COUNTDOWN_ABORTED => {
                self.countdown = None;
                self.host_countdown = None;
                self.push_system("Countdown aborted!");
                self.updated += 1;
            }
            EV_KICKED => {
                // Event 24 (id, kickOnly): the host kicked or banned a player.
                let id = args.get(0).and_then(Value::as_u64).map(|n| n as usize);
                let kick_only = args.get(1).and_then(Value::as_bool).unwrap_or(true);
                if let Some(id) = id {
                    let name = self.player_name(id);
                    if kick_only {
                        self.push_system(format!("{} was kicked.", name));
                    } else {
                        self.push_system(format!("{} was banned.", name));
                    }
                }
            }
            EV_ARM_RECORD => {
                // Event 40 (id): a player asked to save a replay.
                if let Some(id) = args.get(0).and_then(Value::as_u64) {
                    let name = self.player_name(id as usize);
                    self.push_system(format!(
                        "{} recorded the last 15 seconds to the main menu",
                        name
                    ));
                }
            }
            EV_MAP_REORDER => {
                if let (Some(s), Some(e)) = (
                    args.get(0).and_then(Value::as_u64),
                    args.get(1).and_then(Value::as_u64),
                ) {
                    if let Some(m) = self.settings.map_raw.as_object_mut() {
                        // Store nothing structural yet; mark updated for UI.
                        let _ = (s, e, m);
                    }
                }
                self.updated += 1;
            }
            EV_CHANGE_GAMO => {
                if let Some(ga) = args.get(0).and_then(Value::as_str) {
                    self.settings.ga = ga.to_string();
                }
                if let Some(mo) = args.get(1).and_then(Value::as_str) {
                    self.settings.mo = mo.to_string();
                }
                self.updated += 1;
            }
            EV_CHANGE_WL => {
                if let Some(wl) = args.get(0).and_then(Value::as_u64) {
                    self.settings.wl = (wl as u32).min(999);
                }
                self.updated += 1;
            }
            EV_MAP_ADD => {
                if let Some(m) = args.get(0) {
                    if let Some(s) = m.as_str() {
                        if let Ok(mf) = decode_map_string(s) {
                            self.settings.map_name = mf.meta.name.clone();
                            self.settings.map_author = mf.meta.author.clone();
                            self.settings.map_raw = mf.to_db_json();
                            self.settings.map = Some(mf);
                        }
                    } else if m.is_object() {
                        self.settings.set_map_object(m.clone());
                    }
                }
                self.updated += 1;
            }
            EV_CHANGE_MODE => {
                if let Some(mo) = args.get(0).and_then(Value::as_str) {
                    self.settings.mo = mo.to_string();
                }
                self.updated += 1;
            }
            EV_MAP_DELETE => {
                self.updated += 1;
            }
            EV_RECV_INPUTS => self.handle_recv_inputs(args),
            EV_ADMIN_INPUTS => {
                if let Some(payload) = args.get(0) {
                    self.handle_admin_inputs(payload);
                }
            }
            EV_RECV_IN_GAME => {
                if let Some(all) = args.get(0) {
                    self.handle_recv_in_game(all);
                }
            }
            _ => {}
        }
    }
}
