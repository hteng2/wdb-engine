use super::*;

// ---------------------------------------------------------------------------
// Team mapping
// ---------------------------------------------------------------------------

/// Reference team ids: 1 = FFA, 2 = Red, 3 = Blue, 4 = Green, 5 = Yellow.
pub fn ref_team_to_internal(team: u32) -> usize {
    match team {
        3 => 1,
        4 => 2,
        5 => 3,
        _ => 0, // FFA and red
    }
}

pub fn internal_to_ref_team(t: usize) -> u32 {
    match t {
        0 => 2,
        1 => 3,
        2 => 4,
        _ => 5,
    }
}

// ---------------------------------------------------------------------------
// Map → reference JSON helpers
// ---------------------------------------------------------------------------

pub fn meta_to_json(m: &Meta) -> Value {
    json!({
        "a": m.author,
        "n": m.name,
        "dbv": m.db_version,
        "dbid": m.db_id,
        "authid": m.author_id,
        "date": m.date,
        "rxid": m.remix_id,
        "rxn": m.remix_name,
        "rxa": m.remix_author,
        "rxdb": m.remix_db_version,
        "cr": m.contributors,
        "pub": m.published,
        "mo": m.mode,
        "vu": m.upvotes,
        "vd": m.downvotes,
    })
}

pub fn map_settings_to_json(s: &MapSettings) -> Value {
    json!({
        "re": s.respawn,
        "nc": s.no_collide,
        "pq": s.physics_quality,
        "gd": s.grid_size,
        "fl": s.disc_force_boost,
    })
}

fn opt_f64_json(v: Option<f64>) -> Value {
    match v {
        Some(x) => json!(x),
        None => Value::Null,
    }
}

fn body_s_to_json(b: &BodyProps) -> Value {
    json!({
        "type": b.kind,
        "n": b.name,
        "fric": b.friction.unwrap_or(0.3),
        "fricp": b.friction_players,
        "re": b.restitution.unwrap_or(0.8),
        "de": b.density.unwrap_or(0.3),
        "ld": b.linear_damping.unwrap_or(0.0),
        "ad": b.angular_damping.unwrap_or(0.0),
        "fr": b.fixed_rotation,
        "bu": b.anti_tunnel,
        "f_c": b.collide_group.unwrap_or(1),
        "f_p": b.collide_players.unwrap_or(true),
        "f_1": b.collide_group_a.unwrap_or(true),
        "f_2": b.collide_group_b.unwrap_or(true),
        "f_3": b.collide_group_c.unwrap_or(true),
        "f_4": b.collide_group_d.unwrap_or(true),
    })
}

fn fz_to_json(f: &ForceZone) -> Value {
    json!({
        "on": f.enabled,
        "x": f.force_x,
        "y": f.force_y,
        "d": f.affects_discs,
        "p": f.affects_platforms,
        "a": f.affects_arrows,
        "t": f.force_type,
        "cf": f.radial_force,
    })
}

fn fixture_to_json(f: &Fixture) -> Value {
    let fp = match f.friction_players {
        None => Value::Null,
        Some(b) => json!(b),
    };
    json!({
        "sh": f.shape,
        "n": f.name,
        "fr": opt_f64_json(f.friction),
        "fp": fp,
        "re": opt_f64_json(f.restitution),
        "de": opt_f64_json(f.density),
        "f": f.color.unwrap_or(0x4f7cac),
        "d": f.death,
        "np": f.no_physics,
        "ng": f.no_grapple,
        "ig": f.inner_grapple,
    })
}

fn rot(x: f64, y: f64, angle: f64) -> (f64, f64) {
    let s = crate::game::physics::safe_sin(angle);
    let c = crate::game::physics::safe_cos(angle);
    (c * x - s * y, s * x + c * y)
}

fn body_to_json(b: &Body, ppm: f64) -> Value {
    let p = b.position.vec();
    let is_static = b.props.kind == "s";
    // Mirror the reference's in-place mutation of the deep-copied raw map
    // body: only `p`, `cf`, and (for static bodies) `lv`/`av` are rewritten;
    // everything else, including the exact `s`/`fz` key sets, is preserved.
    if let Some(obj) = b.raw.as_object() {
        let mut out = obj.clone();
        out.insert(
            "p".into(),
            json!([(p.x + 365.0) / ppm, (p.y + 250.0) / ppm]),
        );
        if let Some(cf) = out.get_mut("cf") {
            if let Some(c) = cf.as_object_mut() {
                let cx = c.get("x").and_then(Value::as_f64).unwrap_or(0.0) / 30.0;
                let cy = c.get("y").and_then(Value::as_f64).unwrap_or(0.0) / 30.0;
                let ct = c.get("ct").and_then(Value::as_f64).unwrap_or(0.0) / 30.0;
                c.insert("x".into(), json!(cx));
                c.insert("y".into(), json!(cy));
                c.insert("ct".into(), json!(ct));
            }
        }
        if is_static {
            if let Some(cf) = out.get_mut("cf") {
                if let Some(c) = cf.as_object_mut() {
                    c.insert("x".into(), json!(0.0));
                    c.insert("y".into(), json!(0.0));
                    c.insert("ct".into(), json!(0.0));
                }
            }
            out.insert("lv".into(), json!([0.0, 0.0]));
            out.insert("av".into(), json!(0.0));
        }
        return Value::Object(out);
    }
    let lv = b.velocity.vec();
    let cf = if is_static {
        json!({"x": 0.0, "y": 0.0, "w": b.constant_force.as_ref().map(|c| c.world_space).unwrap_or(true), "ct": 0.0})
    } else {
        let c = b.constant_force.clone().unwrap_or(ConstantForce {
            force_x: 0.0,
            force_y: 0.0,
            world_space: true,
            torque: 0.0,
        });
        json!({"x": c.force_x / 30.0, "y": c.force_y / 30.0, "w": c.world_space, "ct": c.torque / 30.0})
    };
    let (lvx, lvy, av) = if is_static {
        (0.0, 0.0, 0.0)
    } else {
        // Reference `createNewState` never rescales map body `lv` (or `av`).
        (lv.x, lv.y, b.angular_velocity)
    };
    json!({
        "p": [(p.x + 365.0) / ppm, (p.y + 250.0) / ppm],
        "a": b.angle,
        "lv": [lvx, lvy],
        "av": av,
        "cf": cf,
        "fx": b.fixtures,
        "fz": fz_to_json(&b.force_zone),
        "s": body_s_to_json(&b.props),
    })
}

fn map_f(m: &serde_json::Map<String, Value>, k: &str) -> f64 {
    m.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn map_set(m: &mut serde_json::Map<String, Value>, k: &str, v: f64) {
    m.insert(k.to_string(), json!(v));
}

/// Normalize one joint exactly like `GameState.createNewState` (reference
/// deep-clones the raw map joint and mutates it in place, so we preserve the
/// original key set and only update the fields the reference touches).
fn joint_to_json(j: &Joint, bodies_norm: &[(f64, f64, f64)], ppm: f64) -> Option<Value> {
    let mut obj: serde_json::Map<String, Value> = match &j.raw {
        Value::Object(m) => m.clone(),
        _ => serde_json::Map::new(),
    };
    let mut d: serde_json::Map<String, Value> = obj
        .get("d")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kind = j.kind.as_str();

    // First pass: scale joint-specific fields by ppm.
    if kind == "rv" {
        if let Some(Value::Array(aa)) = obj.get_mut("aa") {
            if aa.len() >= 2 {
                let x = aa[0].as_f64().unwrap_or(0.0) / ppm;
                let y = aa[1].as_f64().unwrap_or(0.0) / ppm;
                aa[0] = json!(x);
                aa[1] = json!(y);
            }
        }
    }
    if kind == "p" || kind == "d" {
        for key in ["aa", "ab"] {
            if let Some(Value::Array(a)) = obj.get_mut(key) {
                if a.len() >= 2 {
                    let x = a[0].as_f64().unwrap_or(0.0) / ppm;
                    let y = a[1].as_f64().unwrap_or(0.0) / ppm;
                    a[0] = json!(x);
                    a[1] = json!(y);
                }
            }
        }
    }
    if kind == "p" {
        let ut = map_f(&d, "ut") / ppm;
        let lt = map_f(&d, "lt") / ppm;
        let mmf = (map_f(&d, "mmf") / (ppm * ppm * ppm)) * 17280.0;
        let ms = (map_f(&d, "ms") / ppm) * 12.0;
        map_set(&mut d, "ut", ut);
        map_set(&mut d, "lt", lt);
        map_set(&mut d, "mmf", mmf);
        map_set(&mut d, "ms", ms);
    }

    // Second pass: common normalization + type-specific rebuild.
    if kind != "g" {
        if map_f(&d, "bf") > 0.0 {
            let bf = map_f(&d, "bf") / (ppm * ppm);
            map_set(&mut d, "bf", bf);
        }
        for key in ["ba", "bb"] {
            if obj.get(key).and_then(Value::as_i64) == Some(-2) {
                obj.insert(key.to_string(), json!(-1));
            }
        }
        let ba = obj.get("ba").and_then(Value::as_i64).unwrap_or(-1);
        let bb = obj.get("bb").and_then(Value::as_i64).unwrap_or(-1);
        let body_a = if ba >= 0 {
            bodies_norm.get(ba as usize).copied()
        } else {
            None
        };
        let body_b = if bb >= 0 {
            bodies_norm.get(bb as usize).copied()
        } else {
            None
        };
        match kind {
            "lpj" => {
                if let Some(b) = body_a {
                    map_set(&mut obj, "pax", b.0);
                    map_set(&mut obj, "pay", b.1);
                }
                let plen = map_f(&obj, "plen") / ppm;
                let pms = map_f(&obj, "pms") / ppm;
                let pf = map_f(&obj, "pf") / (ppm * ppm);
                map_set(&mut obj, "plen", plen);
                map_set(&mut obj, "pms", pms);
                map_set(&mut obj, "pf", pf);
            }
            "lsj" => {
                if let Some(b) = body_a {
                    map_set(&mut obj, "sax", b.0);
                    map_set(&mut obj, "say", b.1);
                }
                let slen = map_f(&obj, "slen") / ppm;
                let sf = map_f(&obj, "sf") / (ppm * ppm);
                map_set(&mut obj, "slen", slen);
                map_set(&mut obj, "sf", sf);
            }
            "rv" => {
                let aa = match obj.get("aa") {
                    Some(Value::Array(a)) if a.len() >= 2 => {
                        (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0))
                    }
                    _ => (0.0, 0.0),
                };
                let world_anchor = match body_a {
                    Some(b) => (b.0 + aa.0, b.1 + aa.1),
                    None => aa,
                };
                let aa_out = match body_a {
                    Some(b) => rot(aa.0, aa.1, -b.2),
                    None => aa,
                };
                obj.insert("aa".to_string(), json!([aa_out.0, aa_out.1]));
                let ab_out = match body_b {
                    Some(b) => rot(world_anchor.0 - b.0, world_anchor.1 - b.1, -b.2),
                    None => world_anchor,
                };
                obj.insert("ab".to_string(), json!([ab_out.0, ab_out.1]));
                let angle_a = body_a.map(|b| b.2).unwrap_or(0.0);
                let angle_b = body_b.map(|b| b.2).unwrap_or(0.0);
                obj.insert("ra".to_string(), json!(angle_b - angle_a));
                let mut la = -map_f(&d, "la");
                let mut ua = -map_f(&d, "ua");
                let ms = -map_f(&d, "ms");
                if la > ua {
                    std::mem::swap(&mut la, &mut ua);
                }
                map_set(&mut d, "la", la);
                map_set(&mut d, "ua", ua);
                map_set(&mut d, "ms", ms);
            }
            "p" => {
                if let Some(b) = body_a {
                    let (ax, ay) = match obj.get("axa") {
                        Some(Value::Array(a)) if a.len() >= 2 => {
                            (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0))
                        }
                        _ => {
                            let p = j.axis.vec();
                            (p.x, p.y)
                        }
                    };
                    let mut ang = crate::game::physics::safe_atan2(ay, ax);
                    ang -= b.2;
                    let t = crate::game::physics::safe_tan(ang);
                    obj.insert("axa".to_string(), json!([1.0, t]));
                }
                let angle_a = body_a.map(|b| b.2).unwrap_or(0.0);
                let angle_b = body_b.map(|b| b.2).unwrap_or(0.0);
                obj.insert("ra".to_string(), json!(angle_b - angle_a));
                obj.insert("cs".to_string(), json!(0));
            }
            "d" => {
                if bb == -1 {
                    if let Some(Value::Array(ab)) = obj.get_mut("ab") {
                        if ab.len() >= 2 {
                            let x = ab[0].as_f64().unwrap_or(0.0) + 365.0 / ppm;
                            let y = ab[1].as_f64().unwrap_or(0.0) + 250.0 / ppm;
                            ab[0] = json!(x);
                            ab[1] = json!(y);
                        }
                    }
                }
                let aa = match obj.get("aa") {
                    Some(Value::Array(a)) if a.len() >= 2 => {
                        (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0))
                    }
                    _ => (0.0, 0.0),
                };
                let ab = match obj.get("ab") {
                    Some(Value::Array(a)) if a.len() >= 2 => {
                        (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0))
                    }
                    _ => (0.0, 0.0),
                };
                let o11 = body_a.map(|b| (b.0, b.1)).unwrap_or((0.0, 0.0));
                let o12 = body_b.map(|b| (b.0, b.1)).unwrap_or((0.0, 0.0));
                let a_ang = body_a.map(|b| b.2).unwrap_or(0.0);
                let b_ang = body_b.map(|b| b.2).unwrap_or(0.0);
                let r13 = rot(aa.0, aa.1, a_ang);
                let r14 = rot(ab.0, ab.1, b_ang);
                let p1 = (o11.0 + r13.0, o11.1 + r13.1);
                let p2 = (o12.0 + r14.0, o12.1 + r14.1);
                let dx = p1.0 - p2.0;
                let dy = p1.1 - p2.1;
                let mut len = (dx * dx + dy * dy).sqrt();
                if len == 0.0 {
                    len = 0.01;
                }
                map_set(&mut obj, "len", len);
                let fh = map_f(&d, "fh");
                let fh = if fh == 0.0 { 0.0001 } else { fh };
                if fh != 0.0 {
                    map_set(&mut d, "fh", 1.0 / fh);
                } else {
                    map_set(&mut d, "fh", fh);
                }
            }
            _ => {}
        }
    }

    if obj.contains_key("d") || !d.is_empty() {
        obj.insert("d".to_string(), Value::Object(d));
    }
    Some(Value::Object(obj))
}
pub fn normalized_physics(tree: &MapFile) -> (Value, Vec<Value>) {
    let raw_ppm = tree.physics.ppm;
    let ppm = if (2.0..=300.0).contains(&raw_ppm) {
        raw_ppm
    } else {
        15.0
    };
    let ph = &tree.physics;

    // Bodies: normalized positions first (joints reference them).
    let mut bodies_norm: Vec<(f64, f64, f64)> = Vec::with_capacity(ph.bodies.len());
    for b in &ph.bodies {
        let p = b.position.vec();
        bodies_norm.push(((p.x + 365.0) / ppm, (p.y + 250.0) / ppm, b.angle));
    }
    let body_templates: Vec<Value> = ph.bodies.iter().map(|b| body_to_json(b, ppm)).collect();

    // Shapes.
    let mut shapes = Vec::with_capacity(ph.shapes.len());
    for s in &ph.shapes {
        let c = s.center.vec();
        let cx = c.x / ppm;
        let cy = c.y / ppm;
        match s.kind.as_str() {
            "bx" => shapes.push(json!({
                "type": "bx",
                "w": s.width / ppm,
                "h": s.height / ppm,
                "c": [cx, cy],
                "a": s.angle,
                "sk": s.shrinks,
            })),
            "ci" => shapes.push(json!({
                "type": "ci",
                "r": s.radius / ppm,
                "c": [cx, cy],
                "sk": s.shrinks,
            })),
            _ => {
                let mut vs: Vec<[f64; 2]> = Vec::with_capacity(s.vertices.len());
                for p in &s.vertices {
                    let pv = p.vec();
                    let (rx, ry) = rot(pv.x / ppm * s.scale, pv.y / ppm * s.scale, s.angle);
                    let nx = rx + cx;
                    let ny = ry + cy;
                    if let Some(last) = vs.last() {
                        if (last[0] - nx).abs() < 1e-12 && (last[1] - ny).abs() < 1e-12 {
                            continue;
                        }
                    }
                    vs.push([nx, ny]);
                }
                shapes.push(json!({
                    "type": s.kind,
                    "s": s.scale,
                    "a": s.angle,
                    "c": [cx, cy],
                    "v": vs,
                }));
            }
        }
    }

    let fixtures: Vec<Value> = ph.fixtures.iter().map(fixture_to_json).collect();

    // Joints.
    let mut joints: Vec<Value> = Vec::new();
    for j in &ph.joints {
        if let Some(v) = joint_to_json(j, &bodies_norm, ppm) {
            joints.push(v);
        } else {
            joints.push(Value::Null);
        }
    }

    let physics = json!({
        "shapes": shapes,
        "fixtures": fixtures,
        "bodies": body_templates,
        "joints": joints,
        "bro": ph.draw_order,
        "ppm": ppm,
    });
    (physics, body_templates)
}

/// Convert map cap zones into the runtime state form.
pub fn cap_zones_to_json(map: &MapFile) -> Value {
    let mut out = Vec::new();
    let mut seen: Vec<i32> = Vec::new();
    for c in &map.cap_zones {
        if seen.contains(&c.fixture) {
            continue;
        }
        if c.fixture < 0 || map.physics.fixtures.get(c.fixture as usize).is_none() {
            continue;
        }
        seen.push(c.fixture);
        out.push(json!({
            "ty": c.zone_type,
            "p": 0,
            "l": c.capture_time * 30.0,
            "i": c.fixture,
            "o": -1,
            "ot": -1,
            "f": -1,
        }));
    }
    Value::Array(out)
}

// ---------------------------------------------------------------------------
// Net-settings and player metadata
// ---------------------------------------------------------------------------
