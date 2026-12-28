use super::*;

pub(super) fn menu_btn_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    // Center the 5-button column vertically; buttons are 16px apart and 500px wide.
    let pitch = 38.0 + 16.0;
    let total = 4.0 * pitch + 38.0;
    (
        w * 0.5 - 160.0,
        h * 0.5 - total * 0.5 + i as f32 * pitch,
        320.0,
        38.0,
    )
}

pub(super) fn menu_replay_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (w * 0.5 - 340.0, h - 116.0, 680.0, 44.0)
}

/// 0 = previous replay, 1 = next replay.
pub(super) fn menu_replay_btn_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (bx, by, bw, bh) = menu_replay_rect(w, h);
    if i == 0 {
        (bx + 6.0, by + 4.0, 100.0, bh - 8.0)
    } else {
        (bx + bw - 106.0, by + 4.0, 100.0, bh - 8.0)
    }
}

pub(super) fn handle_menu(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    app.ensure_replays();
    app.tick_replay();
    let hovering_replay = if app.replays.is_empty() {
        false
    } else {
        let (rx, ry, rw, rh) = menu_replay_rect(sw, sh);
        hit_rect(rx, ry, rw, rh)
    };
    let target = if hovering_replay { 0.0 } else { 1.0 };
    let step = get_frame_time().min(0.1) * 8.0;
    if app.menu_btn_alpha < target {
        app.menu_btn_alpha = (app.menu_btn_alpha + step).min(target);
    } else if app.menu_btn_alpha > target {
        app.menu_btn_alpha = (app.menu_btn_alpha - step).max(target);
    }
    if !app.replays.is_empty() {
        let (px, py, pw, ph) = menu_replay_btn_rect(sw, sh, 0);
        if clicked_rect(px, py, pw, ph) {
            app.prev_replay();
            return;
        }
        let (nx, ny, nw, nh) = menu_replay_btn_rect(sw, sh, 1);
        if clicked_rect(nx, ny, nw, nh) {
            app.next_replay();
            return;
        }
    }
    if clicked_rect_btn(sw, sh, 0) {
        app.enter_rooms();
    } else if clicked_rect_btn(sw, sh, 1) {
        app.screen = Screen::Skins;
        app.skin_status.clear();
    } else if clicked_rect_btn(sw, sh, 2) {
        app.controls_listening = None;
        app.screen = Screen::Controls;
    } else if clicked_rect_btn(sw, sh, 3) {
        app.sign_out();
    } else if clicked_rect_btn(sw, sh, 4) {
        std::process::exit(0);
    }
}

pub(super) fn clicked_rect_btn(w: f32, h: f32, i: usize) -> bool {
    let (x, y, bw, bh) = menu_btn_rect(w, h, i);
    clicked_rect(x, y, bw, bh)
}

pub(super) const CONTROLS_CONTENT_H: f32 = (6.0 * 50.0 + 34.0) + 16.0 + 36.0;

pub(super) fn controls_top(h: f32) -> f32 {
    h * 0.5 - CONTROLS_CONTENT_H * 0.5
}

pub(super) fn controls_box_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (
        w * 0.5 - 160.0,
        controls_top(h) - 24.0,
        320.0,
        CONTROLS_CONTENT_H + 48.0,
    )
}

pub(super) fn controls_row_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    (
        w * 0.5 + 12.0,
        controls_top(h) + i as f32 * 50.0,
        132.0,
        34.0,
    )
}

pub(super) fn controls_framerate_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (w * 0.5 + 12.0, controls_top(h) + 6.0 * 50.0, 132.0, 34.0)
}

/// 0 = Restore defaults, 1 = Back (Back is rightmost).
pub(super) fn controls_action_rect(w: f32, h: f32, which: usize) -> (f32, f32, f32, f32) {
    let y = controls_top(h) + 6.0 * 50.0 + 34.0 + 16.0;
    if which == 0 {
        (w * 0.5 - 144.0, y, 136.0, 36.0)
    } else {
        (w * 0.5 + 8.0, y, 136.0, 36.0)
    }
}

pub(super) fn commit_framerate(app: &mut App) {
    if let Ok(v) = app.framerate_text.trim().parse::<u32>() {
        if (1..=9999).contains(&v) {
            app.framerate = v;
        }
    }
    app.framerate_text = app.framerate.to_string();
    app.framerate_focus = false;
    app.save_framerate();
}

pub(super) fn handle_controls(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    app.ensure_replays();
    app.tick_replay();
    if let Some(idx) = app.controls_listening {
        // Escape cancels rebinding; any other bindable key becomes the new key.
        if is_key_pressed(KeyCode::Escape) {
            app.controls_listening = None;
            return;
        }
        if let Some(k) = get_last_key_pressed() {
            if BINDABLE_KEYS.contains(&k) {
                app.controls[idx] = k;
                app.controls_listening = None;
                app.save_controls();
            }
        }
        return;
    }
    let (fx, fy, fw, fh) = controls_framerate_rect(sw, sh);
    if app.framerate_focus {
        if is_key_pressed(KeyCode::Escape) {
            app.framerate_focus = false;
            app.framerate_text = app.framerate.to_string();
            return;
        }
        if is_key_pressed(KeyCode::Enter) {
            commit_framerate(app);
            return;
        }
        let mut typed = Vec::new();
        while let Some(c) = get_char_pressed() {
            typed.push(c);
        }
        for c in typed {
            if c.is_ascii_digit() && app.framerate_text.len() < 4 {
                app.framerate_text.push(c);
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            app.framerate_text.pop();
        }
        if is_mouse_button_pressed(MouseButton::Left) && !hit_rect(fx, fy, fw, fh) {
            commit_framerate(app);
            // fall through so the same click can still activate a row/button
        } else {
            return;
        }
    }
    if clicked_rect(fx, fy, fw, fh) {
        app.framerate_focus = true;
        app.framerate_text = app.framerate.to_string();
        return;
    }
    for i in 0..6 {
        let (x, y, w, h) = controls_row_rect(sw, sh, i);
        if clicked_rect(x, y, w, h) {
            app.controls_listening = Some(i);
            return;
        }
    }
    let (rx, ry, rw, rh) = controls_action_rect(sw, sh, 0);
    if clicked_rect(rx, ry, rw, rh) {
        app.controls = default_binds();
        app.save_controls();
        return;
    }
    let (x, y, bw, bh) = controls_action_rect(sw, sh, 1);
    if clicked_rect(x, y, bw, bh) {
        app.controls_listening = None;
        app.screen = Screen::Menu;
    }
}
pub(super) fn draw_menu(app: &App, w: f32, h: f32) {
    draw_app_background(app, w, h);
    let cx = w * 0.5;

    // Centered player profile box: skin on the left, name / level-or-guest on
    // the right.
    let box_w = 320.0f32;
    let box_h = 70.0f32;
    let box_x = cx - box_w * 0.5;
    let pa = app.menu_btn_alpha;
    let fade = |c: Color| Color::new(c.r, c.g, c.b, c.a * pa);
    // Profile sits 32px above the top menu button.
    let btn_top = menu_btn_rect(w, h, 0).1;
    let box_y = btn_top - 32.0 - box_h;
    draw_rectangle(box_x, box_y, box_w, box_h, fade(PANEL));
    draw_rectangle_lines(box_x, box_y, box_w, box_h, 2.0, fade(PANEL_BORDER));
    let skin_cx = box_x + 44.0;
    let skin_cy = box_y + box_h * 0.5;
    let av = app.current_avatar();
    if app.skins.loaded() {
        app.skins.draw_alpha(&av, skin_cx, skin_cy, 26.0, pa);
    } else {
        draw_circle(skin_cx, skin_cy, 26.0, fade(world_color(av.bc)));
    }
    let display_name = app
        .account
        .as_ref()
        .map(|a| a.username.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            if app.account_username.trim().is_empty() {
                "Guest".to_string()
            } else {
                app.account_username.trim().to_string()
            }
        });
    let sub = if let Some(acc) = app.account.as_ref() {
        format!("Level {}  ·  {} xp", acc.level(), acc.xp)
    } else {
        "Guest".to_string()
    };
    let text_x = box_x + 88.0;
    draw_ui_text(
        &app.font,
        &display_name,
        text_x,
        box_y + 30.0,
        20.0,
        fade(HUD_TEXT),
    );
    draw_ui_text(&app.font, &sub, text_x, box_y + 53.0, 15.0, fade(HUD_DIM));

    let items = [
        "Rooms".to_string(),
        "Skins".to_string(),
        "Settings".to_string(),
        "Sign out".to_string(),
        "Quit".to_string(),
    ];
    for (i, label) in items.iter().enumerate() {
        let (x, y, bw, bh) = menu_btn_rect(w, h, i);
        draw_btn_alpha(
            app,
            label,
            x,
            y,
            bw,
            bh,
            20.0,
            false,
            true,
            app.menu_btn_alpha,
        );
    }
    if !app.replays.is_empty() {
        let (bx, by, bw, bh) = menu_replay_rect(w, h);
        draw_rectangle(bx, by, bw, bh, PANEL);
        draw_rectangle_lines(bx, by, bw, bh, 1.5, PANEL_BORDER);
        let (px, py, pw, ph) = menu_replay_btn_rect(w, h, 0);
        draw_btn(app, "‹ Prev", px, py, pw, ph, 16.0, false, true);
        let (nx, ny, nw, nh) = menu_replay_btn_rect(w, h, 1);
        draw_btn(app, "Next ›", nx, ny, nw, nh, 16.0, false, true);
        let idx = app.replay_idx.min(app.replays.len() - 1);
        let rep = &app.replays[idx];
        let credits = if app.replay_credit_state == 2 && !rep.rxn.is_empty() {
            format!("…based on {} by {}", rep.rxn, rep.rxa)
        } else {
            format!("{} by {}", rep.mn, rep.ma)
        };
        draw_centered(&app.font, &credits, cx, by + 27.0, 18.0, HUD_TEXT);
    }
    if let Some(msg) = &app.status {
        draw_centered(
            &app.font,
            msg,
            cx,
            h - 40.0,
            20.0,
            Color::new(1.0, 0.5, 0.45, 1.0),
        );
    }
}

pub(super) fn draw_controls(app: &App, w: f32, h: f32) {
    draw_app_background(app, w, h);
    let cx = w * 0.5;
    let (bx0, by0, bw0, bh0) = controls_box_rect(w, h);
    draw_rectangle(bx0, by0, bw0, bh0, PANEL);
    draw_rectangle_lines(bx0, by0, bw0, bh0, 2.0, PANEL_BORDER);
    let top = controls_top(h);
    for (i, action) in BIND_ACTIONS.iter().enumerate() {
        let y = top + i as f32 * 50.0;
        draw_ui_text(
            &app.font,
            action,
            cx - 144.0,
            y + 34.0 * 0.5 + 5.0,
            15.0,
            HUD_TEXT,
        );
        let (x, by, bw, bh) = controls_row_rect(w, h, i);
        let listening = app.controls_listening == Some(i);
        let label = if listening {
            "Press a key...".to_string()
        } else {
            key_label(app.controls[i])
        };
        draw_btn(app, &label, x, by, bw, bh, 16.0, listening, true);
    }
    let (fx, fy, fw, fh) = controls_framerate_rect(w, h);
    draw_ui_text(
        &app.font,
        "Framerate",
        cx - 144.0,
        fy + fh * 0.5 + 5.0,
        15.0,
        HUD_TEXT,
    );
    draw_inline_field(
        app,
        "Framerate",
        &app.framerate_text,
        fx,
        fy,
        fw,
        fh,
        app.framerate_focus,
        false,
    );
    let (rx, ry, rw, rh) = controls_action_rect(w, h, 0);
    draw_btn(app, "Restore defaults", rx, ry, rw, rh, 15.0, false, true);
    let (bx, by, bw, bh) = controls_action_rect(w, h, 1);
    draw_btn(app, "Back", bx, by, bw, bh, 16.0, false, true);
}
