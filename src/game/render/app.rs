use super::app_types::*;
use super::*;

pub(super) struct App {
    pub(super) screen: Screen,
    pub(super) maps: Vec<MapEntry>,
    pub(super) font: Option<Font>,
    pub(super) status: Option<String>,
    pub(super) game: Option<GameClient>,
    pub(super) lobby_chat_input: String,
    pub(super) lobby_chat_edit: bool,
    pub(super) rooms_password: String,

    // --- rooms UI focus + create-room popup ---
    pub(super) rooms_search: String,
    pub(super) rooms_search_focus: bool,
    pub(super) rooms_modes: [bool; 6],
    pub(super) join_popup_open: bool,
    pub(super) join_popup_room: String,
    pub(super) create_open: bool,
    pub(super) create_focus: u8, // 0 none, 1 name, 2 password, 3 max players, 4 min level, 5 max level
    pub(super) create_name: String,
    pub(super) create_password: String,
    pub(super) create_max_players: String,
    pub(super) create_min_level: String,
    pub(super) create_max_level: String,
    pub(super) create_hidden: bool,
    pub(super) api: Bonk2Client,
    pub(super) account: Option<Account>,
    pub(super) guest_signed_in: bool,
    pub(super) avatars: Vec<Avatar>,
    pub(super) active_avatar: usize,
    pub(super) api_rxs: Vec<Receiver<ApiResult>>,
    pub(super) account_username: String,
    pub(super) account_password: String,
    pub(super) account_remember: bool,
    pub(super) account_idx: usize,
    pub(super) account_status: String,
    pub(super) account_friends: Vec<serde_json::Value>,
    pub(super) skins: SkinTextures,
    pub(super) skin_slot: usize,
    pub(super) skin_status: String,
    pub(super) edit_slot: usize,
    pub(super) edit_avatar: Avatar,
    pub(super) edit_layer: usize,
    pub(super) edit_prop: usize,
    pub(super) rooms: Vec<Room>,
    pub(super) rooms_list: Option<RoomList>,
    pub(super) room_counts: Option<PlayerCounts>,
    pub(super) rooms_status: String,
    pub(super) rooms_idx: usize,
    pub(super) rooms_scroll: usize,
    pub(super) rooms_need_geo: bool,
    pub(super) rooms_country: String,
    pub(super) rooms_lat: f64,
    pub(super) rooms_long: f64,
    pub(super) rooms_createserver: String,
    pub(super) lobby_map_idx: usize,
    pub(super) lobby_rounds_text: String,
    pub(super) lobby_rounds_focus: bool,
    pub(super) lobby_menu_player: Option<usize>,
    pub(super) lobby_move_player: Option<usize>,
    pub(super) lobby_mode_menu: bool,
    pub(super) lobby_chat_scroll: usize,
    pub(super) map_preview: Option<MapPreview>,
    pub(super) map_preview_sig: String,

    // --- host map picker (popup over the lobby) ---
    pub(super) map_picker_open: bool,
    pub(super) map_picker_category: MapCategory,
    pub(super) map_picker_menu: bool,
    pub(super) map_picker_hotness: usize,
    pub(super) map_picker_search_name: bool,
    pub(super) map_picker_search_author: bool,
    pub(super) map_picker_search_best: bool,
    pub(super) map_picker_scroll: usize,
    pub(super) map_picker_query: String,
    pub(super) map_picker_editing: bool,
    pub(super) map_picker_items: Vec<MapPickerItem>,
    pub(super) map_picker_page: u32,
    pub(super) map_picker_gen: u64,
    pub(super) map_picker_more: bool,
    pub(super) map_picker_status: String,
    pub(super) map_picker_loading: bool,
    pub(super) map_picker_previews: HashMap<String, Option<MapPreview>>,

    // --- configurable controls ---
    pub(super) controls: [KeyCode; 6],
    pub(super) controls_listening: Option<usize>,
    pub(super) framerate: u32,
    pub(super) framerate_text: String,
    pub(super) framerate_focus: bool,
    pub(super) login_mode: LoginMode,

    pub(super) stats_open: bool,

    // --- main-menu background replays ---
    pub(super) menu_btn_alpha: f32,
    pub(super) replays: Vec<DecodedReplay>,
    pub(super) replay_idx: usize,
    pub(super) replay_sim: Option<ReplaySim>,
    pub(super) replays_fetching: bool,
    pub(super) replays_fetched: bool,
    pub(super) replay_accum: f64,
    pub(super) replay_elapsed: f64,
    pub(super) replay_last_time: f64,
    pub(super) replay_credit_timer: f64,
    pub(super) replay_credit_state: u8,
}

impl App {
    pub(super) fn new() -> Self {
        let maps = load_map_entries();
        let font = load_ui_font();
        let mut app = Self {
            screen: Screen::Login,
            maps,
            font,
            status: None,
            game: None,
            lobby_chat_input: String::new(),
            lobby_chat_edit: false,
            rooms_password: String::new(),
            rooms_search: String::new(),
            rooms_search_focus: false,
            rooms_modes: [true; 6],
            join_popup_open: false,
            join_popup_room: String::new(),
            create_open: false,
            create_focus: 0,
            create_name: String::new(),
            create_password: String::new(),
            create_max_players: "8".into(),
            create_min_level: "0".into(),
            create_max_level: "999".into(),
            create_hidden: false,
            api: Bonk2Client::new(),
            account: None,
            guest_signed_in: false,
            avatars: vec![Avatar::default(); 5],
            active_avatar: 0,
            api_rxs: Vec::new(),
            account_username: String::new(),
            account_password: String::new(),
            account_remember: false,
            account_idx: 0,
            account_status: String::new(),
            account_friends: Vec::new(),
            skins: SkinTextures::default(),
            skin_slot: 0,
            skin_status: String::new(),
            edit_slot: 0,
            edit_avatar: Avatar::default(),
            edit_layer: 0,
            edit_prop: 0,
            rooms: Vec::new(),
            rooms_list: None,
            room_counts: None,
            rooms_status: String::new(),
            rooms_idx: 0,
            rooms_scroll: 0,
            rooms_need_geo: true,
            rooms_country: String::new(),
            rooms_lat: 0.0,
            rooms_long: 0.0,
            rooms_createserver: String::new(),
            lobby_map_idx: 0,
            lobby_rounds_text: String::new(),
            lobby_rounds_focus: false,
            lobby_menu_player: None,
            lobby_move_player: None,
            lobby_mode_menu: false,
            lobby_chat_scroll: 0,
            map_preview: None,
            map_preview_sig: String::new(),
            map_picker_open: false,
            map_picker_category: MapCategory::Local,
            map_picker_menu: false,
            map_picker_hotness: 4,
            map_picker_search_name: true,
            map_picker_search_author: true,
            map_picker_search_best: true,
            map_picker_scroll: 0,
            map_picker_query: String::new(),
            map_picker_editing: false,
            map_picker_items: Vec::new(),
            map_picker_page: 0,
            map_picker_gen: 0,
            map_picker_more: false,
            map_picker_status: String::new(),
            map_picker_loading: false,
            map_picker_previews: HashMap::new(),
            controls: default_binds(),
            controls_listening: None,
            framerate: default_framerate(),
            framerate_text: default_framerate().to_string(),
            framerate_focus: false,
            login_mode: LoginMode::Choose,
            stats_open: false,
            menu_btn_alpha: 1.0,
            replays: Vec::new(),
            replay_idx: 0,
            replay_sim: None,
            replays_fetching: false,
            replays_fetched: false,
            replay_accum: 0.0,
            replay_elapsed: 0.0,
            replay_last_time: 0.0,
            replay_credit_timer: 0.0,
            replay_credit_state: 1,
        };
        // Restore saved skins and try auto-login from the remember token.
        let saved = read_saved_session();
        if saved.avatars.len() == 5 {
            app.avatars = saved.avatars;
            app.active_avatar = saved.active_avatar.min(4);
        }
        let defaults = default_binds();
        for i in 0..6 {
            app.controls[i] = key_from_name(&saved.binds[i]).unwrap_or(defaults[i]);
        }
        app.framerate = if saved.framerate == 0 {
            default_framerate()
        } else {
            saved.framerate.clamp(1, 9999)
        };
        app.framerate_text = app.framerate.to_string();
        app.account_username = saved.username.clone();
        if !saved.remember_token.is_empty() {
            let token = saved.remember_token.clone();
            app.account_status = "Auto logging in...".into();
            app.spawn_job(move |mut api| ApiResult::AutoLogin {
                res: api.login_auto(&token),
            });
        }
        // Main-menu background replays are public; prefetch them at startup.
        app.ensure_replays();
        // CLI arguments are parsed by the binary (for `--headless`); the
        // interactive client is online-only and starts on the sign-in screen.
        app
    }

    // --- account / skin / api helpers -------------------------------------

    pub(super) fn current_avatar(&self) -> Avatar {
        self.avatars
            .get(self.active_avatar)
            .or_else(|| self.avatars.first())
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn persist_session(&self) {
        let s = SavedSession {
            remember_token: match &self.account {
                Some(acc) if self.account_remember => acc.remember_token.clone(),
                _ => String::new(),
            },
            username: self.account_username.clone(),
            avatars: self.avatars.clone(),
            active_avatar: self.active_avatar,
            binds: self.controls.map(|k| format!("{k:?}")),
            framerate: self.framerate,
        };
        write_saved_session(&s);
    }

    pub(super) fn save_controls(&self) {
        let mut s = read_saved_session();
        s.binds = self.controls.map(|k| format!("{k:?}"));
        write_saved_session(&s);
    }

    pub(super) fn save_framerate(&self) {
        let mut s = read_saved_session();
        s.framerate = self.framerate;
        write_saved_session(&s);
    }

    /// Return to the sign-in screen, clearing the account/token but keeping
    /// saved skins and control bindings.
    pub(super) fn sign_out(&mut self) {
        self.account = None;
        self.guest_signed_in = false;
        self.api.set_token(String::new());
        self.account_remember = false;
        self.account_password.clear();
        self.account_idx = 0;
        self.account_status.clear();
        self.game = None;
        self.persist_session();
        self.login_mode = LoginMode::Choose;
        self.account_idx = 0;
        self.screen = Screen::Login;
    }

    pub(super) fn spawn_job<F>(&mut self, f: F)
    where
        F: FnOnce(Bonk2Client) -> ApiResult + Send + 'static,
    {
        let api = self.api.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(api)))
                .unwrap_or_else(|_| ApiResult::Failed("API worker panicked".into()));
            let _ = tx.send(res);
        });
        self.api_rxs.push(rx);
    }

    pub(super) fn apply_account(&mut self, mut acc: Account, remember: bool) {
        acc.ensure_slots();
        self.api.set_token(acc.token.clone());
        self.avatars = acc.avatars.clone();
        self.active_avatar = acc.active_avatar.min(4);
        self.account_username = acc.username.clone();
        self.account_remember = remember;
        self.guest_signed_in = false;
        self.account_status = format!("Logged in as {} (#{})", acc.username, acc.id);
        if let Some(arr) = acc.friends.as_array() {
            self.account_friends = arr.clone();
        }
        self.account = Some(acc);
        self.persist_session();
        self.login_mode = LoginMode::Choose;
        if self.screen == Screen::Login {
            self.screen = Screen::Menu;
        }
    }

    /// Continue as a guest (no bonk2.io account); required sign-in alternative.
    pub(super) fn login_as_guest(&mut self) {
        if self.account_username.trim().is_empty() {
            self.account_username = "Guest".into();
        }
        self.account = None;
        self.api.set_token(String::new());
        self.guest_signed_in = true;
        self.account_status = format!("Signed in as guest {}", self.account_username.trim());
        // Remember the guest name without discarding any saved account token.
        let mut saved = read_saved_session();
        saved.username = self.account_username.clone();
        write_saved_session(&saved);
        self.login_mode = LoginMode::Choose;
        self.screen = Screen::Menu;
    }

    pub(super) fn submit_login(&mut self, register: bool) {
        let username = self.account_username.trim().to_string();
        let password = self.account_password.clone();
        let remember = self.account_remember;
        if username.is_empty() || password.is_empty() {
            self.account_status = "Enter username and password".into();
            return;
        }
        self.account_status = if register {
            "Creating account..."
        } else {
            "Signing in..."
        }
        .into();
        self.spawn_job(move |mut api| {
            let res = if register {
                api.register(&username, &password, remember)
            } else {
                api.login(&username, &password, remember)
            };
            ApiResult::Login {
                register,
                res,
                remember,
            }
        });
    }

    pub(super) fn poll_api(&mut self) {
        let mut results = Vec::new();
        let mut i = 0;
        while i < self.api_rxs.len() {
            match self.api_rxs[i].try_recv() {
                Ok(r) => {
                    results.push(r);
                    self.api_rxs.swap_remove(i);
                }
                Err(TryRecvError::Empty) => i += 1,
                Err(TryRecvError::Disconnected) => {
                    self.api_rxs.swap_remove(i);
                }
            }
        }
        for r in results {
            self.handle_api_result(r);
        }
    }

    pub(super) fn handle_api_result(&mut self, r: ApiResult) {
        match r {
            ApiResult::Login {
                register,
                res,
                remember,
            } => match res {
                Ok(acc) => {
                    self.apply_account(acc, remember);
                    self.account_password.clear();
                    if register {
                        self.account_status = format!("Account created: {}", self.account_username);
                    }
                }
                Err(e) => {
                    if self.screen == Screen::Login {
                        self.account_status = format!("Sign in failed: {}", e);
                    } else {
                        self.account_status = e;
                    }
                }
            },
            ApiResult::AutoLogin { res } => match res {
                Ok(acc) => {
                    let name = acc.username.clone();
                    self.apply_account(acc, true);
                    self.account_status = format!("Auto logged in as {}", name);
                }
                Err(e) => {
                    self.account_status = format!("Auto login failed: {}", e);
                    let mut s = read_saved_session();
                    s.remember_token.clear();
                    write_saved_session(&s);
                }
            },
            ApiResult::SaveAvatar { slot, res } => {
                self.skin_status = match res {
                    Ok(()) => format!("Saved skin slot {} to bonk2.io", slot + 1),
                    Err(e) => format!("Save failed: {}", e),
                };
            }
            ApiResult::SetActive { slot, res } => {
                self.skin_status = match res {
                    Ok(()) => format!("Active skin slot set to {}", slot + 1),
                    Err(e) => format!("Failed to set active slot: {}", e),
                };
            }
            ApiResult::Rooms { res } => match res {
                Ok(list) => {
                    let lat = list.lat_opt().unwrap_or(self.rooms_lat);
                    let long = list.long_opt().unwrap_or(self.rooms_long);
                    self.rooms_lat = lat;
                    self.rooms_long = long;
                    if !list.country.is_empty() {
                        self.rooms_country = list.country.clone();
                    }
                    if !list.createserver.is_empty() {
                        self.rooms_createserver = list.createserver.clone();
                    }
                    let miles = self.rooms_country == "GB" || self.rooms_country == "US";
                    let sorted = list.sorted_rooms(lat, long, miles);
                    if sorted.is_empty() {
                        self.rooms_idx = 0;
                    } else {
                        self.rooms_idx = self.rooms_idx.min(sorted.len() - 1);
                    }
                    self.rooms_status.clear();
                    self.rooms_need_geo = false;
                    self.rooms = sorted;
                    self.rooms_list = Some(list);
                }
                Err(e) => self.rooms_status = format!("Room list failed: {}", e),
            },
            ApiResult::Counts { res } => {
                if let Ok(c) = res {
                    self.room_counts = Some(c);
                }
            }
            ApiResult::GameConnected { res } => match res {
                Ok(game) => {
                    self.status = None;
                    self.game = Some(game);
                    self.lobby_chat_input.clear();
                    self.lobby_chat_edit = false;
                    self.map_picker_open = false;
                    self.map_picker_menu = false;
                    let needs_map = self
                        .game
                        .as_ref()
                        .map(|g| g.is_host() && g.settings.map.is_none())
                        .unwrap_or(false);
                    if needs_map {
                        // Freshly created custom room: ask the host to pick a map.
                        self.open_map_picker();
                    }
                    self.screen = Screen::Lobby;
                }
                Err(e) => {
                    self.status = Some(format!("Game server: {}", e));
                    self.rooms_status = format!("Game server: {}", e);
                }
            },
            ApiResult::Friends { res } => match res {
                Ok(v) => {
                    if let Some(arr) = v
                        .get("friends")
                        .and_then(|f| f.as_array())
                        .or_else(|| v.as_array())
                    {
                        self.account_friends = arr.clone();
                        if let Some(acc) = self.account.as_mut() {
                            acc.friends = v.get("friends").cloned().unwrap_or_default();
                        }
                    }
                    self.account_status = "Friends refreshed".into();
                }
                Err(e) => self.account_status = format!("Friends failed: {}", e),
            },
            ApiResult::MapList { res, page, gen } => {
                if gen == self.map_picker_gen {
                    self.map_picker_loading = false;
                    match res {
                        Ok(list) => {
                            let more = list.has_more();
                            let new_items = map_picker_items_from_list(list);
                            if page == 0 {
                                self.map_picker_items = new_items;
                                self.map_picker_scroll = 0;
                            } else {
                                self.map_picker_items.extend(new_items);
                            }
                            self.map_picker_more = more;
                            self.map_picker_status = if self.map_picker_items.is_empty() {
                                "No Maps".to_string()
                            } else {
                                String::new()
                            };
                            // A hot/picks response replaces the whole list and
                            // is never paginated further.
                            if matches!(
                                self.map_picker_category,
                                MapCategory::Picks | MapCategory::Hot | MapCategory::DeathArrows
                            ) {
                                self.map_picker_more = false;
                            }
                        }
                        Err(e) => {
                            self.map_picker_status = format!("Fetch error: {}", e);
                            self.map_picker_more = false;
                        }
                    }
                }
            }
            ApiResult::Replays { res } => {
                self.replays_fetching = false;
                self.replays_fetched = true;
                match res {
                    Ok(list) if !list.is_empty() => {
                        self.replays = list;
                        self.start_replay(0);
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("bonk-game: main-menu replays unavailable: {}", e),
                }
            }
            ApiResult::Failed(e) => {
                self.account_status = e.clone();
                self.rooms_status = e.clone();
                self.skin_status = e;
            }
        }
    }

    // --- main-menu background replays -------------------------------------

    pub(super) fn ensure_replays(&mut self) {
        if self.replays_fetched || self.replays_fetching {
            return;
        }
        self.replays_fetching = true;
        self.spawn_job(move |api| {
            let res = api.get_replays(0).and_then(|entries| {
                let mut out = Vec::new();
                for e in entries {
                    match decode_replay(e.id, &e.replaydata) {
                        Ok(r) => out.push(r),
                        Err(err) => eprintln!("bonk-game: skipping replay {}: {}", e.id, err),
                    }
                }
                if out.is_empty() {
                    Err("no playable replays".into())
                } else {
                    Ok(out)
                }
            });
            ApiResult::Replays { res }
        });
    }

    pub(super) fn start_replay(&mut self, idx: usize) {
        self.replay_sim = None;
        self.replay_accum = 0.0;
        self.replay_elapsed = 0.0;
        self.replay_credit_timer = 0.0;
        self.replay_credit_state = 1;
        self.replay_last_time = get_time();
        self.replay_idx = idx;
        if self.replays.is_empty() {
            return;
        }
        // Skip entries the simulation cannot build from.
        for off in 0..self.replays.len() {
            let i = (idx + off) % self.replays.len();
            match ReplaySim::new(&self.replays[i]) {
                Ok(sim) => {
                    self.replay_idx = i;
                    self.replay_sim = Some(sim);
                    break;
                }
                Err(e) => eprintln!(
                    "bonk-game: replay {} could not start: {}",
                    self.replays[i].id, e
                ),
            }
        }
    }

    pub(super) fn next_replay(&mut self) {
        if self.replays.is_empty() {
            return;
        }
        let next = (self.replay_idx + 1) % self.replays.len();
        self.start_replay(next);
    }

    pub(super) fn prev_replay(&mut self) {
        if self.replays.is_empty() {
            return;
        }
        let len = self.replays.len();
        let prev = (self.replay_idx + len - 1) % len;
        self.start_replay(prev);
    }

    /// Advance the background replay at the reference 30 fps clock.
    pub(super) fn tick_replay(&mut self) {
        let now = get_time();
        let dt = (now - self.replay_last_time).clamp(0.0, 0.1);
        self.replay_last_time = now;
        if self.replay_sim.is_none() {
            return;
        }
        self.replay_elapsed += dt;
        // Reference caps a replay at 16 seconds.
        if self.replay_elapsed > 16.0 {
            self.next_replay();
            return;
        }
        self.replay_accum += dt;
        let step_dt = 1.0 / 30.0;
        let mut steps = 0;
        while self.replay_accum >= step_dt && steps < 3 {
            self.replay_accum -= step_dt;
            steps += 1;
            if let Some(sim) = self.replay_sim.as_mut() {
                sim.step();
            }
            let done = self
                .replay_sim
                .as_ref()
                .map(|s| s.finished())
                .unwrap_or(true);
            if done {
                self.next_replay();
                return;
            }
        }
        // Alternate map credits with the original-map credits every 2.5s.
        self.replay_credit_timer += dt;
        if self.replay_credit_timer >= 2.5 {
            self.replay_credit_timer = 0.0;
            if let Some(rep) = self.replays.get(self.replay_idx) {
                if !rep.rxn.is_empty() {
                    self.replay_credit_state = if self.replay_credit_state == 1 { 2 } else { 1 };
                }
            }
        }
    }

    pub(super) fn enter_rooms(&mut self) {
        self.screen = Screen::Rooms;
        self.refresh_rooms();
    }

    // --- host map picker (popup over the lobby) ---------------------------

    pub(super) fn open_map_picker(&mut self) {
        self.map_picker_open = true;
        self.map_picker_menu = false;
        self.map_picker_editing = false;
        self.map_picker_query.clear();
        self.map_picker_status.clear();
        self.map_picker_scroll = 0;
        self.map_picker_page = 0;
        self.map_picker_more = false;
        self.map_picker_loading = false;
        self.map_picker_previews.clear();
        self.map_picker_category = MapCategory::Local;
        self.map_picker_fill_local();
    }

    pub(super) fn close_map_picker(&mut self) {
        self.map_picker_open = false;
        self.map_picker_menu = false;
        self.map_picker_editing = false;
        self.map_picker_loading = false;
        self.map_picker_gen = self.map_picker_gen.wrapping_add(1);
    }

    pub(super) fn map_picker_fill_local(&mut self) {
        let q = self.map_picker_query.trim().to_lowercase();
        let items: Vec<MapPickerItem> = self
            .maps
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                q.is_empty()
                    || m.name.to_lowercase().contains(&q)
                    || m.author.to_lowercase().contains(&q)
            })
            .map(|(i, m)| MapPickerItem {
                name: m.name.clone(),
                author: m.author.clone(),
                mode: m.mode.clone(),
                votes: None,
                date: String::new(),
                source: MapPickerSource::Local(i),
                preview_key: format!("l:{}", i),
            })
            .collect();
        self.map_picker_items = items;
        self.map_picker_more = false;
        self.map_picker_page = 0;
        if self.map_picker_items.is_empty() {
            self.map_picker_status = "No Maps".into();
        } else {
            self.map_picker_status.clear();
        }
    }

    pub(super) fn map_picker_select_category(&mut self, category: MapCategory) {
        if category.needs_login() && !self.api.is_logged_in() {
            return;
        }
        self.map_picker_category = category;
        self.map_picker_menu = false;
        self.map_picker_scroll = 0;
        self.map_picker_items.clear();
        self.map_picker_page = 0;
        self.map_picker_more = false;
        self.map_picker_status.clear();
        self.map_picker_loading = false;
        self.map_picker_gen = self.map_picker_gen.wrapping_add(1);
        match category {
            MapCategory::Local => self.map_picker_fill_local(),
            c if c.is_b1() => {
                self.map_picker_status = "BONK 1 maps are not supported".into();
            }
            _ => self.map_picker_fetch(0),
        }
    }

    pub(super) fn map_picker_fetch(&mut self, page: u32) {
        if !matches!(
            self.map_picker_category,
            MapCategory::Picks
                | MapCategory::Hot
                | MapCategory::DeathArrows
                | MapCategory::MyMaps
                | MapCategory::MyFavs
                | MapCategory::Search
        ) {
            return;
        }
        self.map_picker_loading = true;
        self.map_picker_page = page;
        if page == 0 {
            self.map_picker_status = "Fetching...".into();
        }
        self.map_picker_gen = self.map_picker_gen.wrapping_add(1);
        let gen = self.map_picker_gen;
        let cat = self.map_picker_category;
        let query = self.map_picker_query.trim().to_string();
        let best = self.map_picker_search_best;
        let search_name = self.map_picker_search_name;
        let search_author = self.map_picker_search_author;
        let hotness = self.map_picker_hotness;
        self.spawn_job(move |api| {
            let res = match cat {
                MapCategory::Picks => api.map_picks(),
                MapCategory::Hot => api.map_hot("hot", hotness),
                MapCategory::DeathArrows => api.map_hot("ard", hotness),
                MapCategory::MyMaps => api.map_own(page),
                MapCategory::MyFavs => api.map_favorites(page),
                MapCategory::Search => {
                    api.map_search(&query, best, search_author, search_name, page)
                }
                _ => Ok(MapList::default()),
            };
            ApiResult::MapList { res, page, gen }
        });
    }

    pub(super) fn map_picker_build_visible_previews(&mut self, visible: usize) {
        let start = self.map_picker_scroll;
        let end = (start + visible).min(self.map_picker_items.len());
        for idx in start..end {
            let Some(item) = self.map_picker_items.get(idx) else {
                continue;
            };
            let key = item.preview_key.clone();
            if self.map_picker_previews.contains_key(&key) {
                continue;
            }
            let source = item.source.clone();
            let pv = match source {
                MapPickerSource::Local(i) => self
                    .maps
                    .get(i)
                    .and_then(|e| MapFile::load(&e.path).ok())
                    .map(|m| MapPreview::from_map(&m)),
                MapPickerSource::Online { leveldata } => {
                    crate::game::codec::decode_map_string(&leveldata)
                        .ok()
                        .map(|m| MapPreview::from_map(&m))
                }
            };
            self.map_picker_previews.insert(key, pv);
        }
    }

    /// Load the clicked picker entry into the hosted room (host only) and
    /// close the picker popup.
    pub(super) fn map_picker_choose(&mut self, idx: usize) {
        let is_host = self.game.as_ref().map(|g| g.is_host()).unwrap_or(false);
        if !is_host {
            self.map_picker_status = "Only the host can choose the map".into();
            return;
        }
        let Some(item) = self.map_picker_items.get(idx).cloned() else {
            return;
        };
        let picked: Result<(MapFile, String, Option<usize>), String> = match &item.source {
            MapPickerSource::Local(i) => match self.maps.get(*i) {
                Some(entry) => match MapFile::load(&entry.path) {
                    Ok(map) => {
                        let enc = crate::game::codec::encode_map_string(&map);
                        Ok((map, enc, Some(*i)))
                    }
                    Err(e) => Err(format!("Failed to load map: {}", e)),
                },
                None => Err("No map selected".into()),
            },
            MapPickerSource::Online { leveldata } => {
                if leveldata.trim().is_empty() {
                    Err("Map has no level data".into())
                } else {
                    match crate::game::codec::decode_map_string(leveldata) {
                        Ok(map) => {
                            let enc = crate::game::codec::encode_map_string(&map);
                            Ok((map, enc, None))
                        }
                        Err(e) => Err(format!("Failed to decode map: {}", e)),
                    }
                }
            }
        };
        match picked {
            Ok((map, encoded, local_idx)) => {
                let name = map.meta.name.clone();
                let author = map.meta.author.clone();
                if let Some(i) = local_idx {
                    self.lobby_map_idx = i;
                }
                if let Some(game) = self.game.as_mut() {
                    game.settings.map_name = name.clone();
                    game.settings.map_author = author.clone();
                    game.settings.map_raw = map.to_db_json();
                    game.settings.map = Some(map);
                    game.send_map_add(&encoded);
                }
                self.close_map_picker();
            }
            Err(e) => self.map_picker_status = e,
        }
    }

    // --- game-server endpoint helpers -------------------------------------

    pub(super) fn identity(&self) -> ClientIdentity {
        let (name, guest, token, dbid, level) = match &self.account {
            Some(acc) => (
                acc.username.clone(),
                false,
                self.api.token.clone(),
                acc.id,
                acc.level(),
            ),
            None => {
                let n = self.account_username.trim();
                (
                    if n.is_empty() {
                        "Guest".to_string()
                    } else {
                        n.to_string()
                    },
                    true,
                    String::new(),
                    0,
                    1,
                )
            }
        };
        ClientIdentity {
            name,
            guest,
            token,
            dbid,
            level,
            avatar: self.current_avatar(),
            latitude: self.rooms_lat,
            longitude: self.rooms_long,
            country: if self.rooms_country.is_empty() {
                "na".to_string()
            } else {
                self.rooms_country.clone()
            },
        }
    }

    pub(super) fn connect_room_by_id(&mut self, id: String) {
        let identity = self.identity();
        let password = self.rooms_password.clone();
        let room_name = self
            .rooms
            .iter()
            .find(|r| r.id_string() == id)
            .map(|r| r.roomname.clone())
            .unwrap_or_default();
        self.rooms_status = format!("Resolving room {}...", id);
        self.spawn_job(move |api| {
            let res = match api.get_room_address(&id) {
                Ok(addr) => GameClient::join(identity, &addr.server, &addr.address, &password, "")
                    .map(|mut c| {
                        c.room_name = room_name;
                        c
                    }),
                Err(e) => Err(e),
            };
            ApiResult::GameConnected { res }
        });
    }

    pub(super) fn create_room(&mut self, opts: RoomOptions) {
        let identity = self.identity();
        let server = if self.rooms_createserver.is_empty() {
            "river1".to_string()
        } else {
            self.rooms_createserver.clone()
        };
        let mut opts = opts;
        if opts.room_name.trim().is_empty() {
            opts.room_name = format!("{}'s game", identity.name);
        } else {
            opts.room_name = opts.room_name.trim().to_string();
        }
        // Start a newly created room with a random local map.
        if opts.map_raw.is_none() && !self.maps.is_empty() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as usize)
                .unwrap_or(0);
            let idx = nanos % self.maps.len();
            if let Ok(map) = MapFile::load(&self.maps[idx].path) {
                let enc = crate::game::codec::encode_map_string(&map);
                opts.map_raw = Some(serde_json::json!(enc));
                self.lobby_map_idx = idx;
            }
        }
        self.rooms_status = format!("Creating room on {}...", server);
        self.spawn_job(move |_api| ApiResult::GameConnected {
            res: GameClient::create(identity, &server, &opts),
        });
    }

    pub(super) fn refresh_rooms(&mut self) {
        let need_geo = self.rooms_need_geo;
        self.rooms_status.clear();
        self.spawn_job(move |mut api| ApiResult::Rooms {
            res: api.get_rooms(need_geo),
        });
        self.spawn_job(move |api| ApiResult::Counts {
            res: api.player_counts(),
        });
    }
}

pub(super) fn manifest_path(rel: &str) -> PathBuf {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    if m.exists() {
        return m;
    }
    PathBuf::from(rel)
}

pub(super) fn load_ui_font() -> Option<Font> {
    let bytes = std::fs::read(manifest_path("fonts/fptmed.otf")).ok()?;
    load_ttf_font_from_bytes(&bytes).ok()
}

pub(super) fn load_map_entries() -> Vec<MapEntry> {
    let dir = manifest_path("maps");
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        if let Ok(map) = MapFile::load(&path) {
            out.push(MapEntry {
                path,
                name: if map.meta.name.is_empty() {
                    "unnamed".to_string()
                } else {
                    map.meta.name.clone()
                },
                author: if map.meta.author.is_empty() {
                    "unknown".to_string()
                } else {
                    map.meta.author.clone()
                },
                mode: mode_label(&map.meta.mode),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub(super) fn mode_label(mo: &str) -> String {
    match mo {
        "" => "Classic".into(),
        "ar" => "Arrows".into(),
        "sp" => "Standard Pool".into(),
        "v" => "Volley".into(),
        "bs" => "Bouncy".into(),
        other => {
            if other.is_empty() {
                "Classic".into()
            } else {
                other.to_string()
            }
        }
    }
}
