use super::*;

pub(super) const MODE_FILTERS: [(&str, &str); 6] = [
    ("b", "Classic"),
    ("ar", "Arrows"),
    ("ard", "Death Arrows"),
    ("sp", "Grapple"),
    ("f", "Football"),
    ("v", "VTOL"),
];
pub(super) const ROOMS_TABLE_TOP: f32 = 116.0;
pub(super) const ROOMS_ROW_H: f32 = 26.0;
pub(super) const ROOMS_COL: [f32; 7] = [0.02, 0.315, 0.395, 0.535, 0.645, 0.715, 0.815];
pub(super) const ROOMS_MODE_WIDTH: f32 = 88.0;
pub(super) const ROOMS_MODE_GAP: f32 = 16.0;
/// The rooms UI is capped to (and centered within) a 960x640 region.
pub(super) const ROOMS_UI_W: f32 = 960.0;
pub(super) const ROOMS_UI_H: f32 = 640.0;

pub(super) fn rooms_frame(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let rw = w.min(ROOMS_UI_W);
    let rh = h.min(ROOMS_UI_H);
    ((w - rw) * 0.5, (h - rh) * 0.5, rw, rh)
}

pub(super) fn rooms_modes_total_w() -> f32 {
    ROOMS_MODE_WIDTH * 6.0 + ROOMS_MODE_GAP * 5.0
}

/// How many room rows fit between the table header and the bottom buttons.
pub(super) fn rooms_visible(h: f32) -> usize {
    let avail = h.min(ROOMS_UI_H) - ROOMS_TABLE_TOP - 16.0 - 34.0 - 8.0 - 30.0;
    ((avail / ROOMS_ROW_H).floor() as i64).max(1) as usize
}

pub(super) fn rooms_search_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (ox, oy, rw, _) = rooms_frame(w, h);
    let width = ((rw - 80.0) - rooms_modes_total_w() - 16.0).max(120.0);
    (ox + 40.0, oy + 52.0, width, 28.0)
}

pub(super) fn rooms_mode_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (ox, oy, rw, _) = rooms_frame(w, h);
    let mut x = rw - 40.0 - rooms_modes_total_w();
    for _ in 0..i.min(6) {
        x += ROOMS_MODE_WIDTH + ROOMS_MODE_GAP;
    }
    (ox + x, oy + 52.0, ROOMS_MODE_WIDTH, 28.0)
}

/// 0 = Refresh, 1 = Back, 2 = Join, 3 = Create room.
pub(super) fn rooms_bottom_btn_rect(w: f32, h: f32, i: u8) -> (f32, f32, f32, f32) {
    let (ox, oy, rw, rh) = rooms_frame(w, h);
    let y = oy + ROOMS_TABLE_TOP + rooms_visible(rh) as f32 * ROOMS_ROW_H + 16.0;
    (ox + rw * 0.5 - 324.0 + i as f32 * 166.0, y, 150.0, 34.0)
}

pub(super) fn join_popup_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (ox, oy, rw, rh) = rooms_frame(w, h);
    let pw = 460.0f32;
    let ph = 260.0f32;
    (
        ox + (rw - pw) * 0.5,
        oy + ((rh - ph) * 0.5).max(10.0),
        pw,
        ph,
    )
}

/// 0 = Join, 1 = Cancel.
pub(super) fn join_popup_action_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (ox, _, rw, _) = rooms_frame(w, h);
    let (_, py, _, _) = join_popup_rect(w, h);
    (
        ox + rw * 0.5 - 120.0,
        py + 138.0 + i as f32 * 58.0,
        240.0,
        42.0,
    )
}

pub(super) fn create_popup_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (ox, oy, rw, rh) = rooms_frame(w, h);
    let py = oy + ((rh - 440.0) * 0.5).max(10.0);
    (ox + rw * 0.5 - 240.0, py, 480.0, 440.0)
}

/// Field i: 0 = room name, 1 = password, 2 = max players, 3 = min level,
/// 4 = max level. Returns the field rect.
pub(super) fn create_field_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (ox, _, rw, _) = rooms_frame(w, h);
    let (_, py, _, _) = create_popup_rect(w, h);
    let y = py + 90.0 + i as f32 * 52.0;
    (ox + rw * 0.5 - 58.0, y - 18.0, 282.0, 36.0)
}

pub(super) fn create_hidden_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (ox, _, rw, _) = rooms_frame(w, h);
    let (_, py, _, _) = create_popup_rect(w, h);
    (ox + rw * 0.5 - 58.0, py + 332.0, 282.0, 32.0)
}

/// 0 = Create, 1 = Cancel.
pub(super) fn create_action_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (ox, _, rw, _) = rooms_frame(w, h);
    let (_, py, _, _) = create_popup_rect(w, h);
    (
        ox + rw * 0.5 - 224.0 + i as f32 * 232.0,
        py + 380.0,
        216.0,
        38.0,
    )
}

/// Rooms visible after the search + mode filters (actual indices into `app.rooms`).
pub(super) fn rooms_view(app: &App) -> Vec<usize> {
    let q = app.rooms_search.trim().to_lowercase();
    let mut out = Vec::new();
    for (i, r) in app.rooms.iter().enumerate() {
        let has_friend = !r.friends.is_empty();
        if !r.mode_ga.is_empty() && r.mode_ga != "b" && r.mode_ga != "f" {
            continue;
        }
        let Some(mi) = MODE_FILTERS
            .iter()
            .position(|(id, _)| *id == r.mode_mo.as_str())
        else {
            continue;
        };
        if !app.rooms_modes[mi] && !has_friend {
            continue;
        }
        if !q.is_empty() && !r.roomname.to_lowercase().contains(&q) {
            continue;
        }
        out.push(i);
    }
    out
}

pub(super) fn join_selected_room(app: &mut App) {
    let Some(r) = app.rooms.get(app.rooms_idx).cloned() else {
        app.rooms_status = "Select a room first".into();
        return;
    };
    if r.password_required() {
        app.join_popup_open = true;
        app.join_popup_room = r.id_string();
        app.rooms_password.clear();
    } else {
        app.connect_room_by_id(r.id_string());
    }
}

pub(super) fn handle_rooms(app: &mut App) {
    app.ensure_replays();
    app.tick_replay();
    let (sw, sh) = (screen_width(), screen_height());
    let (ox, oy, rw, rh) = rooms_frame(sw, sh);
    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
    }
    let backspace = is_key_pressed(KeyCode::Backspace);

    if app.create_open {
        for i in 0..5 {
            let (x, y, w, h) = create_field_rect(sw, sh, i);
            if clicked_rect(x, y, w, h) {
                app.create_focus = (i + 1) as u8;
            }
        }
        let push_digits = |text: &mut String, max_len: usize, typed: &[char]| {
            for &c in typed {
                if c.is_ascii_digit() && text.len() < max_len {
                    text.push(c);
                }
            }
        };
        match app.create_focus {
            1 => {
                if backspace {
                    app.create_name.pop();
                }
                for c in typed {
                    if !c.is_control() && app.create_name.len() < 28 {
                        app.create_name.push(c);
                    }
                }
            }
            2 => {
                if backspace {
                    app.create_password.pop();
                }
                for c in typed {
                    if !c.is_control() && app.create_password.len() < 48 {
                        app.create_password.push(c);
                    }
                }
            }
            3 => {
                if backspace {
                    app.create_max_players.pop();
                }
                push_digits(&mut app.create_max_players, 1, &typed);
            }
            4 => {
                if backspace {
                    app.create_min_level.pop();
                }
                push_digits(&mut app.create_min_level, 3, &typed);
            }
            5 => {
                if backspace {
                    app.create_max_level.pop();
                }
                push_digits(&mut app.create_max_level, 3, &typed);
            }
            _ => {}
        }
        let (hx, hy, hw, hh) = create_hidden_rect(sw, sh);
        if clicked_rect(hx, hy, hw, hh) {
            app.create_hidden = !app.create_hidden;
        }
        let (cx0, cy0, cw0, ch0) = create_action_rect(sw, sh, 0);
        if clicked_rect(cx0, cy0, cw0, ch0) {
            let max_players = app
                .create_max_players
                .trim()
                .parse::<u32>()
                .unwrap_or(8)
                .clamp(1, 8);
            let min_level = app
                .create_min_level
                .trim()
                .parse::<u32>()
                .unwrap_or(0)
                .min(999);
            let max_level = app
                .create_max_level
                .trim()
                .parse::<u32>()
                .unwrap_or(999)
                .min(999)
                .max(min_level);
            app.create_max_players = max_players.to_string();
            app.create_min_level = min_level.to_string();
            app.create_max_level = max_level.to_string();
            let opts = RoomOptions {
                room_name: app.create_name.clone(),
                password: app.create_password.clone(),
                max_players,
                min_level,
                max_level,
                hidden: app.create_hidden,
                ..Default::default()
            };
            app.create_open = false;
            app.create_focus = 0;
            app.create_room(opts);
            return;
        }
        let (x0, y0, w0, h0) = create_action_rect(sw, sh, 1);
        if clicked_rect(x0, y0, w0, h0) {
            app.create_open = false;
            app.create_focus = 0;
        }
        return;
    }

    // Password popup for joining a passworded room.
    if app.join_popup_open {
        if backspace {
            app.rooms_password.pop();
        }
        for c in typed {
            if !c.is_control() && app.rooms_password.len() < 48 {
                app.rooms_password.push(c);
            }
        }
        if is_key_pressed(KeyCode::Enter) {
            let id = app.join_popup_room.clone();
            app.join_popup_open = false;
            app.connect_room_by_id(id);
            return;
        }
        if is_key_pressed(KeyCode::Escape) {
            app.join_popup_open = false;
            app.rooms_password.clear();
            return;
        }
        let (jx, jy, jw, jh) = join_popup_action_rect(sw, sh, 0);
        if clicked_rect(jx, jy, jw, jh) {
            let id = app.join_popup_room.clone();
            app.join_popup_open = false;
            app.connect_room_by_id(id);
            return;
        }
        let (cx, cy, cw, ch) = join_popup_action_rect(sw, sh, 1);
        if clicked_rect(cx, cy, cw, ch) {
            app.join_popup_open = false;
            app.rooms_password.clear();
        }
        return;
    }

    // Search field focus + typing.
    let (sx, sy, sw_rect, sh_rect) = rooms_search_rect(sw, sh);
    if clicked_rect(sx, sy, sw_rect, sh_rect) {
        app.rooms_search_focus = true;
    }
    if app.rooms_search_focus {
        if backspace {
            app.rooms_search.pop();
        }
        for c in typed {
            if !c.is_control() && app.rooms_search.len() < 32 {
                app.rooms_search.push(c);
            }
        }
    }

    // Mode checkboxes.
    for i in 0..6 {
        let (x, y, w, h) = rooms_mode_rect(sw, sh, i);
        if clicked_rect(x, y, w, h) {
            app.rooms_modes[i] = !app.rooms_modes[i];
            app.rooms_search_focus = false;
        }
    }

    // Room list rows + mouse-wheel scrolling (over the filtered view).
    let view = rooms_view(app);
    let visible = rooms_visible(rh);
    let table_x = ox + 40.0;
    let table_w = rw - 80.0;
    let (_, wheel) = mouse_wheel();
    if wheel != 0.0 && !view.is_empty() {
        let max_scroll = view.len().saturating_sub(visible);
        if wheel > 0.0 {
            app.rooms_scroll = app.rooms_scroll.saturating_sub(1).min(max_scroll);
        } else {
            app.rooms_scroll = (app.rooms_scroll + 1).min(max_scroll);
        }
    }
    if app.rooms_scroll > view.len().saturating_sub(visible) {
        app.rooms_scroll = view.len().saturating_sub(visible);
    }
    for row in 0..visible {
        let vi = app.rooms_scroll + row;
        if vi >= view.len() {
            break;
        }
        let room_idx = view[vi];
        let row_top = oy + ROOMS_TABLE_TOP + row as f32 * ROOMS_ROW_H;
        if clicked_rect(table_x, row_top, table_w, ROOMS_ROW_H - 2.0) {
            app.rooms_idx = room_idx;
            app.rooms_search_focus = false;
        }
    }

    // Bottom buttons: Refresh, Join, Create room, Back (Back is rightmost).
    for which in 0..4u8 {
        let (x, y, w, h) = rooms_bottom_btn_rect(sw, sh, which);
        if !clicked_rect(x, y, w, h) {
            continue;
        }
        app.rooms_search_focus = false;
        match which {
            0 => app.refresh_rooms(),
            1 => join_selected_room(app),
            2 => {
                app.create_open = true;
                app.create_focus = 1;
                app.create_name = format!("{}'s game", app.identity().name);
                app.create_password.clear();
                app.create_max_players = "8".into();
                app.create_min_level = "0".into();
                app.create_max_level = "999".into();
                app.create_hidden = false;
            }
            _ => app.screen = Screen::Menu,
        }
        return;
    }
}

pub(super) fn draw_rooms(app: &App, w: f32, h: f32) {
    draw_app_background(app, w, h);
    let (ox, oy, rw, rh) = rooms_frame(w, h);
    let cx = ox + rw * 0.5;

    // Panel enclosing the rooms UI.
    draw_rectangle(
        ox + 16.0,
        oy + 16.0,
        rw - 32.0,
        rh - 32.0,
        Color::new(0.07, 0.085, 0.115, 0.80),
    );
    draw_rectangle_lines(
        ox + 16.0,
        oy + 16.0,
        rw - 32.0,
        rh - 32.0,
        1.5,
        PANEL_BORDER,
    );

    // Bar: search + mode checkboxes.
    let (sx, sy, sw_rect, sh_rect) = rooms_search_rect(w, h);
    draw_inline_field(
        app,
        "Search",
        &app.rooms_search,
        sx,
        sy,
        sw_rect,
        sh_rect,
        app.rooms_search_focus,
        false,
    );
    for (i, (_, label)) in MODE_FILTERS.iter().enumerate() {
        let (x, y, bw, bh) = rooms_mode_rect(w, h, i);
        draw_btn(app, label, x, y, bw, bh, 13.0, app.rooms_modes[i], true);
    }

    // Table header.
    let table_x = ox + 40.0;
    let table_w = rw - 80.0;
    draw_rectangle(table_x, oy + ROOMS_TABLE_TOP - 20.0, table_w, 18.0, PANEL);
    let headers = [
        "ROOM", "PLAYERS", "MODE", "LEVEL", "PASS", "DISTANCE", "COUNTRY",
    ];
    for (i, htext) in headers.iter().enumerate() {
        draw_ui_text(
            &app.font,
            htext,
            table_x + table_w * ROOMS_COL[i],
            oy + ROOMS_TABLE_TOP - 5.0,
            13.0,
            ACCENT,
        );
    }

    let view = rooms_view(app);
    let miles = app.rooms_country == "GB" || app.rooms_country == "US";
    let mut hover_friend_names: Option<Vec<String>> = None;
    for row in 0..rooms_visible(rh) {
        let vi = app.rooms_scroll + row;
        if vi >= view.len() {
            break;
        }
        let room_idx = view[vi];
        let r = &app.rooms[room_idx];
        let row_top = oy + ROOMS_TABLE_TOP + row as f32 * ROOMS_ROW_H;
        let rect_h = ROOMS_ROW_H - 2.0;
        let hover = hit_rect(table_x, row_top, table_w, rect_h);
        let selected = room_idx == app.rooms_idx;
        let has_friend = !r.friends.is_empty();
        if selected {
            draw_rectangle(table_x, row_top, table_w, rect_h, SELECT_BG);
        } else if hover {
            draw_rectangle(
                table_x,
                row_top,
                table_w,
                rect_h,
                Color::new(0.10, 0.13, 0.18, 0.9),
            );
        }
        if has_friend {
            draw_rectangle(
                table_x,
                row_top,
                table_w,
                rect_h,
                Color::new(1.0, 0.85, 0.2, 0.16),
            );
        }
        if selected {
            draw_rectangle_lines(table_x, row_top, table_w, rect_h, 1.5, ACCENT);
        }
        if hover && has_friend {
            hover_friend_names = Some(r.friends.clone());
        }
        let y = row_top + 17.0;
        let text_col = if selected { HUD_TEXT } else { HUD_DIM };
        draw_ui_text(
            &app.font,
            &truncate(&r.roomname, 40),
            table_x + table_w * ROOMS_COL[0],
            y,
            16.0,
            text_col,
        );
        let players = format!("{}/{}", r.players_u32(), r.maxplayers_u32());
        draw_ui_text(
            &app.font,
            &players,
            table_x + table_w * ROOMS_COL[1],
            y,
            16.0,
            HUD_TEXT,
        );
        draw_ui_text(
            &app.font,
            r.mode_label(),
            table_x + table_w * ROOMS_COL[2],
            y,
            15.0,
            HUD_DIM,
        );
        let lvl = format!("{}-{}", r.minlevel_u32(), r.maxlevel_u32());
        draw_ui_text(
            &app.font,
            &lvl,
            table_x + table_w * ROOMS_COL[3],
            y,
            15.0,
            HUD_DIM,
        );
        draw_ui_text(
            &app.font,
            if r.password_required() { "yes" } else { "no" },
            table_x + table_w * ROOMS_COL[4],
            y,
            15.0,
            HUD_DIM,
        );
        let dist = lat_lng_distance(
            app.rooms_lat,
            app.rooms_long,
            r.latitude_f64(),
            r.longitude_f64(),
            miles,
        );
        let dist_text = format!("{} {}", dist as i64, if miles { "mi" } else { "km" });
        draw_ui_text(
            &app.font,
            &dist_text,
            table_x + table_w * ROOMS_COL[5],
            y,
            15.0,
            HUD_DIM,
        );
        let country = country_name(&r.country);
        draw_ui_text(
            &app.font,
            &truncate(&country, 26),
            table_x + table_w * ROOMS_COL[6],
            y,
            15.0,
            HUD_DIM,
        );
    }

    // Friend tooltip next to the cursor.
    if let Some(names) = hover_friend_names {
        let (mx, my) = mouse_position();
        let line_h = 20.0f32;
        let mut width = 100.0f32;
        for n in &names {
            width = width.max(text_size(&app.font, n, 16.0).width + 24.0);
        }
        let height = names.len() as f32 * line_h + 16.0;
        let x = (mx + 14.0).min(ox + rw - width - 4.0).max(ox + 4.0);
        let y = (my + 14.0).min(oy + rh - height - 4.0).max(oy + 4.0);
        draw_rectangle(x, y, width, height, Color::new(0.06, 0.07, 0.10, 0.97));
        draw_rectangle_lines(x, y, width, height, 1.0, ACCENT);
        for (i, name) in names.iter().enumerate() {
            draw_ui_text(
                &app.font,
                name,
                x + 12.0,
                y + 22.0 + i as f32 * line_h,
                16.0,
                HUD_TEXT,
            );
        }
    }

    // Below the list: Refresh, Join, Create room, Back (Back is rightmost).
    let labels = ["Refresh", "Join", "Create room", "Back"];
    for (i, label) in labels.iter().enumerate() {
        let (x, y, bw, bh) = rooms_bottom_btn_rect(w, h, i as u8);
        draw_btn(
            app,
            label,
            x,
            y,
            bw,
            bh,
            17.0,
            false,
            i != 1 || !app.rooms.is_empty(),
        );
    }
    let status_y =
        oy + ROOMS_TABLE_TOP + rooms_visible(rh) as f32 * ROOMS_ROW_H + 16.0 + 34.0 + 20.0;
    if !app.rooms_status.is_empty() {
        draw_centered(
            &app.font,
            &truncate(&app.rooms_status, 100),
            cx,
            status_y,
            16.0,
            ACCENT,
        );
    }

    // Create-room popup.
    if app.create_open {
        draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.62));
        let (px, py, pw, ph) = create_popup_rect(w, h);
        draw_rectangle(px, py, pw, ph, Color::new(0.07, 0.085, 0.115, 0.99));
        draw_rectangle_lines(px, py, pw, ph, 2.0, ACCENT);
        draw_centered(&app.font, "Create Room", cx, py + 36.0, 26.0, ACCENT);
        let labels = [
            "Room name",
            "Password",
            "Max players (1-8)",
            "Min level (0-999)",
            "Max level (0-999)",
        ];
        for (i, label) in labels.iter().enumerate() {
            let y = py + 90.0 + i as f32 * 52.0;
            let value = match i {
                0 => app.create_name.as_str(),
                1 => app.create_password.as_str(),
                2 => app.create_max_players.as_str(),
                3 => app.create_min_level.as_str(),
                _ => app.create_max_level.as_str(),
            };
            draw_field(
                app,
                label,
                value,
                cx,
                y,
                app.create_focus == (i + 1) as u8,
                i == 1,
                150.0,
                282.0,
            );
        }
        let (hx, hy, hw, hh) = create_hidden_rect(w, h);
        draw_ui_text(
            &app.font,
            "Unlisted",
            cx - 224.0,
            hy + hh * 0.5 + 6.0,
            16.0,
            HUD_DIM,
        );
        draw_btn(
            app,
            if app.create_hidden { "yes" } else { "no" },
            hx,
            hy,
            hw,
            hh,
            17.0,
            app.create_hidden,
            true,
        );
        let (c0x, c0y, c0w, c0h) = create_action_rect(w, h, 0);
        draw_btn(app, "Create", c0x, c0y, c0w, c0h, 19.0, false, true);
        let (c1x, c1y, c1w, c1h) = create_action_rect(w, h, 1);
        draw_btn(app, "Cancel", c1x, c1y, c1w, c1h, 19.0, false, true);
    }

    // Password popup.
    if app.join_popup_open {
        draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.62));
        let (px, py, pw, ph) = join_popup_rect(w, h);
        draw_rectangle(px, py, pw, ph, Color::new(0.07, 0.085, 0.115, 0.99));
        draw_rectangle_lines(px, py, pw, ph, 2.0, ACCENT);
        draw_centered(&app.font, "Join Room", cx, py + 34.0, 26.0, ACCENT);
        draw_field(
            app,
            "Password",
            &app.rooms_password,
            cx,
            py + 104.0,
            true,
            true,
            150.0,
            254.0,
        );
        let (jx, jy, jw, jh) = join_popup_action_rect(w, h, 0);
        draw_btn(app, "Join", jx, jy, jw, jh, 19.0, false, true);
        let (cx2, cy2, cw2, ch2) = join_popup_action_rect(w, h, 1);
        draw_btn(app, "Cancel", cx2, cy2, cw2, ch2, 19.0, false, true);
    }
}
