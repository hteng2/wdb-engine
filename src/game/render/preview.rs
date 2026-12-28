use super::*;

pub(super) fn clip_poly_edge(
    pts: Vec<Vec2>,
    inside: impl Fn(Vec2) -> bool,
    intersect: impl Fn(Vec2, Vec2) -> Vec2,
) -> Vec<Vec2> {
    if pts.is_empty() {
        return pts;
    }
    let mut out = Vec::with_capacity(pts.len() + 4);
    let mut prev = *pts.last().unwrap();
    let mut prev_in = inside(prev);
    for &cur in &pts {
        let cur_in = inside(cur);
        if cur_in {
            if !prev_in {
                out.push(intersect(prev, cur));
            }
            out.push(cur);
        } else if prev_in {
            out.push(intersect(prev, cur));
        }
        prev = cur;
        prev_in = cur_in;
    }
    out
}

pub(super) fn clip_poly_rect(pts: &[Vec2], x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
    if pts.len() < 3 {
        return Vec::new();
    }
    let at_x = |a: Vec2, b: Vec2, xe: f32| -> Vec2 {
        let dx = b.x - a.x;
        if dx.abs() < 1e-9 {
            b
        } else {
            let t = (xe - a.x) / dx;
            Vec2::new(xe, a.y + (b.y - a.y) * t)
        }
    };
    let at_y = |a: Vec2, b: Vec2, ye: f32| -> Vec2 {
        let dy = b.y - a.y;
        if dy.abs() < 1e-9 {
            b
        } else {
            let t = (ye - a.y) / dy;
            Vec2::new(a.x + (b.x - a.x) * t, ye)
        }
    };
    let mut out = pts.to_vec();
    out = clip_poly_edge(out, |p| p.x >= x0, |a, b| at_x(a, b, x0));
    out = clip_poly_edge(out, |p| p.x <= x1, |a, b| at_x(a, b, x1));
    out = clip_poly_edge(out, |p| p.y >= y0, |a, b| at_y(a, b, y0));
    out = clip_poly_edge(out, |p| p.y <= y1, |a, b| at_y(a, b, y1));
    out
}

pub(super) fn draw_poly_fan(pts: &[Vec2], color: Color) {
    if pts.len() < 3 {
        return;
    }
    for i in 1..pts.len() - 1 {
        draw_triangle(pts[0], pts[i], pts[i + 1], color);
    }
}

pub(super) fn circle_poly(c: Vec2, rr: f32, seg: usize) -> Vec<Vec2> {
    let mut pts = Vec::with_capacity(seg);
    for i in 0..seg {
        let a = i as f32 / seg as f32 * std::f32::consts::TAU;
        pts.push(Vec2::new(c.x + rr * a.cos(), c.y + rr * a.sin()));
    }
    pts
}

pub(super) fn draw_disc_clipped(
    c: Vec2,
    rr: f32,
    color: Color,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) {
    if rr <= 0.0 || c.x + rr < x0 || c.x - rr > x1 || c.y + rr < y0 || c.y - rr > y1 {
        return;
    }
    if c.x - rr >= x0 && c.x + rr <= x1 && c.y - rr >= y0 && c.y + rr <= y1 {
        draw_circle(c.x, c.y, rr.max(0.5), color);
    } else {
        let seg = ((rr * 1.5) as usize).clamp(24, 160);
        let pts = circle_poly(c, rr, seg);
        let clipped = clip_poly_rect(&pts, x0, y0, x1, y1);
        draw_poly_fan(&clipped, color);
    }
}

/// Draw a map thumbnail fitted into `rect`, clipped to the visible 730x500
/// map canvas (shapes outside that canvas are cut off).
pub(super) fn draw_preview(pv: &MapPreview, rect: (f32, f32, f32, f32)) {
    let (pvx, pvy, pvw, pvh) = rect;
    draw_rectangle(pvx, pvy, pvw, pvh, Color::new(0.03, 0.04, 0.06, 1.0));
    draw_rectangle_lines(pvx, pvy, pvw, pvh, 1.0, PANEL_BORDER);
    let span_x = (pv.max.x - pv.min.x).max(1e-6);
    let span_y = (pv.max.y - pv.min.y).max(1e-6);
    let scale = ((pvw as f64) / span_x).min((pvh as f64) / span_y);
    let ccx = (pv.min.x + pv.max.x) * 0.5;
    let ccy = (pv.min.y + pv.max.y) * 0.5;
    let cx = pvx as f64 + pvw as f64 * 0.5;
    let cy = pvy as f64 + pvh as f64 * 0.5;
    // Clip to the visible 730x500 canvas itself (which is letterboxed inside
    // `rect` when the aspect ratios differ), not merely the outer rectangle.
    let canvas_w = span_x * scale;
    let canvas_h = span_y * scale;
    let x0 = (cx - canvas_w * 0.5) as f32;
    let x1 = (cx + canvas_w * 0.5) as f32;
    let y0 = (cy - canvas_h * 0.5) as f32;
    let y1 = (cy + canvas_h * 0.5) as f32;
    let to_scr = |p: V2| -> Vec2 {
        Vec2::new(
            (cx + (p.x - ccx) * scale) as f32,
            (cy + (p.y - ccy) * scale) as f32,
        )
    };
    for item in &pv.items {
        match item {
            PreviewItem::Circle { pos, r, color } => {
                let c = to_scr(*pos);
                let rr = (*r * scale) as f32;
                draw_disc_clipped(c, rr, *color, x0, y0, x1, y1);
            }
            PreviewItem::Poly { pts, color } => {
                if pts.len() < 3 {
                    continue;
                }
                let sp: Vec<Vec2> = pts.iter().map(|p| to_scr(*p)).collect();
                let clipped = clip_poly_rect(&sp, x0, y0, x1, y1);
                draw_poly_fan(&clipped, *color);
            }
            PreviewItem::Spawn { pos, r, colors } => {
                if colors.is_empty() {
                    continue;
                }
                let c = to_scr(*pos);
                let rr = (*r * scale) as f32;
                if rr <= 0.0 || c.x + rr < x0 || c.x - rr > x1 || c.y + rr < y0 || c.y - rr > y1 {
                    continue;
                }
                draw_disc_clipped(c, rr, colors[0], x0, y0, x1, y1);
                if colors.len() == 1 {
                    continue;
                }
                // Multiple teams can use this spawn: diagonal alternating
                // stripes, clipped to the disc and the visible canvas.
                let seg = ((rr * 3.0) as usize).clamp(16, 96);
                let disc = circle_poly(c, rr, seg);
                let n = Vec2::new(
                    std::f32::consts::FRAC_1_SQRT_2,
                    std::f32::consts::FRAC_1_SQRT_2,
                );
                let dot = |p: Vec2| -> f32 { (p.x - c.x) * n.x + (p.y - c.y) * n.y };
                let at_s = |a: Vec2, b: Vec2, s: f32| -> Vec2 {
                    let da = dot(a);
                    let db = dot(b);
                    let denom = db - da;
                    if denom.abs() < 1e-9 {
                        b
                    } else {
                        let t = (s - da) / denom;
                        Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
                    }
                };
                let band_w = (rr * 0.55).max(1.6);
                let total = 2.0 * rr;
                let bands = ((total / band_w).ceil() as usize).max(1);
                let real_w = total / bands as f32;
                for k in 1..bands {
                    if k % colors.len() == 0 {
                        continue;
                    }
                    let s0 = -rr + k as f32 * real_w;
                    let s1 = s0 + real_w + 0.15;
                    let mut band =
                        clip_poly_edge(disc.clone(), |p| dot(p) >= s0, |a, b| at_s(a, b, s0));
                    band = clip_poly_edge(band, |p| dot(p) <= s1, |a, b| at_s(a, b, s1));
                    if band.len() < 3 {
                        continue;
                    }
                    let band = clip_poly_rect(&band, x0, y0, x1, y1);
                    draw_poly_fan(&band, colors[k % colors.len()]);
                }
            }
        }
    }
}

pub(super) fn draw_map_preview(app: &App, rect: (f32, f32, f32, f32)) {
    let (pvx, pvy, pvw, pvh) = rect;
    if let Some(pv) = &app.map_preview {
        draw_preview(pv, rect);
    } else {
        draw_rectangle(pvx, pvy, pvw, pvh, Color::new(0.03, 0.04, 0.06, 1.0));
        draw_rectangle_lines(pvx, pvy, pvw, pvh, 1.0, PANEL_BORDER);
        draw_centered(
            &app.font,
            "No map selected",
            pvx + pvw * 0.5,
            pvy + pvh * 0.5,
            14.0,
            HUD_DIM,
        );
    }
}
