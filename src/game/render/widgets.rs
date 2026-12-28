use super::app::*;
use super::*;

// ---------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------

pub(super) fn text_size(font: &Option<Font>, text: &str, size: f32) -> TextDimensions {
    measure_text(text, font.as_ref(), size as u16, 1.0)
}

pub(super) fn draw_ui_text(
    font: &Option<Font>,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    color: Color,
) {
    draw_text_ex(
        text,
        x,
        y,
        TextParams {
            font: font.as_ref(),
            font_size: size as u16,
            font_scale: 1.0,
            font_scale_aspect: 1.0,
            rotation: 0.0,
            color,
        },
    );
}

pub(super) fn draw_centered(
    font: &Option<Font>,
    text: &str,
    center_x: f32,
    y: f32,
    size: f32,
    color: Color,
) {
    let dims = text_size(font, text, size);
    draw_ui_text(font, text, center_x - dims.width * 0.5, y, size, color);
}

/// Centered text with a 1px outline drawn behind it.
pub(super) fn draw_centered_outlined(
    font: &Option<Font>,
    text: &str,
    center_x: f32,
    y: f32,
    size: f32,
    color: Color,
    outline: Color,
) {
    let dims = text_size(font, text, size);
    let x = center_x - dims.width * 0.5;
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        draw_ui_text(font, text, x + dx, y + dy, size, outline);
    }
    draw_ui_text(font, text, x, y, size, color);
}

/// True when the mouse cursor is inside the rectangle `(x, y, w, h)`.
pub(super) fn hit_rect(x: f32, y: f32, w: f32, h: f32) -> bool {
    let (mx, my) = mouse_position();
    mx >= x && mx <= x + w && my >= y && my <= y + h
}

/// True when the left mouse button was pressed inside `(x, y, w, h)`.
pub(super) fn clicked_rect(x: f32, y: f32, w: f32, h: f32) -> bool {
    hit_rect(x, y, w, h) && is_mouse_button_pressed(MouseButton::Left)
}

/// Draw a clickable mouse button. `active` highlights the current choice,
/// `enabled == false` renders it greyed out.
pub(super) fn draw_btn(
    app: &App,
    label: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    size: f32,
    active: bool,
    enabled: bool,
) {
    draw_btn_alpha(app, label, x, y, w, h, size, active, enabled, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_btn_alpha(
    app: &App,
    label: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    size: f32,
    active: bool,
    enabled: bool,
    alpha: f32,
) {
    let fade = |c: Color| Color::new(c.r, c.g, c.b, c.a * alpha);
    let hover = enabled && hit_rect(x, y, w, h);
    let bg = if !enabled {
        Color::new(0.06, 0.07, 0.09, 0.9)
    } else if active {
        SELECT_BG
    } else if hover {
        Color::new(0.12, 0.17, 0.24, 0.98)
    } else {
        PANEL
    };
    draw_rectangle(x, y, w, h, fade(bg));
    draw_rectangle_lines(
        x,
        y,
        w,
        h,
        if active || hover { 2.0 } else { 1.2 },
        fade(if !enabled {
            Color::new(0.16, 0.19, 0.24, 0.7)
        } else if active {
            ACCENT
        } else if hover {
            Color::new(0.45, 0.58, 0.78, 0.95)
        } else {
            PANEL_BORDER
        }),
    );
    let col = if !enabled {
        Color::new(0.42, 0.46, 0.52, 0.9)
    } else if active {
        HUD_TEXT
    } else {
        HUD_DIM
    };
    draw_centered(
        &app.font,
        label,
        x + w * 0.5,
        y + h * 0.5 + size * 0.34,
        size,
        fade(col),
    );
}

/// Horizontal button centered on `cx`.
pub(super) fn world_color(c: u32) -> Color {
    Color::from_rgba(
        (c >> 16) as u8,
        ((c >> 8) & 0xff) as u8,
        (c & 0xff) as u8,
        255,
    )
}

// ---------------------------------------------------------------------------
// Camera
// ---------------------------------------------------------------------------

/// Reference game viewport aspect ratio (730 × 500 map canvas).
pub(super) const GAME_ASPECT: f32 = 1.46;

pub(super) struct View {
    pub(super) cx: f32,
    pub(super) cy: f32,
    pub(super) scale: f32,
    /// Game viewport rectangle inside the window (pillarboxed/letterboxed to
    /// the reference 1.46 aspect).
    pub(super) vx: f32,
    pub(super) vy: f32,
    pub(super) vw: f32,
    pub(super) vh: f32,
}

impl View {
    /// Match the reference renderer: the map canvas fills a fixed 1.46-aspect
    /// viewport fitted and centered in the given window rect.
    pub(super) fn for_bounds(bounds: (V2, V2), w: f32, h: f32) -> Self {
        Self::for_bounds_in_rect(bounds, 0.0, 0.0, w, h)
    }

    pub(super) fn for_bounds_in_rect(bounds: (V2, V2), x: f32, y: f32, w: f32, h: f32) -> Self {
        let (min, max) = bounds;
        let span_x = (max.x - min.x).max(1.0);
        let (vw, vh) = if w / h > GAME_ASPECT {
            (h * GAME_ASPECT, h)
        } else {
            (w, w / GAME_ASPECT)
        };
        let vx = x + (w - vw) * 0.5;
        let vy = y + (h - vh) * 0.5;
        let scale = (vw as f64 / span_x).max(0.2) as f32;
        Self {
            cx: ((min.x + max.x) * 0.5) as f32,
            cy: ((min.y + max.y) * 0.5) as f32,
            scale,
            vx,
            vy,
            vw,
            vh,
        }
    }

    pub(super) fn for_session_in_rect(session: &Session, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self::for_bounds_in_rect(session.bounds, x, y, w, h)
    }
    pub(super) fn to_screen(&self, p: V2) -> (f32, f32) {
        (
            ((p.x - self.cx as f64) * self.scale as f64 + (self.vx + self.vw * 0.5) as f64) as f32,
            ((p.y - self.cy as f64) * self.scale as f64 + (self.vy + self.vh * 0.5) as f64) as f32,
        )
    }
}

pub(super) fn draw_background(w: f32, h: f32) {
    draw_rectangle(0.0, 0.0, w, h, BG);
    // Subtle diagonal accents.
    let c1 = Color::new(0.10, 0.16, 0.26, 0.35);
    let c2 = Color::new(0.22, 0.12, 0.18, 0.30);
    draw_triangle(
        Vec2::new(0.0, 0.0),
        Vec2::new(w * 0.45, 0.0),
        Vec2::new(0.0, h * 0.55),
        c1,
    );
    draw_triangle(
        Vec2::new(w, h),
        Vec2::new(w * 0.55, h),
        Vec2::new(w, h * 0.5),
        c2,
    );
}

pub(super) fn draw_app_background(app: &App, w: f32, h: f32) {
    if let Some(sim) = &app.replay_sim {
        draw_replay_scene(app, sim, w, h);
    } else {
        draw_background(w, h);
    }
}
// ---------------------------------------------------------------------------
// bonk2.io account, skins and rooms UI
// ---------------------------------------------------------------------------

pub(super) fn draw_field(
    app: &App,
    label: &str,
    value: &str,
    cx: f32,
    y: f32,
    selected: bool,
    password: bool,
    label_w: f32,
    input_w: f32,
) {
    let total = label_w + 16.0 + input_w;
    let start = cx - total * 0.5;
    // Side label + 16px gap + input box.
    draw_ui_text(&app.font, label, start, y + 6.0, 16.0, HUD_DIM);
    let (x, top, box_w, box_h) = (start + label_w + 16.0, y - 18.0, input_w, 36.0);
    draw_rectangle(
        x,
        top,
        box_w,
        box_h,
        if selected { SELECT_BG } else { PANEL },
    );
    draw_rectangle_lines(
        x,
        top,
        box_w,
        box_h,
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
        top + box_h * 0.5 + 19.0 * 0.34,
        19.0,
        if selected || !value.is_empty() {
            HUD_TEXT
        } else {
            HUD_DIM
        },
    );
}

pub(super) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Mandatory sign-in screen shown before the main menu. First choose guest,
/// login or register, then fill in that mode's form.
pub(super) fn draw_inline_field(
    app: &App,
    label: &str,
    value: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    focused: bool,
    password: bool,
) {
    draw_rectangle(x, y, w, h, if focused { SELECT_BG } else { PANEL });
    draw_rectangle_lines(
        x,
        y,
        w,
        h,
        if focused { 2.0 } else { 1.2 },
        if focused { ACCENT } else { PANEL_BORDER },
    );
    let mut shown = if password {
        "\u{00b7}".repeat(value.chars().count())
    } else {
        value.to_string()
    };
    if focused {
        shown.push('_');
    }
    let txt = if shown.is_empty() {
        label.to_string()
    } else {
        shown
    };
    let col = if focused || !value.is_empty() {
        HUD_TEXT
    } else {
        HUD_DIM
    };
    // When the value is wider than the field, drop leading characters so the
    // tail (and the cursor) stays visible.
    let avail = (w - 20.0).max(0.0);
    let display = if text_size(&app.font, &txt, 15.0).width > avail {
        let chars: Vec<char> = txt.chars().collect();
        let mut start = 0usize;
        while start < chars.len() {
            let cand: String = chars[start..].iter().collect();
            if text_size(&app.font, &cand, 15.0).width <= avail {
                break;
            }
            start += 1;
        }
        chars[start.min(chars.len())..].iter().collect::<String>()
    } else {
        txt.clone()
    };
    draw_ui_text(&app.font, &display, x + 10.0, y + h * 0.5 + 5.0, 15.0, col);
}
