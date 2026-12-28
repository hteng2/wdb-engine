use super::*;

#[derive(Clone)]
pub struct Bonk2Client {
    pub token: String,
    base: String,
}

impl Default for Bonk2Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Bonk2Client {
    pub fn new() -> Self {
        Self {
            token: String::new(),
            base: API_BASE.to_string(),
        }
    }

    /// Point the client at a different base URL (used by tests / local mocks).
    pub fn with_base(base: impl Into<String>) -> Self {
        Self {
            token: String::new(),
            base: base.into(),
        }
    }

    pub fn set_token(&mut self, token: impl Into<String>) {
        self.token = token.into();
    }

    pub fn is_logged_in(&self) -> bool {
        !self.token.is_empty()
    }

    fn post_raw(&self, path: &str, params: &[(&str, String)]) -> Result<String, String> {
        let url = format!("{}{}", self.base, path);
        let body = form_encode(params);
        let req = agent()
            .post(&url)
            .set("content-type", "application/x-www-form-urlencoded")
            .set("user-agent", UA)
            .set("origin", "https://bonk.io")
            .set("referer", "https://bonk.io/")
            .set("x-requested-with", "XMLHttpRequest")
            .set("accept", "*/*")
            .set("accept-encoding", "identity");
        let resp = match req.send_string(&body) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                return Err(format!(
                    "bonk2.io HTTP {}: {}",
                    code,
                    text.chars().take(120).collect::<String>()
                ));
            }
            Err(e) => return Err(format!("bonk2.io request failed: {}", e)),
        };
        resp.into_string()
            .map_err(|e| format!("bonk2.io read failed: {}", e))
    }

    fn get_text(&self, path: &str) -> Result<String, String> {
        let url = format!("{}{}", self.base, path);
        let req = agent()
            .get(&url)
            .set("user-agent", UA)
            .set("origin", "https://bonk.io")
            .set("referer", "https://bonk.io/")
            .set("x-requested-with", "XMLHttpRequest")
            .set("accept", "*/*")
            .set("accept-encoding", "identity");
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("bonk2.io HTTP {}", code));
            }
            Err(e) => return Err(format!("bonk2.io request failed: {}", e)),
        };
        resp.into_string()
            .map_err(|e| format!("bonk2.io read failed: {}", e))
    }

    fn post_json(&self, path: &str, params: &[(&str, String)]) -> Result<Value, String> {
        let text = self.post_raw(path, params)?;
        serde_json::from_str(&text).map_err(|_| {
            format!(
                "bonk2.io returned non-JSON from {}: {}",
                path,
                text.chars().take(120).collect::<String>()
            )
        })
    }

    // -- accounts ----------------------------------------------------------

    pub fn login(
        &mut self,
        username: &str,
        password: &str,
        remember: bool,
    ) -> Result<Account, String> {
        let v = self.post_json(
            "/scripts/login_legacy.php",
            &[
                ("username", username.to_string()),
                ("password", password.to_string()),
                ("remember", remember.to_string()),
            ],
        )?;
        let acc = Account::from_login(&v)?;
        self.token = acc.token.clone();
        Ok(acc)
    }

    pub fn register(
        &mut self,
        username: &str,
        password: &str,
        remember: bool,
    ) -> Result<Account, String> {
        let v = self.post_json(
            "/scripts/register_legacy.php",
            &[
                ("username", username.to_string()),
                ("password", password.to_string()),
                ("remember", remember.to_string()),
            ],
        )?;
        let acc = Account::from_login(&v)?;
        self.token = acc.token.clone();
        Ok(acc)
    }

    pub fn login_auto(&mut self, remember_token: &str) -> Result<Account, String> {
        let v = self.post_json(
            "/scripts/login_auto.php",
            &[("rememberToken", remember_token.to_string())],
        )?;
        let acc = Account::from_login(&v)?;
        self.token = acc.token.clone();
        Ok(acc)
    }

    pub fn update_avatar(&self, slot: usize, avatar: &Avatar) -> Result<(), String> {
        let v = self.post_json(
            "/scripts/avatar_update.php",
            &[
                ("token", self.token.clone()),
                ("task", "updateavatar".to_string()),
                ("newavatarslot", (slot + 1).to_string()),
                ("newavatar", avatar.to_string()),
            ],
        )?;
        check_result(&v)
    }

    pub fn set_active_avatar(&self, slot: usize) -> Result<(), String> {
        let v = self.post_json(
            "/scripts/avatar_update.php",
            &[
                ("token", self.token.clone()),
                ("task", "updateslot".to_string()),
                ("newactive", (slot + 1).to_string()),
            ],
        )?;
        check_result(&v)
    }

    pub fn change_password(&self, old_password: &str, new_password: &str) -> Result<(), String> {
        let v = self.post_json(
            "/scripts/account_changepassword.php",
            &[
                ("token", self.token.clone()),
                ("oldpassword", old_password.to_string()),
                ("newpassword", new_password.to_string()),
            ],
        )?;
        check_result(&v)
    }

    // -- rooms -------------------------------------------------------------

    /// Fetch the public room list. Pass `need_geolocate = true` on the first
    /// call when the client has no cached latitude/longitude (the server then
    /// locates the client and returns `lat`/`long`/`country`/`createserver`).
    pub fn get_rooms(&mut self, need_geolocate: bool) -> Result<RoomList, String> {
        let gl = if need_geolocate { "y" } else { "n" };
        let v = self.post_json(
            "/scripts/getrooms.php",
            &[
                ("version", CLIENT_VERSION.to_string()),
                ("gl", gl.to_string()),
                ("token", self.token.clone()),
            ],
        )?;
        check_result(&v)?;
        serde_json::from_value(v).map_err(|e| format!("bad room list: {}", e))
    }

    pub fn get_room_address(&self, id: &str) -> Result<RoomAddress, String> {
        let v = self.post_json("/scripts/getroomaddress.php", &[("id", id.to_string())])?;
        if v.get("r").and_then(Value::as_str) != Some("success") {
            return Err(map_api_error(
                v.get("e").and_then(Value::as_str).unwrap_or(""),
            ));
        }
        Ok(RoomAddress {
            id: jstr(v.get("id")),
            address: jstr(v.get("address")),
            server: jstr(v.get("server")),
        })
    }

    /// Fetch the latest main-menu replays (`scripts/replay_get.php`).
    /// The reference posts `{version, offset}` (plus `mode`/`startingFrom`
    /// only when the replay filter is enabled) and receives
    /// `{r, replays: [{id, replaydata, mapid}]}`.
    pub fn get_replays(
        &self,
        offset: u32,
    ) -> Result<Vec<crate::game::replay::ReplayListEntry>, String> {
        let v = self.post_json(
            "/scripts/replay_get.php",
            &[
                ("version", CLIENT_VERSION.to_string()),
                ("offset", offset.to_string()),
            ],
        )?;
        if v.get("r").and_then(Value::as_str) == Some("fail") {
            return Err("replay_get failed".into());
        }
        let arr = v
            .get("replays")
            .cloned()
            .unwrap_or_else(|| Value::Array(vec![]));
        serde_json::from_value(arr).map_err(|e| format!("bad replay list: {}", e))
    }

    pub fn player_counts(&self) -> Result<PlayerCounts, String> {
        let text = self.get_text("/scripts/combinedplayercount.txt")?;
        let v: Value =
            serde_json::from_str(&text).map_err(|e| format!("bad player count response: {}", e))?;
        if !v.get("bonk").map(Value::is_object).unwrap_or(false) {
            return Err("bad player count response".to_string());
        }
        serde_json::from_value(v).map_err(|e| format!("bad player counts: {}", e))
    }

    // -- friends -----------------------------------------------------------

    pub fn friends_task(&self, task: &str, extra: &[(&str, String)]) -> Result<Value, String> {
        let mut params: Vec<(&str, String)> =
            vec![("token", self.token.clone()), ("task", task.to_string())];
        params.extend(extra.iter().cloned());
        self.post_json("/scripts/friends.php", &params)
    }

    pub fn get_friends(&self) -> Result<Value, String> {
        self.friends_task("getfriends", &[])
    }

    pub fn send_friend_request(&self, username: &str) -> Result<Value, String> {
        self.friends_task("send", &[("theirname", username.to_string())])
    }

    pub fn accept_friend(&self, their_id: &str) -> Result<Value, String> {
        self.friends_task("accept", &[("theirid", their_id.to_string())])
    }

    pub fn unfriend(&self, their_id: &str) -> Result<Value, String> {
        self.friends_task("unfriend", &[("theirid", their_id.to_string())])
    }

    pub fn delete_friend_request(&self, their_id: &str) -> Result<Value, String> {
        self.friends_task("deleterequest", &[("theirid", their_id.to_string())])
    }

    // -- maps --------------------------------------------------------------

    fn parse_map_list(path: &str, text: &str) -> Result<MapList, String> {
        let v: Value = serde_json::from_str(text).map_err(|_| {
            format!(
                "bonk2.io returned non-JSON from {}: {}",
                path,
                text.chars().take(120).collect::<String>()
            )
        })?;
        if v.get("r").and_then(Value::as_str) != Some("success") {
            return Err(map_api_error(
                v.get("e").and_then(Value::as_str).unwrap_or(""),
            ));
        }
        let maps = v.get("maps").cloned().unwrap_or(Value::Array(vec![]));
        let more = v.get("more").cloned().unwrap_or(Value::Bool(false));
        let maps: Vec<MapEntry> = serde_json::from_value(maps).unwrap_or_default();
        Ok(MapList { maps, more })
    }

    fn map_list_from(&self, path: &str, params: &[(&str, String)]) -> Result<MapList, String> {
        let text = self.post_raw(path, params)?;
        Self::parse_map_list(path, &text)
    }

    /// Curated picks list (`scripts/hotmaps/picks.txt`, GET).
    pub fn map_picks(&self) -> Result<MapList, String> {
        let path = "/scripts/hotmaps/picks.txt";
        let text = self.get_text(path)?;
        Self::parse_map_list(path, &text)
    }

    /// Hot maps cache (`scripts/hotmaps/cache3_{level}_{kind}.txt`, GET).
    /// `kind` is `hot` (general), `ard` (death arrows) or `sp` (grapple);
    /// `level` selects the NEWEST (1) .. TOP RATED (7) slider position.
    pub fn map_hot(&self, kind: &str, level: usize) -> Result<MapList, String> {
        let level = level.clamp(1, 7);
        let path = format!("/scripts/hotmaps/cache3_{}_{}.txt", level, kind);
        let text = self.get_text(&path)?;
        Self::parse_map_list(&path, &text)
    }

    pub fn map_search(
        &self,
        query: &str,
        sort_best: bool,
        search_author: bool,
        search_map_name: bool,
        page: u32,
    ) -> Result<MapList, String> {
        self.map_list_from(
            "/scripts/map_getsearch.php",
            &[
                ("searchauthor", search_author.to_string()),
                ("searchmapname", search_map_name.to_string()),
                (
                    "searchsort",
                    if sort_best { "best" } else { "newest" }.to_string(),
                ),
                ("searchstring", query.to_string()),
                ("startingfrom", (page * 32).to_string()),
            ],
        )
    }

    pub fn map_fresh(&self, page: u32) -> Result<MapList, String> {
        self.map_list_from(
            "/scripts/map_getfresh.php",
            &[("startingfrom", (page * 32).to_string())],
        )
    }

    pub fn map_favorites(&self, page: u32) -> Result<MapList, String> {
        self.map_list_from(
            "/scripts/map_getfave.php",
            &[
                ("token", self.token.clone()),
                ("startingfrom", (page * 32).to_string()),
            ],
        )
    }

    pub fn map_own(&self, page: u32) -> Result<MapList, String> {
        self.map_list_from(
            "/scripts/map_getown.php",
            &[
                ("token", self.token.clone()),
                ("startingfrom", (page * 30).to_string()),
            ],
        )
    }

    pub fn map_set_favorite(&self, map_id: &str, favorite: bool) -> Result<(), String> {
        let v = self.post_json(
            "/scripts/map_fave.php",
            &[
                ("token", self.token.clone()),
                ("mapid", map_id.to_string()),
                ("action", if favorite { "f" } else { "u" }.to_string()),
            ],
        )?;
        if let Some(r) = v.get("r").and_then(Value::as_str) {
            if r != "success" {
                return Err(map_api_error(
                    v.get("e").and_then(Value::as_str).unwrap_or(""),
                ));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn map_save_public(
        &self,
        map_name: &str,
        leveldata: &str,
        public: bool,
        overwrite_ok: bool,
        mode: &str,
    ) -> Result<Value, String> {
        self.post_json(
            "/scripts/map_save_pub.php",
            &[
                ("mapname", map_name.to_string()),
                ("overwriteok", overwrite_ok.to_string()),
                ("leveldata", leveldata.to_string()),
                ("token", self.token.clone()),
                ("rxid", "0".to_string()),
                ("rxdb", "0".to_string()),
                ("rxn", String::new()),
                ("rxa", String::new()),
                ("public", if public { "1" } else { "0" }.to_string()),
                ("mo", mode.to_string()),
            ],
        )
    }
}
