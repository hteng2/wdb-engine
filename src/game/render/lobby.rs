use super::game_view::ping_color;
use super::preview::draw_map_preview;
use super::*;

pub(super) struct LobbyLayout {
    players: (f32, f32, f32, f32),
    settings: (f32, f32, f32, f32),
    chat: (f32, f32, f32, f32),
}

pub(super) const LOBBY_TOP_H: f32 = 40.0;
pub(super) const LOBBY_TEAM_BTNS: [(&str, u32); 6] = [
    ("FFA", 1),
    ("Red", 2),
    ("Blue", 3),
    ("Green", 4),
    ("Yellow", 5),
    ("Spec", 0),
];

pub(super) fn lobby_layout(w: f32, h: f32) -> LobbyLayout {
    let content_y = LOBBY_TOP_H + 12.0;
    let content_h = (h - content_y - 16.0).max(240.0);
    let left_w = ((w - 48.0) * 0.58).max(380.0);
    let px = 16.0;
    let players_h = 194.0;
    let settings_y = content_y + players_h + 12.0;
    let settings_h = ((content_y + content_h) - settings_y).max(150.0);
    let rx = px + left_w + 16.0;
    let chat_w = (w - rx - 16.0).max(220.0);
    LobbyLayout {
        players: (px, content_y, left_w, players_h),
        settings: (px, settings_y, left_w, settings_h),
        chat: (rx, content_y, chat_w, content_h),
    }
}

pub(super) fn lobby_player_cell(r: (f32, f32, f32, f32), k: usize) -> (f32, f32, f32, f32) {
    let (px, py, pw, _) = r;
    let cell_w = (pw - 24.0 - 8.0) * 0.5;
    let col = k / 4;
    let row = k % 4;
    (
        px + 12.0 + col as f32 * (cell_w + 8.0),
        py + 34.0 + row as f32 * 22.0,
        cell_w,
        22.0,
    )
}

pub(super) fn lobby_player_entries(
    game: &GameClient,
    l: &LobbyLayout,
) -> Vec<(usize, (f32, f32, f32, f32))> {
    let mut out = Vec::new();
    let mut k = 0usize;
    for (id, p) in game.players.iter().enumerate() {
        if p.is_some() {
            if k >= 8 {
                break;
            }
            out.push((id, lobby_player_cell(l.players, k)));
            k += 1;
        }
    }
    out
}

/// Equal-width button slot on the players panel bottom row (7 slots:
/// FFA/Red/Blue/Green/Yellow/Spec/Ready).
pub(super) fn lobby_team_btn_rect(l: &LobbyLayout, i: usize) -> (f32, f32, f32, f32) {
    let (px, py, pw, ph) = l.players;
    let inner = pw - 24.0;
    let n = 7.0f32;
    let gap = 6.0;
    let bw = (inner - gap * (n - 1.0)) / n;
    (px + 12.0 + i as f32 * (bw + gap), py + ph - 42.0, bw, 30.0)
}

pub(super) fn lobby_settings_inner(l: &LobbyLayout) -> (f32, f32, f32) {
    let (sx, sy, sw, _) = l.settings;
    (sx + 12.0, sy + 34.0, sw - 24.0)
}

pub(super) fn lobby_mode_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let bw = (iw - 12.0) * 0.5;
    (ix, iy, bw, 32.0)
}

pub(super) fn lobby_rounds_field_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let bw = (iw - 12.0) * 0.5;
    (ix + bw + 12.0, iy, bw, 32.0)
}

pub(super) fn lobby_teams_rect(l: &LobbyLayout, lock: bool) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let bw = (iw - 12.0) * 0.5;
    let x = if lock { ix + bw + 12.0 } else { ix };
    (x, iy + 42.0, bw, 32.0)
}

pub(super) fn lobby_map_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let bw = (iw - 12.0) * 0.5;
    (ix, iy + 84.0, bw, 32.0)
}

pub(super) fn lobby_start_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let bw = (iw - 12.0) * 0.5;
    (ix + bw + 12.0, iy + 84.0, bw, 32.0)
}

pub(super) fn lobby_map_preview_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    let (ix, iy, iw) = lobby_settings_inner(l);
    let (_, sy, _, sh) = l.settings;
    let top = iy + 84.0 + 32.0 + 12.0;
    // Reserve a line under the preview for the map name / author caption.
    let bottom = sy + sh - 12.0 - 22.0;
    (ix, top, iw, (bottom - top).max(40.0))
}

pub(super) fn chat_field_rect(chat: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let (cx, cy, cw, ch) = chat;
    (cx + 12.0, cy + ch - 44.0, cw - 24.0, 32.0)
}

pub(super) fn lobby_chat_field_rect(l: &LobbyLayout) -> (f32, f32, f32, f32) {
    chat_field_rect(l.chat)
}

const CHAT_LINE_H: f32 = 20.0;

/// Number of chat lines that fit in a panel of the given height.
pub(super) fn chat_visible_lines(rect_h: f32) -> usize {
    (((rect_h - 86.0) / CHAT_LINE_H).floor() as usize).max(1)
}

/// Greedy word wrap with character-level fallback for long tokens.
fn wrap_chat_line(font: &Option<Font>, text: &str, first_w: f32, rest_w: f32) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut idx = 0usize;
    while idx < chars.len() {
        let width_limit = if lines.is_empty() { first_w } else { rest_w };
        let mut end = idx;
        let mut last_space: Option<usize> = None;
        let mut candidate = String::new();
        while end < chars.len() {
            candidate.push(chars[end]);
            if text_size(font, &candidate, 14.0).width > width_limit {
                break;
            }
            if chars[end] == ' ' {
                last_space = Some(end);
            }
            end += 1;
        }
        let break_at = if end >= chars.len() {
            chars.len()
        } else if let Some(sp) = last_space.filter(|sp| *sp > idx) {
            sp
        } else {
            (end + 1).min(chars.len())
        };
        let line: String = chars[idx..break_at].iter().collect();
        lines.push(line.trim_end().to_string());
        idx = break_at;
        while idx < chars.len() && chars[idx] == ' ' {
            idx += 1;
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Flatten chat entries into wrapped display lines. Each line is the text plus
/// an optional timestamp shown on the right of a message's first line.
pub(super) fn chat_display_lines(
    app: &App,
    game: &GameClient,
    rect: (f32, f32, f32, f32),
) -> Vec<(String, Option<String>)> {
    let (_, _, cbw, _) = rect;
    let inner_w = (cbw - 24.0).max(20.0);
    let mut lines = Vec::new();
    for (name, msg, time) in game.chat.iter() {
        let time_txt = format!("[{}]", time);
        let time_w = text_size(&app.font, &time_txt, 12.0).width;
        let first_w = (cbw - 24.0 - time_w - 8.0).max(40.0);
        let text = if name == "*" {
            format!("* {}", msg)
        } else {
            format!("{}: {}", name, msg)
        };
        for (i, line) in wrap_chat_line(&app.font, &text, first_w, inner_w)
            .into_iter()
            .enumerate()
        {
            lines.push((line, if i == 0 { Some(time_txt.clone()) } else { None }));
        }
    }
    lines
}

/// Draw the scrollable chat panel for a room or live match.
pub(super) fn draw_chat_panel(app: &App, game: &GameClient, rect: (f32, f32, f32, f32)) {
    let (cbx, cby, cbw, cbh) = rect;
    draw_rectangle(cbx, cby, cbw, cbh, PANEL);
    draw_rectangle_lines(cbx, cby, cbw, cbh, 1.5, PANEL_BORDER);
    draw_ui_text(&app.font, "Chat", cbx + 12.0, cby + 22.0, 17.0, ACCENT);
    let line_h = CHAT_LINE_H;
    let list_top = cby + 34.0;
    let visible = chat_visible_lines(cbh);
    let lines = chat_display_lines(app, game, rect);
    let total = lines.len();
    let max_scroll = total.saturating_sub(visible);
    let scroll = app.lobby_chat_scroll.min(max_scroll);
    let end = total.saturating_sub(scroll);
    let start = end.saturating_sub(visible);
    let mut cy = list_top + 15.0;
    for (text, time_opt) in &lines[start..end] {
        draw_ui_text(&app.font, text, cbx + 12.0, cy, 14.0, HUD_TEXT);
        if let Some(time_txt) = time_opt {
            let dims = text_size(&app.font, time_txt, 12.0);
            draw_ui_text(
                &app.font,
                time_txt,
                cbx + cbw - dims.width - 10.0,
                cy,
                12.0,
                HUD_DIM,
            );
        }
        cy += line_h;
    }
    let (cfx, cfy, cfw, cfh) = chat_field_rect(rect);
    draw_inline_field(
        app,
        "Press Enter to chat",
        &app.lobby_chat_input,
        cfx,
        cfy,
        cfw,
        cfh,
        app.lobby_chat_edit,
        false,
    );
}

pub(super) fn lobby_leave_rect(w: f32, _h: f32) -> (f32, f32, f32, f32) {
    // Fills the top bar height so there is no top/bottom padding.
    (w - 140.0, 0.0, 140.0, LOBBY_TOP_H)
}

pub(super) fn lobby_entry_menu_rect(
    entry: (f32, f32, f32, f32),
    count: usize,
    w: f32,
    h: f32,
) -> (f32, f32, f32, f32) {
    let width = 170.0f32;
    let height = count as f32 * 28.0 + 8.0;
    let x = (entry.0 + entry.2 + 4.0).min(w - width - 8.0).max(8.0);
    let y = entry.1.min(h - height - 8.0).max(8.0);
    (x, y, width, height)
}

pub(super) fn lobby_menu_item_rect(menu: (f32, f32, f32, f32), i: usize) -> (f32, f32, f32, f32) {
    (
        menu.0 + 4.0,
        menu.1 + 4.0 + i as f32 * 28.0,
        menu.2 - 8.0,
        26.0,
    )
}

pub(super) fn lobby_team_enabled(team: u32, tea: bool) -> bool {
    if tea {
        team == 0 || (2..=5).contains(&team)
    } else {
        team == 0 || team == 1
    }
}

/// Normalize the team shown in the lobby for the current teams setting.
///
/// When teams are on, FFA (team 1) no longer exists: the reference client
/// shows those players in the spectator box and omits them from spawning.
/// When teams are off, every non-spectator player is FFA (team 1); the
/// server's player list can still carry stale team ids from before teams
/// were turned off, especially for a client joining the room later, so map
/// them to FFA for display and team selection.
pub(super) fn lobby_effective_team(team: u32, tea: bool) -> u32 {
    if tea {
        if team == 1 {
            0
        } else {
            team
        }
    } else if team == 0 {
        0
    } else {
        1
    }
}

pub(super) fn lobby_team_color(team: u32) -> u32 {
    match team {
        2 => 0xe5484d,
        3 => 0x4d8ee5,
        4 => 0x3fb950,
        5 => 0xe3b341,
        1 => 0xdddddd,
        _ => 0x888888,
    }
}

pub(super) fn friend_name(v: &serde_json::Value) -> String {
    v.get("name")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("username").and_then(|x| x.as_str()))
        .or_else(|| v.get("userName").and_then(|x| x.as_str()))
        .or_else(|| v.as_str())
        .unwrap_or("")
        .to_string()
}

pub(super) fn lobby_friend_entry(app: &App, name: &str) -> Option<serde_json::Value> {
    app.account_friends
        .iter()
        .find(|f| friend_name(f).eq_ignore_ascii_case(name))
        .cloned()
}

pub(super) fn friend_id_str(v: &serde_json::Value) -> Option<String> {
    for k in ["id", "userid", "theirid", "friendid"] {
        if let Some(x) = v.get(k) {
            if let Some(n) = x.as_u64() {
                return Some(n.to_string());
            }
            if let Some(s) = x.as_str() {
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
    }
    None
}

/// Action codes for the player entry menu.
pub(super) fn lobby_menu_items(
    app: &App,
    game: &GameClient,
    pid: usize,
) -> Vec<(&'static str, u8)> {
    let Some(p) = game.player(pid) else {
        return Vec::new();
    };
    let mut items: Vec<(&'static str, u8)> = Vec::new();
    let is_friend = lobby_friend_entry(app, &p.user_name).is_some();
    items.push((if is_friend { "Unfriend" } else { "Friend" }, 1));
    if game.is_host() {
        items.push(("Move", 2));
        items.push(("Kick", 3));
        items.push(("Ban", 4));
        items.push(("Make host", 5));
    }
    items
}

pub(super) fn commit_lobby_rounds(app: &mut App) {
    let parsed = app.lobby_rounds_text.trim().parse::<u32>().ok();
    let (cur, is_host) = app
        .game
        .as_ref()
        .map(|g| (g.settings.wl, g.is_host()))
        .unwrap_or((3, false));
    let wl = parsed.map(|v| v.min(999)).unwrap_or(cur);
    if is_host && wl != cur {
        if let Some(g) = app.game.as_mut() {
            g.send_wl(wl);
            g.settings.wl = wl;
        }
    }
    app.lobby_rounds_focus = false;
    app.lobby_rounds_text.clear();
}

pub(super) fn handle_lobby(app: &mut App) {
    {
        let Some(game) = app.game.as_mut() else {
            app.screen = Screen::Rooms;
            return;
        };
        game.poll();
    }
    if app.game.is_none() {
        app.screen = Screen::Rooms;
        return;
    }
    if let Some(game) = app.game.as_mut() {
        let _ = game.net_messages.pop_front();
    }
    if app.game.as_ref().map(|g| g.net.is_some()).unwrap_or(false) {
        app.stats_open = false;
        app.close_map_picker();
        app.lobby_chat_edit = false;
        app.lobby_chat_input.clear();
        app.screen = Screen::OnlineMatch;
        return;
    }

    // Refresh the cached lobby map thumbnail when the room map changes.
    let sig = app
        .game
        .as_ref()
        .and_then(|g| g.settings.map.as_ref())
        .map(|m| {
            format!(
                "{}|{}|{}|{}|{}",
                m.meta.name,
                m.meta.author,
                m.meta.db_id,
                m.physics.bodies.len(),
                m.physics.shapes.len()
            )
        })
        .unwrap_or_default();
    if sig != app.map_preview_sig {
        let map = app.game.as_ref().and_then(|g| g.settings.map.clone());
        app.map_preview = map.as_ref().map(MapPreview::from_map);
        app.map_preview_sig = sig;
    }

    let (sw, sh) = (screen_width(), screen_height());
    let l = lobby_layout(sw, sh);
    let is_host = app.game.as_ref().map(|g| g.is_host()).unwrap_or(false);
    let tea = app
        .game
        .as_ref()
        .map(|g| g.settings.teams_enabled)
        .unwrap_or(false);
    let tl = app.game.as_ref().map(|g| g.settings.tl).unwrap_or(false);
    let football = app
        .game
        .as_ref()
        .map(|g| g.settings.mo == "f" || g.settings.ga == "f")
        .unwrap_or(false);
    let my_id = app.game.as_ref().map(|g| g.you).unwrap_or(0);

    // The map picker is a modal popup over the lobby.
    if app.map_picker_open {
        handle_map_picker(app);
        return;
    }

    // Drain typed characters every frame so keys pressed while no field is
    // focused do not stay buffered and flush into a field once it gains focus.
    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
    }

    // --- player entry menu ---------------------------------------------
    if let Some(pid) = app.lobby_menu_player {
        let (entry_rect, items) = {
            let Some(game) = app.game.as_ref() else {
                return;
            };
            let entries = lobby_player_entries(game, &l);
            let rect = entries
                .iter()
                .find(|(id, _)| *id == pid)
                .map(|(_, r)| *r)
                .unwrap_or((0.0, 0.0, 0.0, 0.0));
            (rect, lobby_menu_items(app, game, pid))
        };
        if items.is_empty() {
            app.lobby_menu_player = None;
        } else {
            let menu = lobby_entry_menu_rect(entry_rect, items.len(), sw, sh);
            for (i, (_, code)) in items.iter().enumerate() {
                let r = lobby_menu_item_rect(menu, i);
                if !clicked_rect(r.0, r.1, r.2, r.3) {
                    continue;
                }
                match code {
                    1 => {
                        let name = app
                            .game
                            .as_ref()
                            .and_then(|g| g.player(pid))
                            .map(|p| p.user_name.clone())
                            .unwrap_or_default();
                        if app.account.is_some() && !name.is_empty() {
                            let existing = lobby_friend_entry(app, &name);
                            let is_friend = existing.is_some();
                            let fid = existing.as_ref().and_then(friend_id_str);
                            if !is_friend || fid.is_some() {
                                let fname = name.clone();
                                app.spawn_job(move |api| {
                                    let res = if is_friend {
                                        api.unfriend(fid.as_deref().unwrap_or(""))
                                    } else {
                                        api.send_friend_request(&fname)
                                    };
                                    let out = match res {
                                        Ok(_) => api.get_friends(),
                                        Err(e) => Err(e),
                                    };
                                    ApiResult::Friends { res: out }
                                });
                            }
                        }
                        app.lobby_menu_player = None;
                    }
                    2 => {
                        app.lobby_move_player = Some(pid);
                        app.lobby_menu_player = None;
                    }
                    3 => {
                        if let Some(g) = app.game.as_mut() {
                            g.kick_player(pid);
                        }
                        app.lobby_menu_player = None;
                    }
                    4 => {
                        if let Some(g) = app.game.as_mut() {
                            g.ban_player(pid);
                        }
                        app.lobby_menu_player = None;
                    }
                    _ => {
                        if let Some(g) = app.game.as_mut() {
                            g.send_host_change(pid);
                        }
                        app.lobby_menu_player = None;
                    }
                }
                return;
            }
            if is_mouse_button_pressed(MouseButton::Left) {
                app.lobby_menu_player = None;
            }
            return;
        }
    }

    // --- move submenu ---------------------------------------------------
    if let Some(pid) = app.lobby_move_player {
        let choices: Vec<(&str, u32)> = if tea && football {
            vec![("Red", 2), ("Blue", 3), ("Spec", 0)]
        } else if tea {
            vec![
                ("Red", 2),
                ("Blue", 3),
                ("Green", 4),
                ("Yellow", 5),
                ("Spec", 0),
            ]
        } else {
            vec![("FFA", 1), ("Spec", 0)]
        };
        let entry_rect = {
            let Some(game) = app.game.as_ref() else {
                return;
            };
            lobby_player_entries(game, &l)
                .iter()
                .find(|(id, _)| *id == pid)
                .map(|(_, r)| *r)
                .unwrap_or((0.0, 0.0, 0.0, 0.0))
        };
        let menu = lobby_entry_menu_rect(entry_rect, choices.len(), sw, sh);
        for (i, (label, team)) in choices.iter().enumerate() {
            let r = lobby_menu_item_rect(menu, i);
            if clicked_rect(r.0, r.1, r.2, r.3) {
                let _ = label;
                if let Some(g) = app.game.as_mut() {
                    g.change_other_team(pid, *team);
                }
                app.lobby_move_player = None;
                return;
            }
        }
        if is_mouse_button_pressed(MouseButton::Left) {
            app.lobby_move_player = None;
        }
        return;
    }

    // --- mode dropdown --------------------------------------------------
    if app.lobby_mode_menu && is_host {
        const LOBBY_MODES: [(&str, &str); 6] = [
            ("b", "Classic"),
            ("ar", "Arrows"),
            ("ard", "Death Arrows"),
            ("sp", "Grapple"),
            ("v", "VTOL"),
            ("f", "Football"),
        ];
        let (mx, my, mw, _) = lobby_mode_rect(&l);
        let menu_y = my + 34.0;
        for (i, (mo, _label)) in LOBBY_MODES.iter().enumerate() {
            let r = (mx, menu_y + i as f32 * 26.0, mw, 24.0);
            if clicked_rect(r.0, r.1, r.2, r.3) {
                let (ga, tea_new) = if *mo == "f" {
                    ("f", true)
                } else {
                    ("b", false)
                };
                if let Some(g) = app.game.as_mut() {
                    g.send_gamo(ga, mo);
                    if tea_new {
                        g.set_team_settings(true);
                    }
                    g.settings.mo = mo.to_string();
                    g.settings.ga = ga.to_string();
                }
                app.lobby_mode_menu = false;
                return;
            }
        }
        if is_mouse_button_pressed(MouseButton::Left) {
            app.lobby_mode_menu = false;
            return;
        }
        return;
    }

    // --- rounds number field -------------------------------------------
    let (rfx, rfy, rfw, rfh) = lobby_rounds_field_rect(&l);
    let clicked_rounds = is_host && clicked_rect(rfx, rfy, rfw, rfh);
    if clicked_rounds {
        app.lobby_rounds_focus = true;
        app.lobby_rounds_text = app
            .game
            .as_ref()
            .map(|g| g.settings.wl)
            .unwrap_or(3)
            .to_string();
        app.lobby_chat_edit = false;
    } else if app.lobby_rounds_focus && is_mouse_button_pressed(MouseButton::Left) {
        commit_lobby_rounds(app);
    }
    if app.lobby_rounds_focus {
        for &c in &typed {
            if c.is_ascii_digit() && app.lobby_rounds_text.len() < 3 {
                app.lobby_rounds_text.push(c);
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            app.lobby_rounds_text.pop();
        }
        if is_key_pressed(KeyCode::Enter) {
            commit_lobby_rounds(app);
        }
    }

    // --- chat input -----------------------------------------------------
    let (cfx, cfy, cfw, cfh) = lobby_chat_field_rect(&l);
    if clicked_rect(cfx, cfy, cfw, cfh) {
        if app.lobby_rounds_focus {
            commit_lobby_rounds(app);
        }
        app.lobby_chat_edit = true;
    }
    if app.lobby_chat_edit {
        for &c in &typed {
            if !c.is_control() && app.lobby_chat_input.chars().count() < 256 {
                app.lobby_chat_input.push(c);
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            app.lobby_chat_input.pop();
        }
        if is_key_pressed(KeyCode::Escape) {
            app.lobby_chat_input.clear();
            app.lobby_chat_edit = false;
        }
        if is_key_pressed(KeyCode::Enter) {
            let msg = app.lobby_chat_input.trim().to_string();
            if !msg.is_empty() {
                if let Some(g) = app.game.as_mut() {
                    g.send_chat(&msg);
                }
            }
            app.lobby_chat_input.clear();
            app.lobby_chat_edit = false;
        }
    } else if is_key_pressed(KeyCode::Enter) && !app.lobby_rounds_focus {
        app.lobby_chat_edit = true;
    }

    // Chat scrolling.
    let (_, wheel) = mouse_wheel();
    if wheel != 0.0 && hit_rect(l.chat.0, l.chat.1, l.chat.2, l.chat.3) {
        if wheel > 0.0 {
            app.lobby_chat_scroll = app.lobby_chat_scroll.saturating_add(1);
        } else {
            app.lobby_chat_scroll = app.lobby_chat_scroll.saturating_sub(1);
        }
    }
    if let Some(g) = app.game.as_ref() {
        let visible = chat_visible_lines(l.chat.3);
        let total = chat_display_lines(app, g, l.chat).len();
        let max_scroll = total.saturating_sub(visible);
        if app.lobby_chat_scroll > max_scroll {
            app.lobby_chat_scroll = max_scroll;
        }
    }

    // --- player entries (open menu) -------------------------------------
    let entries = app
        .game
        .as_ref()
        .map(|g| lobby_player_entries(g, &l))
        .unwrap_or_default();
    for (id, r) in &entries {
        if clicked_rect(r.0, r.1, r.2, r.3) {
            if *id == my_id {
                app.lobby_menu_player = None;
            } else {
                app.lobby_menu_player = Some(*id);
                app.lobby_move_player = None;
                app.lobby_mode_menu = false;
            }
            return;
        }
    }

    // --- team + ready buttons -------------------------------------------
    let my_ready = app
        .game
        .as_ref()
        .and_then(|g| g.player(g.you))
        .map(|p| p.ready)
        .unwrap_or(false);
    for (i, (_, team)) in LOBBY_TEAM_BTNS.iter().enumerate() {
        if football && (*team == 4 || *team == 5) {
            continue;
        }
        let enabled = (!tl || is_host) && lobby_team_enabled(*team, tea);
        let r = lobby_team_btn_rect(&l, i);
        if clicked_rect(r.0, r.1, r.2, r.3) {
            if enabled {
                if let Some(g) = app.game.as_mut() {
                    g.change_team(*team);
                }
            }
            return;
        }
    }
    let rr = lobby_team_btn_rect(&l, 6);
    if clicked_rect(rr.0, rr.1, rr.2, rr.3) {
        if let Some(g) = app.game.as_mut() {
            g.set_ready(!my_ready);
        }
        return;
    }

    // --- leave ----------------------------------------------------------
    let lv = lobby_leave_rect(sw, sh);
    if clicked_rect(lv.0, lv.1, lv.2, lv.3) {
        if let Some(g) = app.game.as_mut() {
            g.leave();
        }
        app.game = None;
        app.lobby_menu_player = None;
        app.lobby_move_player = None;
        app.lobby_mode_menu = false;
        app.screen = Screen::Rooms;
        app.refresh_rooms();
        return;
    }

    // --- host settings --------------------------------------------------
    if is_host {
        let (mbx, mby, mbw, mbh) = lobby_mode_rect(&l);
        if clicked_rect(mbx, mby, mbw, mbh) {
            app.lobby_mode_menu = !app.lobby_mode_menu;
            return;
        }
        let (t1x, t1y, t1w, t1h) = lobby_teams_rect(&l, false);
        if clicked_rect(t1x, t1y, t1w, t1h) {
            if !football {
                let nt = !tea;
                if let Some(g) = app.game.as_mut() {
                    g.set_team_settings(nt);
                }
            }
            return;
        }
        let (t2x, t2y, t2w, t2h) = lobby_teams_rect(&l, true);
        if clicked_rect(t2x, t2y, t2w, t2h) {
            let nl = !tl;
            if let Some(g) = app.game.as_mut() {
                g.set_team_lock(nl);
                g.settings.tl = nl;
            }
            return;
        }
        let (stx, sty, stw, sth) = lobby_start_rect(&l);
        if clicked_rect(stx, sty, stw, sth) {
            let has_map = app
                .game
                .as_ref()
                .and_then(|g| g.settings.map.as_ref())
                .is_some();
            let football = app
                .game
                .as_ref()
                .map(|g| g.settings.ga == "f" || g.settings.mo == "f")
                .unwrap_or(false);
            if !has_map && !football {
                app.open_map_picker();
                return;
            }
            if let Some(g) = app.game.as_mut() {
                g.start_clicked();
            }
            return;
        }
        let (mpx, mpy, mpw, mph) = lobby_map_rect(&l);
        if clicked_rect(mpx, mpy, mpw, mph) {
            if !football {
                app.open_map_picker();
            }
            return;
        }
    }
}

pub(super) fn draw_lobby(app: &App, w: f32, h: f32) {
    draw_background(w, h);
    let cx = w * 0.5;
    let Some(game) = app.game.as_ref() else {
        draw_centered(&app.font, "No room connected", cx, h * 0.5, 30.0, HUD_DIM);
        return;
    };
    let l = lobby_layout(w, h);
    let s = &game.settings;
    let is_host = game.is_host();

    // --- top bar --------------------------------------------------------
    draw_rectangle(0.0, 0.0, w, LOBBY_TOP_H, PANEL);
    draw_line(0.0, LOBBY_TOP_H, w, LOBBY_TOP_H, 1.0, PANEL_BORDER);
    draw_ui_text(&app.font, &game.server, 16.0, 26.0, 15.0, HUD_TEXT);
    let room_text = if !game.room_name.is_empty() {
        game.room_name.clone()
    } else if !game.address.is_empty() {
        game.address.clone()
    } else {
        "(new room)".to_string()
    };
    draw_centered(
        &app.font,
        &truncate(&room_text, 40),
        cx,
        26.0,
        15.0,
        HUD_TEXT,
    );
    let lv = lobby_leave_rect(w, h);
    draw_btn(app, "Leave", lv.0, lv.1, lv.2, lv.3, 15.0, false, true);
    if let Some(cd) = game.countdown {
        draw_centered(
            &app.font,
            &format!("Starting in {}...", cd),
            cx,
            h * 0.5,
            28.0,
            ACCENT,
        );
    }

    // --- players panel --------------------------------------------------
    let (px, py, pw, ph) = l.players;
    draw_rectangle(px, py, pw, ph, PANEL);
    draw_rectangle_lines(px, py, pw, ph, 1.5, PANEL_BORDER);
    draw_ui_text(&app.font, "Players", px + 12.0, py + 22.0, 17.0, ACCENT);
    let entries = lobby_player_entries(game, &l);
    for (id, r) in &entries {
        let Some(p) = game.player(*id) else { continue };
        let hover = hit_rect(r.0, r.1, r.2, r.3);
        if app.lobby_menu_player == Some(*id) {
            draw_rectangle(r.0, r.1, r.2, r.3, SELECT_BG);
        } else if hover {
            draw_rectangle(r.0, r.1, r.2, r.3, Color::new(0.10, 0.13, 0.18, 0.9));
        }
        let col_u = lobby_team_color(lobby_effective_team(p.team, s.teams_enabled));
        let col = world_color(col_u);
        let cx_skin = r.0 + 12.0;
        let cy_skin = r.1 + 11.0;
        draw_circle(cx_skin, cy_skin, 10.0, col);
        if app.skins.loaded() {
            app.skins.draw(&p.avatar, cx_skin, cy_skin, 10.0);
        }
        let name = format!(
            "{}{}",
            p.user_name,
            if *id == game.host_id { " ★" } else { "" }
        );
        draw_ui_text(
            &app.font,
            &truncate(&name, 16),
            r.0 + 26.0,
            r.1 + 16.0,
            14.0,
            col,
        );
        let ping_txt = format!("{}ms", p.ping);
        let dims = text_size(&app.font, &ping_txt, 12.0);
        draw_ui_text(
            &app.font,
            &ping_txt,
            r.0 + r.2 - dims.width - 4.0,
            r.1 + 15.0,
            12.0,
            ping_color(p.ping),
        );
    }

    // Team + ready row (7 equal-width buttons).
    let my_team = lobby_effective_team(
        game.player(game.you).map(|p| p.team).unwrap_or(0),
        s.teams_enabled,
    );
    let my_ready = game.player(game.you).map(|p| p.ready).unwrap_or(false);
    let football = s.mo == "f" || s.ga == "f";
    for (i, (label, team)) in LOBBY_TEAM_BTNS.iter().enumerate() {
        if football && (*team == 4 || *team == 5) {
            continue;
        }
        let enabled = (!s.tl || is_host) && lobby_team_enabled(*team, s.teams_enabled);
        let r = lobby_team_btn_rect(&l, i);
        draw_btn(
            app,
            label,
            r.0,
            r.1,
            r.2,
            r.3,
            13.0,
            my_team == *team,
            enabled,
        );
    }
    let rr = lobby_team_btn_rect(&l, 6);
    draw_btn(
        app,
        if my_ready { "Not ready" } else { "Ready" },
        rr.0,
        rr.1,
        rr.2,
        rr.3,
        13.0,
        my_ready,
        true,
    );

    // --- game settings panel -------------------------------------------
    let (sx, sy, sw, sh) = l.settings;
    draw_rectangle(sx, sy, sw, sh, PANEL);
    draw_rectangle_lines(sx, sy, sw, sh, 1.5, PANEL_BORDER);
    draw_ui_text(
        &app.font,
        "Game settings",
        sx + 12.0,
        sy + 22.0,
        17.0,
        ACCENT,
    );
    let (mbx, mby, mbw, mbh) = lobby_mode_rect(&l);
    draw_btn(
        app,
        &format!("Mode: {}", s.mode_label()),
        mbx,
        mby,
        mbw,
        mbh,
        15.0,
        app.lobby_mode_menu,
        is_host,
    );
    let (rfx, rfy, rfw, rfh) = lobby_rounds_field_rect(&l);
    if is_host {
        let rounds_val = if app.lobby_rounds_focus {
            app.lobby_rounds_text.clone()
        } else {
            format!("{} rounds to win", s.wl)
        };
        draw_inline_field(
            app,
            "Rounds to win",
            &rounds_val,
            rfx,
            rfy,
            rfw,
            rfh,
            app.lobby_rounds_focus,
            false,
        );
    } else {
        draw_btn(
            app,
            &format!("{} rounds to win", s.wl),
            rfx,
            rfy,
            rfw,
            rfh,
            15.0,
            false,
            false,
        );
    }
    let (t1x, t1y, t1w, t1h) = lobby_teams_rect(&l, false);
    if !football {
        draw_btn(
            app,
            &format!("Teams: {}", if s.teams_enabled { "on" } else { "off" }),
            t1x,
            t1y,
            t1w,
            t1h,
            15.0,
            s.teams_enabled,
            is_host,
        );
    }
    let (t2x, t2y, t2w, t2h) = lobby_teams_rect(&l, true);
    draw_btn(
        app,
        &format!("Team lock: {}", if s.tl { "on" } else { "off" }),
        t2x,
        t2y,
        t2w,
        t2h,
        15.0,
        s.tl,
        is_host,
    );
    if !football {
        let (mpx, mpy, mpw, mph) = lobby_map_rect(&l);
        draw_btn(app, "Map", mpx, mpy, mpw, mph, 15.0, false, is_host);
    }
    let (stx, sty, stw, sth) = lobby_start_rect(&l);
    let start_label = if game.host_countdown_active() {
        "Abort"
    } else {
        "Start match"
    };
    draw_btn(app, start_label, stx, sty, stw, sth, 15.0, false, is_host);
    if !football {
        let pv_rect = lobby_map_preview_rect(&l);
        draw_map_preview(app, pv_rect);
        if !s.map_name.is_empty() {
            let caption = if s.map_author.is_empty() {
                s.map_name.clone()
            } else {
                format!("{} — {}", s.map_name, s.map_author)
            };
            draw_centered(
                &app.font,
                &truncate(&caption, 46),
                pv_rect.0 + pv_rect.2 * 0.5,
                pv_rect.1 + pv_rect.3 + 16.0,
                13.0,
                HUD_DIM,
            );
        }
    } else {
        // Football ignores the map: show a short pitch hint in the preview area.
        let (ix, iy, iw) = lobby_settings_inner(&l);
        let top = iy + 84.0 + 32.0 + 12.0;
        let (_, sy, _, sh) = l.settings;
        let bottom = sy + sh - 12.0 - 22.0;
        let (pvx, pvy, pvw, pvh) = (ix, top, iw, (bottom - top).max(40.0));
        draw_rectangle(pvx, pvy, pvw, pvh, world_color(0x5a7f64));
        draw_rectangle_lines(pvx, pvy, pvw, pvh, 1.0, PANEL_BORDER);
        draw_centered(
            &app.font,
            "Football pitch",
            pvx + pvw * 0.5,
            pvy + pvh * 0.5,
            16.0,
            HUD_TEXT,
        );
    }

    // Mode dropdown overlay.
    if app.lobby_mode_menu && is_host {
        const LOBBY_MODES: [(&str, &str); 6] = [
            ("b", "Classic"),
            ("ar", "Arrows"),
            ("ard", "Death Arrows"),
            ("sp", "Grapple"),
            ("v", "VTOL"),
            ("f", "Football"),
        ];
        let (mx, my, mw, _) = lobby_mode_rect(&l);
        let count = LOBBY_MODES.len() as f32;
        draw_rectangle(
            mx,
            my + 34.0,
            mw,
            count * 26.0 + 4.0,
            Color::new(0.06, 0.07, 0.10, 0.98),
        );
        draw_rectangle_lines(mx, my + 34.0, mw, count * 26.0 + 4.0, 1.0, PANEL_BORDER);
        for (i, (mo, label)) in LOBBY_MODES.iter().enumerate() {
            draw_btn(
                app,
                label,
                mx + 2.0,
                my + 36.0 + i as f32 * 26.0,
                mw - 4.0,
                24.0,
                14.0,
                s.mo == *mo,
                true,
            );
        }
    }

    // --- chat panel -----------------------------------------------------
    draw_chat_panel(app, game, l.chat);

    // --- player menu overlay -------------------------------------------
    if let Some(pid) = app.lobby_menu_player {
        if let Some(p) = game.player(pid) {
            let entries = lobby_player_entries(game, &l);
            let entry_rect = entries
                .iter()
                .find(|(id, _)| *id == pid)
                .map(|(_, r)| *r)
                .unwrap_or((0.0, 0.0, 0.0, 0.0));
            let items = lobby_menu_items(app, game, pid);
            if !items.is_empty() {
                let menu = lobby_entry_menu_rect(entry_rect, items.len(), w, h);
                draw_rectangle(
                    menu.0,
                    menu.1,
                    menu.2,
                    menu.3,
                    Color::new(0.06, 0.07, 0.10, 0.98),
                );
                draw_rectangle_lines(menu.0, menu.1, menu.2, menu.3, 1.5, ACCENT);
                for (i, (label, code)) in items.iter().enumerate() {
                    let r = lobby_menu_item_rect(menu, i);
                    let enabled = if *code == 1 {
                        app.account.is_some()
                    } else {
                        true
                    };
                    draw_btn(app, label, r.0, r.1, r.2, r.3, 15.0, false, enabled);
                }
                let _ = p;
            }
        }
    }

    // --- move submenu overlay ------------------------------------------
    if let Some(pid) = app.lobby_move_player {
        let choices: Vec<(&str, u32)> = if s.teams_enabled {
            vec![
                ("Red", 2),
                ("Blue", 3),
                ("Green", 4),
                ("Yellow", 5),
                ("Spec", 0),
            ]
        } else {
            vec![("FFA", 1), ("Spec", 0)]
        };
        let entries = lobby_player_entries(game, &l);
        let entry_rect = entries
            .iter()
            .find(|(id, _)| *id == pid)
            .map(|(_, r)| *r)
            .unwrap_or((0.0, 0.0, 0.0, 0.0));
        let menu = lobby_entry_menu_rect(entry_rect, choices.len(), w, h);
        draw_rectangle(
            menu.0,
            menu.1,
            menu.2,
            menu.3,
            Color::new(0.06, 0.07, 0.10, 0.98),
        );
        draw_rectangle_lines(menu.0, menu.1, menu.2, menu.3, 1.5, ACCENT);
        for (i, (label, _)) in choices.iter().enumerate() {
            let r = lobby_menu_item_rect(menu, i);
            draw_btn(app, label, r.0, r.1, r.2, r.3, 15.0, false, true);
        }
    }

    // --- host map picker popup -----------------------------------------
    if app.map_picker_open {
        draw_map_picker_popup(app, w, h);
    }
}
#[cfg(test)]
mod lobby_team_tests {
    use super::lobby_effective_team;

    #[test]
    fn stale_team_ids_show_as_ffa_when_teams_off() {
        // A client joining after teams were turned off can receive stale
        // team ids (e.g. Blue = 3) from the server's player snapshot.
        assert_eq!(lobby_effective_team(0, false), 0);
        assert_eq!(lobby_effective_team(1, false), 1);
        assert_eq!(lobby_effective_team(2, false), 1);
        assert_eq!(lobby_effective_team(3, false), 1);
        assert_eq!(lobby_effective_team(4, false), 1);
        assert_eq!(lobby_effective_team(5, false), 1);
    }

    #[test]
    fn ffa_shows_as_spec_when_teams_on() {
        assert_eq!(lobby_effective_team(0, true), 0);
        assert_eq!(lobby_effective_team(1, true), 0);
        assert_eq!(lobby_effective_team(2, true), 2);
        assert_eq!(lobby_effective_team(3, true), 3);
        assert_eq!(lobby_effective_team(4, true), 4);
        assert_eq!(lobby_effective_team(5, true), 5);
    }
}
