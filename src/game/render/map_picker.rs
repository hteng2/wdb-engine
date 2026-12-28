use super::preview::draw_preview;
use super::*;

// --- host map picker popup layout -----------------------------------------

pub(super) const MAP_PICKER_W: f32 = 480.0;
pub(super) const MAP_PICKER_ROW_H: f32 = 92.0;
pub(super) const MAP_PICKER_PREVIEW_W: f32 = 120.0;
pub(super) const MAP_PICKER_PREVIEW_H: f32 = 78.0;

pub(super) fn map_picker_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let pw = MAP_PICKER_W;
    let ph = (h - 48.0).clamp(460.0, 640.0);
    let px = (w - pw) * 0.5;
    let py = ((h - ph) * 0.5).max(8.0);
    (px, py, pw, ph)
}

pub(super) fn map_picker_search_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (px, py, pw, _) = map_picker_rect(w, h);
    (px + 16.0, py + 44.0, pw - 32.0 - 210.0 - 8.0, 30.0)
}

pub(super) fn map_picker_category_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (px, py, pw, _) = map_picker_rect(w, h);
    (px + pw - 16.0 - 210.0, py + 44.0, 210.0, 30.0)
}

pub(super) fn map_picker_options_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (px, py, pw, _) = map_picker_rect(w, h);
    (px + 16.0, py + 82.0, pw - 32.0, 28.0)
}

pub(super) fn map_picker_list_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (px, py, pw, ph) = map_picker_rect(w, h);
    let top = py + 118.0;
    (
        px + 16.0,
        top,
        pw - 32.0,
        (py + ph - 46.0 - top).max(MAP_PICKER_ROW_H),
    )
}

pub(super) fn map_picker_visible_rows(w: f32, h: f32) -> usize {
    let (_, _, _, lh) = map_picker_list_rect(w, h);
    ((lh / MAP_PICKER_ROW_H).floor() as usize).max(1)
}

pub(super) fn map_picker_row_rect(w: f32, h: f32, vis: usize) -> (f32, f32, f32, f32) {
    let (lx, ly, lw, _) = map_picker_list_rect(w, h);
    (
        lx,
        ly + vis as f32 * MAP_PICKER_ROW_H,
        lw,
        MAP_PICKER_ROW_H - 4.0,
    )
}

pub(super) fn map_picker_close_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (px, py, pw, ph) = map_picker_rect(w, h);
    (px + pw - 16.0 - 90.0, py + ph - 38.0, 90.0, 28.0)
}

pub(super) fn map_picker_dropdown_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (cx, cy, cw, ch) = map_picker_category_rect(w, h);
    // Right-align the menu with the category button so it stays in the popup.
    (
        cx + cw - 320.0,
        cy + ch + 2.0 + i as f32 * 24.0,
        320.0,
        24.0,
    )
}

/// Split the options row into 3 equal-width buttons.
pub(super) fn map_picker_option_btn_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let (ox, oy, ow, oh) = map_picker_options_rect(w, h);
    let gap = 6.0;
    let bw = (ow - gap * 2.0) / 3.0;
    (ox + i as f32 * (bw + gap), oy, bw, oh)
}

pub(super) fn map_picker_hotness_track_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (ox, oy, ow, oh) = map_picker_options_rect(w, h);
    let lx = 46.0;
    let rx = 58.0;
    (ox + lx, oy + oh * 0.5 - 2.0, (ow - lx - rx).max(20.0), 4.0)
}

pub(super) fn map_picker_start_search(app: &mut App) {
    app.map_picker_editing = false;
    if app.map_picker_query.trim().is_empty() {
        app.map_picker_select_category(MapCategory::Hot);
    } else {
        app.map_picker_category = MapCategory::Search;
        app.map_picker_menu = false;
        app.map_picker_scroll = 0;
        app.map_picker_items.clear();
        app.map_picker_more = false;
        app.map_picker_fetch(0);
    }
}

pub(super) fn handle_map_picker(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    let (px, py, pw, ph) = map_picker_rect(sw, sh);

    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
    }
    let backspace = is_key_pressed(KeyCode::Backspace);

    if is_key_pressed(KeyCode::Escape) {
        if app.map_picker_editing {
            app.map_picker_editing = false;
        } else if app.map_picker_menu {
            app.map_picker_menu = false;
        } else {
            app.close_map_picker();
        }
        return;
    }

    // Category dropdown overlay has input priority while open.
    if app.map_picker_menu {
        for (i, &cat) in MAP_PICKER_CATEGORIES.iter().enumerate() {
            let (x, y, w, h) = map_picker_dropdown_rect(sw, sh, i);
            if clicked_rect(x, y, w, h) {
                app.map_picker_select_category(cat);
                return;
            }
        }
        if is_mouse_button_pressed(MouseButton::Left) {
            app.map_picker_menu = false;
        }
        return;
    }

    // Search field focus + typing.
    let (sfx, sfy, sfw, sfh) = map_picker_search_rect(sw, sh);
    if clicked_rect(sfx, sfy, sfw, sfh) {
        app.map_picker_editing = true;
    }
    let mut local_query_changed = false;
    if app.map_picker_editing {
        if backspace {
            app.map_picker_query.pop();
            local_query_changed = true;
        }
        for c in typed {
            if !c.is_control() && app.map_picker_query.len() < 48 {
                app.map_picker_query.push(c);
                local_query_changed = true;
            }
        }
    }
    if local_query_changed && app.map_picker_category == MapCategory::Local {
        app.map_picker_scroll = 0;
        app.map_picker_fill_local();
    }
    if is_mouse_button_pressed(MouseButton::Left) && !hit_rect(sfx, sfy, sfw, sfh) {
        app.map_picker_editing = false;
    }

    if is_key_pressed(KeyCode::Enter) {
        map_picker_start_search(app);
        return;
    }

    let (cbx, cby, cbw, cbh) = map_picker_category_rect(sw, sh);
    if clicked_rect(cbx, cby, cbw, cbh) {
        app.map_picker_menu = true;
        app.map_picker_editing = false;
        return;
    }

    // Category-specific options row.
    if app.map_picker_category == MapCategory::Search {
        for i in 0..3 {
            let (bx, by, bw, bh) = map_picker_option_btn_rect(sw, sh, i);
            if clicked_rect(bx, by, bw, bh) {
                match i {
                    0 => app.map_picker_search_name = !app.map_picker_search_name,
                    1 => app.map_picker_search_author = !app.map_picker_search_author,
                    _ => app.map_picker_search_best = !app.map_picker_search_best,
                }
                app.map_picker_fetch(0);
                return;
            }
        }
    } else if app.map_picker_category.supports_hotness() {
        let (tx, ty, tw, th) = map_picker_hotness_track_rect(sw, sh);
        if clicked_rect(tx - 10.0, ty - 10.0, tw + 20.0, th + 20.0) {
            let (mx, _) = mouse_position();
            let frac = ((mx - tx) / tw).clamp(0.0, 1.0);
            let level = (frac * 6.0).round() as usize + 1;
            if level != app.map_picker_hotness {
                app.map_picker_hotness = level;
                app.map_picker_fetch(0);
            }
        }
    }

    // List scrolling, pagination and row clicks.
    let visible = map_picker_visible_rows(sw, sh);
    let (lx, ly, lw, lh) = map_picker_list_rect(sw, sh);
    let count = app.map_picker_items.len();
    let max_scroll = count.saturating_sub(visible);
    let (_, wheel) = mouse_wheel();
    if wheel != 0.0 && hit_rect(lx, ly, lw, lh) && count > 0 {
        if wheel > 0.0 {
            app.map_picker_scroll = app.map_picker_scroll.saturating_sub(1).min(max_scroll);
        } else {
            app.map_picker_scroll = (app.map_picker_scroll + 1).min(max_scroll);
        }
    }
    if app.map_picker_scroll > max_scroll {
        app.map_picker_scroll = max_scroll;
    }
    if app.map_picker_more
        && !app.map_picker_loading
        && count > 0
        && app.map_picker_scroll + visible >= count
    {
        app.map_picker_fetch(app.map_picker_page + 1);
    }
    for vis in 0..visible {
        let idx = app.map_picker_scroll + vis;
        if idx >= count {
            break;
        }
        let (rx, ry, rw, rh) = map_picker_row_rect(sw, sh, vis);
        if clicked_rect(rx, ry, rw, rh) {
            app.map_picker_editing = false;
            app.map_picker_choose(idx);
            return;
        }
    }

    app.map_picker_build_visible_previews(visible);

    let (clx, cly, clw, clh) = map_picker_close_rect(sw, sh);
    if clicked_rect(clx, cly, clw, clh) {
        app.close_map_picker();
        return;
    }
    if is_mouse_button_pressed(MouseButton::Left) && !hit_rect(px, py, pw, ph) {
        app.close_map_picker();
    }
}

pub(super) fn draw_map_picker_popup(app: &App, w: f32, h: f32) {
    let (px, py, pw, ph) = map_picker_rect(w, h);
    draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.62));
    draw_rectangle(px, py, pw, ph, Color::new(0.07, 0.085, 0.115, 0.99));
    draw_rectangle_lines(px, py, pw, ph, 2.0, ACCENT);
    draw_ui_text(
        &app.font,
        "Level Select",
        px + 16.0,
        py + 28.0,
        21.0,
        ACCENT,
    );

    // Search row.
    let (sfx, sfy, sfw, sfh) = map_picker_search_rect(w, h);
    draw_inline_field(
        app,
        "Search",
        &app.map_picker_query,
        sfx,
        sfy,
        sfw,
        sfh,
        app.map_picker_editing,
        false,
    );

    // Category button (in the search row).
    let (cbx, cby, cbw, cbh) = map_picker_category_rect(w, h);
    draw_btn(
        app,
        app.map_picker_category.label(),
        cbx,
        cby,
        cbw,
        cbh,
        14.0,
        app.map_picker_menu,
        true,
    );
    if app.map_picker_category == MapCategory::Search {
        let labels = [
            "NAME",
            "AUTHOR",
            if app.map_picker_search_best {
                "BEST"
            } else {
                "NEWEST"
            },
        ];
        let active = [app.map_picker_search_name, app.map_picker_search_author];
        for i in 0..3 {
            let (bx, by, bw, bh) = map_picker_option_btn_rect(w, h, i);
            let act = if i < 2 { active[i] } else { false };
            draw_btn(app, labels[i], bx, by, bw, bh, 11.0, act, true);
        }
    } else if app.map_picker_category.supports_hotness() {
        let (ox, oy, ow, _) = map_picker_options_rect(w, h);
        draw_ui_text(&app.font, "NEWEST", ox, oy + 18.0, 10.0, HUD_DIM);
        let dims = text_size(&app.font, "TOP RATED", 10.0);
        draw_ui_text(
            &app.font,
            "TOP RATED",
            ox + ow - dims.width,
            oy + 18.0,
            10.0,
            HUD_DIM,
        );
        let (tx, ty, tw, th) = map_picker_hotness_track_rect(w, h);
        draw_rectangle(tx, ty, tw, th, Color::new(0.16, 0.20, 0.27, 1.0));
        let frac = app.map_picker_hotness.saturating_sub(1) as f32 / 6.0;
        let kx = tx + tw * frac;
        draw_circle(kx, ty + th * 0.5, 5.0, ACCENT);
    }

    // List rows.
    let (lx, ly, lw, lh) = map_picker_list_rect(w, h);
    draw_rectangle(
        lx - 4.0,
        ly - 2.0,
        lw + 8.0,
        lh + 4.0,
        Color::new(0.05, 0.06, 0.09, 0.8),
    );
    draw_rectangle_lines(lx - 4.0, ly - 2.0, lw + 8.0, lh + 4.0, 1.0, PANEL_BORDER);
    let visible = map_picker_visible_rows(w, h);
    let count = app.map_picker_items.len();
    for vis in 0..visible {
        let idx = app.map_picker_scroll + vis;
        if idx >= count {
            break;
        }
        let item = &app.map_picker_items[idx];
        let (rx, ry, rw, rh) = map_picker_row_rect(w, h, vis);
        let hover = hit_rect(rx, ry, rw, rh);
        let bg = if hover {
            SELECT_BG
        } else {
            Color::new(0.10, 0.12, 0.16, 0.92)
        };
        draw_rectangle(rx, ry, rw, rh, bg);
        let prect = (
            rx + 6.0,
            ry + 5.0,
            MAP_PICKER_PREVIEW_W,
            MAP_PICKER_PREVIEW_H,
        );
        match app.map_picker_previews.get(&item.preview_key) {
            Some(Some(pv)) => draw_preview(pv, prect),
            _ => {
                draw_rectangle(
                    prect.0,
                    prect.1,
                    prect.2,
                    prect.3,
                    Color::new(0.03, 0.04, 0.06, 1.0),
                );
                draw_rectangle_lines(prect.0, prect.1, prect.2, prect.3, 1.0, PANEL_BORDER);
                draw_centered(
                    &app.font,
                    "No preview",
                    prect.0 + prect.2 * 0.5,
                    prect.1 + prect.3 * 0.5 + 4.0,
                    11.0,
                    HUD_DIM,
                );
            }
        }
        let tx = rx + 6.0 + MAP_PICKER_PREVIEW_W + 10.0;
        let tw = rx + rw - 8.0 - tx;
        let max_chars = ((tw / 8.0) as usize).max(8);
        draw_ui_text(
            &app.font,
            &truncate(&item.name, max_chars),
            tx,
            ry + 24.0,
            16.0,
            HUD_TEXT,
        );
        draw_ui_text(
            &app.font,
            &truncate(&format!("by {}", item.author), max_chars + 2),
            tx,
            ry + 44.0,
            13.0,
            HUD_DIM,
        );
        let mut extra = String::new();
        if !item.mode.is_empty() {
            extra.push_str(&item.mode);
        }
        if let Some((u, d)) = item.votes {
            if !extra.is_empty() {
                extra.push_str("  ·  ");
            }
            extra.push_str(&format!("+{} -{}", u, d));
        }
        if !item.date.is_empty() {
            if !extra.is_empty() {
                extra.push_str("  ·  ");
            }
            extra.push_str(&item.date);
        }
        if !extra.is_empty() {
            draw_ui_text(
                &app.font,
                &truncate(&extra, max_chars + 6),
                tx,
                ry + 64.0,
                11.0,
                HUD_DIM,
            );
        }
    }
    if count == 0 {
        let msg = if app.map_picker_loading {
            "Fetching..."
        } else if !app.map_picker_status.is_empty() {
            app.map_picker_status.as_str()
        } else {
            "No Maps"
        };
        draw_centered(&app.font, msg, lx + lw * 0.5, ly + lh * 0.5, 16.0, HUD_DIM);
    }

    // Footer: status + Close.
    if !app.map_picker_status.is_empty() {
        draw_ui_text(
            &app.font,
            &truncate(&app.map_picker_status, 46),
            px + 16.0,
            py + ph - 20.0,
            13.0,
            ACCENT,
        );
    }
    let (clx, cly, clw, clh) = map_picker_close_rect(w, h);
    draw_btn(app, "Close", clx, cly, clw, clh, 15.0, false, true);

    // Category dropdown overlay (drawn last so it sits above the list).
    if app.map_picker_menu {
        let n = MAP_PICKER_CATEGORIES.len();
        let (menu_x, menu_y, menu_w, _) = map_picker_dropdown_rect(w, h, 0);
        let menu_h = n as f32 * 24.0 + 4.0;
        draw_rectangle(
            menu_x,
            menu_y - 2.0,
            menu_w,
            menu_h,
            Color::new(0.06, 0.07, 0.10, 0.99),
        );
        draw_rectangle_lines(menu_x, menu_y - 2.0, menu_w, menu_h, 1.0, PANEL_BORDER);
        for (i, &cat) in MAP_PICKER_CATEGORIES.iter().enumerate() {
            let (x, y, ww, hh) = map_picker_dropdown_rect(w, h, i);
            let enabled = !cat.needs_login() || app.api.is_logged_in();
            draw_btn(
                app,
                cat.label(),
                x + 2.0,
                y,
                ww - 4.0,
                hh - 2.0,
                14.0,
                app.map_picker_category == cat,
                enabled,
            );
        }
    }
}
