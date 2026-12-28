use super::game_view::*;
use super::*;
use crate::game::netmatch::ref_team_to_internal;

pub(super) fn replay_shape(
    sh: &serde_json::Value,
    ss: &HashMap<usize, f64>,
    si: usize,
) -> Option<LocalShape> {
    let ty = sh.get("type").and_then(serde_json::Value::as_str)?;
    let c_arr = sh.get("c").and_then(serde_json::Value::as_array);
    let c = V2::new(
        c_arr
            .and_then(|a| a.first())
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0),
        c_arr
            .and_then(|a| a.get(1))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0),
    );
    let sk = sh
        .get("sk")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    match ty {
        "bx" => {
            let mut w = sh
                .get("w")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            if sk {
                if let Some(v) = ss.get(&si) {
                    w = *v;
                }
            }
            Some(LocalShape::new_box(
                c,
                V2::new(
                    w / 2.0,
                    sh.get("h")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0)
                        / 2.0,
                ),
                sh.get("a")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
            ))
        }
        "ci" => {
            let mut r = sh
                .get("r")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            if sk {
                if let Some(v) = ss.get(&si) {
                    r = *v;
                }
            }
            Some(LocalShape::Circle { c, r })
        }
        "po" => {
            let mut pts: Vec<V2> = sh
                .get("v")
                .and_then(serde_json::Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_array())
                        .map(|p| {
                            V2::new(
                                p.first().and_then(serde_json::Value::as_f64).unwrap_or(0.0),
                                p.get(1).and_then(serde_json::Value::as_f64).unwrap_or(0.0),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            if pts.len() >= 3 {
                pts = convex_hull(&pts);
                Some(LocalShape::new_poly(pts))
            } else {
                Some(LocalShape::Circle {
                    c: V2::default(),
                    r: 2.0,
                })
            }
        }
        _ => None,
    }
}

/// Draw a replay straight from its GameState. The state's physics is already in
/// normalized world units (canvas `0..730/ppm`, `0..500/ppm`), so it must not
/// be passed through the raw-map `build_physics` transform.
pub(super) fn draw_replay_scene(app: &App, sim: &ReplaySim, w: f32, h: f32) {
    let state = &sim.state;
    let ph = state.get("physics");
    let ppm = ph
        .and_then(|p| p.get("ppm"))
        .and_then(serde_json::Value::as_f64)
        .filter(|p| (2.0..=300.0).contains(p))
        .unwrap_or(15.0);
    let bounds = (V2::new(0.0, 0.0), V2::new(730.0 / ppm, 500.0 / ppm));
    let view = View::for_bounds(bounds, w, h);
    draw_map_background(&view, ppm, 0.0, 0.0, w, h);

    // Grid.
    let grid = Color::new(1.0, 1.0, 1.0, 0.025);
    let step = 2.0f64;
    let mut x = (bounds.0.x / step).floor() * step;
    while x <= bounds.1.x {
        let (sx, _) = view.to_screen(V2::new(x, 0.0));
        draw_line(sx, view.vy, sx, view.vy + view.vh, 1.0, grid);
        x += step;
    }
    let mut y = (bounds.0.y / step).floor() * step;
    while y <= bounds.1.y {
        let (_, sy) = view.to_screen(V2::new(0.0, y));
        draw_line(view.vx, sy, view.vx + view.vw, sy, 1.0, grid);
        y += step;
    }

    let shapes_in = ph
        .and_then(|p| p.get("shapes"))
        .and_then(serde_json::Value::as_array);
    let fixtures_in = ph
        .and_then(|p| p.get("fixtures"))
        .and_then(serde_json::Value::as_array);
    let bodies: &[serde_json::Value] = ph
        .and_then(|p| p.get("bodies"))
        .and_then(serde_json::Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let mut ss: HashMap<usize, f64> = HashMap::new();
    if let Some(arr) = ph
        .and_then(|p| p.get("ss"))
        .and_then(serde_json::Value::as_array)
    {
        for v in arr {
            if let Some(pair) = v.as_array() {
                if let (Some(si), Some(val)) = (
                    pair.first().and_then(serde_json::Value::as_u64),
                    pair.get(1).and_then(serde_json::Value::as_f64),
                ) {
                    ss.insert(si as usize, val);
                }
            }
        }
    }
    let shapes: Vec<Option<LocalShape>> = shapes_in
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(si, sh)| replay_shape(sh, &ss, si))
                .collect()
        })
        .unwrap_or_default();

    // Bodies / fixtures in reference layer order (`physics.bro` reversed).
    let mut order: Vec<usize> = Vec::new();
    if let Some(bro) = ph
        .and_then(|p| p.get("bro"))
        .and_then(serde_json::Value::as_array)
    {
        for v in bro.iter().rev() {
            if let Some(i) = v.as_i64() {
                if i >= 0 && (i as usize) < bodies.len() && !order.contains(&(i as usize)) {
                    order.push(i as usize);
                }
            }
        }
    }
    for i in 0..bodies.len() {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    for bi in order {
        let Some(b) = bodies[bi].as_object() else {
            continue;
        };
        let p_arr = b.get("p").and_then(serde_json::Value::as_array);
        let pos = V2::new(
            p_arr
                .and_then(|a| a.first())
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
            p_arr
                .and_then(|a| a.get(1))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
        );
        let angle = b
            .get("a")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let Some(fxs) = b.get("fx").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for fxv in fxs {
            let Some(fxi) = fxv.as_i64() else {
                continue;
            };
            if fxi < 0 {
                continue;
            }
            let Some(fx) = fixtures_in.and_then(|a| a.get(fxi as usize)) else {
                continue;
            };
            let Some(shi) = fx.get("sh").and_then(serde_json::Value::as_i64) else {
                continue;
            };
            if shi < 0 {
                continue;
            }
            let Some(Some(shape)) = shapes.get(shi as usize) else {
                continue;
            };
            let fill = world_color(
                fx.get("f")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0xcccccc) as u32,
            );
            match shape {
                LocalShape::Circle { c, r } => {
                    let wc = pos + c.rotated(angle);
                    let (sx, sy) = view.to_screen(wc);
                    let rr = (*r as f32 * view.scale).max(1.0);
                    draw_circle(sx, sy, rr, fill);
                }
                LocalShape::Box { .. } | LocalShape::Poly { .. } => {
                    let pts = world_poly(shape, pos, angle);
                    if !pts.is_empty() {
                        draw_quad_world(&pts, &view, fill);
                    }
                }
            }
        }
    }

    let mode = sim
        .game_settings
        .get("mo")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("b");
    let tea = sim
        .game_settings
        .get("tea")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let disc_pos = |d: &serde_json::Value| -> V2 {
        V2::new(
            d.get("x")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
            d.get("y")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
        )
    };
    let body_anchor = |bi: usize| -> Option<V2> {
        let b = bodies.get(bi)?.as_object()?;
        let p = b.get("p")?.as_array()?;
        Some(V2::new(
            p.first().and_then(serde_json::Value::as_f64)?,
            p.get(1).and_then(serde_json::Value::as_f64)?,
        ))
    };
    let body_angle = |bi: usize| -> f64 {
        bodies
            .get(bi)
            .and_then(|b| b.get("a"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0)
    };

    let discs = state
        .get("discs")
        .and_then(serde_json::Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[]);

    // Grapple ropes.
    for d in discs.iter().filter(|d| d.is_object()) {
        let Some(sw) = d.get("swing").filter(|v| v.is_object()) else {
            continue;
        };
        let Some(bi) = sw
            .get("b")
            .and_then(serde_json::Value::as_i64)
            .filter(|b| *b >= 0)
        else {
            continue;
        };
        let Some(bpos) = body_anchor(bi as usize) else {
            continue;
        };
        let lp = sw.get("p").and_then(serde_json::Value::as_array);
        let local = V2::new(
            lp.and_then(|a| a.first())
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
            lp.and_then(|a| a.get(1))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
        );
        let anchor = bpos + local.rotated(body_angle(bi as usize));
        let (x1, y1) = view.to_screen(disc_pos(d));
        let (x2, y2) = view.to_screen(anchor);
        draw_line(x1, y1, x2, y2, 2.5, Color::new(0.0, 0.0, 0.0, 0.5));
        draw_line(x1, y1, x2, y2, 1.0, Color::new(1.0, 1.0, 1.0, 0.5));
    }

    // Discs.
    for (i, d) in discs.iter().enumerate() {
        if !d.is_object() {
            continue;
        }
        let (sx, sy) = view.to_screen(disc_pos(d));
        let rr = (1.0 * view.scale).max(3.0);
        let ref_team = d
            .get("team")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1) as u32;
        let internal = if tea {
            ref_team_to_internal(ref_team)
        } else {
            0
        };
        let col = world_color(team_color(internal));
        let meta = sim.metas.get(i).and_then(|m| m.as_ref());
        let avatar = meta.and_then(|m| m.avatar.as_ref());
        if let Some(av) = avatar {
            if app.skins.loaded() {
                app.skins.draw(av, sx, sy, rr);
            } else {
                draw_circle(sx, sy, rr, col);
            }
        } else {
            draw_circle(sx, sy, rr, col);
        }
        if mode == "v" {
            let disc_angle = d
                .get("a")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let wing_col = team_mode_color(internal, tea, avatar, 0xcccccc);
            let wc = world_color(wing_col);
            let pos = disc_pos(d);
            for sx_dir in [-1.0f64, 1.0] {
                let shape = LocalShape::new_box(
                    V2::new(sx_dir, 0.0),
                    V2::new(0.3, 0.2),
                    0.0,
                );
                let pts = world_poly(&shape, pos, disc_angle);
                draw_quad_world(&pts, &view, wc);
            }
            let vt = d.get("vt").and_then(serde_json::Value::as_i64).unwrap_or(0);
            if (1..=6).contains(&vt) {
                let (c, s) = ((disc_angle as f32).cos(), (disc_angle as f32).sin());
                let local_pt = |lx: f32, ly: f32| -> (f32, f32) {
                    let wx = pos.x as f32 + c * lx - s * ly;
                    let wy = pos.y as f32 + s * lx + c * ly;
                    view.to_screen(V2::new(wx as f64, wy as f64))
                };
                let pr = (0.075 * view.scale).max(1.5);
                let puff = Color::new(0.92, 0.92, 0.92, 0.8);
                if matches!(vt, 1 | 3 | 4 | 5) {
                    let (tx, ty) = local_pt(-1.2, 0.3);
                    draw_circle(tx, ty, pr, puff);
                }
                if matches!(vt, 2 | 3 | 4 | 6) {
                    let (tx, ty) = local_pt(1.2, 0.3);
                    draw_circle(tx, ty, pr, puff);
                }
            }
        }
        let heavy = d
            .get("a1")
            .and_then(|v| v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.0)))
            .unwrap_or(false);
        let outline = if heavy || !tea {
            Color::new(1.0, 1.0, 1.0, 1.0)
        } else if avatar.is_some() && app.skins.loaded() {
            col
        } else {
            Color::new(1.0, 1.0, 1.0, 0.9)
        };
        draw_circle_lines(sx, sy, rr, 2.0, outline);
        if mode == "sp" {
            let arc_r = rr + 3.0;
            let stamina = d
                .get("a1a")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1000.0);
            if stamina < 500.0 {
                draw_circle_lines(sx, sy, arc_r, 2.0, Color::new(0.0, 0.0, 0.0, 0.5));
            } else {
                let frac = ((stamina - 500.0) / 500.0) as f32;
                draw_arc_clockwise(sx, sy, arc_r, frac, 2.0, Color::new(1.0, 1.0, 1.0, 0.5));
            }
        }
        if let Some(meta) = meta {
            if !meta.user_name.is_empty() {
                draw_centered_outlined(
                    &app.font,
                    &meta.user_name,
                    sx,
                    sy + rr + 16.0,
                    14.0,
                    Color::new(1.0, 1.0, 1.0, 0.5),
                    Color::new(0.0, 0.0, 0.0, 0.5),
                );
            }
        }
    }

    // Arrow projectiles.
    let _ = tea;
    if let Some(projs) = state
        .get("projectiles")
        .and_then(serde_json::Value::as_array)
    {
        let death = mode == "ard";
        for pr in projs.iter().filter(|p| p.is_object()) {
            let pos = V2::new(
                pr.get("x")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
                pr.get("y")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
            );
            let a = pr
                .get("a")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let ref_team = pr
                .get("team")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1) as u32;
            let did = pr
                .get("did")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize;
            let avatar = sim
                .metas
                .get(did)
                .and_then(|m| m.as_ref())
                .and_then(|m| m.avatar.as_ref());
            let color = avatar
                .map(|av| teamify_color(av.bc, ref_team))
                .unwrap_or(0xffffff);
            draw_projectile_rect(&view, pos, a, color, death);
        }
    }
}
