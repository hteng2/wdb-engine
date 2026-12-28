use super::*;
use crate::game::netmatch::{ref_team_to_internal, NetMatch};

pub(super) const GAME_BAR_H: f32 = 40.0;
pub(super) const MATCH_FOOTER_H: f32 = 40.0;

/// Rect for the game viewport: fills the height between the top bar and the
/// bottom status bar on the left, with the width derived to preserve the 1.46
/// map aspect ratio.
pub(super) fn game_frame_rect(_w: f32, h: f32) -> (f32, f32, f32, f32) {
    let fh = (h - GAME_BAR_H - MATCH_FOOTER_H).max(0.0);
    let fw = fh * GAME_ASPECT;
    (0.0, GAME_BAR_H, fw, fh)
}

/// Bottom status bar spanning the width of the game viewport.
pub(super) fn match_footer_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (_, fy, fw, fh) = game_frame_rect(w, h);
    (0.0, fy + fh, fw, MATCH_FOOTER_H)
}

/// Chat panel fills the remaining space to the right of the game viewport.
pub(super) fn match_chat_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (_, fy, fw, _) = game_frame_rect(w, h);
    let x = fw;
    let cw = (w - x).max(0.0);
    let ch = (h - fy).max(0.0);
    (x, fy, cw, ch)
}

pub(super) fn stats_btn_rect(w: f32) -> (f32, f32, f32, f32) {
    (w * 0.5 - 70.0, 0.0, 140.0, GAME_BAR_H)
}

/// Input + networking for a live online match. The simulation itself is
/// stepped inside `GameClient::poll` on the 30 Hz server clock.
pub(super) fn leave_btn_rect(w: f32) -> (f32, f32, f32, f32) {
    (w - 140.0, 0.0, 140.0, GAME_BAR_H)
}

fn handle_match_chat(app: &mut App, chat_rect: (f32, f32, f32, f32)) {
    let Some(game) = app.game.as_ref() else {
        return;
    };
    if game.net.is_none() {
        return;
    }
    let (fx, fy, fw, fh) = super::lobby::chat_field_rect(chat_rect);
    if clicked_rect(fx, fy, fw, fh) {
        app.lobby_chat_edit = true;
    } else if app.lobby_chat_edit && is_mouse_button_pressed(MouseButton::Left) {
        app.lobby_chat_edit = false;
    }
    // Always drain typed characters so keys pressed while chat is not focused
    // do not stay buffered and flush into the field after pressing Enter.
    let mut typed = Vec::new();
    while let Some(c) = get_char_pressed() {
        typed.push(c);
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
    } else if is_key_pressed(KeyCode::Enter) {
        app.lobby_chat_edit = true;
    }

    let (_, wheel) = mouse_wheel();
    if wheel != 0.0 && hit_rect(chat_rect.0, chat_rect.1, chat_rect.2, chat_rect.3) {
        if wheel > 0.0 {
            app.lobby_chat_scroll = app.lobby_chat_scroll.saturating_add(1);
        } else {
            app.lobby_chat_scroll = app.lobby_chat_scroll.saturating_sub(1);
        }
    }
    if let Some(g) = app.game.as_ref() {
        let visible = super::lobby::chat_visible_lines(chat_rect.3);
        let total = super::lobby::chat_display_lines(app, g, chat_rect).len();
        let max_scroll = total.saturating_sub(visible);
        if app.lobby_chat_scroll > max_scroll {
            app.lobby_chat_scroll = max_scroll;
        }
    }
}

pub(super) fn handle_online_match(app: &mut App) {
    let (sw, sh) = (screen_width(), screen_height());
    handle_match_chat(app, match_chat_rect(sw, sh));
    let binds = app.controls;
    let chat_editing = app.lobby_chat_edit;
    let Some(game) = app.game.as_mut() else {
        app.screen = Screen::Rooms;
        return;
    };
    // Sample the keyboard before `poll()` so `net_tick` sees the current input
    // state at the frame it is about to step (reference `w3Z()` runs `getInputs`
    // right before the simulation step). Suppress gameplay input while typing chat.
    let left = !chat_editing && is_key_down(binds[0]);
    let right = !chat_editing && is_key_down(binds[1]);
    let up = !chat_editing && is_key_down(binds[2]);
    let down = !chat_editing && is_key_down(binds[3]);
    let heavy = !chat_editing && is_key_down(binds[4]);
    let action2 = !chat_editing && is_key_down(binds[5]);
    game.set_local_input(&PlayerInput {
        left,
        right,
        up,
        down,
        heavy,
        action2,
        aim: V2::default(),
        has_aim: false,
    });
    game.poll();
    let _ = game.net_messages.pop_front();
    if game.net.is_none() {
        // Match completed or returned to lobby.
        app.lobby_chat_edit = false;
        app.screen = Screen::Lobby;
        return;
    }
    let (sx, sy, sw, sh) = stats_btn_rect(screen_width());
    if clicked_rect(sx, sy, sw, sh) {
        app.stats_open = !app.stats_open;
        return;
    }
    let (lx, ly, lw, lh) = leave_btn_rect(screen_width());
    if clicked_rect(lx, ly, lw, lh) {
        app.stats_open = false;
        app.lobby_chat_edit = false;
        if game.is_host() {
            game.return_to_lobby();
        } else {
            game.leave();
            app.game = None;
            app.screen = Screen::Rooms;
            app.refresh_rooms();
        }
        return;
    }
}
// ---------------------------------------------------------------------------
// Game rendering
// ---------------------------------------------------------------------------

pub(super) fn draw_quad_world(pts: &[V2], view: &View, color: Color) {
    if pts.len() < 3 {
        return;
    }
    let s: Vec<Vec2> = pts
        .iter()
        .map(|p| {
            let (x, y) = view.to_screen(*p);
            Vec2::new(x, y)
        })
        .collect();
    for i in 1..s.len() - 1 {
        draw_triangle(s[0], s[i], s[i + 1], color);
    }
}

/// Arc starting at the top (`-y` on screen / `+y` in math coords) and filling
/// clockwise, used for the grapple-stamina indicator.
pub(super) fn draw_arc_clockwise(
    sx: f32,
    sy: f32,
    radius: f32,
    fraction: f32,
    thickness: f32,
    color: Color,
) {
    let frac = fraction.clamp(0.0, 1.0);
    if frac <= 0.0 {
        return;
    }
    let segments = ((72.0 * frac).ceil() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * frac;
    let mut prev = (sx, sy - radius);
    for i in 1..=segments {
        let a = start + sweep * (i as f32 / segments as f32);
        let p = (sx + radius * a.cos(), sy + radius * a.sin());
        draw_line(prev.0, prev.1, p.0, p.1, thickness, color);
        prev = p;
    }
    if frac >= 1.0 {
        draw_line(prev.0, prev.1, sx, sy - radius, thickness, color);
    }
}

/// Reference map background: radial gradient from #3b536b (center at map
/// pixel (-25, -25), inner radius 10px) to #2c3e50 at radius 540px.
pub(super) fn draw_map_background(view: &View, ppm: f64, x: f32, y: f32, w: f32, h: f32) {
    const INNER: [f32; 3] = [59.0 / 255.0, 83.0 / 255.0, 107.0 / 255.0];
    const OUTER: [f32; 3] = [44.0 / 255.0, 62.0 / 255.0, 80.0 / 255.0];
    let outer = Color::new(OUTER[0], OUTER[1], OUTER[2], 1.0);
    draw_rectangle(x, y, w, h, outer);
    let (cx, cy) = view.to_screen(V2::new(-25.0 / ppm, -25.0 / ppm));
    let px_per_map_px = (view.scale as f64 / ppm) as f32;
    let r_inner = 10.0 * px_per_map_px;
    let r_outer = 540.0 * px_per_map_px;
    let steps = 96;
    for i in (0..=steps).rev() {
        let t = i as f32 / steps as f32;
        let r = r_inner + (r_outer - r_inner) * t;
        let c = Color::new(
            INNER[0] + (OUTER[0] - INNER[0]) * t,
            INNER[1] + (OUTER[1] - INNER[1]) * t,
            INNER[2] + (OUTER[2] - INNER[2]) * t,
            1.0,
        );
        draw_circle(cx, cy, r, c);
    }
}

/// Reference `hueify`/`teamify` colors for team discs in special modes.
pub(super) fn team_mode_color(
    team_internal: usize,
    tea: bool,
    avatar: Option<&Avatar>,
    ffa_default: u32,
) -> u32 {
    if tea {
        match team_internal {
            0 => 0xf44336,
            1 => 0x2196f3,
            2 => 0x4caf50,
            _ => 0xffeb3b,
        }
    } else if let Some(av) = avatar {
        av.bc
    } else {
        ffa_default
    }
}

/// Reference football renderer (`m3`): pitch, ball, discs and scoreboard.
pub(super) fn draw_football_scene(app: &App, session: &Session, x: f32, y: f32, w: f32, h: f32) {
    let view = View::for_session_in_rect(session, x, y, w, h);
    let span_x = (session.bounds.1.x - session.bounds.0.x).max(1e-6);
    let ppm = 730.0 / span_x;
    let cs = (view.scale / ppm as f32).max(0.01); // screen px per canvas px
    let pxs =
        |x: f32, y: f32| -> (f32, f32) { view.to_screen(V2::new(x as f64 / ppm, y as f64 / ppm)) };
    let green = world_color(0x5a7f64);
    draw_rectangle(x, y, w, h, world_color(0x2c3e50));
    draw_rectangle(view.vx, view.vy, view.vw, view.vh, green);
    // Pitch inner rect with faint diagonal stripes (reference texture).
    let stripe = Color::new(1.0, 1.0, 1.0, 0.025);
    let stripe_w = 24.0 * cs;
    let k_start = (((30.0f32 + 75.0) / 64.0).floor() as i32) * 64;
    let k_end = (((700.0f32 + 425.0) / 64.0).ceil() as i32) * 64;
    let mut k = k_start;
    while k <= k_end {
        let lo = 30.0f32.max(k as f32 - 425.0);
        let hi = 700.0f32.min(k as f32 - 75.0);
        if hi > lo {
            let (ax, ay) = pxs(lo, k as f32 - lo);
            let (bx, by) = pxs(hi, k as f32 - hi);
            draw_line(ax, ay, bx, by, stripe_w, stripe);
        }
        k += 64;
    }
    // White pitch lines.
    let line_col = Color::new(1.0, 1.0, 1.0, 0.5);
    let lw = cs.max(1.0);
    let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
        let (ax, ay) = pxs(ax, ay);
        let (bx, by) = pxs(bx, by);
        draw_line(ax, ay, bx, by, lw, line_col);
    };
    seg(30.0, 75.0, 700.0, 75.0);
    seg(700.0, 75.0, 700.0, 425.0);
    seg(700.0, 425.0, 30.0, 425.0);
    seg(30.0, 425.0, 30.0, 75.0);
    seg(365.0, 75.0, 365.0, 425.0);
    {
        let (cx, cy) = pxs(365.0, 250.0);
        draw_circle_lines(cx, cy, 50.0 * cs, lw, line_col);
    }
    seg(30.0, 115.0, 85.0, 115.0);
    seg(85.0, 115.0, 85.0, 385.0);
    seg(85.0, 385.0, 30.0, 385.0);
    seg(700.0, 115.0, 645.0, 115.0);
    seg(645.0, 115.0, 645.0, 385.0);
    seg(645.0, 385.0, 700.0, 385.0);
    // Goal mouth markers: blue on the left, red on the right.
    let blue = world_color(0x448aff);
    let red = world_color(0xd32f2f);
    for (px, py) in [(30.0, 178.5), (30.0, 321.5)] {
        let (sx, sy) = pxs(px, py);
        draw_circle(sx, sy, 8.0 * cs, blue);
    }
    for (px, py) in [(700.0, 178.5), (700.0, 321.5)] {
        let (sx, sy) = pxs(px, py);
        draw_circle(sx, sy, 8.0 * cs, red);
    }
    // Discs.
    for p in &session.players {
        if !p.alive {
            continue;
        }
        let b = &session.world.bodies[p.body];
        let (sx, sy) = view.to_screen(b.pos);
        let rr = (1.0 * view.scale).max(3.0);
        let base = p.avatar.as_ref().map(|a| a.bc).unwrap_or(0x448aff);
        let ref_team = match p.team {
            0 => 2,
            1 => 3,
            2 => 4,
            _ => 5,
        };
        let col = world_color(teamify_color(base, ref_team));
        draw_circle(sx + cs, sy + cs, rr, Color::new(0.0, 0.0, 0.0, 0.25));
        draw_circle(sx, sy, rr, col);
        if let Some(av) = &p.avatar {
            if app.skins.loaded() {
                app.skins.draw(av, sx, sy, rr);
            }
        }
        if p.heavy {
            draw_circle_lines(
                sx,
                sy,
                rr + 0.5 * cs,
                (1.5 * cs).max(1.0),
                Color::new(1.0, 1.0, 1.0, 1.0),
            );
        }
        if !p.name.is_empty() {
            draw_centered(
                &app.font,
                &p.name,
                sx,
                sy + 1.2 * view.scale,
                (11.0 * cs).max(8.0),
                world_color(0xe0e0e0),
            );
        }
    }
    // Ball.
    if let Some(ball) = session.ball {
        let b = &session.world.bodies[ball];
        let (sx, sy) = view.to_screen(b.pos);
        let rr = (session.ball_radius as f32 * view.scale).max(2.0);
        draw_circle(sx + cs, sy + cs, rr, Color::new(0.0, 0.0, 0.0, 0.3));
        draw_circle(sx, sy, rr, Color::new(1.0, 1.0, 1.0, 1.0));
    }
    // Scoreboard at top center: Blue (left) / Red (right).
    let score_size = (40.0 * cs).max(14.0);
    let label_size = (17.0 * cs).max(9.0);
    let left_score = session.scores.get(1).copied().unwrap_or(0).to_string();
    let right_score = session.scores.get(0).copied().unwrap_or(0).to_string();
    let white = Color::new(1.0, 1.0, 1.0, 1.0);
    let put_right = |text: &str, px: f32, py: f32, size: f32, col: Color| {
        let (sx, sy) = pxs(px, py);
        let dims = text_size(&app.font, text, size);
        draw_ui_text(
            &app.font,
            text,
            sx - dims.width,
            sy - dims.height * 0.5,
            size,
            col,
        );
    };
    let put_left = |text: &str, px: f32, py: f32, size: f32, col: Color| {
        let (sx, sy) = pxs(px, py);
        let dims = text_size(&app.font, text, size);
        draw_ui_text(&app.font, text, sx, sy - dims.height * 0.5, size, col);
    };
    put_right(&left_score, 358.1, 30.0, score_size, white);
    put_left(&right_score, 374.1, 30.0, score_size, white);
    put_right("Blue", 357.1, 55.0, label_size, white);
    put_left("Red", 375.1, 55.0, label_size, white);
}

/// Draw the map, ropes, discs and ball for one session (shared by the live
/// match renderer and the main-menu replay background).
pub(super) fn draw_session_scene(
    app: &App,
    session: &Session,
    tea: bool,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    if session.mode == GameMode::Football {
        draw_football_scene(app, session, x, y, w, h);
        return;
    }
    let view = View::for_session_in_rect(session, x, y, w, h);
    let span_x = (session.bounds.1.x - session.bounds.0.x).max(1e-6);
    let ppm = 730.0 / span_x;
    draw_map_background(&view, ppm, x, y, w, h);

    // Grid.
    let grid = Color::new(1.0, 1.0, 1.0, 0.025);
    let (min, max) = session.bounds;
    let step = 2.0f64;
    let mut x = (min.x / step).floor() * step;
    while x <= max.x {
        let (sx, _) = view.to_screen(V2::new(x, 0.0));
        draw_line(sx, view.vy, sx, view.vy + view.vh, 1.0, grid);
        x += step;
    }
    let mut y = (min.y / step).floor() * step;
    while y <= max.y {
        let (_, sy) = view.to_screen(V2::new(0.0, y));
        draw_line(view.vx, sy, view.vx + view.vw, sy, 1.0, grid);
        y += step;
    }

    let _ = (min, max);
    // Bodies / fixtures in reference layer order (`physics.bro` reversed).
    let natural_order: Vec<usize>;
    let draw_order: &[usize] = if session.draw_order.is_empty() {
        natural_order = (0..session.world.bodies.len()).collect();
        &natural_order
    } else {
        &session.draw_order
    };
    for &bi in draw_order {
        let Some(b) = session.world.bodies.get(bi) else {
            continue;
        };
        if b.is_player || !b.enabled {
            continue;
        }
        for f in &b.fixtures {
            if f.no_physics && !b.fixtures.is_empty() {
                // still render np visuals (decorative spikes etc.)
            }
            let fill = world_color(f.color);
            match f.shape.as_ref() {
                LocalShape::Circle { c, r } => {
                    let wc = b.pos + c.rotated(b.angle);
                    let (sx, sy) = view.to_screen(wc);
                    let rr = (*r as f32 * view.scale).max(1.0);
                    draw_circle(sx, sy, rr, fill);
                }
                LocalShape::Box { .. } => {
                    let pts = world_poly(&f.shape, b.pos, b.angle);
                    draw_quad_world(&pts, &view, fill);
                }
                LocalShape::Poly { .. } => {
                    let pts = world_poly(&f.shape, b.pos, b.angle);
                    draw_quad_world(&pts, &view, fill);
                }
            }
        }
    }

    // Grapple ropes (white line with a dark outline, thin, 0.5 opacity).
    for p in &session.players {
        if !p.alive {
            continue;
        }
        let a_world = session.world.bodies[p.body].pos;
        let b_world = if let Some(info) = &p.swing_info {
            session
                .world
                .bodies
                .get(info.target)
                .map(|tb| tb.pos + info.local_b.rotated(tb.angle))
        } else if let Some(ji) = p.grapple {
            session.world.distance_joints.get(ji).map(|j| match j.b {
                Some(b) => {
                    session.world.bodies[b].pos + j.local_b.rotated(session.world.bodies[b].angle)
                }
                None => j.local_b,
            })
        } else {
            None
        };
        if let Some(b_world) = b_world {
            let (x1, y1) = view.to_screen(a_world);
            let (x2, y2) = view.to_screen(b_world);
            let dark = Color::new(0.0, 0.0, 0.0, 0.5);
            let white = Color::new(1.0, 1.0, 1.0, 0.5);
            draw_line(x1, y1, x2, y2, 2.5, dark);
            draw_line(x1, y1, x2, y2, 1.0, white);
        }
    }

    // Players.
    for p in &session.players {
        if !p.alive {
            continue;
        }
        let b = &session.world.bodies[p.body];
        let (sx, sy) = view.to_screen(b.pos);
        let rr = (1.0 * view.scale).max(3.0);
        let col = world_color(team_color(p.team));
        if let Some(av) = &p.avatar {
            if app.skins.loaded() {
                app.skins.draw(av, sx, sy, rr);
            } else {
                draw_circle(sx, sy, rr, col);
            }
        } else {
            draw_circle(sx, sy, rr, col);
        }
        if session.mode == GameMode::Vtol {
            let wing_col = team_mode_color(p.team, tea, p.avatar.as_ref(), 0xcccccc);
            for f in b.fixtures.iter().skip(1) {
                if matches!(f.shape.as_ref(), LocalShape::Box { .. }) {
                    let pts = world_poly(&f.shape, b.pos, b.angle);
                    draw_quad_world(&pts, &view, world_color(wing_col));
                }
            }
            // Thruster puffs behind the feet (reference particles for vt 1..6).
            if (1..=6).contains(&p.vt) {
                let angle = b.angle as f32;
                let (c, s) = (angle.cos(), angle.sin());
                let local_pt = |lx: f32, ly: f32| -> (f32, f32) {
                    let wx = b.pos.x as f32 + c * lx - s * ly;
                    let wy = b.pos.y as f32 + s * lx + c * ly;
                    view.to_screen(V2::new(wx as f64, wy as f64))
                };
                let c4y = -1.2f32;
                let z3 = 0.3f32;
                let pr = (0.075 * view.scale).max(1.5);
                let puff = Color::new(0.92, 0.92, 0.92, 0.8);
                if matches!(p.vt, 1 | 3 | 4 | 5) {
                    let (tx, ty) = local_pt(c4y, z3);
                    draw_circle(tx, ty, pr, puff);
                }
                if matches!(p.vt, 2 | 3 | 4 | 6) {
                    let (tx, ty) = local_pt(-c4y, z3);
                    draw_circle(tx, ty, pr, puff);
                }
            }
        }
        // Holding heavy turns the disc outline white. In FFA (teams off) the
        // reference draws the plain white outline; the team-colored outline
        // only exists in team games.
        let outline = if p.heavy || !tea {
            Color::new(1.0, 1.0, 1.0, 1.0)
        } else if p.avatar.is_some() && app.skins.loaded() {
            col
        } else {
            Color::new(1.0, 1.0, 1.0, 0.9)
        };
        draw_circle_lines(sx, sy, rr, 2.0, outline);
        if session.mode == GameMode::Grapple {
            let arc_r = rr + 3.0;
            if p.stamina < 500.0 {
                // Grapple unavailable (cooldown): solid dark ring.
                draw_circle_lines(sx, sy, arc_r, 2.0, Color::new(0.0, 0.0, 0.0, 0.5));
            } else {
                let frac = ((p.stamina - 500.0) / 500.0) as f32;
                draw_arc_clockwise(sx, sy, arc_r, frac, 2.0, Color::new(1.0, 1.0, 1.0, 0.5));
            }
        }
        if matches!(session.mode, GameMode::Arrows | GameMode::DeathArrows) {
            let scale_ratio = (view.scale / ppm as f32).max(0.01);
            let rad = view.scale; // disc radius in screen px
            if p.charge <= 0.0 {
                let frac = ((p.stamina - 500.0) / 500.0) as f32;
                let arc_r = rad + scale_ratio;
                draw_arc_clockwise(
                    sx,
                    sy,
                    arc_r,
                    frac,
                    (2.0 * scale_ratio).max(1.0),
                    Color::new(1.0, 1.0, 1.0, 0.3),
                );
            } else {
                let ang = (p.aim_deg as f32).to_radians();
                let dir = (ang.cos(), ang.sin());
                let perp = (-dir.1, dir.0);
                let local = |dx: f32, dy: f32| -> (f32, f32) {
                    (sx + dir.0 * dx + perp.0 * dy, sy + dir.1 * dx + perp.1 * dy)
                };
                let w_rect = view.scale; // 1 world unit
                let h_rect = 0.5 * view.scale;
                let shaft = (p.charge.sqrt() / 4.0) as f32 * rad;
                let x_left = -w_rect / 2.0 - shaft + rad;
                let arrow_col =
                    world_color(team_mode_color(p.team, tea, p.avatar.as_ref(), 0xd32f2f));
                let corners = [
                    local(x_left, -h_rect / 2.0),
                    local(x_left + w_rect, -h_rect / 2.0),
                    local(x_left + w_rect, h_rect / 2.0),
                    local(x_left, h_rect / 2.0),
                ];
                for i in 1..3 {
                    draw_triangle(
                        Vec2::new(corners[0].0, corners[0].1),
                        Vec2::new(corners[i].0, corners[i].1),
                        Vec2::new(corners[i + 1].0, corners[i + 1].1),
                        arrow_col,
                    );
                }
                if session.mode == GameMode::DeathArrows {
                    let black = Color::new(0.0, 0.0, 0.0, 1.0);
                    let lw2 = 1.0f32.max(scale_ratio);
                    for i in 0..4 {
                        let a = corners[i];
                        let b = corners[(i + 1) % 4];
                        draw_line(a.0, a.1, b.0, b.1, lw2, black);
                    }
                }
                let faint = Color::new(1.0, 1.0, 1.0, 0.3);
                let lw3 = scale_ratio.max(1.0);
                let f1 = local(0.6 * rad, -1.6 * rad);
                let t1 = local(x_left, -h_rect / 2.0);
                draw_line(f1.0, f1.1, t1.0, t1.1, lw3, faint);
                let f2 = local(0.6 * rad, 1.6 * rad);
                let t2 = local(x_left, h_rect / 2.0);
                draw_line(f2.0, f2.1, t2.0, t2.1, lw3, faint);
                let o = local(0.0, 0.0);
                let e = local(5.0 * view.scale, 0.0);
                draw_line(o.0, o.1, e.0, e.1, lw3, faint);
            }
        }
        draw_centered_outlined(
            &app.font,
            &p.name,
            sx,
            sy + rr + 16.0,
            14.0,
            Color::new(1.0, 1.0, 1.0, 0.5),
            Color::new(0.0, 0.0, 0.0, 0.5),
        );
    }

    // Ball ring.
    if let Some(ball) = session.ball {
        let b = &session.world.bodies[ball];
        if b.enabled {
            let (sx, sy) = view.to_screen(b.pos);
            let rr = (session.ball_radius as f32 * view.scale).max(2.0);
            draw_circle_lines(sx, sy, rr + 3.0, 2.0, Color::new(1.0, 1.0, 1.0, 0.55));
        }
    }

    // Arrow projectiles (live state mirror and local session arrows).
    for pr in &session.projectiles {
        draw_projectile_rect(&view, pr.pos, pr.angle, pr.color, pr.death);
    }
    for a in &session.arrows {
        if let Some(b) = session.world.bodies.get(a.body) {
            if b.enabled {
                let owner_team = session.players.get(a.owner).map(|p| p.team).unwrap_or(0);
                let av = session.players.get(a.owner).and_then(|p| p.avatar.as_ref());
                let color = team_mode_color(owner_team, tea, av, 0xd32f2f);
                draw_projectile_rect(&view, b.pos, b.angle, color, a.death);
            }
        }
    }
}

/// Arrow projectile sprite: 1×0.5 world rectangle oriented along its angle,
/// black outlined in Death Arrows.
pub(super) fn draw_projectile_rect(view: &View, pos: V2, angle: f64, color: u32, death: bool) {
    let (sx, sy) = view.to_screen(pos);
    let dir = (angle.cos() as f32, angle.sin() as f32);
    let perp = (-dir.1, dir.0);
    let w = view.scale;
    let h = 0.5 * view.scale;
    let mk = |dx: f32, dy: f32| -> (f32, f32) {
        (sx + dir.0 * dx + perp.0 * dy, sy + dir.1 * dx + perp.1 * dy)
    };
    if death {
        let bw = w / 2.0 + 0.075 * view.scale;
        let bh = h / 2.0 + 0.075 * view.scale;
        let c = [mk(-bw, -bh), mk(bw, -bh), mk(bw, bh), mk(-bw, bh)];
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        for i in 1..3 {
            draw_triangle(
                Vec2::new(c[0].0, c[0].1),
                Vec2::new(c[i].0, c[i].1),
                Vec2::new(c[i + 1].0, c[i + 1].1),
                black,
            );
            draw_triangle(
                Vec2::new(c[0].0, c[0].1),
                Vec2::new(c[i + 1].0, c[i + 1].1),
                Vec2::new(c[i].0, c[i].1),
                black,
            );
        }
    }
    let hw = w / 2.0;
    let hh = h / 2.0;
    let c = [mk(-hw, -hh), mk(hw, -hh), mk(hw, hh), mk(-hw, hh)];
    let fill = world_color(color);
    for i in 1..3 {
        draw_triangle(
            Vec2::new(c[0].0, c[0].1),
            Vec2::new(c[i].0, c[i].1),
            Vec2::new(c[i + 1].0, c[i + 1].1),
            fill,
        );
    }
}

/// Convert a normalized state physics shape into a renderable local shape.
pub(super) fn draw_game(app: &App, w: f32, h: f32, mx: f32, my: f32) {
    let game_ref = app.game.as_ref();
    let net_ref = game_ref.and_then(|g| g.net.as_ref());
    let Some(net) = net_ref else {
        draw_background(w, h);
        return;
    };
    let Some(game) = game_ref else {
        draw_background(w, h);
        return;
    };
    draw_background(w, h);
    let (fx, fy, fw, fh) = game_frame_rect(w, h);
    let session = &net.m.session;
    let tea = net.m.teams_enabled;
    draw_session_scene(app, session, tea, fx, fy, fw, fh);
    draw_rectangle_lines(fx, fy, fw, fh, 1.5, PANEL_BORDER);
    let _ = (mx, my);

    // Bottom bar: local player's heavy charge and special stamina.
    let (bx, by, bw, bh) = match_footer_rect(w, h);
    draw_rectangle(bx, by, bw, bh, PANEL);
    draw_line(bx, by, bx + bw, by, 1.0, PANEL_BORDER);
    let local_stamina = net
        .m
        .lobby_to_session
        .get(&net.m.local_id)
        .and_then(|&si| session.players.get(si))
        .map(|p| p.stamina.clamp(0.0, 1000.0))
        .unwrap_or(1000.0);
    // Only one resource changes in any given mode: heavy's charge in
    // Classic/VTOL, or the special's stamina in Grapple/Arrows. Show just
    // that meter across the full footer width.
    let meter = match session.mode {
        GameMode::Classic | GameMode::Vtol => Some(("Heavy", local_stamina, 1000.0)),
        GameMode::Grapple | GameMode::Arrows | GameMode::DeathArrows => {
            Some(("Special", (local_stamina - 500.0).clamp(0.0, 500.0), 500.0))
        }
        GameMode::Simple | GameMode::Football => None,
    };
    if let Some((label, val, max)) = meter {
        let inner_x = bx + 12.0;
        let inner_w = (bw - 24.0).max(0.0);
        draw_meter(app, label, val, max, inner_x, by, inner_w, bh);
    }

    // Chat panel on the right side of the game viewport.
    super::lobby::draw_chat_panel(app, game, match_chat_rect(w, h));

    // Top bar: map credit (left), stats toggle (center), leave (right).
    // Buttons fill the full bar height so there is no padding above/below.
    draw_rectangle(0.0, 0.0, w, GAME_BAR_H, PANEL);
    draw_line(0.0, GAME_BAR_H, w, GAME_BAR_H, 1.0, PANEL_BORDER);
    let credit = if session.map_author.is_empty() {
        session.map_name.clone()
    } else {
        format!("{} — {}", session.map_name, session.map_author)
    };
    draw_ui_text(
        &app.font,
        &truncate(&credit, 40),
        14.0,
        26.0,
        16.0,
        HUD_TEXT,
    );
    let (stx, sty, stw, sth) = stats_btn_rect(w);
    draw_btn(app, "Stats", stx, sty, stw, sth, 16.0, app.stats_open, true);
    let (lx, ly, lw, lh) = leave_btn_rect(w);
    draw_btn(app, "Leave game", lx, ly, lw, lh, 16.0, false, true);

    // HUD (anchored to the game viewport).
    let frame_cx = fx + fw * 0.5;
    if let Some(ev) = session.events.last() {
        draw_centered(&app.font, ev, frame_cx, fy + 32.0, 18.0, ACCENT);
    }
    if !game.p2p_info.is_empty() {
        draw_ui_text(
            &app.font,
            &game.p2p_info,
            fx + 18.0,
            fy + 18.0,
            14.0,
            ACCENT,
        );
    }
    if app.stats_open {
        draw_stats_panel(app, session, fx, fy, fw);
    }
    if net.m.fte >= 0 {
        draw_finish_overlay(app, &net.m, session, fx, fy, fw, fh);
    } else if net.m.ftu >= 0 {
        draw_match_countdown(app, net.m.ftu, fx, fy, fw, fh);
    }

    if let Some(team) = session.winner {
        draw_rectangle(
            fx,
            fy + fh * 0.5 - 74.0,
            fw,
            148.0,
            Color::new(0.02, 0.03, 0.05, 0.82),
        );
        draw_centered(
            &app.font,
            &format!("{} WINS!", team_name(team)),
            frame_cx,
            fy + fh * 0.5,
            56.0,
            world_color(team_color(team)),
        );
        draw_centered(
            &app.font,
            "Match over",
            frame_cx,
            fy + fh * 0.5 + 42.0,
            22.0,
            HUD_TEXT,
        );
    }
}

/// 3-2-1 countdown shown while the unfreeze timer (`ftu`) is running.
fn draw_match_countdown(app: &App, ftu: i64, fx: f32, fy: f32, fw: f32, fh: f32) {
    let n = ((ftu + 29) / 30).clamp(1, 3);
    let cx = fx + fw * 0.5;
    let cy = fy + fh * 0.5;
    draw_rectangle(fx, fy, fw, fh, Color::new(0.02, 0.03, 0.05, 0.55));
    draw_centered(&app.font, &n.to_string(), cx, cy + 34.0, 96.0, HUD_TEXT);
}

/// Round-result banner shown while the finish timer (`fte`) is running: the
/// round winner (team or player) and the current scores.
fn draw_finish_overlay(
    app: &App,
    m: &NetMatch,
    session: &Session,
    fx: f32,
    fy: f32,
    fw: f32,
    fh: f32,
) {
    let cx = fx + fw * 0.5;
    let cy = fy + fh * 0.5;
    draw_rectangle(fx, fy, fw, fh, Color::new(0.02, 0.03, 0.05, 0.72));
    let lscr = m.lscr;
    let (title, color) = if lscr < 0 {
        ("DRAW".to_string(), HUD_TEXT)
    } else if m.teams_enabled && (2..=5).contains(&lscr) {
        let internal = ref_team_to_internal(lscr as u32);
        (
            format!("{} WINS!", team_name(internal)),
            world_color(team_color(internal)),
        )
    } else {
        let name = m
            .metas
            .get(lscr as usize)
            .and_then(|x| x.as_ref())
            .map(|x| x.user_name.clone())
            .unwrap_or_else(|| format!("Player {}", lscr));
        (format!("{} WINS!", name), HUD_TEXT)
    };
    // (label, score, most-recent-scorer, color)
    let mut entries: Vec<(String, u32, bool, Color)> = if m.teams_enabled {
        (0..4usize)
            .map(|i| {
                let recent = (2..=5).contains(&lscr) && ref_team_to_internal(lscr as u32) == i;
                (
                    team_name(i).to_string(),
                    session.scores[i],
                    recent,
                    world_color(team_color(i)),
                )
            })
            .collect()
    } else {
        m.metas
            .iter()
            .enumerate()
            .filter_map(|(id, meta)| {
                let meta = meta.as_ref()?;
                if !m.present.get(id).copied().unwrap_or(true) {
                    return None;
                }
                Some((
                    meta.user_name.clone(),
                    m.score_for(id),
                    lscr == id as i64,
                    HUD_TEXT,
                ))
            })
            .collect()
    };
    entries.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
    let line_h = 36.0;
    let block_h = 48.0 + entries.len() as f32 * line_h;
    let top = cy - block_h * 0.5;
    draw_centered(&app.font, &title, cx, top + 40.0, 40.0, color);
    let mut y = top + 40.0 + line_h;
    for (label, score, _recent, col) in &entries {
        draw_centered(
            &app.font,
            &format!("{} {}", label, score),
            cx,
            y,
            22.0,
            *col,
        );
        y += line_h;
    }
}

/// Draw a labelled progress meter with a `value/max` readout.
fn draw_meter(app: &App, label: &str, value: f64, max: f64, x: f32, y: f32, w: f32, h: f32) {
    let baseline = y + h * 0.5 + 5.0;
    draw_ui_text(&app.font, label, x, baseline, 14.0, HUD_TEXT);
    let frac_text = if max > 0.0 {
        format!("{:.0}/{:.0}", value.round(), max)
    } else {
        "—".to_string()
    };
    let frac_w = text_size(&app.font, &frac_text, 13.0).width;
    draw_ui_text(
        &app.font,
        &frac_text,
        x + w - frac_w,
        baseline,
        13.0,
        HUD_TEXT,
    );
    let label_w = 62.0;
    let bar_x = x + label_w;
    let bar_w = (w - label_w - frac_w - 10.0).max(10.0);
    let bar_h = 12.0;
    let bar_y = y + (h - bar_h) * 0.5;
    draw_rectangle(
        bar_x,
        bar_y,
        bar_w,
        bar_h,
        Color::new(0.06, 0.08, 0.11, 1.0),
    );
    draw_rectangle_lines(bar_x, bar_y, bar_w, bar_h, 1.0, PANEL_BORDER);
    if max > 0.0 {
        let frac = (value / max).clamp(0.0, 1.0) as f32;
        draw_rectangle(
            bar_x + 1.0,
            bar_y + 1.0,
            (bar_w - 2.0) * frac,
            bar_h - 2.0,
            ACCENT,
        );
    }
}

pub(super) fn ping_color(ms: u32) -> Color {
    if ms <= 100 {
        world_color(0x3fb950)
    } else if ms <= 200 {
        world_color(0xe3b341)
    } else {
        world_color(0xe5484d)
    }
}

pub(super) struct StatsRow {
    indent: f32,
    left: String,
    ping: Option<(String, Color)>,
    right: Option<String>,
}

/// Stats overlay: rounds to win at the top, then either team scores with
/// player pings, or per-player ping and score in FFA.
pub(super) fn draw_stats_panel(
    app: &App,
    session: &Session,
    frame_x: f32,
    frame_y: f32,
    frame_w: f32,
) {
    let net = app.game.as_ref().and_then(|g| g.net.as_ref());
    let tea = net.map(|n| n.m.teams_enabled).unwrap_or(false);
    let rounds = net
        .map(|n| n.m.rounds_to_win)
        .unwrap_or(session.rounds_to_win);
    let ping_for = |si: usize| -> Option<u32> {
        let g = app.game.as_ref()?;
        if let Some(id) = net.and_then(|n| n.m.session_to_lobby.get(si).copied()) {
            if let Some(Some(p)) = g.players.get(id) {
                return Some(p.ping);
            }
        }
        let name = session
            .players
            .get(si)
            .map(|p| p.name.as_str())
            .unwrap_or("");
        g.players
            .iter()
            .flatten()
            .find(|p| p.user_name == name)
            .map(|p| p.ping)
    };
    let mut rows: Vec<StatsRow> = Vec::new();
    if tea {
        for internal in 0..4usize {
            let idxs: Vec<usize> = session
                .players
                .iter()
                .enumerate()
                .filter(|(_, p)| p.alive && p.team == internal)
                .map(|(i, _)| i)
                .collect();
            let score = session.scores[internal];
            if idxs.is_empty() && score == 0 {
                continue;
            }
            rows.push(StatsRow {
                indent: 0.0,
                left: team_name(internal).to_string(),
                ping: None,
                right: Some(score.to_string()),
            });
            for si in idxs {
                let p = &session.players[si];
                let ping = ping_for(si);
                rows.push(StatsRow {
                    indent: 16.0,
                    left: p.name.clone(),
                    ping: ping.map(|ms| (format!("({})", ms), ping_color(ms))),
                    right: None,
                });
            }
        }
    } else {
        for si in 0..session.players.len() {
            let p = &session.players[si];
            if !p.alive {
                continue;
            }
            let ping = ping_for(si);
            let score = net
                .and_then(|n| n.m.session_to_lobby.get(si).map(|&id| n.m.score_for(id)))
                .unwrap_or(0);
            rows.push(StatsRow {
                indent: 0.0,
                left: p.name.clone(),
                ping: ping.map(|ms| (format!("({})", ms), ping_color(ms))),
                right: Some(score.to_string()),
            });
        }
    }

    let pw = 360.0f32;
    let row_h = 24.0f32;
    let rounds_h = 30.0f32;
    let ph = 8.0 + rounds_h + 8.0 + rows.len() as f32 * row_h + 8.0;
    let px = frame_x + frame_w * 0.5 - pw * 0.5;
    let py = frame_y;
    draw_rectangle(px, py, pw, ph, Color::new(0.06, 0.07, 0.10, 0.97));
    draw_rectangle_lines(px, py, pw, ph, 1.5, PANEL_BORDER);
    let ry0 = py + 8.0 + 20.0;
    draw_ui_text(&app.font, "rounds to win", px + 12.0, ry0, 16.0, HUD_DIM);
    let rtext = rounds.to_string();
    let dims = text_size(&app.font, &rtext, 16.0);
    draw_ui_text(
        &app.font,
        &rtext,
        px + pw - 12.0 - dims.width,
        ry0,
        16.0,
        HUD_TEXT,
    );
    let sep_y = py + 8.0 + rounds_h;
    draw_line(px + 8.0, sep_y, px + pw - 8.0, sep_y, 1.0, PANEL_BORDER);
    let mut ry = py + 8.0 + rounds_h + 8.0 + 16.0;
    for r in &rows {
        draw_ui_text(
            &app.font,
            &truncate(&r.left, 20),
            px + 12.0 + r.indent,
            ry,
            16.0,
            HUD_TEXT,
        );
        if let Some((ptxt, col)) = &r.ping {
            draw_ui_text(&app.font, ptxt, px + 150.0 + r.indent, ry, 16.0, *col);
        }
        if let Some(sc) = &r.right {
            let dims = text_size(&app.font, sc, 16.0);
            draw_ui_text(
                &app.font,
                sc,
                px + pw - 12.0 - dims.width,
                ry,
                16.0,
                HUD_TEXT,
            );
        }
        ry += row_h;
    }
}
