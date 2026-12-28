use super::*;

pub(super) fn login_field_count(mode: LoginMode) -> usize {
    match mode {
        LoginMode::Guest => 1,
        LoginMode::Login | LoginMode::Register => 2,
        LoginMode::Choose => 0,
    }
}

pub(super) fn login_content_height(mode: LoginMode) -> f32 {
    match mode {
        LoginMode::Choose => 4.0 * 40.0 + 3.0 * 16.0,
        _ => login_field_count(mode) as f32 * 52.0 + 40.0,
    }
}

/// Top of the vertically centered login content block (boxes 16px apart).
pub(super) fn login_content_top(h: f32, mode: LoginMode) -> f32 {
    h * 0.5 - login_content_height(mode) * 0.5
}

/// Readability panel enclosing the login form UI (not the choice page).
/// Includes room for the form title above the fields.
pub(super) fn login_box_rect(w: f32, h: f32, mode: LoginMode) -> (f32, f32, f32, f32) {
    let bw = 320.0f32;
    let bh = login_content_height(mode) + 100.0;
    (
        w * 0.5 - bw * 0.5,
        login_content_top(h, mode) - 72.0,
        bw,
        bh,
    )
}

pub(super) fn login_title(mode: LoginMode) -> &'static str {
    match mode {
        LoginMode::Guest => "Guest",
        LoginMode::Login => "Log in",
        LoginMode::Register => "Register",
        LoginMode::Choose => "",
    }
}

pub(super) fn login_choice_rect(w: f32, h: f32, i: usize) -> (f32, f32, f32, f32) {
    let top = login_content_top(h, LoginMode::Choose);
    (w * 0.5 - 160.0, top + i as f32 * 56.0, 320.0, 40.0)
}

pub(super) fn login_quit_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    login_choice_rect(w, h, 3)
}

/// Center Y of form field `i`.
pub(super) fn login_field_y(h: f32, mode: LoginMode, i: usize) -> f32 {
    login_content_top(h, mode) + i as f32 * 52.0 + 18.0
}

pub(super) fn login_field_rect(w: f32, h: f32, mode: LoginMode, i: usize) -> (f32, f32, f32, f32) {
    let y = login_field_y(h, mode, i);
    (w * 0.5 - 40.0, y - 18.0, 184.0, 36.0)
}

/// Login input box with its label on the left and text left-justified.
/// Label + input span the same 288px width as the two buttons below.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_login_input(
    app: &App,
    label: &str,
    value: &str,
    cx: f32,
    y: f32,
    selected: bool,
    password: bool,
) {
    draw_ui_text(&app.font, label, cx - 144.0, y + 6.0, 19.0, HUD_TEXT);
    let (x, top, w, h) = (cx - 40.0, y - 18.0, 184.0, 36.0);
    draw_rectangle(x, top, w, h, if selected { SELECT_BG } else { PANEL });
    draw_rectangle_lines(
        x,
        top,
        w,
        h,
        2.0,
        if selected { ACCENT } else { PANEL_BORDER },
    );
    let shown = if password {
        "\u{00b7}".repeat(value.chars().count())
    } else {
        value.to_string()
    };
    let shown = if selected {
        format!("{}_", shown)
    } else {
        shown
    };
    draw_ui_text(
        &app.font,
        &shown,
        x + 12.0,
        top + h * 0.5 + 19.0 * 0.34,
        19.0,
        if selected || !value.is_empty() {
            HUD_TEXT
        } else {
            HUD_DIM
        },
    );
}

pub(super) fn login_submit_rect(w: f32, h: f32, mode: LoginMode) -> (f32, f32, f32, f32) {
    let n = login_field_count(mode) as f32;
    let y = login_content_top(h, mode) + n * 52.0;
    (w * 0.5 - 144.0, y, 136.0, 40.0)
}

/// Back sits beside the submit button on every login form page.
pub(super) fn login_back_rect(w: f32, h: f32, mode: LoginMode) -> (f32, f32, f32, f32) {
    let n = login_field_count(mode) as f32;
    let y = login_content_top(h, mode) + n * 52.0;
    (w * 0.5 + 8.0, y, 136.0, 40.0)
}

pub(super) fn handle_login(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    app.ensure_replays();
    app.tick_replay();
    let mode = app.login_mode;
    if mode == LoginMode::Choose {
        for i in 0..3 {
            let (x, y, w, h) = login_choice_rect(sw, sh, i);
            if clicked_rect(x, y, w, h) {
                app.login_mode = match i {
                    0 => LoginMode::Guest,
                    1 => LoginMode::Login,
                    _ => LoginMode::Register,
                };
                app.account_idx = 0;
                app.account_status.clear();
                return;
            }
        }
        let (qx, qy, qw, qh) = login_quit_rect(sw, sh);
        if clicked_rect(qx, qy, qw, qh) {
            std::process::exit(0);
        }
        return;
    }
    let (bx, by, bw, bh) = login_back_rect(sw, sh, mode);
    if clicked_rect(bx, by, bw, bh) {
        app.login_mode = LoginMode::Choose;
        app.account_status.clear();
        return;
    }
    let n = login_field_count(mode);
    for i in 0..n {
        let (x, y, w, h) = login_field_rect(sw, sh, mode, i);
        if clicked_rect(x, y, w, h) {
            app.account_idx = i;
        }
    }
    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
    }
    let backspace = is_key_pressed(KeyCode::Backspace);
    let field = app.account_idx.min(n.saturating_sub(1));
    match field {
        0 => {
            if backspace {
                app.account_username.pop();
            }
            for c in typed {
                if !c.is_control() && app.account_username.len() < 24 {
                    app.account_username.push(c);
                }
            }
        }
        1 if mode != LoginMode::Guest => {
            if backspace {
                app.account_password.pop();
            }
            for c in typed {
                if !c.is_control() && app.account_password.len() < 64 {
                    app.account_password.push(c);
                }
            }
        }
        _ => {}
    }
    let submit = |app: &mut App| match mode {
        LoginMode::Guest => app.login_as_guest(),
        LoginMode::Login => app.submit_login(false),
        LoginMode::Register => app.submit_login(true),
        LoginMode::Choose => {}
    };
    if is_key_pressed(KeyCode::Enter) {
        submit(app);
        return;
    }
    let (sx, sy, sw2, sh2) = login_submit_rect(sw, sh, mode);
    if clicked_rect(sx, sy, sw2, sh2) {
        submit(app);
    }
}

pub(super) fn draw_login(app: &App, w: f32, h: f32) {
    draw_app_background(app, w, h);
    let cx = w * 0.5;
    let (bx0, by0, bw0, bh0) = login_box_rect(w, h, app.login_mode);
    if app.login_mode != LoginMode::Choose {
        draw_rectangle(bx0, by0, bw0, bh0, PANEL);
        draw_rectangle_lines(bx0, by0, bw0, bh0, 2.0, PANEL_BORDER);
        draw_centered(
            &app.font,
            login_title(app.login_mode),
            cx,
            by0 + 38.0,
            28.0,
            ACCENT,
        );
    }
    match app.login_mode {
        LoginMode::Choose => {
            let choices = ["Guest", "Log in", "Register", "Quit"];
            for (i, label) in choices.iter().enumerate() {
                let (x, y, bw, bh) = login_choice_rect(w, h, i);
                draw_btn(app, label, x, y, bw, bh, 20.0, false, true);
            }
        }
        LoginMode::Guest => {
            draw_login_input(
                app,
                "Guest name",
                &app.account_username,
                cx,
                login_field_y(h, LoginMode::Guest, 0),
                app.account_idx == 0,
                false,
            );
            let (sx, sy, sw2, sh2) = login_submit_rect(w, h, LoginMode::Guest);
            draw_btn(app, "Play as guest", sx, sy, sw2, sh2, 19.0, false, true);
            let (bx, by, bw, bh) = login_back_rect(w, h, LoginMode::Guest);
            draw_btn(app, "Back", bx, by, bw, bh, 18.0, false, true);
        }
        LoginMode::Login | LoginMode::Register => {
            let labels = ["Username", "Password"];
            let values = [app.account_username.as_str(), app.account_password.as_str()];
            for i in 0..2 {
                draw_login_input(
                    app,
                    labels[i],
                    values[i],
                    cx,
                    login_field_y(h, app.login_mode, i),
                    app.account_idx == i,
                    i == 1,
                );
            }
            let (sx, sy, sw2, sh2) = login_submit_rect(w, h, app.login_mode);
            let submit = if app.login_mode == LoginMode::Register {
                "Register"
            } else {
                "Log in"
            };
            draw_btn(app, submit, sx, sy, sw2, sh2, 19.0, false, true);
            let (bx, by, bw, bh) = login_back_rect(w, h, app.login_mode);
            draw_btn(app, "Back", bx, by, bw, bh, 18.0, false, true);
        }
    }
    if !app.account_status.is_empty() {
        draw_centered(
            &app.font,
            &app.account_status,
            cx,
            by0 + bh0 + 34.0,
            17.0,
            ACCENT,
        );
    }
}

pub(super) fn account_field_rect(w: f32, i: usize) -> (f32, f32, f32, f32) {
    let y = 90.0 + i as f32 * 52.0;
    (w * 0.5 - 44.0, y - 18.0, 254.0, 36.0)
}

pub(super) fn account_remember_rect(w: f32) -> (f32, f32, f32, f32) {
    (w * 0.5 - 150.0, 176.0, 300.0, 30.0)
}

pub(super) fn account_form_btn_rect(w: f32, i: usize) -> (f32, f32, f32, f32) {
    (w * 0.5 - 150.0, 222.0 + i as f32 * 50.0, 300.0, 34.0)
}

pub(super) fn account_manage_btn_rect(w: f32, i: usize) -> (f32, f32, f32, f32) {
    (w * 0.5 - 160.0, 292.0 + i as f32 * 52.0, 320.0, 36.0)
}

pub(super) fn handle_account(app: &mut App) {
    let (sw, _sh) = (screen_width(), screen_height());
    if app.account.is_some() {
        for i in 0..4 {
            let (x, y, w, h) = account_manage_btn_rect(sw, i);
            if !clicked_rect(x, y, w, h) {
                continue;
            }
            match i {
                0 => {
                    app.screen = Screen::Skins;
                    app.skin_status.clear();
                }
                1 => {
                    app.account_status = "Refreshing friends...".into();
                    app.spawn_job(move |api| ApiResult::Friends {
                        res: api.get_friends(),
                    });
                }
                2 => {
                    app.sign_out();
                }
                _ => app.screen = Screen::Menu,
            }
            return;
        }
        return;
    }

    for i in 0..2 {
        let (x, y, w, h) = account_field_rect(sw, i);
        if clicked_rect(x, y, w, h) {
            app.account_idx = i;
        }
    }
    let (rx, ry, rw, rh) = account_remember_rect(sw);
    if clicked_rect(rx, ry, rw, rh) {
        app.account_remember = !app.account_remember;
    }
    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
    }
    let backspace = is_key_pressed(KeyCode::Backspace);
    match app.account_idx {
        0 => {
            if backspace {
                app.account_username.pop();
            }
            for c in typed {
                if !c.is_control() && app.account_username.len() < 24 {
                    app.account_username.push(c);
                }
            }
        }
        1 => {
            if backspace {
                app.account_password.pop();
            }
            for c in typed {
                if !c.is_control() && app.account_password.len() < 64 {
                    app.account_password.push(c);
                }
            }
        }
        _ => {}
    }
    for i in 0..3 {
        let (x, y, w, h) = account_form_btn_rect(sw, i);
        if clicked_rect(x, y, w, h) {
            match i {
                0 => app.submit_login(false),
                1 => app.submit_login(true),
                _ => app.screen = Screen::Menu,
            }
            return;
        }
    }
}

pub(super) fn draw_account(app: &App, w: f32, h: f32) {
    draw_background(w, h);
    let cx = w * 0.5;
    if let Some(acc) = app.account.as_ref() {
        let av = app.current_avatar();
        if app.skins.loaded() {
            app.skins.draw(&av, cx, 110.0, 44.0);
        } else {
            draw_circle(cx, 110.0, 44.0, world_color(av.bc));
        }
        draw_centered(
            &app.font,
            &format!("{}  (#{})", acc.username, acc.id),
            cx,
            188.0,
            24.0,
            HUD_TEXT,
        );
        draw_centered(
            &app.font,
            &format!(
                "level {}  ·  {} XP  ·  active skin slot {} of 5",
                acc.level(),
                acc.xp,
                app.active_avatar + 1
            ),
            cx,
            222.0,
            16.0,
            HUD_DIM,
        );
        let names: Vec<String> = app
            .account_friends
            .iter()
            .take(8)
            .map(|f| {
                f.get("name")
                    .and_then(|v| v.as_str())
                    .or_else(|| f.get("username").and_then(|v| v.as_str()))
                    .or_else(|| f.get("userName").and_then(|v| v.as_str()))
                    .or_else(|| f.as_str())
                    .unwrap_or("?")
                    .to_string()
            })
            .collect();
        if !names.is_empty() {
            draw_centered(
                &app.font,
                &truncate(&format!("friends: {}", names.join(", ")), 80),
                cx,
                252.0,
                15.0,
                HUD_DIM,
            );
        }
        let items = ["Open Skin Manager", "Refresh Friends", "Log out", "Back"];
        for (i, label) in items.iter().enumerate() {
            let (x, y, bw, bh) = account_manage_btn_rect(w, i);
            draw_btn(app, label, x, y, bw, bh, 18.0, false, true);
        }
        if !app.account_status.is_empty() {
            draw_centered(&app.font, &app.account_status, cx, h - 64.0, 17.0, ACCENT);
        }
        draw_centered(
            &app.font,
            "Click a button to continue",
            cx,
            h - 34.0,
            17.0,
            HUD_DIM,
        );
        return;
    }

    let labels = ["Username", "Password"];
    let values = [app.account_username.as_str(), app.account_password.as_str()];
    for i in 0..2 {
        let y = 90.0 + i as f32 * 52.0;
        draw_field(
            app,
            labels[i],
            values[i],
            cx,
            y,
            app.account_idx == i,
            i == 1,
            150.0,
            254.0,
        );
    }
    let (rx, ry, rw, rh) = account_remember_rect(w);
    draw_btn(
        app,
        &format!(
            "Remember me: {}",
            if app.account_remember { "[x]" } else { "[ ]" }
        ),
        rx,
        ry,
        rw,
        rh,
        16.0,
        app.account_remember,
        true,
    );
    let buttons = ["Log in", "Create account", "Back"];
    for (i, label) in buttons.iter().enumerate() {
        let (x, y, bw, bh) = account_form_btn_rect(w, i);
        draw_btn(app, label, x, y, bw, bh, 18.0, false, true);
    }
    if !app.account_status.is_empty() {
        draw_centered(&app.font, &app.account_status, cx, h - 64.0, 17.0, ACCENT);
    }
    draw_centered(
        &app.font,
        "Click a field to type · click a button to continue",
        cx,
        h - 28.0,
        15.0,
        HUD_DIM,
    );
}
