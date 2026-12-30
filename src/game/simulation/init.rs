use super::*;

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

pub(super) fn vf(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

pub(super) fn vi(v: &Value, k: &str) -> i64 {
    v.get(k)
        .and_then(Value::as_f64)
        .map(|x| x as i64)
        .unwrap_or(0)
}

pub(super) fn vb(v: &Value, k: &str) -> bool {
    v.get(k)
        .map(|x| match x {
            Value::Bool(b) => *b,
            Value::Null => false,
            Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
            _ => false,
        })
        .unwrap_or(false)
}

pub(super) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(s)) => !s.is_empty(),
        _ => true,
    }
}

pub(super) fn set(obj: &mut Value, k: &str, val: Value) {
    if let Value::Object(m) = obj {
        if let Some(slot) = m.get_mut(k) {
            *slot = val;
        } else {
            m.insert(k.to_string(), val);
        }
    }
}

pub(super) fn norm_exact(v: V2) -> V2 {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l > 0.0 {
        V2::new(v.x / l, v.y / l)
    } else {
        V2::default()
    }
}

// ---------------------------------------------------------------------------
// createNewState
// ---------------------------------------------------------------------------

/// Reference `GameState.createNewState(players, map, seed, o1f, safeIds, gs, s7q)`.
/// `players` is the sparse players array (objects `{id, team}` or null).
pub fn create_new_state(
    players: &Value,
    map: &MapFile,
    seed_in: i64,
    safe_ids: Option<&[usize]>,
    gs: &Value,
    s7q: bool,
    o1f: bool,
) -> Value {
    let mut state = create_new_state_core(players, map, seed_in, safe_ids, gs, s7q, o1f);
    if let Value::Object(obj) = &mut state {
        let physics = super::map_json::normalized_physics_arc(map);
        obj.insert("physics".to_string(), (*physics).clone());
    }
    state
}

/// Build a `createNewState` result without the map physics payload (the
/// `physics` key is a placeholder). Used by resets that only need the dynamic
/// fields and a lazily materialized map physics template.
pub(super) fn create_new_state_core(
    players: &Value,
    map: &MapFile,
    seed_in: i64,
    safe_ids: Option<&[usize]>,
    gs: &Value,
    s7q: bool,
    o1f: bool,
) -> Value {
    let raw_ppm = map.physics.ppm;
    let ppm = if (2.0..=300.0).contains(&raw_ppm) {
        raw_ppm
    } else {
        15.0
    };
    let tea = vb(gs, "tea");
    let mo = gs
        .get("mo")
        .and_then(Value::as_str)
        .unwrap_or("b")
        .to_string();

    // Spawns (reference copies and normalizes the map spawns).
    let mut spawns: Vec<Value> = map
        .spawns
        .iter()
        .map(|sp| {
            json!({
                "x": sp.x, "y": sp.y, "xv": sp.xv, "yv": sp.yv,
                "priority": sp.priority,
                "r": sp.red, "b": sp.blue, "gr": sp.green, "ye": sp.yellow, "f": sp.ffa,
                "n": sp.name,
            })
        })
        .collect();
    let any_gr = spawns.iter().any(|s| vb(s, "gr"));
    let any_ye = spawns.iter().any(|s| vb(s, "ye"));
    for sp in &mut spawns {
        if !any_gr {
            let r = sp.get("r").cloned().unwrap_or(Value::Null);
            set(sp, "gr", r);
        }
        if !any_ye {
            let b = sp.get("b").cloned().unwrap_or(Value::Null);
            set(sp, "ye", b);
        }
    }
    for sp in &mut spawns {
        let x = (vf(sp, "x") + 365.0) / ppm;
        let y = (vf(sp, "y") + 250.0) / ppm;
        set(sp, "x", json!(x));
        set(sp, "y", json!(y));
        set(sp, "xv", json!(vf(sp, "xv") / ppm));
        set(sp, "yv", json!(vf(sp, "yv") / ppm));
    }
    let mut seed = seed_in;
    for sp in &mut spawns {
        seed = (seed * 7) % 101;
        let add = ((seed % 10) as f64) / 10.0;
        let p = vf(sp, "priority") + add;
        set(sp, "priority", json!(p));
    }
    spawns.sort_by(|a, b| {
        let pa = vf(a, "priority");
        let pb = vf(b, "priority");
        if pa > pb {
            std::cmp::Ordering::Less
        } else if pb > pa {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });

    // Filter players like the reference.
    let mut remaining: Vec<Value> = players
        .as_array()
        .map(|a| a.iter().filter(|p| p.is_object()).cloned().collect())
        .unwrap_or_default();
    if let Some(ids) = safe_ids {
        remaining.retain(|p| ids.contains(&(vi(p, "id") as usize)));
    }
    if tea {
        remaining.retain(|p| {
            let t = vi(p, "team");
            (2..=5).contains(&t)
        });
    }
    remaining.retain(|p| {
        let t = vi(p, "team");
        spawn_matches_team(&spawns, t)
    });

    let mut discs: Vec<Value> = Vec::new();
    let mut guard = 0usize;
    while !remaining.is_empty() && !spawns.is_empty() && guard < 1000 {
        guard += 1;
        let before = remaining.len();
        for sp in spawns.iter() {
            let matching: Vec<usize> = remaining
                .iter()
                .enumerate()
                .filter(|(_, p)| spawn_matches_team_one(sp, vi(p, "team")))
                .map(|(i, _)| i)
                .collect();
            if matching.is_empty() {
                continue;
            }
            let mut pick_idx;
            let chosen;
            let mut tries = 0usize;
            loop {
                seed = (seed * 7) % 101;
                let r = ((seed % 10) as f64) / 9.0;
                pick_idx = (r * matching.len() as f64).floor() as usize;
                if pick_idx < matching.len() {
                    chosen = matching[pick_idx];
                    break;
                }
                tries += 1;
                if tries > 1000 {
                    chosen = matching[0];
                    break;
                }
            }
            let _ = pick_idx;
            let player = remaining.remove(chosen);
            let id = vi(&player, "id") as usize;
            if discs.len() <= id {
                discs.resize(id + 1, Value::Null);
            }
            let a1a = match mo.as_str() {
                "ar" => 750,
                "ard" => 500,
                _ => 1000,
            };
            discs[id] = json!({
                "x": vf(sp, "x"), "y": vf(sp, "y"),
                "xv": vf(sp, "xv"), "yv": vf(sp, "yv"),
                "sx": vf(sp, "x"), "sy": vf(sp, "y"),
                "sxv": vf(sp, "xv"), "syv": vf(sp, "yv"),
                "a": 0, "av": 0, "a1a": a1a,
                "team": vi(&player, "team"),
                "a1": false, "lhid": -1, "lht": 0,
                "ds": 0, "da": 270, "vt": 0,
            });
            if remaining.is_empty() {
                break;
            }
        }
        if remaining.len() == before {
            break;
        }
    }

    // capZones
    let mut cap_zones: Vec<Value> = Vec::new();
    let mut seen: Vec<i32> = Vec::new();
    let fixture_count = map.physics.fixtures.len();
    for cz in &map.cap_zones {
        if seen.contains(&cz.fixture) {
            continue;
        }
        if cz.fixture < 0 || (cz.fixture as usize) >= fixture_count {
            continue;
        }
        seen.push(cz.fixture);
        cap_zones.push(json!({
            "ty": cz.zone_type, "p": 0, "l": cz.capture_time * 30.0, "i": cz.fixture,
            "o": -1, "ot": -1, "f": -1,
        }));
    }

    // players output = input players array verbatim (holes as null).
    let mut players_out: Vec<Value> = players.as_array().cloned().unwrap_or_default();

    // scores
    let scores: Vec<Value> = if tea {
        let mut max_t = 0usize;
        for p in players_out.iter().filter(|p| p.is_object()) {
            max_t = max_t.max(vi(p, "team") as usize);
        }
        let mut sc = vec![Value::Null; max_t + 1];
        for p in players_out.iter().filter(|p| p.is_object()) {
            let t = vi(p, "team") as usize;
            if t < sc.len() {
                sc[t] = json!(0);
            }
        }
        sc
    } else {
        let mut sc = vec![Value::Null; players_out.len()];
        for (i, p) in players_out.iter().enumerate() {
            if p.is_object() {
                sc[i] = json!(0);
            }
        }
        sc
    };
    let _ = &mut players_out;

    let mut ftu: i64 = 90;
    if s7q {
        ftu = 60;
    }
    if o1f {
        ftu = 5;
    }

    json!({
        "discs": discs,
        "discDeaths": [],
        "physics": Value::Null,
        "capZones": cap_zones,
        "seed": seed,
        "fte": -1,
        "ftu": ftu,
        "players": players,
        "scores": scores,
        "lscr": -1,
        "rl": 0,
        "projectiles": [],
        "ms": if map.raw_settings.is_object() { map.raw_settings.clone() } else { map_settings_to_json(&map.settings) },
        "mm": if map.raw_meta.is_object() { map.raw_meta.clone() } else { meta_to_json(&map.meta) },
    })
}

pub(super) fn spawn_matches_team_one(sp: &Value, team: i64) -> bool {
    match team {
        1 => vb(sp, "f"),
        2 => vb(sp, "r"),
        3 => vb(sp, "b"),
        4 => vb(sp, "gr"),
        5 => vb(sp, "ye"),
        _ => false,
    }
}

pub(super) fn spawn_matches_team(spawns: &[Value], team: i64) -> bool {
    spawns.iter().any(|sp| spawn_matches_team_one(sp, team))
}
