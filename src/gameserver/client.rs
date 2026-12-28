use super::*;

impl GameClient {
    /// Join an existing room by its game-server address (from
    /// `getroomaddress.php` or `matchmaking_query.php`).
    pub fn join(
        identity: ClientIdentity,
        server: &str,
        address: &str,
        password: &str,
        bypass: &str,
    ) -> Result<Self, String> {
        let mut sock = GameSocket::connect_server(server)?;
        let host = sock.host().to_string();
        let (p2p, peer_id) = try_start_p2p(&host);
        let mut payload = json!({
            "joinID": address,
            "roomPassword": password,
            "guest": identity.guest,
            "dbid": 2,
            "version": CLIENT_VERSION,
            "peerID": peer_id,
            "bypass": bypass,
        });
        if identity.guest {
            payload["guestName"] = json!(identity.name);
        } else {
            payload["token"] = json!(identity.token);
        }
        payload["avatar"] = avatar_to_wire(&identity.avatar);
        sock.emit(CMD_JOIN_ROOM, vec![payload]);
        let mut client = Self::new(sock, identity, server, address);
        client.p2p = p2p;
        client.our_peer_id = peer_id;
        client.wait_for(
            |c| c.in_lobby || !c.status.is_empty(),
            Duration::from_secs(6),
        )?;
        if !client.in_lobby {
            return Err(if client.status.is_empty() {
                "no response from game server".into()
            } else {
                client.status.clone()
            });
        }
        Ok(client)
    }

    /// Create a new custom room on a game server.
    pub fn create(
        identity: ClientIdentity,
        server: &str,
        opts: &RoomOptions,
    ) -> Result<Self, String> {
        let mut sock = GameSocket::connect_server(server)?;
        let host = sock.host().to_string();
        let (p2p, peer_id) = try_start_p2p(&host);
        // The game server rejects non-numeric `hidden` with invalid_params
        // (reference createRoom).
        let mut payload = json!({
            "peerID": peer_id,
            "roomName": opts.room_name,
            "maxPlayers": opts.max_players,
            "password": opts.password,
            "dbid": identity.dbid,
            "guest": identity.guest,
            "minLevel": opts.min_level,
            "maxLevel": opts.max_level,
            "latitude": identity.latitude,
            "longitude": identity.longitude,
            "country": if identity.country.is_empty() { "na" } else { identity.country.as_str() },
            "version": CLIENT_VERSION,
            "hidden": if opts.hidden { 1 } else { 0 },
            "quick": false,
            "mode": "custom",
        });
        if identity.guest {
            payload["guestName"] = json!(identity.name);
        } else {
            payload["token"] = json!(identity.token);
        }
        payload["avatar"] = avatar_to_wire(&identity.avatar);
        sock.emit(CMD_CREATE_ROOM, vec![payload]);
        let mut client = Self::new(sock, identity, server, "");
        client.p2p = p2p;
        client.our_peer_id = peer_id;
        client.room_name = opts.room_name.clone();
        if let Some(raw) = &opts.map_raw {
            client.settings.set_map_object(raw.clone());
        }
        client.wait_for(
            |c| c.in_lobby || !c.status.is_empty(),
            Duration::from_secs(6),
        )?;
        if !client.in_lobby {
            return Err(if client.status.is_empty() {
                "no response from game server".into()
            } else {
                client.status.clone()
            });
        }
        if let Some(Value::String(enc)) = &opts.map_raw {
            client.send_map_add(enc.as_str());
        }
        Ok(client)
    }

    pub(super) fn new(
        sock: GameSocket,
        identity: ClientIdentity,
        server: &str,
        address: &str,
    ) -> Self {
        Self {
            sock,
            identity,
            server: server.to_string(),
            address: address.to_string(),
            room_name: String::new(),
            you: 0,
            host_id: 0,
            players: Vec::new(),
            settings: LobbySettings::default(),
            chat: VecDeque::new(),
            status: String::new(),
            in_lobby: false,
            countdown: None,
            host_countdown: None,
            game_start: None,
            updated: 0,
            net: None,
            time_offset_ms: 0.0,
            time_synced: false,
            rpc_id: 0,
            pending_sync: Vec::new(),
            last_sync: Instant::now(),
            net_messages: VecDeque::new(),
            random: json!([]),
            local_bits_pending: 0,
            p2p: None,
            our_peer_id: String::new(),
            p2p_info: String::new(),
            p2p_by_player: HashMap::new(),
            player_by_peer: HashMap::new(),
            p2p_messages: Vec::new(),
            p2p_reverts: Vec::new(),
            p2p_ban_level: Vec::new(),
            p2p_ban_until: Vec::new(),
            last_p2p_sweep: Instant::now(),
            pending_inputs: Vec::new(),
            input_counter: 0,
        }
    }

    pub(super) fn wait_for<F: FnMut(&Self) -> bool>(
        &mut self,
        mut pred: F,
        timeout: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.poll();
            if pred(self) {
                return Ok(());
            }
            if self.sock.closed.is_some() {
                return Err(self
                    .sock
                    .closed
                    .clone()
                    .unwrap_or_else(|| "connection closed".into()));
            }
            if Instant::now() >= deadline {
                return Err("timed out waiting for game server".into());
            }
            self.sock.pump(Duration::from_millis(15));
        }
    }

    pub fn poll(&mut self) {
        self.sock.pump(Duration::from_millis(0));
        let events = self.sock.drain_events();
        for arr in events {
            self.handle_event(&arr);
        }
        if self.sock.closed.is_some() && self.status.is_empty() {
            self.status = self.sock.closed.clone().unwrap_or_default();
        }
        self.p2p_tick();
        self.timesync_tick();
        self.net_tick();
        self.host_countdown_tick();
    }

    /// Current server time in unix milliseconds (local clock + offset).
    pub fn server_now_ms(&self) -> f64 {
        unix_now_ms() + self.time_offset_ms
    }

    pub(super) fn timesync_tick(&mut self) {
        // Drop timed-out sync requests.
        self.pending_sync
            .retain(|p| p.sent.elapsed() < Duration::from_secs(10));
        if self.sock.closed.is_some() {
            return;
        }
        if self.pending_sync.is_empty()
            && (!self.time_synced || self.last_sync.elapsed() >= Duration::from_secs(10))
        {
            self.start_timesync();
        }
    }

    pub(super) fn start_timesync(&mut self) {
        self.last_sync = Instant::now();
        self.rpc_id = self.rpc_id.wrapping_add(1);
        let rpc = self.rpc_id;
        let ack = self.sock.emit_with_ack(
            CMD_TIMESYNC,
            vec![json!({"jsonrpc": "2.0", "id": rpc, "method": "timesync"})],
        );
        self.pending_sync.push(PendingSync {
            rpc_id: rpc,
            ack_id: ack,
            sent: Instant::now(),
        });
    }

    pub(super) fn handle_timesync(&mut self, payload: &Value) {
        let (id, result) = if let Some(obj) = payload.as_object() {
            (
                obj.get("id").and_then(Value::as_u64),
                obj.get("result").and_then(Value::as_f64),
            )
        } else {
            (None, payload.as_f64())
        };
        let Some(result) = result else { return };
        let pos = match id {
            Some(id) => self.pending_sync.iter().position(|p| p.rpc_id == id),
            None => {
                if self.pending_sync.is_empty() {
                    None
                } else {
                    Some(0)
                }
            }
        };
        let Some(pos) = pos else { return };
        let p = self.pending_sync.remove(pos);
        let rtt = p.sent.elapsed().as_secs_f64() * 1000.0;
        let offset = result - unix_now_ms() + rtt / 2.0;
        self.time_offset_ms = offset;
        self.time_synced = true;
    }

    /// Advance the live match according to the server clock.
    pub(super) fn net_tick(&mut self) {
        let Some(mut ns) = self.net.take() else {
            return;
        };
        let frame_ms = 1000.0 / 30.0;
        let now = self.server_now_ms();
        let elapsed = now - ns.start_time_ms;
        let target = if elapsed <= 0.0 {
            0u32
        } else {
            (elapsed / frame_ms).floor() as u32
        };
        // Reference `v6V` calls `w3Z()` before each step: the local input is
        // sampled and stored at the frame that is about to be stepped, so an
        // input change (e.g. releasing grapple) affects that very step.
        let mut send_inputs: Vec<Value> = Vec::new();
        let mut steps = 0u32;
        while ns.m.frame < target && steps < 120 {
            let local = ns.m.local_id;
            let f = ns.m.frame;
            let bits = ns.local_bits;
            let last = latest_input(&ns.m, local, f);
            let should = match last {
                None => bits != 0,
                Some(l) => l != bits,
            };
            if should {
                ns.m.store_input_overwrite(local, f, bits);
                let c = self.input_counter;
                self.input_counter += 1;
                send_inputs.push(json!({"i": bits, "f": f, "c": c}));
            }
            ns.m.step_from_history();
            steps += 1;
        }
        // Round completion notifications (host only).
        let mut round_events: Vec<(u32, Value)> = Vec::new();
        if ns.m.rc != ns.last_rc {
            ns.last_rc = ns.m.rc;
            if self.you == self.host_id {
                let q = self.settings.q.clone();
                if !matches!(q, Value::Bool(false)) && !q.is_null() {
                    round_events.push((CMD_UPDATE_RC, json!({"rc": ns.m.rc})));
                } else if ns.m.map.meta.db_version == 2 && ns.m.map.meta.db_id > 0 {
                    let mo =
                        ns.m.game_settings
                            .get("mo")
                            .and_then(Value::as_str)
                            .unwrap_or("b");
                    round_events.push((
                        CMD_SEND_ROUND_COMPLETE,
                        json!({"mo": mo, "mid": ns.m.map.meta.db_id}),
                    ));
                }
            }
        }
        // XP request when our team scores a round (logged-in classic games).
        let my_score = ns.m.local_score();
        if my_score > ns.last_my_score
            && !self.identity.guest
            && ns
                .m
                .game_settings
                .get("ga")
                .and_then(Value::as_str)
                .unwrap_or("b")
                == "b"
        {
            self.sock.emit(CMD_SEND_REQ_XP, Vec::new());
        }
        ns.last_my_score = my_score;

        // Match completion.
        let mut finished = false;
        if !ns.finished && ns.m.winner().is_some() {
            ns.finished = true;
            finished = true;
        }
        for v in &send_inputs {
            // Always send to the game server (authoritative relay), and in
            // parallel over every open P2P data channel like the reference.
            self.sock.emit(CMD_SEND_INPUTS, vec![v.clone()]);
            if let Some(p2p) = self.p2p.as_mut() {
                let bytes = crate::binarypack::encode(v);
                p2p.broadcast(&bytes);
            }
        }
        for (ev, v) in round_events {
            self.sock.emit(ev, vec![v]);
        }
        if finished {
            let winner = ns.m.winner().unwrap_or(0);
            self.net_messages.push_back(format!(
                "{} wins the match!",
                crate::game::session::team_name(winner)
            ));
            self.net = None;
            self.in_lobby = true;
            self.countdown = None;
            self.game_start = None;
            for p in self.players.iter_mut().flatten() {
                p.ready = false;
            }
            self.updated += 1;
            return;
        }
        self.net = Some(ns);
    }

    /// Set the local player's current input buttons.
    pub fn set_local_input(&mut self, input: &PlayerInput) {
        self.local_bits_pending = input.to_bits();
        if let Some(ns) = self.net.as_mut() {
            ns.local_bits = self.local_bits_pending;
        }
    }

    /// Append a system line to the chat (rendered as `* text`).
    pub(super) fn push_system(&mut self, text: impl Into<String>) {
        self.chat
            .push_back(("*".to_string(), text.into(), current_time_hms()));
        while self.chat.len() > 200 {
            self.chat.pop_front();
        }
        self.updated += 1;
    }

    pub(super) fn player_name(&self, id: usize) -> String {
        self.players
            .get(id)
            .and_then(|p| p.as_ref())
            .map(|p| p.user_name.clone())
            .unwrap_or_else(|| "unknown".to_string())
    }

    /// Number of slots currently occupied in the room.
    pub(super) fn occupied_players(&self) -> usize {
        self.players.iter().filter(|p| p.is_some()).count()
    }

    /// Host: start button behavior from the reference `W7R`/`h95`: with more
    /// than one player in the room, count down from 3 (broadcasting each
    /// second) before triggering the match; a second press aborts the countdown.
    pub fn start_clicked(&mut self) {
        if !self.is_host() || self.net.is_some() {
            return;
        }
        if self.host_countdown.is_some() {
            self.host_countdown = None;
            self.send_abort_countdown();
            return;
        }
        if self.occupied_players() <= 1 {
            let _ = self.host_start();
            return;
        }
        self.host_countdown = Some((3, Instant::now()));
        self.host_countdown_tick();
    }

    pub fn host_countdown_active(&self) -> bool {
        self.host_countdown.is_some()
    }

    pub(super) fn host_countdown_tick(&mut self) {
        loop {
            let Some((num, due)) = self.host_countdown else {
                return;
            };
            if Instant::now() < due {
                return;
            }
            if num > 0 {
                self.send_start_countdown(num);
                self.host_countdown = Some((num - 1, due + Duration::from_secs(1)));
            } else {
                self.host_countdown = None;
                let _ = self.host_start();
                return;
            }
        }
    }

    /// Host: build the initial GameState and trigger the match start.
    pub fn host_start(&mut self) -> Result<(), String> {
        if !self.is_host() {
            return Err("only the host can start the match".into());
        }
        if self.net.is_some() {
            return Err("a match is already running".into());
        }
        let football = self.settings.ga == "f" || self.settings.mo == "f";
        let map = match self.settings.map.clone() {
            Some(m) => m,
            None if football => MapFile::default(),
            None => return Err("no map selected".into()),
        };
        let metas = self.lobby_metas();
        if metas.iter().flatten().count() == 0 {
            return Err("no players on a team".into());
        }
        let seed = (unix_now_ms() as i64).rem_euclid(1000);
        let mut gs_obj = self.settings.to_wire();
        gs_obj["map"] = Value::Null;
        let m = NetMatch::new_host(map.clone(), gs_obj, metas, seed, self.you)?;
        let is_str = m.encode_initial_state();
        let mut gs_wire = self.settings.to_wire();
        gs_wire["map"] = if football && self.settings.map.is_none() {
            Value::Null
        } else {
            json!(encode_map_string(&map))
        };
        self.sock.emit(
            CMD_TRIGGER_START,
            vec![json!({"is": is_str, "gs": gs_wire})],
        );
        Ok(())
    }

    pub(super) fn lobby_metas(&self) -> Vec<Option<NetPlayerMeta>> {
        let mut v: Vec<Option<NetPlayerMeta>> = Vec::new();
        for (i, p) in self.players.iter().enumerate() {
            v.push(p.as_ref().and_then(|p| {
                if p.team == 0 || (self.settings.teams_enabled && p.team == 1) {
                    None
                } else {
                    Some(NetPlayerMeta {
                        id: i,
                        user_name: p.user_name.clone(),
                        team: p.team,
                        avatar: Some(p.avatar.clone()),
                    })
                }
            }));
        }
        if v.is_empty() {
            v.push(Some(NetPlayerMeta {
                id: self.you,
                user_name: self.identity.name.clone(),
                team: 1,
                avatar: Some(self.identity.avatar.clone()),
            }));
        }
        v
    }

    /// Copy current lobby player metadata (names/avatars/teams) into the live
    /// match's meta list so admin joins get proper names.
    pub(super) fn merge_lobby_metas(&mut self) {
        let metas = self.lobby_metas();
        let Some(ns) = self.net.as_mut() else { return };
        if ns.m.metas.len() < metas.len() {
            ns.m.metas.resize(metas.len(), None);
        }
        for (i, m) in metas.into_iter().enumerate() {
            if let Some(m) = m {
                let cur = ns.m.metas[i].as_mut();
                if let Some(cur) = cur {
                    cur.user_name = m.user_name;
                    cur.avatar = m.avatar.or(cur.avatar.take());
                    cur.team = m.team;
                } else {
                    ns.m.metas[i] = Some(m);
                }
            }
        }
    }

    pub(super) fn decode_gs(&self, gs: &Value) -> Result<(MapFile, Value), String> {
        let mut gs_dec = gs.clone();
        let mut ga = gs_dec
            .get("ga")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if ga.is_empty() {
            let mo = gs_dec.get("mo").and_then(Value::as_str).unwrap_or("b");
            ga = if mo == "f" { "f".into() } else { "b".into() };
            gs_dec["ga"] = json!(ga);
        }
        let map = match gs.get("map") {
            Some(Value::String(s)) if !s.is_empty() => decode_map_string(s)?,
            Some(v) if v.is_object() => {
                serde_json::from_value::<MapFile>(v.clone()).map_err(|e| e.to_string())?
            }
            _ if ga == "f" => MapFile::default(),
            _ => return Err("game settings have no map".into()),
        };
        if gs_dec
            .get("mo")
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
        {
            gs_dec["mo"] = json!(self.settings.mo);
        }
        Ok((map, gs_dec))
    }

    pub(super) fn begin_net_match(
        &mut self,
        state: Value,
        gs_wire: &Value,
        state_id: u32,
        target_frame: u32,
        inputs: Option<&Value>,
        admin: Option<&Value>,
        random: Option<&Value>,
        start_time_override: Option<f64>,
    ) -> Result<(), String> {
        let (map, gs_dec) = self.decode_gs(gs_wire)?;
        let metas = self.lobby_metas();
        let mut m = NetMatch::from_state(&state, map, gs_dec, metas, self.you)?;
        m.frame = state_id;
        m.snapshots.clear();
        m.snapshots.push_back((state_id, m.snapshot()));
        if let Some(inp) = inputs {
            m.install_inputs(inp);
        }
        if let Some(ad) = admin {
            m.install_admin(ad);
        }
        if let Some(r) = random {
            self.random = r.clone();
        }
        // P2P inputs that arrived while the match was still starting (the
        // reference merges its `list_4` pending queue at this point).
        let pending = std::mem::take(&mut self.pending_inputs);
        for (pid, f, bits) in pending {
            m.store_input(pid, f, bits);
        }
        m.replay_to(target_frame.max(state_id));
        let now = self.server_now_ms();
        let frame_ms = 1000.0 / 30.0;
        let start_time_ms =
            start_time_override.unwrap_or_else(|| now - (m.frame as f64) * frame_ms);
        let our_ref_team = self.player(self.you).map(|p| p.team).unwrap_or(1);
        let tea = self.settings.teams_enabled
            || gs_wire.get("tea").and_then(Value::as_bool).unwrap_or(false);
        let our_team = if tea {
            crate::game::netmatch::ref_team_to_internal(our_ref_team)
        } else {
            0
        };
        let my_score = m.local_score();
        let ns = NetSession {
            last_rc: m.rc,
            last_my_score: my_score,
            start_time_ms,
            local_bits: self.local_bits_pending,
            our_team,
            finished: false,
            m,
        };
        self.net = Some(ns);
        self.in_lobby = false;
        self.countdown = None;
        self.updated += 1;
        Ok(())
    }

    pub(super) fn handle_schedule_game_start(&mut self, args: &[Value]) {
        // (startTime, is string, gs object)
        let start_time = args
            .get(0)
            .and_then(Value::as_f64)
            .unwrap_or_else(unix_now_ms);
        let is_str = args.get(1).and_then(Value::as_str).unwrap_or("");
        let gs_wire = args.get(2).cloned().unwrap_or(Value::Null);
        if is_str.is_empty() {
            self.status = "game start without state".into();
            return;
        }
        let state = match decode_state_string(is_str) {
            Ok(s) => s,
            Err(e) => {
                self.status = format!("failed to decode starting state: {}", e);
                return;
            }
        };
        if let Err(e) =
            self.begin_net_match(state, &gs_wire, 0, 0, None, None, None, Some(start_time))
        {
            self.status = format!("failed to start match: {}", e);
        } else {
            self.net_messages.push_back("Match started".into());
        }
    }

    pub(super) fn handle_recv_in_game(&mut self, all: &Value) {
        let state_str = all.get("state").and_then(Value::as_str).unwrap_or("");
        let state = match decode_state_string(state_str) {
            Ok(s) => s,
            Err(e) => {
                self.status = format!("failed to decode match state: {}", e);
                return;
            }
        };
        let gs_wire = all.get("gs").cloned().unwrap_or(Value::Null);
        let state_id = all.get("stateID").and_then(Value::as_u64).unwrap_or(0) as u32;
        let fc = all.get("fc").and_then(Value::as_u64).unwrap_or(0) as u32;
        let inputs = all.get("inputs");
        let admin = all.get("admin");
        let random = all.get("random");
        if let Err(e) =
            self.begin_net_match(state, &gs_wire, state_id, fc, inputs, admin, random, None)
        {
            self.status = format!("failed to join match: {}", e);
        } else {
            self.net_messages
                .push_back("Joined match in progress".into());
        }
    }

    pub(super) fn handle_recv_inputs(&mut self, args: &[Value]) {
        let pid = args.get(0).and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(obj) = args.get(1) else { return };
        let f = match obj.get("f").and_then(Value::as_i64) {
            Some(f) if f >= 0 => f as u32,
            _ => return,
        };
        let Some(bits) = parse_input_bits(obj.get("i")) else {
            return;
        };
        let Some(c) = obj.get("c").and_then(Value::as_u64) else {
            self.apply_node_input(pid, f, bits);
            return;
        };
        self.ensure_p2p_player(pid);
        let now = Instant::now();
        match self.p2p_messages[pid].get_mut(&c) {
            Some(rec) => {
                rec.node = true;
                if rec.reverted || rec.p2p_ignored {
                    self.apply_node_input(pid, f, bits);
                }
            }
            None => {
                self.p2p_messages[pid].insert(
                    c,
                    P2pMsgRecord {
                        frame: f,
                        time: now,
                        p2p: false,
                        node: true,
                        p2p_ignored: false,
                        reverted: false,
                    },
                );
                self.apply_node_input(pid, f, bits);
            }
        }
    }

    /// Store a server-relayed input (skipping stale frames). Late inputs for
    /// already-stepped frames rewind and replay from that frame, matching the
    /// reference `recvInputs` → `local4571` replay pass.
    pub(super) fn apply_node_input(&mut self, pid: usize, f: u32, bits: u8) {
        if let Some(ns) = self.net.as_mut() {
            if f as usize + 1800 > ns.m.frame as usize {
                let inserted = ns.m.store_input(pid, f, bits);
                if inserted && f < ns.m.frame {
                    ns.m.rewind_replay(f);
                }
            }
        } else {
            self.pending_inputs.push((pid, f, bits));
        }
    }

    pub(super) fn ensure_p2p_player(&mut self, id: usize) {
        if self.p2p_messages.len() <= id {
            self.p2p_messages.resize_with(id + 1, HashMap::new);
        }
        if self.p2p_reverts.len() <= id {
            self.p2p_reverts.resize(id + 1, 0);
        }
        if self.p2p_ban_level.len() <= id {
            self.p2p_ban_level.resize(id + 1, 0);
        }
        if self.p2p_ban_until.len() <= id {
            self.p2p_ban_until.resize(id + 1, None);
        }
    }

    pub(super) fn reset_p2p_player(&mut self, id: usize) {
        self.ensure_p2p_player(id);
        self.p2p_messages[id].clear();
        self.p2p_reverts[id] = 0;
        self.p2p_ban_level[id] = 0;
        self.p2p_ban_until[id] = None;
    }

    pub(super) fn register_player_peer(&mut self, id: usize, peer_id: &str, connect: bool) {
        if peer_id.is_empty() || id == self.you {
            return;
        }
        self.p2p_by_player.insert(id, peer_id.to_string());
        self.player_by_peer.insert(peer_id.to_string(), id);
        if connect {
            if let Some(p2p) = self.p2p.as_mut() {
                p2p.connect_peer(peer_id);
            }
        }
    }

    pub(super) fn unregister_player_peer(&mut self, id: usize) {
        if let Some(peer) = self.p2p_by_player.remove(&id) {
            self.player_by_peer.remove(&peer);
            if let Some(p2p) = self.p2p.as_mut() {
                p2p.close_peer(&peer);
            }
        }
        self.reset_p2p_player(id);
    }

    pub(super) fn p2p_tick(&mut self) {
        let events = {
            let Some(p2p) = self.p2p.as_mut() else {
                return;
            };
            p2p.poll();
            p2p.take_events()
        };
        for ev in events {
            match ev {
                P2pEvent::Open { peer } => {
                    self.p2p_info = format!("P2P connected ({})", peer);
                }
                P2pEvent::Closed { peer } => {
                    if self.p2p_info.contains(&peer) {
                        self.p2p_info.clear();
                    }
                }
                P2pEvent::Data { peer, data } => {
                    self.handle_p2p_data(&peer, &data);
                }
            }
        }
        self.p2p_sweep();
    }

    /// Handle one BinaryPack-encoded input message received over a P2P data
    /// channel. Mirrors the reference wrapper's `data` handler plus the game
    /// world's `recvInputs(..., "p2p")` latency guard.
    pub(super) fn handle_p2p_data(&mut self, peer: &str, data: &[u8]) {
        let Some(&pid) = self.player_by_peer.get(peer) else {
            return;
        };
        if let Some(Some(until)) = self.p2p_ban_until.get(pid) {
            if Instant::now() < *until {
                return;
            }
        }
        let Ok(v) = crate::binarypack::decode(data) else {
            return;
        };
        let Some(c) = v.get("c").and_then(Value::as_u64) else {
            return;
        };
        let Some(f) = v.get("f").and_then(Value::as_i64).filter(|f| *f >= 0) else {
            return;
        };
        let bits = match parse_input_bits(v.get("i")) {
            Some(b) => b,
            None => return,
        };
        self.ensure_p2p_player(pid);
        if self.p2p_messages[pid].contains_key(&c) {
            return; // duplicate / already seen
        }
        self.p2p_messages[pid].insert(
            c,
            P2pMsgRecord {
                frame: f as u32,
                time: Instant::now(),
                p2p: true,
                node: false,
                p2p_ignored: false,
                reverted: false,
            },
        );
        if let Some(ns) = self.net.as_mut() {
            let cur = ns.m.frame;
            if (f as u32) + 12 < cur {
                // Too late for P2P (more than `npma` = 0.4 s behind); wait for
                // the server relay copy to arrive and mark it p2pIgnored.
                if let Some(rec) = self.p2p_messages[pid].get_mut(&c) {
                    rec.p2p_ignored = true;
                }
            } else if f as u32 + 1800 > cur {
                let inserted = ns.m.store_input(pid, f as u32, bits);
                if inserted && (f as u32) < cur {
                    ns.m.rewind_replay(f as u32);
                }
            }
        } else {
            self.pending_inputs.push((pid, f as u32, bits));
        }
    }

    /// Periodic sweep matching the reference `A$0` timer: P2P messages that
    /// were not confirmed by the server relay within 800 ms are reverted (and
    /// removed from the local frame buffer) so the authoritative copy can be
    /// applied. Repeated reverts temporarily stop trusting direct P2P input
    /// from that peer with exponential backoff.
    pub(super) fn p2p_sweep(&mut self) {
        if self.last_p2p_sweep.elapsed() < Duration::from_millis(100) {
            return;
        }
        self.last_p2p_sweep = Instant::now();
        let now = Instant::now();
        let mut reverts: Vec<(usize, u32)> = Vec::new();
        for (pid, msgs) in self.p2p_messages.iter_mut().enumerate() {
            for rec in msgs.values_mut() {
                let age = now.saturating_duration_since(rec.time);
                if age > Duration::from_millis(2000) {
                    continue;
                }
                if age > Duration::from_millis(800)
                    && rec.p2p
                    && !rec.node
                    && !rec.p2p_ignored
                    && !rec.reverted
                {
                    rec.reverted = true;
                    reverts.push((pid, rec.frame));
                }
            }
        }
        for (pid, frame) in reverts {
            self.ensure_p2p_player(pid);
            self.p2p_reverts[pid] += 1;
            if self.p2p_reverts[pid] >= 4 {
                self.p2p_reverts[pid] = 0;
                self.p2p_ban_level[pid] = self.p2p_ban_level[pid].saturating_add(1);
                let level = self.p2p_ban_level[pid].min(8) as i32;
                let ban_ms = (15000.0 * 2f64.powi(level)).min(3_600_000.0) as u64;
                self.p2p_ban_until[pid] = Some(now + Duration::from_millis(ban_ms));
            }
            if let Some(ns) = self.net.as_mut() {
                ns.m.recv_revert(pid, frame);
            }
        }
    }

    pub(super) fn handle_admin_inputs(&mut self, payload: &Value) {
        let f = payload.get("f").and_then(Value::as_u64).unwrap_or(0) as u32;
        let a = payload.get("a").cloned().unwrap_or(Value::Null);
        let af = AdminFrame::from_json(&a);
        if af.is_empty() {
            return;
        }
        self.merge_lobby_metas();
        if let Some(ns) = self.net.as_mut() {
            ns.m.apply_late_admin(f, af);
        }
    }

    pub(super) fn send_new_player_state(&mut self, sid: usize) {
        let Some(ns) = self.net.as_ref() else { return };
        let (state_frame, snap) = ns.m.join_snapshot();
        let state_str = encode_state_string(&snap);
        let inputs = Value::Array(ns.m.inputs_since(state_frame));
        let admin = Value::Array(ns.m.admin_since(state_frame));
        let mut gs_wire = self.settings.to_wire();
        if let Some(map) = &self.settings.map {
            gs_wire["map"] = json!(encode_map_string(map));
        }
        let all = json!({
            "state": state_str,
            "stateID": state_frame,
            "fc": ns.m.frame,
            "inputs": inputs,
            "admin": admin,
            "gs": gs_wire,
            "random": self.random.clone(),
        });
        self.sock.emit(
            CMD_INFORM_IN_GAME,
            vec![json!({"sid": sid, "allData": all})],
        );
    }

    pub(super) fn add_maps(&mut self, maps: &Value) {
        // Map payloads arrive as an array of entries/strings, a single encoded
        // string, or a `{size, maps: [{id, s, v}]}` object.
        let arr = maps.as_array().or_else(|| {
            maps.get("maps")
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
        });
        if let Some(arr) = arr {
            for m in arr {
                if let Some(s) = m.as_str() {
                    if let Ok(mf) = decode_map_string(s) {
                        self.settings.map_name = mf.meta.name.clone();
                        self.settings.map_author = mf.meta.author.clone();
                        self.settings.map_raw = mf.to_db_json();
                        self.settings.map = Some(mf);
                        break;
                    }
                } else if let Some(s) = m.get("s").and_then(Value::as_str) {
                    if let Ok(mf) = decode_map_string(s) {
                        self.settings.map_name = mf.meta.name.clone();
                        self.settings.map_author = mf.meta.author.clone();
                        self.settings.map_raw = mf.to_db_json();
                        self.settings.map = Some(mf);
                        break;
                    }
                }
            }
        } else if let Some(s) = maps.as_str() {
            if let Ok(mf) = decode_map_string(s) {
                self.settings.map_name = mf.meta.name.clone();
                self.settings.map_author = mf.meta.author.clone();
                self.settings.map_raw = mf.to_db_json();
                self.settings.map = Some(mf);
            }
        }
    }

    // -- lobby actions -----------------------------------------------------

    pub fn set_ready(&mut self, ready: bool) {
        self.sock.emit(CMD_SET_READY, vec![json!({"ready": ready})]);
    }

    pub fn change_team(&mut self, team: u32) {
        self.sock
            .emit(CMD_CHANGE_OWN_TEAM, vec![json!({"targetTeam": team})]);
    }

    pub fn send_chat(&mut self, msg: &str) {
        self.sock
            .emit(CMD_CHAT_MESSAGE, vec![json!({"message": msg})]);
    }

    pub fn set_team_lock(&mut self, lock: bool) {
        self.sock
            .emit(CMD_DO_TEAM_LOCK, vec![json!({"teamLock": lock})]);
    }

    pub fn send_map_add(&mut self, encoded_map: &str) {
        self.sock
            .emit(CMD_SEND_MAP_ADD, vec![json!({"m": encoded_map})]);
    }

    pub fn send_gamo(&mut self, ga: &str, mo: &str) {
        self.sock
            .emit(CMD_SEND_GAMO, vec![json!({"ga": ga, "mo": mo})]);
    }

    pub fn send_wl(&mut self, wl: u32) {
        self.sock.emit(CMD_SEND_WL, vec![json!({"w": wl})]);
    }

    pub fn set_team_settings(&mut self, tea: bool) {
        self.sock
            .emit(CMD_TEAM_SETTINGS_CHANGE, vec![json!({"t": tea})]);
        // Reference `U_V`: apply locally immediately (the sender may not get
        // event 39 back), then let any echoed event be idempotent.
        self.apply_team_settings_change(tea);
    }

    /// Apply a server `teamSettingsChange` event (reference `k14`): store the
    /// team flag, and when teams are turned off move every non-spectator
    /// player to FFA team 1 (spectators keep team 0).
    pub(super) fn apply_team_settings_change(&mut self, tea: bool) {
        self.settings.teams_enabled = tea;
        if !tea {
            for p in self.players.iter_mut().flatten() {
                if p.team != 0 {
                    p.team = 1;
                }
            }
            for m in self
                .net
                .as_mut()
                .into_iter()
                .flat_map(|ns| ns.m.metas.iter_mut())
            {
                if let Some(m) = m {
                    if m.team != 0 {
                        m.team = 1;
                    }
                }
            }
        }
        if let Some(ns) = self.net.as_mut() {
            ns.m.teams_enabled = tea;
        }
        self.updated += 1;
    }

    pub fn send_map_vote(&mut self, map_id: i64, vote: i64) {
        self.sock.emit(
            CMD_SEND_MAP_VOTE,
            vec![json!({"mapid": map_id, "vote": vote})],
        );
    }

    pub fn send_start_countdown(&mut self, num: u32) {
        self.sock
            .emit(CMD_SEND_START_COUNTDOWN, vec![json!({"num": num})]);
    }

    pub fn send_abort_countdown(&mut self) {
        self.sock.emit(CMD_SEND_ABORT_COUNTDOWN, vec![]);
    }

    /// Host: move another player to a team (reference team ids 0=spec,
    /// 1=FFA, 2=Red, 3=Blue, 4=Green, 5=Yellow).
    pub fn change_other_team(&mut self, id: usize, team: u32) {
        self.sock.emit(
            CMD_CHANGE_OTHER_TEAM,
            vec![json!({"targetID": id, "targetTeam": team})],
        );
    }

    pub fn kick_player(&mut self, id: usize) {
        self.sock.emit(
            CMD_BAN_PLAYER,
            vec![json!({"banshortid": id, "kickonly": true})],
        );
    }

    pub fn ban_player(&mut self, id: usize) {
        self.sock.emit(
            CMD_BAN_PLAYER,
            vec![json!({"banshortid": id, "kickonly": false})],
        );
    }

    pub fn send_host_change(&mut self, id: usize) {
        self.sock
            .emit(CMD_SEND_HOST_CHANGE, vec![json!({"id": id})]);
    }

    pub fn leave(&mut self) {
        if let Some(mut p2p) = self.p2p.take() {
            p2p.close();
        }
        self.sock.ws.close();
    }

    /// Ask the server to return the room from the match back to the lobby
    /// (host action; the server broadcasts event 13 to everyone). The host
    /// also applies the transition locally immediately, like the reference
    /// client (`sendReturnToLobby(); I4f();`) so the button responds even if
    /// the server does not echo event 13 back to the sender.
    pub fn return_to_lobby(&mut self) {
        self.sock.emit(CMD_SEND_RETURN_TO_LOBBY, Vec::new());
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

    /// Whether a live match is currently running on this connection.
    pub fn in_match(&self) -> bool {
        self.net.is_some()
    }

    pub fn is_host(&self) -> bool {
        self.you == self.host_id
    }

    pub fn player(&self, id: usize) -> Option<&LobbyPlayerInfo> {
        self.players.get(id).and_then(|p| p.as_ref())
    }
}
