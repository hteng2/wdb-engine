use super::*;

pub(super) fn skin_metrics(w: f32) -> (f32, f32, f32, f32) {
    let card_w = ((w - 160.0) / 5.0).clamp(140.0, 240.0);
    let start_x = w * 0.5 - card_w * 5.0 * 0.5;
    let r = (card_w * 0.22).clamp(24.0, 48.0);
    // 20px top padding + skin + text rows + 20px bottom padding.
    let card_h = 108.0 + 2.0 * r;
    (card_w, start_x, r, card_h)
}

pub(super) fn skin_cards_top(w: f32, h: f32) -> f32 {
    let (_, _, _, card_h) = skin_metrics(w);
    // Cards + 16px gap + buttons + status line, vertically centered.
    ((h - (card_h + 80.0)) * 0.5).max(12.0)
}

pub(super) fn skin_card_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (card_w, start_x, _, card_h) = skin_metrics(w);
    (
        start_x + i as f32 * card_w + 8.0,
        skin_cards_top(w, h),
        card_w - 16.0,
        card_h,
    )
}

pub(super) fn skin_btn_y(w: f32, h: f32) -> f32 {
    let (_, _, _, card_h) = skin_metrics(w);
    skin_cards_top(w, h) + card_h + 16.0
}

pub(super) fn skin_btn_rect(w: f32, i: usize) -> (f32, f32, f32, f32) {
    let bw = 170.0;
    let gap = 16.0;
    let total = bw * 3.0 + gap * 2.0;
    (w * 0.5 - total * 0.5 + i as f32 * (bw + gap), 0.0, bw, 36.0)
}

pub(super) fn handle_skins(app: &mut App) {
    app.ensure_replays();
    app.tick_replay();
    while app.avatars.len() < 5 {
        app.avatars.push(Avatar::default());
    }
    let (sw, sh) = (screen_width(), screen_height());
    for i in 0..5 {
        let (x, y, w, h) = skin_card_rect(sw, sh, i);
        if clicked_rect(x, y, w, h) {
            app.skin_slot = i;
        }
    }
    let btn_y = skin_btn_y(sw, sh);
    for i in 0..3 {
        let (x, _, bw, bh) = skin_btn_rect(sw, i);
        if !clicked_rect(x, btn_y, bw, bh) {
            continue;
        }
        match i {
            0 => {
                app.edit_slot = app.skin_slot;
                app.edit_avatar = app.avatars[app.skin_slot].clone();
                app.edit_layer = 0;
                app.edit_prop = 0;
                app.screen = Screen::SkinEditor;
            }
            1 => {
                app.active_avatar = app.skin_slot;
                if let Some(acc) = app.account.as_mut() {
                    acc.active_avatar = app.skin_slot;
                }
                app.persist_session();
                if app.api.is_logged_in() {
                    let slot = app.skin_slot;
                    app.skin_status = format!("Setting active slot {}...", slot + 1);
                    app.spawn_job(move |api| ApiResult::SetActive {
                        slot,
                        res: api.set_active_avatar(slot),
                    });
                } else {
                    app.skin_status = format!(
                        "Active slot set to {} (local; log in to sync)",
                        app.skin_slot + 1
                    );
                }
            }
            _ => app.screen = Screen::Menu,
        }
    }
}

pub(super) fn draw_skins(app: &App, w: f32, h: f32) {
    draw_app_background(app, w, h);
    let cx = w * 0.5;
    let (card_w, start_x, r, _) = skin_metrics(w);
    for i in 0..5 {
        let ccx = start_x + card_w * (i as f32 + 0.5);
        let selected = i == app.skin_slot;
        let (x0, y0, cw, ch) = skin_card_rect(w, h, i);
        draw_rectangle(x0, y0, cw, ch, if selected { SELECT_BG } else { PANEL });
        draw_rectangle_lines(
            x0,
            y0,
            cw,
            ch,
            if selected { 3.0 } else { 1.5 },
            if selected { ACCENT } else { PANEL_BORDER },
        );
        let av = app.avatars.get(i).cloned().unwrap_or_default();
        // Equal 20px padding above the skin and below the ACTIVE label.
        let skin_cy = y0 + 20.0 + r;
        if app.skins.loaded() {
            app.skins.draw(&av, ccx, skin_cy, r);
        } else {
            draw_circle(ccx, skin_cy, r, world_color(av.bc));
            draw_circle_lines(ccx, skin_cy, r, 2.0, Color::new(1.0, 1.0, 1.0, 0.6));
        }
        let slot_y = y0 + 20.0 + 2.0 * r + 24.0;
        let layers_y = slot_y + 20.0;
        let active_y = layers_y + 20.0;
        draw_centered(
            &app.font,
            &format!("Slot {}", i + 1),
            ccx,
            slot_y,
            19.0,
            HUD_TEXT,
        );
        draw_centered(
            &app.font,
            &format!("{} layers", av.layers.len()),
            ccx,
            layers_y,
            14.0,
            HUD_DIM,
        );
        if i == app.active_avatar {
            draw_centered(&app.font, "ACTIVE", ccx, active_y, 15.0, ACCENT);
        }
    }
    let btn_y = skin_btn_y(w, h);
    let buttons = ["Edit skin", "Set active", "Back"];
    for (i, label) in buttons.iter().enumerate() {
        let (x, _, bw, bh) = skin_btn_rect(w, i);
        draw_btn(app, label, x, btn_y, bw, bh, 18.0, false, true);
    }
    if !app.skin_status.is_empty() {
        draw_centered(
            &app.font,
            &app.skin_status,
            cx,
            btn_y + 36.0 + 24.0,
            17.0,
            ACCENT,
        );
    }
}

pub(super) fn adjust_edit_avatar(app: &mut App, dir: i32) {
    let prop = app.edit_prop;
    if prop == 8 {
        let idx = PALETTE
            .iter()
            .position(|&c| c == app.edit_avatar.bc)
            .unwrap_or(0) as i32;
        let n = PALETTE.len() as i32;
        app.edit_avatar.bc = PALETTE[((idx + dir).rem_euclid(n)) as usize];
        return;
    }
    let len = app.edit_avatar.layers.len();
    if len == 0 {
        return;
    }
    let li = app.edit_layer.min(len - 1);
    app.edit_layer = li;
    let l = &mut app.edit_avatar.layers[li];
    match prop {
        0 => {
            let mut id = l.id as i32 + dir;
            while id < 1 {
                id += 115;
            }
            while id > 115 {
                id -= 115;
            }
            l.id = id as u32;
        }
        1 => l.x += dir as f32 * 0.5,
        2 => l.y += dir as f32 * 0.5,
        3 => l.scale = (l.scale + dir as f32 * 0.05).clamp(0.05, 2.0),
        4 => l.angle = (l.angle + dir as f32 * 15.0).rem_euclid(360.0),
        5 => l.flip_x = !l.flip_x,
        6 => l.flip_y = !l.flip_y,
        7 => {
            let idx = PALETTE.iter().position(|&c| c == l.color).unwrap_or(0) as i32;
            let n = PALETTE.len() as i32;
            l.color = PALETTE[((idx + dir).rem_euclid(n)) as usize];
        }
        _ => {}
    }
}

pub(super) fn handle_skin_editor(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    let lay_x = sw * 0.5;
    let lay_w = sw * 0.21;

    // Layer list rows are clickable.
    for i in 0..app.edit_avatar.layers.len().min(16) {
        let y = 92.0 + i as f32 * 26.0;
        if clicked_rect(lay_x - 6.0, y - 19.0, lay_w - 4.0, 24.0) {
            app.edit_layer = i;
        }
    }

    // Add / remove layer buttons.
    let act_y = (sh - 160.0).max(300.0);
    let abw = (lay_w - 6.0) * 0.5;
    if clicked_rect(lay_x, act_y, abw, 34.0) && app.edit_avatar.layers.len() < 16 {
        app.edit_avatar.layers.insert(0, AvatarLayer::default());
        app.edit_layer = 0;
    }
    if clicked_rect(lay_x + abw + 6.0, act_y, abw, 34.0) && !app.edit_avatar.layers.is_empty() {
        let len = app.edit_avatar.layers.len();
        let i = app.edit_layer.min(len - 1);
        app.edit_avatar.layers.remove(i);
        let new_len = app.edit_avatar.layers.len();
        app.edit_layer = if new_len == 0 { 0 } else { i.min(new_len - 1) };
    }

    // Property rows: [-] and [+] buttons adjust the property.
    let prop_x = sw * 0.75;
    let prop_w = sw * 0.22;
    for i in 0..EDIT_PROPS.len() {
        let y = 94.0 + i as f32 * 32.0;
        let minus = (prop_x + prop_w * 0.36, y - 17.0, 30.0, 24.0);
        let plus = (prop_x + prop_w * 0.80, y - 17.0, 30.0, 24.0);
        if clicked_rect(minus.0, minus.1, minus.2, minus.3) {
            app.edit_prop = i;
            adjust_edit_avatar(app, -1);
        } else if clicked_rect(plus.0, plus.1, plus.2, plus.3) {
            app.edit_prop = i;
            adjust_edit_avatar(app, 1);
        }
    }

    // Save / cancel buttons.
    let by = sh - 84.0;
    if clicked_rect(sw * 0.5 - 190.0, by, 180.0, 36.0) {
        app.edit_avatar.make_safe();
        let slot = app.edit_slot.min(4);
        app.avatars[slot] = app.edit_avatar.clone();
        if let Some(acc) = app.account.as_mut() {
            acc.ensure_slots();
            acc.avatars[slot] = app.edit_avatar.clone();
        }
        app.persist_session();
        if app.api.is_logged_in() {
            let av = app.edit_avatar.clone();
            app.skin_status = format!("Saving skin slot {}...", slot + 1);
            app.spawn_job(move |api| ApiResult::SaveAvatar {
                slot,
                res: api.update_avatar(slot, &av),
            });
        } else {
            app.skin_status = format!("Saved slot {} locally (log in to sync)", slot + 1);
        }
        app.screen = Screen::Skins;
        return;
    }
    if clicked_rect(sw * 0.5 + 10.0, by, 180.0, 36.0) {
        app.screen = Screen::Skins;
    }
}

pub(super) fn draw_skin_editor(app: &App, w: f32, h: f32) {
    draw_background(w, h);
    let preview_x = w * 0.25;
    let preview_y = h * 0.48;
    let radius = (h * 0.26).min(160.0);
    draw_circle(
        preview_x,
        preview_y,
        radius + 12.0,
        Color::new(0.10, 0.12, 0.16, 0.7),
    );
    if app.skins.loaded() {
        app.skins
            .draw(&app.edit_avatar, preview_x, preview_y, radius);
    } else {
        draw_circle(
            preview_x,
            preview_y,
            radius,
            world_color(app.edit_avatar.bc),
        );
        draw_circle_lines(
            preview_x,
            preview_y,
            radius,
            2.0,
            Color::new(1.0, 1.0, 1.0, 0.6),
        );
    }

    // Layer list.
    let lay_x = w * 0.5;
    let lay_w = w * 0.21;
    draw_ui_text(
        &app.font,
        &format!("Layers ({})", app.edit_avatar.layers.len()),
        lay_x,
        52.0,
        17.0,
        ACCENT,
    );
    draw_rectangle(lay_x - 8.0, 64.0, lay_w, 16.0 * 26.0 + 12.0, PANEL);
    for (i, l) in app.edit_avatar.layers.iter().enumerate().take(16) {
        let y = 92.0 + i as f32 * 26.0;
        if i == app.edit_layer && !app.edit_avatar.layers.is_empty() {
            draw_rectangle(lay_x - 6.0, y - 17.0, lay_w - 4.0, 24.0, SELECT_BG);
            draw_rectangle_lines(lay_x - 6.0, y - 17.0, lay_w - 4.0, 24.0, 1.5, ACCENT);
        }
        draw_rectangle(lay_x + 2.0, y - 12.0, 14.0, 14.0, world_color(l.color));
        draw_ui_text(
            &app.font,
            &truncate(
                &format!("#{} s={:.2} ({:.1},{:.1})", l.id, l.scale, l.x, l.y),
                26,
            ),
            lay_x + 22.0,
            y,
            16.0,
            HUD_TEXT,
        );
    }
    let act_y = (h - 160.0).max(300.0);
    let abw = (lay_w - 6.0) * 0.5;
    draw_btn(
        app,
        "Add layer",
        lay_x,
        act_y,
        abw,
        34.0,
        16.0,
        false,
        app.edit_avatar.layers.len() < 16,
    );
    draw_btn(
        app,
        "Remove",
        lay_x + abw + 6.0,
        act_y,
        abw,
        34.0,
        16.0,
        false,
        !app.edit_avatar.layers.is_empty(),
    );

    // Properties.
    let prop_x = w * 0.75;
    let prop_w = w * 0.22;
    draw_ui_text(&app.font, "Properties", prop_x, 52.0, 17.0, ACCENT);
    draw_rectangle(prop_x - 8.0, 64.0, prop_w + 8.0, 9.0 * 32.0 + 12.0, PANEL);
    let layer_opt = app.edit_avatar.layers.get(app.edit_layer);
    for (i, name) in EDIT_PROPS.iter().enumerate() {
        let y = 94.0 + i as f32 * 32.0;
        let (value, swatch): (String, Option<u32>) = match i {
            0 => (
                layer_opt
                    .map(|l| l.id.to_string())
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            1 => (
                layer_opt
                    .map(|l| format!("{:.2}", l.x))
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            2 => (
                layer_opt
                    .map(|l| format!("{:.2}", l.y))
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            3 => (
                layer_opt
                    .map(|l| format!("{:.2}", l.scale))
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            4 => (
                layer_opt
                    .map(|l| format!("{:.0}°", l.angle))
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            5 => (
                layer_opt
                    .map(|l| (if l.flip_x { "yes" } else { "no" }).to_string())
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            6 => (
                layer_opt
                    .map(|l| (if l.flip_y { "yes" } else { "no" }).to_string())
                    .unwrap_or_else(|| "-".into()),
                None,
            ),
            7 => (
                layer_opt
                    .map(|l| format!("#{:06x}", l.color))
                    .unwrap_or_else(|| "-".into()),
                layer_opt.map(|l| l.color),
            ),
            _ => (
                format!("#{:06x}", app.edit_avatar.bc),
                Some(app.edit_avatar.bc),
            ),
        };
        draw_ui_text(&app.font, name, prop_x, y, 17.0, HUD_DIM);
        let mx = prop_x + prop_w * 0.36;
        let px = prop_x + prop_w * 0.80;
        draw_btn(app, "-", mx, y - 17.0, 30.0, 24.0, 16.0, false, true);
        draw_btn(app, "+", px, y - 17.0, 30.0, 24.0, 16.0, false, true);
        if let Some(c) = swatch {
            draw_rectangle(prop_x + prop_w * 0.56, y - 13.0, 14.0, 14.0, world_color(c));
        }
        draw_ui_text(&app.font, &value, prop_x + prop_w * 0.67, y, 17.0, HUD_TEXT);
    }

    let by = h - 84.0;
    draw_btn(
        app,
        "Save",
        w * 0.5 - 190.0,
        by,
        180.0,
        36.0,
        18.0,
        false,
        true,
    );
    draw_btn(
        app,
        "Cancel",
        w * 0.5 + 10.0,
        by,
        180.0,
        36.0,
        18.0,
        false,
        true,
    );
    draw_centered(
        &app.font,
        "Click layers/properties and use the on-screen buttons",
        w * 0.5,
        h - 28.0,
        15.0,
        HUD_DIM,
    );
}
