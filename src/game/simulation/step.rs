use super::cache::{pair, CachedJoint, StepCache};
use super::init::*;
use super::rays::*;
use super::*;

// ---------------------------------------------------------------------------
// Step
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(super) struct Disc {
    /// Shared stamina/ability resource (`a1a` in the state).
    stamina: f64,
    team: u32,
    /// Added to the emitted linear velocity (`xv`/`yv`).
    extra_velocity_x: f64,
    extra_velocity_y: f64,
    /// Emitted `ni` flag: renderers skip interpolation when true (respawn).
    no_interpolation: bool,
    /// Heavy/action button held this tick (`a1` in the state).
    heavy_pressed: bool,
    /// Special/action2 button held this tick (`a2` in the state).
    special_pressed: bool,
    radius: f64,
    /// Arrow draw charge 0..100 (`ds` in the state).
    draw_strength: f64,
    /// Arrow aim angle in degrees (`da` in the state).
    aim_angle_deg: f64,
    /// Last disc this disc collided with (`lhid` in the state).
    last_hit_id: i64,
    /// Frames left on `last_hit_id` (`lht` in the state).
    last_hit_timer: i64,
    /// VTOL thruster picture code 0..6 (`vt` in the state).
    vtol_state: i64,
    /// Currently grappling (`swing` in the state).
    grappling: bool,
    /// Seed of the death condition once the disc is eliminated.
    death_reason: Option<i32>,
    /// Index of the disc body in `World::bodies`.
    body_index: usize,
    /// Sum of disc-vs-map normal impulses this tick.
    accumulated_impulse: f64,
    /// Grapple attachment created during this tick (`swing` in the next state).
    pending_swing: Option<SwingNew>,
}

#[derive(Clone, Debug)]
struct SwingNew {
    /// Map body id (not engine body index).
    map_body: usize,
    /// Local anchor point on that body.
    local_anchor: [f64; 2],
    /// Rope length from the disc to the anchor.
    rope_length: f64,
}

#[derive(Default)]
pub(super) struct StepScratch {
    pub(super) map_bodies: Vec<Option<usize>>,
    pub(super) joint_handles: Vec<Option<JointHandle>>,
    pub(super) engine_to_map: Vec<Option<usize>>,
    pub(super) cap_zone_marks: Vec<(usize, (i32, i32))>,
    pub(super) discs: Vec<Option<Disc>>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum JointHandle {
    Distance(usize),
    Revolute(usize),
    Prismatic(usize),
    Gear,
}

fn set_in_map(map: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = map.get_mut(key) {
        *slot = value;
    } else {
        map.insert(key.to_string(), value);
    }
}

fn take_slot_map(map: &mut Map<String, Value>, key: &str) -> Value {
    if let Some(slot) = map.get_mut(key) {
        std::mem::replace(slot, Value::Null)
    } else {
        Value::Null
    }
}

fn take_slot(value: &mut Value, key: &str) -> Value {
    if let Value::Object(map) = value {
        take_slot_map(map, key)
    } else {
        Value::Null
    }
}

fn ground_body_name() -> std::sync::Arc<str> {
    static NAME: std::sync::LazyLock<std::sync::Arc<str>> =
        std::sync::LazyLock::new(|| std::sync::Arc::from("Ground"));
    NAME.clone()
}

fn disc_body_name() -> std::sync::Arc<str> {
    static NAME: std::sync::LazyLock<std::sync::Arc<str>> =
        std::sync::LazyLock::new(|| std::sync::Arc::from("Disc"));
    NAME.clone()
}

fn arrow_body_name() -> std::sync::Arc<str> {
    static NAME: std::sync::LazyLock<std::sync::Arc<str>> =
        std::sync::LazyLock::new(|| std::sync::Arc::from("Arrow"));
    NAME.clone()
}

fn set_pair_value(value: &mut Value, x: f64, y: f64) {
    if let Value::Array(pair) = value {
        if pair.len() == 2 {
            pair[0] = Value::from(x);
            pair[1] = Value::from(y);
            return;
        }
    }
    *value = Value::Array(vec![Value::from(x), Value::from(y)]);
}

fn set_pair_in_map(map: &mut Map<String, Value>, key: &str, x: f64, y: f64) {
    if let Some(Value::Array(pair)) = map.get_mut(key) {
        if pair.len() == 2 {
            pair[0] = Value::from(x);
            pair[1] = Value::from(y);
            return;
        }
    }
    map.insert(
        key.to_string(),
        Value::Array(vec![Value::from(x), Value::from(y)]),
    );
}

/// Reference `GameState.step(state, inputs, admin, 30, game_settings, 1, tutorial, maps)`.
/// `inputs` is indexed by disc/player id (`None` = no input object yet).
/// Reference `BeginContact` listener effects for one touching contact.
fn begin_contact_effects(
    world: &World,
    discs: &mut [Option<Disc>],
    swing_destroyed: &mut Vec<usize>,
    mode: &str,
    a_idx: usize,
    fa_idx: usize,
    b_idx: usize,
    fb_idx: usize,
) {
    let a = &world.bodies[a_idx];
    let b = &world.bodies[b_idx];
    let fa = &a.fixtures[fa_idx];
    let fb = &b.fixtures[fb_idx];
    // disc vs phys death fixture
    if a.is_disc && b.grapple_target && fb.death {
        if let Some(Some(d)) = discs.get_mut(a.disc_id) {
            d.death_reason = Some(1);
        }
    }
    if b.is_disc && a.grapple_target && fa.death {
        if let Some(Some(d)) = discs.get_mut(b.disc_id) {
            d.death_reason = Some(1);
        }
    }
    // disc vs disc
    if a.is_disc && b.is_disc {
        let disc_a_id = a.disc_id;
        let disc_b_id = b.disc_id;
        let disc_a_grappling = discs
            .get(disc_a_id)
            .and_then(|d| d.as_ref())
            .map(|d| d.grappling)
            .unwrap_or(false);
        let disc_b_grappling = discs
            .get(disc_b_id)
            .and_then(|d| d.as_ref())
            .map(|d| d.grappling)
            .unwrap_or(false);
        if disc_a_grappling {
            swing_destroyed.push(disc_a_id);
        }
        if disc_b_grappling {
            swing_destroyed.push(disc_b_id);
        }
        if let Some(Some(disc_a)) = discs.get_mut(disc_a_id) {
            disc_a.last_hit_id = disc_b_id as i64;
            disc_a.last_hit_timer = 120;
        }
        if let Some(Some(disc_b)) = discs.get_mut(disc_b_id) {
            disc_b.last_hit_id = disc_a_id as i64;
            disc_b.last_hit_timer = 120;
        }
    }
    // arrow vs disc
    if (a.is_arrow && b.is_disc) || (b.is_arrow && a.is_disc) {
        let disc_id = if a.is_arrow { b.disc_id } else { a.disc_id };
        if mode == "ard" {
            if let Some(Some(d)) = discs.get_mut(disc_id) {
                d.death_reason = Some(1);
            }
        }
    }
}

pub fn step(
    state: &Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
) -> Value {
    let mut owned = state.clone();
    step_in_place(&mut owned, inputs, admin, map, game_settings)
}

/// In-place variant of [`step`]: consumes `state_slot` and reuses its unchanged
/// subtrees (map physics, settings, identities) in the returned state instead
/// of deep-cloning them every tick.
pub fn step_in_place(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
) -> Value {
    let mut cache = StepCache::default();
    step_impl(state_slot, inputs, admin, map, game_settings, &mut cache)
}

/// Cached variant of [`step_in_place`]: reuses compiled static map data across
/// ticks. The cache must be paired with the same map for its lifetime (it is
/// rebuilt automatically if the map identity changes).
pub fn step_in_place_cached(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
    cache: &mut StepCache,
) -> Value {
    step_impl(state_slot, inputs, admin, map, game_settings, cache)
}

fn step_impl(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
    cache: &mut StepCache,
) -> Value {
    let mut previous = std::mem::replace(state_slot, Value::Null);
    let mut physics_val = Value::Null;
    let mut ms_owned = Value::Null;
    let mut ms_present = false;
    let mut disc_deaths_in: Vec<Value> = Vec::new();
    let mut rc_owned: Option<Value> = None;
    let mut cap_zones_owned: Vec<Value> = Vec::new();
    let mut discs_owned: Vec<Value> = Vec::new();
    let mut projectiles_owned: Vec<Value> = Vec::new();
    let mut players_owned: Vec<Value> = Vec::new();
    let mut scores_owned: Vec<Value> = Vec::new();
    if let Value::Object(m) = &mut previous {
        physics_val = take_slot_map(m, "physics");
        ms_present = m.contains_key("ms");
        ms_owned = take_slot_map(m, "ms");
        disc_deaths_in = match take_slot_map(m, "discDeaths") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
        if m.contains_key("rc") {
            rc_owned = Some(take_slot_map(m, "rc"));
        }
        cap_zones_owned = match take_slot_map(m, "capZones") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
        discs_owned = match take_slot_map(m, "discs") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
        projectiles_owned = match take_slot_map(m, "projectiles") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
        players_owned = match take_slot_map(m, "players") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
        scores_owned = match take_slot_map(m, "scores") {
            Value::Array(a) => a,
            _ => Vec::new(),
        };
    }
    let mut bodies_val = take_slot(&mut physics_val, "bodies");
    let mut joints_val = take_slot(&mut physics_val, "joints");
    let ss_val = take_slot(&mut physics_val, "ss");
    let state: &Value = &previous;
    let empty_obj = Value::Object(Map::new());
    let map_settings = &ms_owned;
    let mode = game_settings
        .get("mo")
        .and_then(Value::as_str)
        .unwrap_or("b");
    let teams_enabled = vb(game_settings, "tea");
    let unfreeze_timer_in = state.get("ftu").and_then(Value::as_i64).unwrap_or(-1);
    let finish_timer_in = state.get("fte").and_then(Value::as_i64).unwrap_or(-1);
    let round_count_in = rc_owned.as_ref().and_then(Value::as_i64).unwrap_or(0);
    let last_score_in = state.get("lscr").and_then(Value::as_i64).unwrap_or(-1);
    let round_ticks_in = state.get("rl").and_then(Value::as_i64).unwrap_or(0);
    let seed_in = state.get("seed").and_then(Value::as_i64).unwrap_or(0);
    let ppm = physics_val
        .get("ppm")
        .and_then(Value::as_f64)
        .unwrap_or(15.0);
    let discs_in: &[Value] = &discs_owned;
    let projectiles_in: &[Value] = &projectiles_owned;
    let cap_zones_in: &[Value] = &cap_zones_owned;
    let players_in: &[Value] = &players_owned;
    let scores_in: &[Value] = &scores_owned;
    let StepScratch {
        mut map_bodies,
        mut joint_handles,
        mut engine_to_map,
        mut cap_zone_marks,
        mut discs,
    } = std::mem::take(&mut cache.scratch);

    let players_left: Vec<usize> = admin
        .get("playersLeft")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|x| x as usize)
                .collect()
        })
        .unwrap_or_default();
    let is_left = |id: usize| players_left.contains(&id);
    let admin_player_count = admin.get("pc").and_then(Value::as_i64);

    // ---- Build list_18 (disc runtime state) ----
    discs.clear();
    if discs.capacity() < discs_in.len() {
        discs.reserve(discs_in.len());
    }
    let balance_adjustments = game_settings.get("bal").and_then(Value::as_array);
    for i in 0..discs_in.len() {
        let disc_json = &discs_in[i];
        if !disc_json.is_object() || is_left(i) {
            discs.push(None);
            continue;
        }
        let mut radius = 1.0f64;
        if let Some(balance_value) = balance_adjustments
            .and_then(|a| a.get(i))
            .and_then(Value::as_f64)
        {
            if balance_value != 0.0 {
                let radius_offset = (balance_value / 100.0).clamp(-0.95, 1.0);
                radius += radius_offset;
            }
        }
        let input = inputs.get(i).copied().flatten();
        let heavy_pressed = input.map(|x| x.action).unwrap_or(false);
        let special_pressed = input.map(|x| x.action2).unwrap_or(false);
        let mut last_hit_id = vi(disc_json, "lhid");
        let mut last_hit_timer = vi(disc_json, "lht");
        if last_hit_timer != 0 {
            last_hit_timer -= 1;
        }
        if last_hit_timer == 0 {
            last_hit_id = -1;
        }
        let grappling = disc_json
            .get("swing")
            .map(|v| truthy(Some(v)))
            .unwrap_or(false)
            && input.is_some()
            && special_pressed;
        let mut stamina = vf(disc_json, "a1a");
        if mode == "b" || mode == "v" {
            if heavy_pressed {
                stamina -= 10.0;
                if stamina < 0.0 {
                    stamina = 0.0;
                }
            }
            if let Some(input) = input {
                if !input.action {
                    stamina += 5.0;
                    if stamina > 1000.0 {
                        stamina = 1000.0;
                    }
                }
            }
        }
        if mode == "sp" {
            if grappling {
                stamina -= 4.0;
                if stamina < 0.0 {
                    stamina = 0.0;
                }
                if stamina < 500.0 {
                    stamina = 0.0;
                }
            } else {
                stamina += 3.0;
                if stamina > 1000.0 {
                    stamina = 1000.0;
                }
            }
        }
        if unfreeze_timer_in == -1 && (mode == "ar" || mode == "ard") {
            stamina += 8.0;
            if stamina > 1000.0 {
                stamina = 1000.0;
            }
        }
        let mut grappling_effective = grappling;
        if mode == "sp" && grappling_effective && stamina < 500.0 {
            grappling_effective = false;
        }
        discs.push(Some(Disc {
            stamina,
            team: vi(disc_json, "team") as u32,
            extra_velocity_x: 0.0,
            extra_velocity_y: 0.0,
            no_interpolation: false,
            heavy_pressed,
            special_pressed,
            radius,
            draw_strength: vf(disc_json, "ds"),
            aim_angle_deg: vf(disc_json, "da"),
            last_hit_id,
            last_hit_timer,
            vtol_state: vi(disc_json, "vt"),
            grappling: grappling_effective,
            death_reason: None,
            body_index: usize::MAX,
            accumulated_impulse: 0.0,
            pending_swing: None,
        }));
    }

    // ---- Build the physics world from state ----
    let mut world = std::mem::take(&mut cache.world);
    world.reset();
    world.gravity = V2::new(0.0, 20.0);
    world.teams_enabled = teams_enabled;
    world.disable_disc_collide = vb(map_settings, "nc");
    world.auto_joint_gameplay = false;
    if vi(map_settings, "pq") == 2 {
        world.velocity_iterations = 15;
        world.position_iterations = 15;
    }
    let ground_body = Body {
        kind: BodyKind::Static,
        name: ground_body_name(),
        fixtures: world.take_fixture_vec(),
        ..Body::default()
    };
    let ground = world.add_body(ground_body);

    // Disc bodies.
    for i in 0..discs.len() {
        let Some(disc) = discs[i].clone() else {
            continue;
        };
        let disc_json = &discs_in[i];
        let base_density = 1.0 / (std::f64::consts::PI * 1.0 * 1.0);
        let mut density = base_density;
        if disc.heavy_pressed && mode != "bs" && !(disc.draw_strength > 0.0) {
            let heavy_extra = 3.7 * (disc.stamina / 1000.0) * base_density;
            density = base_density + heavy_extra;
        }
        let mut body = Body {
            kind: BodyKind::Dynamic,
            name: disc_body_name(),
            fixtures: world.take_fixture_vec(),
            pos: V2::new(vf(disc_json, "x"), vf(disc_json, "y")),
            angle: vf(disc_json, "a"),
            vel: V2::new(vf(disc_json, "xv"), vf(disc_json, "yv")),
            ang_vel: vf(disc_json, "av"),
            damping_lin: 0.01,
            damping_ang: 3.4,
            fixed_rotation: mode != "v",
            bullet: true,
            is_player: true,
            is_disc: true,
            disc_id: i,
            team: disc.team,
            collide_players: true,
            ..Body::default()
        };
        body.fixtures.push(Fixture {
            shape: std::sync::Arc::new(LocalShape::Circle {
                c: V2::default(),
                r: disc.radius,
            }),
            color: 0xffffff,
            density,
            friction: 0.001337,
            restitution: 0.95,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: false,
            inner_grapple: false,
            cap_zone: false,
            cap_type: -1,
            cap_id: -1,
            vtolwing: false,
            cat_bits: 0,
            mask_bits: 0,
            filter_cat: 0,
            filter_mask: 0,
            static_aabb: None,
        });
        if mode == "v" {
            for wing_side in [-1.0f64, 1.0f64] {
                body.fixtures.push(Fixture {
                    shape: std::sync::Arc::new(LocalShape::new_box(
                        V2::new(wing_side * disc.radius, 0.0),
                        V2::new(0.3 * disc.radius, 0.2 * disc.radius),
                        0.0,
                    )),
                    color: 0x8899aa,
                    density: 0.2,
                    friction: 0.2,
                    restitution: 0.7,
                    death: false,
                    no_physics: false,
                    no_grapple: false,
                    collide_players: true,
                    density_scaled: false,
                    inner_grapple: false,
                    cap_zone: false,
                    cap_type: -1,
                    cap_id: -1,
                    vtolwing: true,
                    cat_bits: 0,
                    mask_bits: 0,
                    filter_cat: 0,
                    filter_mask: 0,
                    static_aabb: None,
                });
            }
        }
        if body.fixtures.capacity() < if mode == "v" { 3 } else { 1 } {
            body.fixtures.reserve(if mode == "v" { 3 } else { 1 });
        }
        let disc_body_index = world.add_body(body);
        let disc_mut = discs[i].as_mut().unwrap();
        disc_mut.body_index = disc_body_index;
    }

    // ---- Map physics from cached static templates ----
    let null_value = Value::Null;
    cache.ensure(
        map,
        physics_val.get("shapes").unwrap_or(&null_value),
        physics_val.get("fixtures").unwrap_or(&null_value),
        &bodies_val,
        &joints_val,
    );
    let shrink_values = cache.shrink_values(&ss_val);
    let bodies_in: &[Value] = bodies_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
    let joints_in: &[Value] = joints_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
    let fixtures_len = physics_val
        .get("fixtures")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);

    // Cap-zone fixture marks: iterate state capZones in order (last wins).
    cap_zone_marks.clear();
    if cap_zone_marks.capacity() < cap_zones_in.len() {
        cap_zone_marks.reserve(cap_zones_in.len());
    }
    for (cap_zone_index, cap_zone_json) in cap_zones_in.iter().enumerate() {
        if !cap_zone_json.is_object() {
            continue;
        }
        let fixture_index = vi(cap_zone_json, "i");
        if fixture_index >= 0 && (fixture_index as usize) < fixtures_len {
            let key = fixture_index as usize;
            let value = (cap_zone_index as i32, vi(cap_zone_json, "ty") as i32);
            if let Some(entry) = cap_zone_marks.iter_mut().find(|(k, _)| *k == key) {
                entry.1 = value;
            } else {
                cap_zone_marks.push((key, value));
            }
        }
    }

    // Map bodies.
    map_bodies.clear();
    map_bodies.resize(bodies_in.len(), None);
    for (bi, map_body) in bodies_in.iter().enumerate() {
        let Some(cached_body) = cache.bodies.get(bi).and_then(Option::as_ref) else {
            continue;
        };
        let body_kind = cached_body.kind;
        let position = pair(map_body.get("p"), V2::default());
        let angle = vf(map_body, "a");
        let (linear_velocity, angular_velocity) = if body_kind == BodyKind::Static {
            (V2::default(), 0.0)
        } else {
            (pair(map_body.get("lv"), V2::default()), vf(map_body, "av"))
        };
        let use_cached_static_aabb = body_kind == BodyKind::Static
            && position == cached_body.static_position
            && angle == cached_body.static_angle;
        let use_cached_mass = body_kind != BodyKind::Dynamic
            || !cached_body.has_shrink_shape
            || shrink_values.is_empty();
        let mut body = Body {
            kind: body_kind,
            name: cached_body.name.clone(),
            fixtures: world.take_fixture_vec(),
            pos: position,
            angle,
            vel: if body_kind == BodyKind::Static {
                V2::default()
            } else {
                linear_velocity
            },
            ang_vel: if body_kind == BodyKind::Static {
                0.0
            } else {
                angular_velocity
            },
            mass: if use_cached_mass {
                cached_body.mass
            } else {
                0.0
            },
            inv_mass: if use_cached_mass {
                cached_body.inv_mass
            } else {
                0.0
            },
            inertia: if use_cached_mass {
                cached_body.inertia
            } else {
                0.0
            },
            inv_inertia: if use_cached_mass {
                cached_body.inv_inertia
            } else {
                0.0
            },
            local_center: if use_cached_mass {
                cached_body.local_center
            } else {
                V2::default()
            },
            damping_lin: cached_body.damping_lin,
            damping_ang: cached_body.damping_ang,
            fixed_rotation: cached_body.fixed_rotation,
            bullet: cached_body.bullet,
            collide_players: cached_body.collide_players,
            grapple_target: true,
            group_mask: cached_body.group_mask,
            group: cached_body.group,
            ..Body::default()
        };
        if cached_body.has_force_zone {
            body.force_zone = cached_body.force_zone.clone();
        }
        if body.fixtures.capacity() < cached_body.template_fixtures.len() {
            body.fixtures.reserve(cached_body.template_fixtures.len());
        }
        let needs_shrink = cached_body.has_shrink_shape && !shrink_values.is_empty();
        let needs_cap = !cap_zone_marks.is_empty();
        let needs_static_override = body_kind == BodyKind::Static && !use_cached_static_aabb;
        if !needs_shrink && !needs_cap && !needs_static_override {
            body.fixtures
                .extend_from_slice(&cached_body.template_fixtures);
        } else {
            for (fixture_index, cached_fixture) in cached_body.fixtures.iter().enumerate() {
                let mut fixture = cached_body.template_fixtures[fixture_index].clone();
                if needs_shrink {
                    let Some(shape) = cache.shape_for(cached_fixture.shape_index, &shrink_values)
                    else {
                        continue;
                    };
                    fixture.shape = shape;
                }
                if needs_cap {
                    let (cap_id, cap_type) = cap_zone_marks
                        .iter()
                        .rev()
                        .find(|(fixture_index, _)| {
                            *fixture_index == cached_fixture.map_fixture_index
                        })
                        .map(|(_, (id, type_name))| (*id, *type_name))
                        .unwrap_or((-1, -1));
                    fixture.cap_zone = cap_id >= 0;
                    fixture.cap_type = cap_type;
                    fixture.cap_id = cap_id;
                }
                if needs_static_override {
                    fixture.static_aabb = None;
                }
                body.fixtures.push(fixture);
            }
        }
        if body_kind == BodyKind::Static && body.fixtures.iter().any(|f| f.static_aabb.is_none()) {
            for fixture in &mut body.fixtures {
                if !fixture.no_physics && fixture.static_aabb.is_none() {
                    fixture.static_aabb = Some(fixture.shape.aabb(body.pos, body.angle));
                }
            }
        }
        let engine_body_index = if use_cached_mass {
            world.add_body_precomputed(body)
        } else {
            world.add_body(body)
        };
        map_bodies[bi] = Some(engine_body_index);
        // Reference applies constant force `constant_force_json` after body creation when the
        // match is running (not while `ftu != -1`).
        if unfreeze_timer_in == -1 {
            if let Some(constant_force) = &cached_body.constant_force {
                if constant_force.x != 0.0 || constant_force.y != 0.0 {
                    let mut force_vector = V2::new(constant_force.x, constant_force.y);
                    if !constant_force.world {
                        let angle = world.bodies[engine_body_index].angle;
                        force_vector = force_vector.rotated(angle);
                    }
                    world.bodies[engine_body_index].vel += force_vector;
                }
                if constant_force.torque != 0.0 {
                    world.bodies[engine_body_index].ang_vel += constant_force.torque;
                }
            }
        }
    }

    // Joints (pass 1).
    joint_handles.clear();
    joint_handles.resize(joints_in.len(), None);
    let resolve_body = |map_body_id: i64| -> usize {
        if map_body_id < 0 {
            ground
        } else {
            map_bodies
                .get(map_body_id as usize)
                .copied()
                .flatten()
                .unwrap_or(ground)
        }
    };
    for (joint_index, cached_joint) in cache.joints.iter().enumerate() {
        let Some(cached_joint) = cached_joint else {
            continue;
        };
        match cached_joint {
            CachedJoint::Lpj {
                ba,
                bb,
                pa,
                pax,
                pay,
                plen,
                pf,
            } => {
                let engine_body_a = resolve_body(*ba);
                let engine_body_b = resolve_body(*bb);
                let joint_json = &joints_in[joint_index];
                let p_angle = *pa;
                let engine_body_a_angle = world.bodies[engine_body_a].angle;
                let local_axis = V2::new(
                    safe_cos(p_angle - engine_body_a_angle),
                    safe_sin(p_angle - engine_body_a_angle),
                );
                let p_anchor_x = *pax;
                let p_anchor_y = *pay;
                let p_half_length = *plen;
                let endpoint = V2::new(
                    p_anchor_x + safe_cos(p_angle) * (-p_half_length),
                    p_anchor_y + safe_sin(p_angle) * (-p_half_length),
                );
                let engine_joint_index = world.prismatic_joints.len();
                world.prismatic_joints.push(PrismaticJoint {
                    a: engine_body_a,
                    b: engine_body_b,
                    local_anchor_a: V2::default(),
                    local_anchor_b: V2::new(p_anchor_x, p_anchor_y),
                    local_axis_a: local_axis,
                    reference_angle: -engine_body_a_angle,
                    enable_limit: true,
                    lower_translation: -p_half_length,
                    upper_translation: p_half_length,
                    enable_motor: true,
                    max_motor_force: *pf,
                    motor_speed: vf(joint_json, "pms"),
                    collide_connected: false,
                    impulse: [0.0; 3],
                    motor_impulse: 0.0,
                    limit_state: LimitState::Inactive,
                    axis: V2::default(),
                    perp: V2::default(),
                    a1: 0.0,
                    a2: 0.0,
                    s1: 0.0,
                    s2: 0.0,
                    motor_mass: 0.0,
                    k: [[0.0; 3]; 3],
                    gameplay: PrismaticGameplay::Lpj {
                        endpoint,
                        half_length: p_half_length,
                    },
                });
                joint_handles[joint_index] = Some(JointHandle::Prismatic(engine_joint_index));
                world
                    .joint_order
                    .push(JointRef::Prismatic(engine_joint_index));
            }
            CachedJoint::Lsj {
                ba,
                bb,
                sax,
                say,
                slen,
                sf,
            } => {
                let engine_body_a = resolve_body(*ba);
                let engine_body_b = resolve_body(*bb);
                let s_anchor_x = *sax;
                let s_anchor_y = *say;
                let s_half_length = *slen;
                let s_max_motor_force = *sf;
                let engine_joint_index = world.prismatic_joints.len();
                world.prismatic_joints.push(PrismaticJoint {
                    a: engine_body_a,
                    b: engine_body_b,
                    local_anchor_a: V2::default(),
                    local_anchor_b: V2::new(s_anchor_x, s_anchor_y),
                    local_axis_a: V2::new(0.0, 1.0),
                    reference_angle: -world.bodies[engine_body_a].angle,
                    enable_limit: false,
                    lower_translation: -s_half_length,
                    upper_translation: s_half_length,
                    enable_motor: true,
                    max_motor_force: s_max_motor_force,
                    motor_speed: 300.0,
                    collide_connected: false,
                    impulse: [0.0; 3],
                    motor_impulse: 0.0,
                    limit_state: LimitState::Inactive,
                    axis: V2::default(),
                    perp: V2::default(),
                    a1: 0.0,
                    a2: 0.0,
                    s1: 0.0,
                    s2: 0.0,
                    motor_mass: 0.0,
                    k: [[0.0; 3]; 3],
                    gameplay: PrismaticGameplay::Lsj {
                        anchor_x: s_anchor_x,
                        anchor_y: s_anchor_y,
                        half_length: s_half_length,
                        max_motor_force: s_max_motor_force,
                    },
                });
                joint_handles[joint_index] = Some(JointHandle::Prismatic(engine_joint_index));
                world
                    .joint_order
                    .push(JointRef::Prismatic(engine_joint_index));
            }
            CachedJoint::Revolute {
                ba,
                bb,
                aa,
                ab,
                enable_limit,
                lower_angle,
                upper_angle,
                enable_motor,
                max_motor_torque,
                motor_speed,
                collide_connected,
            } => {
                let engine_body_a = resolve_body(*ba);
                let engine_body_b = resolve_body(*bb);
                let engine_joint_index = world.revolute_joints.len();
                world.revolute_joints.push(RevoluteJoint {
                    a: engine_body_a,
                    b: engine_body_b,
                    local_a: *aa,
                    local_b: *ab,
                    reference_angle: 0.0,
                    enable_limit: *enable_limit,
                    lower_angle: *lower_angle,
                    upper_angle: *upper_angle,
                    enable_motor: *enable_motor,
                    max_motor_torque: *max_motor_torque,
                    motor_speed: *motor_speed,
                    collide_connected: *collide_connected,
                    impulse: [0.0; 3],
                    motor_impulse: 0.0,
                    limit_state: LimitState::Inactive,
                    mass: [[0.0; 3]; 3],
                    motor_mass: 0.0,
                });
                joint_handles[joint_index] = Some(JointHandle::Revolute(engine_joint_index));
                world
                    .joint_order
                    .push(JointRef::Revolute(engine_joint_index));
            }
            CachedJoint::Prismatic {
                ba,
                bb,
                aa,
                ab,
                axa,
                lower_translation,
                upper_translation,
                enable_limit,
                enable_motor,
                max_motor_force,
                collide_connected,
                auto_reverse,
            } => {
                let engine_body_a = resolve_body(*ba);
                let engine_body_b = resolve_body(*bb);
                let joint_json = &joints_in[joint_index];
                let joint_def = joint_json.get("d").unwrap_or(&empty_obj);
                let engine_joint_index = world.prismatic_joints.len();
                world.prismatic_joints.push(PrismaticJoint {
                    a: engine_body_a,
                    b: engine_body_b,
                    local_anchor_a: *aa,
                    local_anchor_b: *ab,
                    local_axis_a: *axa,
                    reference_angle: 0.0,
                    enable_limit: *enable_limit,
                    lower_translation: *lower_translation,
                    upper_translation: *upper_translation,
                    enable_motor: *enable_motor,
                    max_motor_force: *max_motor_force,
                    motor_speed: vf(joint_def, "ms"),
                    collide_connected: *collide_connected,
                    impulse: [0.0; 3],
                    motor_impulse: 0.0,
                    limit_state: LimitState::Inactive,
                    axis: V2::default(),
                    perp: V2::default(),
                    a1: 0.0,
                    a2: 0.0,
                    s1: 0.0,
                    s2: 0.0,
                    motor_mass: 0.0,
                    k: [[0.0; 3]; 3],
                    gameplay: PrismaticGameplay::AutoReverse {
                        auto_reverse: *auto_reverse,
                        enable_limit: *enable_limit,
                        change_side: vi(joint_json, "cs") as i32,
                        lower_translation: *lower_translation,
                        upper_translation: *upper_translation,
                    },
                });
                joint_handles[joint_index] = Some(JointHandle::Prismatic(engine_joint_index));
                world
                    .joint_order
                    .push(JointRef::Prismatic(engine_joint_index));
            }
            CachedJoint::Distance {
                ba,
                bb,
                aa,
                ab,
                len,
                frequency_hz,
                damping_ratio,
                collide_connected,
            } => {
                let engine_body_a = resolve_body(*ba);
                let engine_body_b = resolve_body(*bb);
                let engine_joint_index = world.distance_joints.len();
                world.distance_joints.push(DistanceJoint {
                    a: engine_body_a,
                    b: Some(engine_body_b),
                    local_a: *aa,
                    local_b: *ab,
                    length: *len,
                    frequency_hz: *frequency_hz,
                    damping_ratio: *damping_ratio,
                    collide_connected: *collide_connected,
                    impulse: 0.0,
                    is_grapple: false,
                    u: V2::default(),
                    mass: 0.0,
                    gamma: 0.0,
                    bias: 0.0,
                });
                joint_handles[joint_index] = Some(JointHandle::Distance(engine_joint_index));
                world
                    .joint_order
                    .push(JointRef::Distance(engine_joint_index));
            }
            CachedJoint::Gear { .. } => {}
        }
    }

    // Joints (pass 2: gears).
    for (joint_index, cached_joint) in cache.joints.iter().enumerate() {
        let Some(CachedJoint::Gear { ja, jb, ratio }) = cached_joint else {
            continue;
        };
        let gear_joint_a = *ja;
        let gear_joint_b = *jb;
        let (Some(handle_1), Some(handle_2)) = (
            joint_handles.get(gear_joint_a).copied().flatten(),
            joint_handles.get(gear_joint_b).copied().flatten(),
        ) else {
            continue;
        };
        let (body_a, ground1, local_anchor1) = match handle_1 {
            JointHandle::Revolute(i) => (
                world.revolute_joints[i].a,
                world.revolute_joints[i].b,
                world.revolute_joints[i].local_a,
            ),
            JointHandle::Prismatic(i) => (
                world.prismatic_joints[i].a,
                world.prismatic_joints[i].b,
                world.prismatic_joints[i].local_anchor_a,
            ),
            _ => continue,
        };
        let (body_b, ground2, local_anchor2) = match handle_2 {
            JointHandle::Revolute(i) => (
                world.revolute_joints[i].a,
                world.revolute_joints[i].b,
                world.revolute_joints[i].local_a,
            ),
            JointHandle::Prismatic(i) => (
                world.prismatic_joints[i].a,
                world.prismatic_joints[i].b,
                world.prismatic_joints[i].local_anchor_a,
            ),
            _ => continue,
        };
        let ratio = *ratio;
        let coord_1 = world.gear_coord_inverse(h1_gear_ref(handle_1));
        let coord_2 = world.gear_coord_inverse(h1_gear_ref(handle_2));
        let engine_joint_index = world.gear_joints.len();
        world.gear_joints.push(GearJoint {
            joint1: h1_gear_ref(handle_1),
            joint2: h1_gear_ref(handle_2),
            ratio,
            constant: coord_1 + ratio * coord_2,
            body_a,
            body_b,
            ground1,
            ground2,
            local_anchor1,
            local_anchor2,
            impulse: 0.0,
            mass: 0.0,
            j_lin_a: V2::default(),
            j_ang_a: 0.0,
            j_lin_b: V2::default(),
            j_ang_b: 0.0,
        });
        joint_handles[joint_index] = Some(JointHandle::Gear);
        world.joint_order.push(JointRef::Gear(engine_joint_index));
    }

    // Swing (grapple) joints from input disc swings.
    for (i, disc) in discs.iter().enumerate() {
        let Some(disc) = disc else { continue };
        if !disc.grappling {
            continue;
        }
        let Some(swing_json) = discs_in[i].get("swing") else {
            continue;
        };
        if !swing_json.is_object() {
            continue;
        }
        let anchor_map_body_index = vi(swing_json, "b") as usize;
        let Some(Some(map_body)) = map_bodies.get(anchor_map_body_index).copied() else {
            continue;
        };
        let local_anchor = swing_json
            .get("p")
            .and_then(Value::as_array)
            .map(|a| V2::new(a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0)))
            .unwrap_or_default();
        let rope_length = vf(swing_json, "l");
        let world_anchor =
            world.bodies[map_body].pos + local_anchor.rotated(world.bodies[map_body].angle);
        let anchor_distance = (world_anchor - world.bodies[disc.body_index].pos).len();
        let frequency_hz = if anchor_distance < rope_length {
            0.01
        } else {
            2.0
        };
        let distance_joint_index = world.distance_joints.len();
        world.distance_joints.push(DistanceJoint {
            a: disc.body_index,
            b: Some(map_body),
            local_a: V2::default(),
            local_b: local_anchor,
            length: rope_length,
            frequency_hz: frequency_hz,
            damping_ratio: 0.0,
            collide_connected: true,
            impulse: 0.0,
            is_grapple: true,
            u: V2::default(),
            mass: 0.0,
            gamma: 0.0,
            bias: 0.0,
        });
        world
            .joint_order
            .push(JointRef::Distance(distance_joint_index));
    }

    // Projectiles (arrows).
    let mut arrow_bodies: Vec<Option<usize>> = vec![None; projectiles_in.len()];
    for (projectile_index, projectile_json) in projectiles_in.iter().enumerate() {
        if !projectile_json.is_object() {
            continue;
        }
        let velocity_x = vf(projectile_json, "xv");
        let velocity_y = vf(projectile_json, "yv");
        let speed = (velocity_x * velocity_x + velocity_y * velocity_y).sqrt();
        let (angle, angular_velocity) = if speed > 4.0 {
            (safe_atan2(velocity_y, velocity_x), 0.0)
        } else {
            (vf(projectile_json, "a"), vf(projectile_json, "av"))
        };
        let mut body = Body {
            kind: BodyKind::Dynamic,
            name: arrow_body_name(),
            fixtures: world.take_fixture_vec(),
            pos: V2::new(vf(projectile_json, "x"), vf(projectile_json, "y")),
            angle,
            vel: V2::new(velocity_x, velocity_y),
            ang_vel: angular_velocity,
            damping_lin: 0.0,
            damping_ang: 0.0,
            fixed_rotation: false,
            bullet: true,
            is_arrow: true,
            arrow_owner: vi(projectile_json, "did") as i32,
            arrow_team: vi(projectile_json, "team") as u32,
            arrow_fte: vi(projectile_json, "fte"),
            ..Body::default()
        };
        body.fixtures.push(Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(V2::default(), V2::new(0.5, 0.25), 0.0)),
            color: 0xffd34d,
            density: 2.5,
            friction: 0.5,
            restitution: 1.0,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: false,
            inner_grapple: false,
            cap_zone: false,
            cap_type: -1,
            cap_id: -1,
            vtolwing: false,
            cat_bits: 0,
            mask_bits: 0,
            filter_cat: 0,
            filter_mask: 0,
            static_aabb: None,
        });
        if body.fixtures.capacity() < 1 {
            body.fixtures.reserve(1);
        }
        let engine_body_index = world.add_body(body);
        arrow_bodies[projectile_index] = Some(engine_body_index);
    }

    // ---- Per-disc input actions (reference `fn` loop) ----
    let mut new_projectiles: Vec<Value> = Vec::new();
    engine_to_map.clear();
    engine_to_map.resize(world.bodies.len(), None);
    for (mi, &eb) in map_bodies.iter().enumerate() {
        if let Some(e) = eb {
            engine_to_map[e] = Some(mi);
        }
    }
    if unfreeze_timer_in == -1 {
        for i in 0..discs.len() {
            let Some(disc) = discs[i].clone() else {
                continue;
            };
            let Some(input) = inputs.get(i).copied().flatten() else {
                continue;
            };
            let disc_in = &discs_in[i];
            let disc_body_index = disc.body_index;
            let disc_scale = (std::f64::consts::PI * disc.radius * disc.radius)
                / (std::f64::consts::PI * 1.0 * 1.0);
            // Movement force.
            if mode == "b"
                || mode == "bs"
                || mode == "sp"
                || (mode == "ar" && disc.draw_strength == 0.0)
                || (mode == "ard" && disc.draw_strength == 0.0)
            {
                let mut move_force = 12.0f64;
                if vb(map_settings, "fl") {
                    move_force = 20.0;
                }
                move_force *= disc_scale;
                let mut force = V2::default();
                if input.up {
                    force.y = -move_force;
                } else if input.down {
                    force.y = move_force;
                }
                if input.left {
                    force.x = -move_force;
                } else if input.right {
                    force.x = move_force;
                }
                if input.action {
                    force *= 0.7;
                }
                world.bodies[disc_body_index].force += force;
            }
            // VTOL impulses.
            if mode == "v" {
                let angle = world.bodies[disc_body_index].angle;
                let mut main_thrust = V2::new(0.0, -0.8 * disc_scale).rotated(angle);
                let mut small_thrust = V2::new(0.0, (-0.8 * disc_scale) * 0.2).rotated(angle);
                let foot1 = world.bodies[disc_body_index].pos
                    + V2::new(-1.0 * disc_scale, 0.0).rotated(angle);
                let foot2 = world.bodies[disc_body_index].pos
                    + V2::new(1.0 * disc_scale, 0.0).rotated(angle);
                let state_name = if input.up {
                    if input.left {
                        "right"
                    } else if input.right {
                        "left"
                    } else {
                        "both"
                    }
                } else if input.down {
                    if input.left {
                        "downright"
                    } else if input.right {
                        "downleft"
                    } else {
                        "downboth"
                    }
                } else if input.left && input.right {
                    "both"
                } else if input.left {
                    "right"
                } else if input.right {
                    "left"
                } else {
                    "none"
                };
                match state_name {
                    "both" => {
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 3;
                    }
                    "left" => {
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 1;
                    }
                    "right" => {
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 2;
                    }
                    "downboth" => {
                        main_thrust = -main_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 4;
                    }
                    "downleft" => {
                        main_thrust = -main_thrust;
                        small_thrust = -small_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 5;
                    }
                    "downright" => {
                        main_thrust = -main_thrust;
                        small_thrust = -small_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot2);
                        discs[i].as_mut().unwrap().vtol_state = 6;
                    }
                    "none" => {
                        discs[i].as_mut().unwrap().vtol_state = 0;
                    }
                    _ => {}
                }
            }
            // Arrows draw/release.
            if mode == "ar" || mode == "ard" {
                if input.action2 {
                    let disc_state = discs[i].as_mut().unwrap();
                    if disc_state.stamina == 1000.0 {
                        if disc_state.draw_strength == 0.0 {
                            disc_state.draw_strength = 1.0;
                        } else {
                            disc_state.draw_strength += 1.0;
                            if disc_state.draw_strength > 100.0 {
                                disc_state.draw_strength = 100.0;
                            }
                        }
                        if input.left {
                            disc_state.aim_angle_deg -= 5.0;
                        }
                        if input.right {
                            disc_state.aim_angle_deg += 5.0;
                        }
                        if disc_state.aim_angle_deg < 0.0 {
                            disc_state.aim_angle_deg += 360.0;
                        }
                        if disc_state.aim_angle_deg >= 360.0 {
                            disc_state.aim_angle_deg -= 360.0;
                        }
                    }
                } else {
                    let disc_state = &mut discs[i].as_mut().unwrap();
                    if disc_state.draw_strength != 0.0 {
                        let angle = disc_state.aim_angle_deg * (std::f64::consts::PI / 180.0);
                        let arrow_x = vf(disc_in, "x") + safe_cos(angle) * 1.0;
                        let arrow_y = vf(disc_in, "y") + safe_sin(angle) * 1.0;
                        let speed = 15.0 + disc_state.draw_strength;
                        new_projectiles.push(json!({
                            "x": arrow_x, "y": arrow_y, "a": angle, "av": 0,
                            "did": i,
                            "xv": safe_cos(angle) * speed,
                            "yv": safe_sin(angle) * speed,
                            "fte": 150, "type": "arrow", "team": disc_state.team,
                        }));
                        disc_state.stamina = 500.0;
                        disc_state.draw_strength = 0.0;
                    }
                }
            }
            // Ray-cast boost when pressing up near a surface.
            if input.up && world.bodies[disc_body_index].vel.y.abs() < 4.0 {
                let ray_start = V2::new(vf(disc_in, "x"), vf(disc_in, "y"));
                let ray_end = V2::new(vf(disc_in, "x"), vf(disc_in, "y") + (disc.radius + 0.15));
                let mut ray_hits: Vec<(f64, usize, usize)> = Vec::new();
                for (body_index, body) in world.bodies.iter().enumerate() {
                    if !body.enabled || !body.grapple_target || body.force_zone.enabled {
                        continue;
                    }
                    for (fixture_index, fixture) in body.fixtures.iter().enumerate() {
                        if fixture.cap_zone || fixture.death || !body.collide_players {
                            continue;
                        }
                        if let Some(hit_fraction) =
                            ray_fixture_fraction(fixture, body.pos, body.angle, ray_start, ray_end)
                        {
                            ray_hits.push((hit_fraction, body_index, fixture_index));
                        }
                    }
                }
                ray_hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                if !ray_hits.is_empty() {
                    world.bodies[disc_body_index].vel.y -= 10.0;
                }
            }
            // Grapple attach (sp).
            if discs_in[i]
                .get("swing")
                .map(|v| truthy(Some(v)))
                .unwrap_or(false)
                == false
                && input.action2
                && mode == "sp"
                && disc.stamina > 500.0
            {
                let disc_position = V2::new(vf(disc_in, "x"), vf(disc_in, "y"));
                let grapple_range = 10.0f64;
                let mut candidates: Vec<(f64, usize, usize, V2, V2)> = Vec::new();
                for (body_index, body) in world.bodies.iter().enumerate() {
                    if !body.enabled || !body.grapple_target || body.force_zone.enabled {
                        continue;
                    }
                    let (min_corner, max_corner) = body.compute_aabb();
                    if max_corner.x < disc_position.x - grapple_range
                        || min_corner.x > disc_position.x + grapple_range
                        || max_corner.y < disc_position.y - grapple_range
                        || min_corner.y > disc_position.y + grapple_range
                    {
                        continue;
                    }
                    for (fixture_index, fixture) in body.fixtures.iter().enumerate() {
                        if fixture.cap_zone || fixture.no_grapple {
                            continue;
                        }
                        match fixture.shape.as_ref() {
                            LocalShape::Circle { c, r } => {
                                let world_center = body.pos + c.rotated(body.angle);
                                let delta = world_center - disc_position;
                                let length = delta.len();
                                if length <= 0.0 {
                                    continue;
                                }
                                let world_point = disc_position + delta * ((length - *r) / length);
                                let distance = length - *r;
                                if distance < grapple_range {
                                    candidates.push((
                                        distance,
                                        body_index,
                                        fixture_index,
                                        world_point,
                                        world_center,
                                    ));
                                }
                            }
                            _ => {
                                let vertices = local_shape_verts(&fixture.shape);
                                for vertex_index in 0..vertices.len() {
                                    let segment_start =
                                        body.pos + vertices[vertex_index].rotated(body.angle);
                                    let segment_end = body.pos
                                        + vertices[(vertex_index + 1) % vertices.len()]
                                            .rotated(body.angle);
                                    let world_point = closest_on_segment(
                                        disc_position,
                                        segment_start,
                                        segment_end,
                                    );
                                    let distance = (world_point - disc_position).len();
                                    if distance < grapple_range {
                                        candidates.push((
                                            distance,
                                            body_index,
                                            fixture_index,
                                            world_point,
                                            world_point,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                candidates
                    .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                for (distance, body_index, fixture_index, world_point, _) in candidates {
                    let fixture = &world.bodies[body_index].fixtures[fixture_index];
                    let inside = fixture_test_point(
                        fixture,
                        world.bodies[body_index].pos,
                        world.bodies[body_index].angle,
                        disc_position,
                    );
                    if fixture.inner_grapple || !inside {
                        let local_anchor = (world_point - world.bodies[body_index].pos)
                            .rotated(-world.bodies[body_index].angle);
                        let rope_length = (disc_position - world_point).len();
                        let _ = distance;
                        if let Some(map_body_id) = engine_to_map.get(body_index).copied().flatten()
                        {
                            discs[i].as_mut().unwrap().pending_swing = Some(SwingNew {
                                map_body: map_body_id,
                                local_anchor: [local_anchor.x, local_anchor.y],
                                rope_length,
                            });
                        }
                        break;
                    }
                }
            }
        }
    }

    // ---- Step the world (only when the match is running) ----
    let cache_ref: &StepCache = cache;
    let mut cap_zone_events: Vec<(usize, u32, usize)> = Vec::new();
    let mut team_goal_events: Vec<i32> = Vec::new();
    let mut swing_destroyed: Vec<usize> = Vec::new();
    if unfreeze_timer_in == -1 {
        // Process cap/team-goal/fz geometry before the step as well as inside
        // the contact hook (all in the hook).
        let discs_in_ref = &discs_in;
        let map_bodies_ref = &map_bodies;
        let discs_mut = &mut discs;
        let cap_zone_events_ref = &mut cap_zone_events;
        let team_goal_events_ref = &mut team_goal_events;
        let swing_destroyed_ref = &mut swing_destroyed;
        world.step_with_begin(
            TICK_DT,
            world.velocity_iterations,
            world.position_iterations,
            |world_state| {
                // --- BeginContact effects on enabled touching touching_contacts ---
                {
                    let world_ref: &World = world_state;
                    for contact in &world_ref.contacts {
                        begin_contact_effects(
                            world_ref,
                            discs_mut,
                            swing_destroyed_ref,
                            mode,
                            contact.a,
                            contact.fa,
                            contact.b,
                            contact.fb,
                        );
                    }
                    // Death fixtures also trigger when the pair is disabled by game
                    // rules (force_zone_json/capzone): reference checks death before disabling.
                    for &body_index in &world_ref.raw_death_contacts {
                        let disc_id = world_ref.bodies[body_index].disc_id;
                        if let Some(Some(disc_state)) = discs_mut.get_mut(disc_id) {
                            disc_state.death_reason = Some(1);
                        }
                    }
                }

                // --- Geometric events for touching_contacts disabled in BeginContact ---
                // Cap zone type 1: count disc teams.
                for (map_fixture_index, (cap_id, cap_type)) in cap_zone_marks.iter() {
                    if *cap_type != 1 {
                        continue;
                    }
                    let Some(&(cap_map_body_index, cap_fixture_index)) =
                        cache_ref.fixture_owner.get(map_fixture_index)
                    else {
                        continue;
                    };
                    let Some(Some(cap_body)) = map_bodies_ref.get(cap_map_body_index).copied()
                    else {
                        continue;
                    };
                    for (disc_index, disc) in discs_mut.iter().enumerate() {
                        let Some(disc) = disc else { continue };
                        if !world_state.bodies[disc.body_index].is_disc {
                            continue;
                        }
                        // Disc main fixture only (not vtol wings).
                        let mut hit = false;
                        for (disc_fixture_index, disc_fixture) in world_state.bodies
                            [disc.body_index]
                            .fixtures
                            .iter()
                            .enumerate()
                        {
                            if disc_fixture.vtolwing {
                                continue;
                            }
                            if world_state.fixtures_overlap(
                                disc.body_index,
                                disc_fixture_index,
                                cap_body,
                                cap_fixture_index,
                            ) {
                                hit = true;
                                break;
                            }
                        }
                        if hit {
                            cap_zone_events_ref.push((*cap_id as usize, disc.team, disc_index));
                        }
                    }
                }
                // Phys-phys cap zones with capType != 1: team goal event.
                for (map_fixture_index, (_cap_id, cap_type)) in cap_zone_marks.iter() {
                    if *cap_type == 1 {
                        continue;
                    }
                    let Some(&(cap_map_body_index, cap_fixture_index)) =
                        cache_ref.fixture_owner.get(map_fixture_index)
                    else {
                        continue;
                    };
                    let Some(Some(cap_body)) = map_bodies_ref.get(cap_map_body_index).copied()
                    else {
                        continue;
                    };
                    for (other_map_body_index, other_cached) in cache_ref.bodies.iter().enumerate()
                    {
                        if other_map_body_index == cap_map_body_index || other_cached.is_none() {
                            continue;
                        }
                        let Some(Some(other_body_index)) =
                            map_bodies_ref.get(other_map_body_index).copied()
                        else {
                            continue;
                        };
                        if !world_state.collides(cap_body, other_body_index) {
                            continue;
                        }
                        let mut hit = false;
                        for (other_fixture_index, _) in world_state.bodies[other_body_index]
                            .fixtures
                            .iter()
                            .enumerate()
                        {
                            if world_state.fixtures_overlap(
                                cap_body,
                                cap_fixture_index,
                                other_body_index,
                                other_fixture_index,
                            ) {
                                hit = true;
                                break;
                            }
                        }
                        if hit {
                            team_goal_events_ref.push(*cap_type);
                        }
                    }
                }
                let _ = discs_in_ref;

                // --- Freeze / force zones (force_zone_json) ---
                for (other_map_body_index, cached_body) in cache_ref.bodies.iter().enumerate() {
                    let Some(cached_body) = cached_body else {
                        continue;
                    };
                    if !(cached_body.has_force_zone && cached_body.force_zone.enabled) {
                        continue;
                    }
                    let force_zone = &cached_body.force_zone;
                    let Some(Some(zone_body_index)) =
                        map_bodies_ref.get(other_map_body_index).copied()
                    else {
                        continue;
                    };
                    let zone_position = world_state.bodies[zone_body_index].pos;
                    let zone_angle = world_state.bodies[zone_body_index].angle;
                    for other_body_index in 0..world_state.bodies.len() {
                        if other_body_index == zone_body_index
                            || !world_state.bodies[other_body_index].enabled
                        {
                            continue;
                        }
                        if !world_state.collides(zone_body_index, other_body_index) {
                            continue;
                        }
                        // Count overlapping fixture pairs.
                        let mut overlap_count = 0usize;
                        for zone_fixture_index in
                            0..world_state.bodies[zone_body_index].fixtures.len()
                        {
                            for other_fixture_index in
                                0..world_state.bodies[other_body_index].fixtures.len()
                            {
                                if world_state.fixtures_overlap(
                                    zone_body_index,
                                    zone_fixture_index,
                                    other_body_index,
                                    other_fixture_index,
                                ) {
                                    overlap_count += 1;
                                }
                            }
                        }
                        if overlap_count == 0 {
                            continue;
                        }
                        let mut force = V2::new(force_zone.force_x, force_zone.force_y);
                        let force_type = force_zone.force_type;
                        if force_type == 1 {
                            let cos_angle = safe_cos(zone_angle);
                            let sin_angle = safe_sin(zone_angle);
                            force = V2::new(
                                force.x * cos_angle - force.y * sin_angle,
                                force.x * sin_angle + force.y * cos_angle,
                            );
                        } else if force_type == 2 || force_type == 3 {
                            let radial_strength = force_zone.radial_force;
                            let radial_magnitude = if force_type == 2 {
                                -radial_strength
                            } else {
                                radial_strength
                            };
                            let other_pos = world_state.bodies[other_body_index].pos;
                            let mut radial_direction = V2::new(
                                zone_position.x - other_pos.x,
                                zone_position.y - other_pos.y,
                            );
                            radial_direction = norm_exact(radial_direction) * radial_magnitude;
                            force = radial_direction;
                        }
                        let other_body = &world_state.bodies[other_body_index];
                        let applies = (other_body.is_disc && force_zone.affects_discs)
                            || (other_body.is_arrow && force_zone.affects_arrows)
                            || (other_body.grapple_target && force_zone.affects_platforms);
                        if applies {
                            let total_force = force * (overlap_count as f64);
                            world_state.bodies[other_body_index].force += total_force;
                        }
                    }
                }
            },
        );
        // Reference `b2World.SolveTOI` calls `minContact.Update(listener)` when
        // a candidate first becomes touching during continuous collision, which
        // fires `BeginContact` (death fixtures, disc collisions, arrows).
        for &(contact_index, fixture_a, contact_j, fixture_b) in &world.toi_begin_contacts {
            begin_contact_effects(
                &world,
                &mut discs,
                &mut swing_destroyed,
                mode,
                contact_index,
                fixture_a,
                contact_j,
                fixture_b,
            );
        }
    }

    // ---- PostSolve events (reference b2Island.Report -> PostSolve) ----
    let mut shake = V2::default();
    let mut sounds: Vec<Value> = Vec::new();
    {
        let map_fixture_index = |engine_body: usize, fixture_index: usize| -> i64 {
            engine_to_map
                .get(engine_body)
                .copied()
                .flatten()
                .and_then(|map_bi| cache_ref.bodies.get(map_bi).and_then(Option::as_ref))
                .and_then(|body| body.fixtures.get(fixture_index))
                .map(|fixture| fixture.map_fixture_index as i64)
                .unwrap_or(-1)
        };
        for post_impulse in &world.post_impulses {
            let body_a = &world.bodies[post_impulse.a];
            let body_b = &world.bodies[post_impulse.b];
            let a_disc = body_a.is_disc;
            let b_disc = body_b.is_disc;
            let a_arrow = body_a.is_arrow;
            let b_arrow = body_b.is_arrow;
            let a_phys = !a_disc && !a_arrow;
            let b_phys = !b_disc && !b_arrow;
            if a_disc && b_disc {
                let impulse_magnitude = post_impulse.normal_impulse * 1.3;
                if impulse_magnitude > 3.5 {
                    sounds.push(json!([
                        "discDisc",
                        impulse_magnitude,
                        body_a.disc_id as i64,
                        body_b.disc_id as i64
                    ]));
                }
            }
            if (a_disc && b_phys) || (a_phys && b_disc) {
                let impulse_magnitude = post_impulse.normal_impulse * 1.2;
                let (disc_id, fixture_id) = if a_disc {
                    if let Some(Some(disc_state)) = discs.get_mut(body_a.disc_id) {
                        disc_state.accumulated_impulse += post_impulse.normal_impulse;
                    }
                    (
                        body_a.disc_id,
                        map_fixture_index(post_impulse.b, post_impulse.fb),
                    )
                } else {
                    if let Some(Some(disc_state)) = discs.get_mut(body_b.disc_id) {
                        disc_state.accumulated_impulse += post_impulse.normal_impulse;
                    }
                    (
                        body_b.disc_id,
                        map_fixture_index(post_impulse.a, post_impulse.fa),
                    )
                };
                let angle =
                    crate::game::physics::safe_atan2(post_impulse.normal.y, post_impulse.normal.x);
                if impulse_magnitude > 4.5 {
                    sounds.push(json!([
                        "platBounce",
                        impulse_magnitude,
                        disc_id as i64,
                        fixture_id,
                        angle,
                        post_impulse.point.x,
                        post_impulse.point.y
                    ]));
                }
            }
            if a_disc || b_disc {
                let mut multiplier = 1.0;
                let mut negate_shake = false;
                if a_disc && b_disc {
                    multiplier = 3.0;
                } else if a_arrow || b_arrow {
                    multiplier = 6.0;
                } else {
                    if a_phys
                        && matches!(
                            world.bodies[post_impulse.a].fixtures[post_impulse.fa]
                                .shape
                                .as_ref(),
                            LocalShape::Circle { .. }
                        )
                    {
                        negate_shake = true;
                    }
                    if b_phys
                        && matches!(
                            world.bodies[post_impulse.b].fixtures[post_impulse.fb]
                                .shape
                                .as_ref(),
                            LocalShape::Circle { .. }
                        )
                    {
                        negate_shake = true;
                    }
                }
                let strength = post_impulse.normal_impulse * 0.012 * multiplier;
                let offset_x = post_impulse.normal.x * strength;
                let offset_y = post_impulse.normal.y * strength;
                let minus_x = post_impulse.point.x - offset_x;
                let minus_y = post_impulse.point.y - offset_y;
                let plus_x = post_impulse.point.x + offset_x;
                let plus_y = post_impulse.point.y + offset_y;
                let mut shake_dx = minus_x - plus_x;
                let mut shake_dy = minus_y - plus_y;
                let max_shake = 40.0;
                if shake_dx.abs() > max_shake {
                    shake_dx = if shake_dx < 0.0 {
                        -max_shake
                    } else {
                        max_shake
                    };
                }
                if shake_dy.abs() > max_shake {
                    shake_dy = if shake_dy < 0.0 {
                        -max_shake
                    } else {
                        max_shake
                    };
                }
                if negate_shake {
                    shake_dx = -shake_dx;
                    shake_dy = -shake_dy;
                }
                shake.x += shake_dx;
                shake.y += shake_dy;
            }
        }
    }

    // ---- capZones update & kills ----
    let mut cap_zones_out: Vec<Value> = cap_zones_owned;
    for cap_zone_out in cap_zones_out.iter_mut() {
        if !cap_zone_out.is_object() {
            *cap_zone_out = Value::Null;
            continue;
        }
        if let Value::Object(m) = cap_zone_out {
            for (key, default) in [
                ("ty", 1.0),
                ("p", 0.0),
                ("l", 300.0),
                ("i", -1.0),
                ("o", -1.0),
                ("ot", -1.0),
                ("f", -1.0),
            ] {
                if !m.contains_key(key) {
                    m.insert(key.to_string(), Value::from(default));
                }
            }
            m.retain(|key, _| matches!(key.as_str(), "ty" | "p" | "l" | "i" | "o" | "ot" | "f"));
        }
    }
    // list_19[capID][team] = {count, players}
    let mut cap_zone_counts: HashMap<usize, HashMap<u32, (i64, Vec<usize>)>> = HashMap::new();
    for (cap_id, team, disc_id) in &cap_zone_events {
        let team_entry = cap_zone_counts
            .entry(*cap_id)
            .or_default()
            .entry(*team)
            .or_insert((0, Vec::new()));
        team_entry.0 += 1;
        team_entry.1.push(*disc_id);
    }
    for (cap_zone_index, cap_zone_out) in cap_zones_out.iter_mut().enumerate() {
        if !cap_zone_out.is_object() {
            continue;
        }
        let Some(team_contacts) = cap_zone_counts.get(&cap_zone_index) else {
            continue;
        };
        if vi(cap_zone_out, "f") == -1 && !team_contacts.is_empty() {
            let mut occupying_groups = 0i64;
            let mut occupying_players = 0i64;
            let owner = vi(cap_zone_out, "o");
            let mut last_occupant: Option<usize> = None;
            let mut max_team = 0u32;
            for team_id in team_contacts.keys() {
                max_team = max_team.max(*team_id);
            }
            for team_id in 0..=max_team {
                if let Some(team_entry) = team_contacts.get(&team_id) {
                    if team_id == 1 {
                        occupying_groups += team_entry.0;
                        occupying_players += team_entry.0;
                        if let Some(&player_id) = team_entry.1.first() {
                            last_occupant = Some(player_id);
                        }
                    } else {
                        occupying_groups += 1;
                        occupying_players += team_entry.0;
                        if let Some(&player_id) = team_entry.1.first() {
                            last_occupant = Some(player_id);
                        }
                    }
                }
            }
            if occupying_groups > 1 {
                if let Some(ffa_entry) = team_contacts.get(&1) {
                    let owner_in = ffa_entry
                        .1
                        .iter()
                        .any(|&player_id| player_id as i64 == owner);
                    if !owner_in {
                        let progress = vf(cap_zone_out, "p") - occupying_players as f64;
                        set(cap_zone_out, "p", json!(progress.max(0.0)));
                    }
                }
            } else if occupying_groups == 1 {
                if let Some(player_id) = last_occupant {
                    let team = discs_in
                        .get(player_id)
                        .map(|disc_state| vi(disc_state, "team"))
                        .unwrap_or(1);
                    let owner_key: i64 = if team == 1 { player_id as i64 } else { team };
                    if owner == -1 {
                        set(cap_zone_out, "p", json!(1));
                        set(cap_zone_out, "o", json!(owner_key));
                        set(cap_zone_out, "ot", json!(team));
                    } else if owner_key != owner {
                        let decrease = if teams_enabled {
                            team_contacts
                                .get(&(owner_key as u32))
                                .map(|team_entry| team_entry.0)
                                .unwrap_or(1)
                        } else {
                            1
                        };
                        let mut progress = vf(cap_zone_out, "p") - decrease as f64;
                        if progress <= 0.0 {
                            progress = 0.0;
                            set(cap_zone_out, "o", json!(owner_key));
                            set(cap_zone_out, "ot", json!(team));
                        }
                        set(cap_zone_out, "p", json!(progress));
                    } else {
                        let increase = if teams_enabled {
                            team_contacts
                                .get(&(owner_key as u32))
                                .map(|team_entry| team_entry.0)
                                .unwrap_or(1)
                        } else {
                            1
                        };
                        let mut progress = vf(cap_zone_out, "p") + increase as f64;
                        let limit = vf(cap_zone_out, "l");
                        if progress > limit {
                            progress = limit;
                        }
                        set(cap_zone_out, "p", json!(progress));
                    }
                }
            }
        }
    }
    // Completion kills.
    for cap_zone_out in cap_zones_out.iter_mut() {
        if !cap_zone_out.is_object() {
            continue;
        }
        if vf(cap_zone_out, "p") >= vf(cap_zone_out, "l") {
            let completion_timer = vi(cap_zone_out, "f");
            if completion_timer == -1 {
                set(cap_zone_out, "f", json!(20));
            } else if completion_timer != 0 {
                set(cap_zone_out, "f", json!(completion_timer - 1));
            } else if completion_timer == 0 {
                let owner_disc = vi(cap_zone_out, "o");
                let owner_team = vi(cap_zone_out, "ot");
                for (disc_index, disc) in discs.iter_mut().enumerate() {
                    if let Some(disc_state) = disc {
                        if owner_team == 1 {
                            if disc_index as i64 != owner_disc {
                                disc_state.death_reason = Some(3);
                            }
                        } else if disc_state.team as i64 != owner_team {
                            disc_state.death_reason = Some(3);
                        }
                    }
                }
            }
        }
    }
    // Team goal kills (last team standing via capType).
    for team_id in team_goal_events.iter() {
        for disc in discs.iter_mut().flatten() {
            if disc.team as i64 != *team_id as i64 {
                disc.death_reason = Some(3);
            }
        }
    }

    // ---- Out-of-bounds deaths (type 4) ----
    for disc in discs.iter_mut().flatten() {
        let pos = world.bodies[disc.body_index].pos;
        let too_low = pos.y > 500.0 / ppm;
        let center = V2::new(365.0 / ppm, 250.0 / ppm);
        let too_far = (pos - center).len() > 850.0 / ppm;
        if too_low || too_far {
            disc.death_reason = Some(4);
        }
    }

    // ---- Round end / last team standing ----
    let respawn_enabled = vb(map_settings, "re");
    let mut alive_count = 0i64;
    let mut last_alive: i64 = -1;
    let mut last_alive_team: i64 = -1;
    let mut alive_teams: Vec<i64> = Vec::new();
    for (i, disc) in discs.iter().enumerate() {
        let Some(disc_state) = disc else { continue };
        let alive = match disc_state.death_reason {
            None => true,
            Some(reason) => respawn_enabled && reason != 3,
        };
        if alive {
            alive_count += 1;
            last_alive = i as i64;
            last_alive_team = disc_state.team as i64;
            let max = disc_state.team as usize;
            if alive_teams.len() <= max {
                alive_teams.resize(max + 1, 0);
            }
            if alive_teams[max] == 0 {
                alive_teams[max] = 1;
            }
            // count team occurrences separately below
        }
    }
    // Proper alive/total team group counts.
    let mut alive_team_groups: HashMap<u32, i64> = HashMap::new();
    let mut alive_total = 0i64;
    for disc in discs.iter().flatten() {
        let alive = match disc.death_reason {
            None => true,
            Some(reason) => respawn_enabled && reason != 3,
        };
        if alive {
            alive_total += 1;
            *alive_team_groups.entry(disc.team).or_insert(0) += 1;
        }
    }
    let alive = alive_total;
    let total = discs_in.iter().filter(|d| d.is_object()).count() as i64;
    let mut total_team_groups: HashMap<i64, i64> = HashMap::new();
    for disc_json in discs_in.iter().filter(|disc_json| disc_json.is_object()) {
        *total_team_groups.entry(vi(disc_json, "team")).or_insert(0) += 1;
    }
    let alive_groups = alive_team_groups.len() as i64;
    let total_groups = total_team_groups.len() as i64;
    let mut round_end = false;
    let mut score_last = false;
    let mut score_winner: i64 = -1;
    if !teams_enabled {
        if alive == 1 && total > 1 {
            round_end = true;
            score_last = true;
        }
        if alive == 0 && total == 1 {
            round_end = true;
        }
        if alive == 0 && total > 1 {
            round_end = true;
            score_winner = -1;
        }
        if score_last {
            score_winner = last_alive;
        }
    } else {
        if alive_groups == 1 && total_groups > 1 {
            round_end = true;
            score_last = true;
            score_winner = last_alive_team;
        }
        if alive_groups == 0 && total_groups == 1 {
            round_end = true;
        }
        if alive_groups == 0 && total_groups > 1 {
            round_end = true;
            score_winner = -1;
        }
    }
    let _ = (alive_count, last_alive, alive_teams);

    // ---- Output state ----
    // Reuse the previous state object (its scalar keys and capacity are still
    // present) to avoid rebuilding the top-level map every tick.
    let mut out = previous;
    set(
        &mut out,
        "ms",
        if ms_present {
            ms_owned
        } else {
            Value::Object(Map::new())
        },
    );
    if let Some(Value::Object(shake_map)) = out.get_mut("shk") {
        set_in_map(shake_map, "x", Value::from(shake.x));
        set_in_map(shake_map, "y", Value::from(shake.y));
    } else {
        let mut shake_obj = Map::with_capacity(2);
        shake_obj.insert("x".into(), Value::from(shake.x));
        shake_obj.insert("y".into(), Value::from(shake.y));
        set(&mut out, "shk", Value::Object(shake_obj));
    }
    set(&mut out, "capZones", Value::Array(cap_zones_out));
    set(&mut out, "rl", Value::from(round_ticks_in + 1));
    set(
        &mut out,
        "sts",
        if sounds.is_empty() {
            Value::Null
        } else {
            Value::Array(sounds)
        },
    );
    let mut unfreeze_timer_out = unfreeze_timer_in;
    if unfreeze_timer_out > -1 {
        unfreeze_timer_out -= 1;
    }
    set(&mut out, "ftu", Value::from(unfreeze_timer_out));

    // physics skeleton.
    let mut shrink_states_out: Vec<Value> = Vec::new();
    if unfreeze_timer_out <= 0 {
        for shrink in &cache_ref.shrink_shapes {
            let existing = shrink_values.get(&shrink.index).copied();
            if !shrink.is_circle {
                let mut width = match existing {
                    Some(v) => v,
                    None => shrink.base,
                };
                width -= 0.015 * 2.0;
                if width < 0.5 * 2.0 {
                    width = 0.5 * 2.0;
                }
                shrink_states_out.push(Value::Array(vec![
                    Value::from(shrink.index as u64),
                    Value::from(width),
                ]));
            } else {
                let mut radius = match existing {
                    Some(v) => v,
                    None => shrink.base,
                };
                radius -= 0.015;
                if radius < 0.5 {
                    radius = 0.5;
                }
                shrink_states_out.push(Value::Array(vec![
                    Value::from(shrink.index as u64),
                    Value::from(radius),
                ]));
            }
        }
    }

    // Physics bodies output (mutated in place to reuse keys/subtrees).
    if let Value::Array(bodies_arr) = &mut bodies_val {
        for (map_body_index, map_body) in bodies_arr.iter_mut().enumerate() {
            if !map_body.is_object() {
                *map_body = Value::Null;
                continue;
            }
            let Some(Some(engine_body_index)) = map_bodies.get(map_body_index).copied() else {
                *map_body = Value::Null;
                continue;
            };
            let engine_body = &world.bodies[engine_body_index];
            if let Value::Object(body_map) = map_body {
                let cached_body = cache_ref
                    .bodies
                    .get(map_body_index)
                    .and_then(Option::as_ref);
                if let Some(cached_body) = cached_body.filter(|c| !c.has_unknown_body_keys) {
                    for (value, key) in body_map.values_mut().zip(cached_body.key_order.iter()) {
                        match key {
                            crate::game::simulation::cache::BodyKey::P => {
                                set_pair_value(value, engine_body.pos.x, engine_body.pos.y)
                            }
                            crate::game::simulation::cache::BodyKey::A => {
                                *value = Value::from(engine_body.angle)
                            }
                            crate::game::simulation::cache::BodyKey::Av => {
                                *value = Value::from(engine_body.ang_vel)
                            }
                            crate::game::simulation::cache::BodyKey::Lv => {
                                set_pair_value(value, engine_body.vel.x, engine_body.vel.y)
                            }
                            crate::game::simulation::cache::BodyKey::Other => {}
                        }
                    }
                } else {
                    set_pair_in_map(body_map, "p", engine_body.pos.x, engine_body.pos.y);
                    set_in_map(body_map, "a", Value::from(engine_body.angle));
                    set_in_map(body_map, "av", Value::from(engine_body.ang_vel));
                    set_pair_in_map(body_map, "lv", engine_body.vel.x, engine_body.vel.y);
                    body_map.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "p" | "a" | "av" | "lv" | "cf" | "fx" | "fz" | "s"
                        )
                    });
                }
            }
        }
    }

    // Physics joints output (update p/lpj state, then break force).
    let mut joints_out: Vec<Value> = match std::mem::take(&mut joints_val) {
        Value::Array(v) => v,
        _ => Vec::new(),
    };
    for (joint_index, joint_json) in joints_out.iter_mut().enumerate() {
        if !joint_json.is_object() {
            continue;
        }
        let type_name = joint_json.get("type").and_then(Value::as_str).unwrap_or("");
        if type_name == "p" {
            if let Some(Some(JointHandle::Prismatic(prismatic_index))) =
                joint_handles.get(joint_index).copied()
            {
                let prismatic_joint = &world.prismatic_joints[prismatic_index];
                if let PrismaticGameplay::AutoReverse { change_side, .. } = prismatic_joint.gameplay
                {
                    set(joint_json, "cs", Value::from(change_side));
                }
                if let Some(joint_def_json) = joint_json.get_mut("d") {
                    set(
                        joint_def_json,
                        "ms",
                        Value::from(prismatic_joint.motor_speed),
                    );
                }
            }
        } else if type_name == "lpj" {
            if let Some(Some(JointHandle::Prismatic(prismatic_index))) =
                joint_handles.get(joint_index).copied()
            {
                let prismatic_joint = &world.prismatic_joints[prismatic_index];
                set(joint_json, "pms", Value::from(prismatic_joint.motor_speed));
            }
        }
    }
    let inv_dt = 30.0f64;
    let mut broken: Vec<usize> = Vec::new();
    for (joint_index, joint_json) in joints_out.iter().enumerate() {
        if !joint_json.is_object() {
            continue;
        }
        let type_name = joint_json.get("type").and_then(Value::as_str).unwrap_or("");
        if type_name == "g" {
            continue;
        }
        let break_force = joint_json
            .get("d")
            .map(|joint_def_json| vf(joint_def_json, "bf"))
            .unwrap_or(0.0);
        if break_force <= 0.0 {
            continue;
        }
        let Some(Some(handle)) = joint_handles.get(joint_index).copied() else {
            continue;
        };
        let force_len = match handle {
            JointHandle::Distance(distance_index) => {
                let distance_joint = &world.distance_joints[distance_index];
                let a_pos = world.bodies[distance_joint.a].pos
                    + distance_joint
                        .local_a
                        .rotated(world.bodies[distance_joint.a].angle);
                let b_pos = match distance_joint.b {
                    Some(other_body) => {
                        world.bodies[other_body].pos
                            + distance_joint
                                .local_b
                                .rotated(world.bodies[other_body].angle)
                    }
                    None => distance_joint.local_b,
                };
                let normal = norm_exact(b_pos - a_pos);
                (normal * (inv_dt * distance_joint.impulse)).len()
            }
            JointHandle::Revolute(revolute_index) => {
                let revolute_joint = &world.revolute_joints[revolute_index];
                let joint_force = V2::new(
                    inv_dt * revolute_joint.impulse[0],
                    inv_dt * revolute_joint.impulse[1],
                );
                joint_force.len()
            }
            JointHandle::Prismatic(prismatic_index) => {
                let prismatic_joint = &world.prismatic_joints[prismatic_index];
                let joint_force = (prismatic_joint.perp * prismatic_joint.impulse[0])
                    + (prismatic_joint.axis
                        * (prismatic_joint.motor_impulse + prismatic_joint.impulse[2]));
                (joint_force * inv_dt).len()
            }
            JointHandle::Gear => 0.0,
        };
        if force_len > break_force {
            broken.push(joint_index);
        }
    }
    for joint_index in &broken {
        if let Some(joint_json) = joints_out.get_mut(*joint_index) {
            *joint_json = Value::Null;
        }
    }
    for joint_index in &broken {
        for joint_json in joints_out.iter_mut() {
            if !joint_json.is_object() {
                continue;
            }
            if joint_json.get("type").and_then(Value::as_str) == Some("g")
                && (vi(joint_json, "ja") as usize == *joint_index
                    || vi(joint_json, "jb") as usize == *joint_index)
            {
                *joint_json = Value::Null;
            }
        }
    }

    set(&mut physics_val, "bodies", bodies_val);
    set(&mut physics_val, "joints", Value::Array(joints_out));
    set(&mut physics_val, "ss", Value::Array(shrink_states_out));
    set(&mut out, "physics", physics_val);

    // ---- discs output + discDeaths ----
    let mut disc_deaths: Vec<Value> = Vec::new();
    for death_json in disc_deaths_in {
        if death_json.is_object() && vi(&death_json, "f") <= 90 {
            let mut updated_death = death_json;
            let death_frame = vi(&updated_death, "f");
            set(&mut updated_death, "f", Value::from(death_frame + 1));
            disc_deaths.push(updated_death);
        }
    }
    let mut discs_out: Vec<Value> = Vec::new();
    for (i, disc) in discs.iter().enumerate() {
        let Some(disc) = disc else { continue };
        let disc_in = &discs_in[i];
        let death_reason = disc.death_reason;
        let include = death_reason.is_none() || (respawn_enabled && death_reason != Some(3));
        if include {
            if discs_out.len() <= i {
                discs_out.resize(i + 1, Value::Null);
            }
            let disc_body = &world.bodies[disc.body_index];
            let mut disc_map = Map::with_capacity(21);
            disc_map.insert("x".into(), Value::from(disc_body.pos.x));
            disc_map.insert("y".into(), Value::from(disc_body.pos.y));
            disc_map.insert(
                "xv".into(),
                Value::from(disc_body.vel.x + disc.extra_velocity_x),
            );
            disc_map.insert(
                "yv".into(),
                Value::from(disc_body.vel.y + disc.extra_velocity_y),
            );
            disc_map.insert("a".into(), Value::from(disc_body.angle));
            disc_map.insert("av".into(), Value::from(disc_body.ang_vel));
            disc_map.insert("a1a".into(), Value::from(disc.stamina));
            disc_map.insert("team".into(), Value::from(disc.team));
            disc_map.insert("a1".into(), Value::from(disc.heavy_pressed));
            disc_map.insert("a2".into(), Value::from(disc.special_pressed));
            disc_map.insert("ni".into(), Value::from(disc.no_interpolation));
            disc_map.insert("sx".into(), Value::from(vf(disc_in, "sx")));
            disc_map.insert("sy".into(), Value::from(vf(disc_in, "sy")));
            disc_map.insert("sxv".into(), Value::from(vf(disc_in, "sxv")));
            disc_map.insert("syv".into(), Value::from(vf(disc_in, "syv")));
            disc_map.insert("ds".into(), Value::from(disc.draw_strength));
            disc_map.insert("da".into(), Value::from(disc.aim_angle_deg));
            disc_map.insert("lhid".into(), Value::from(disc.last_hit_id));
            disc_map.insert("lht".into(), Value::from(disc.last_hit_timer));
            disc_map.insert("vt".into(), Value::from(disc.vtol_state));
            let mut disc_out = Value::Object(disc_map);
            if let Some(spawn_team_info) = disc_in.get("spawnTeamInfo") {
                set(&mut disc_out, "spawnTeamInfo", spawn_team_info.clone());
            }
            if let Some(swing_json) = &disc.pending_swing {
                let mut swing_out = Map::with_capacity(3);
                swing_out.insert("b".into(), Value::from(swing_json.map_body));
                swing_out.insert(
                    "p".into(),
                    Value::Array(vec![
                        Value::from(swing_json.local_anchor[0]),
                        Value::from(swing_json.local_anchor[1]),
                    ]),
                );
                swing_out.insert("l".into(), Value::from(swing_json.rope_length));
                set(&mut disc_out, "swing", Value::Object(swing_out));
            } else if disc.grappling {
                if !swing_destroyed.contains(&i) && disc.accumulated_impulse < 300.0 {
                    if let Some(swing_json) = disc_in.get("swing") {
                        set(&mut disc_out, "swing", swing_json.clone());
                    }
                } else {
                    set(&mut disc_out, "a1a", Value::from(0));
                }
            }
            if death_reason.is_some() && respawn_enabled {
                let spawn_x = vf(&disc_out, "sx");
                let spawn_y = vf(&disc_out, "sy");
                let spawn_velocity_x = vf(&disc_out, "sxv");
                let spawn_velocity_y = vf(&disc_out, "syv");
                set(&mut disc_out, "x", Value::from(spawn_x));
                set(&mut disc_out, "y", Value::from(spawn_y));
                set(&mut disc_out, "xv", Value::from(spawn_velocity_x));
                set(&mut disc_out, "yv", Value::from(spawn_velocity_y));
                set(&mut disc_out, "ni", Value::from(true));
                if let Value::Object(disc_object) = &mut disc_out {
                    disc_object.remove("swing");
                }
            }
            discs_out[i] = disc_out;
        }
        if let Some(death_code) = death_reason {
            let disc_body = &world.bodies[disc.body_index];
            let mut death_map = Map::with_capacity(7);
            death_map.insert("i".into(), Value::from(i as u64));
            death_map.insert("x".into(), Value::from(disc_body.pos.x));
            death_map.insert("y".into(), Value::from(disc_body.pos.y));
            death_map.insert("xv".into(), Value::from(disc_body.vel.x));
            death_map.insert("yv".into(), Value::from(disc_body.vel.y));
            death_map.insert("f".into(), Value::from(0));
            death_map.insert("m".into(), Value::from(death_code));
            let mut death_entry = Value::Object(death_map);
            if death_code == 4 {
                let min_x = 1.0 / ppm;
                let max_x = 729.0 / ppm;
                let min_y = 1.0 / ppm;
                let max_y = 499.0 / ppm;
                let clamped_x = disc_body.pos.x.clamp(min_x, max_x);
                let clamped_y = disc_body.pos.y.clamp(min_y, max_y);
                let angle = if clamped_x == min_x && clamped_y == max_y {
                    -std::f64::consts::PI / 4.0 + 0.25
                } else if clamped_x == max_x && clamped_y == max_y {
                    (-3.0 * std::f64::consts::PI) / 4.0 - 0.25
                } else {
                    safe_atan2(clamped_y - disc_body.pos.y, clamped_x - disc_body.pos.x)
                };
                set(&mut death_entry, "x", Value::from(clamped_x));
                set(&mut death_entry, "y", Value::from(clamped_y));
                set(&mut death_entry, "xv", Value::from(safe_cos(angle) * 20.0));
                set(&mut death_entry, "yv", Value::from(safe_sin(angle) * 20.0));
            }
            disc_deaths.push(death_entry);
        }
    }
    set(&mut out, "discs", Value::Array(discs_out));
    set(&mut out, "discDeaths", Value::Array(disc_deaths));

    // ---- scores, finish timer, last score ----
    let mut scores_out: Vec<Value> = scores_in.to_vec();
    if !teams_enabled {
        for (index, score) in scores_out.iter_mut().enumerate() {
            let is_scored = score.as_f64().map(|v| v >= 0.0).unwrap_or(false);
            if is_scored && is_left(index) {
                *score = Value::Null;
            }
        }
    }
    let mut finish_timer_out: i64;
    let mut last_score_out = last_score_in;
    if finish_timer_in >= 0 {
        finish_timer_out = finish_timer_in - 1;
    } else {
        finish_timer_out = -1;
        if round_end {
            finish_timer_out = 90;
            if score_last {
                let winner_index = score_winner.max(0) as usize;
                if scores_out.len() <= winner_index {
                    scores_out.resize(winner_index + 1, Value::Null);
                }
                let current_score = scores_out[winner_index].as_f64().unwrap_or(0.0);
                if current_score == 0.0 || scores_out[winner_index].is_null() {
                    scores_out[winner_index] = json!(1);
                } else {
                    scores_out[winner_index] = json!(current_score + 1.0);
                }
                last_score_out = score_winner;
            } else {
                last_score_out = -1;
            }
        }
    }
    set(&mut out, "fte", Value::from(finish_timer_out));
    set(&mut out, "scores", Value::Array(scores_out));
    set(&mut out, "lscr", Value::from(last_score_out));

    // ---- players (+ joined) ----
    let mut players_out: Vec<Value> = players_in.to_vec();
    for player in players_out.iter_mut() {
        if player.is_object() && is_left(vi(player, "id") as usize) {
            *player = Value::Null;
        }
    }
    if let Some(joined) = admin.get("playersJoined").and_then(Value::as_array) {
        for joined_player in joined {
            let player_id = vi(joined_player, "id") as usize;
            let team = vi(joined_player, "t");
            if players_out.len() <= player_id {
                players_out.resize(player_id + 1, Value::Null);
            }
            let mut joined_map = Map::with_capacity(2);
            joined_map.insert("id".into(), Value::from(player_id as u64));
            joined_map.insert("team".into(), Value::from(team));
            players_out[player_id] = Value::Object(joined_map);
            if let Some(scores) = out.get_mut("scores").and_then(Value::as_array_mut) {
                if scores.len() <= player_id {
                    scores.resize(player_id + 1, Value::Null);
                }
                scores[player_id] = Value::from(0);
            }
        }
    }
    set(&mut out, "players", Value::Array(players_out));

    // ---- projectiles ----
    let mut projs_out: Vec<Value> = vec![Value::Null; projectiles_in.len()];
    for (projectile_index, projectile_json) in projectiles_in.iter().enumerate() {
        if !projectile_json.is_object() {
            continue;
        }
        let Some(Some(arrow_body_index)) = arrow_bodies.get(projectile_index).copied() else {
            continue;
        };
        let arrow_body = &world.bodies[arrow_body_index];
        let remaining_lifetime = vi(projectile_json, "fte");
        if remaining_lifetime > 0 {
            let mut proj_map = Map::with_capacity(10);
            proj_map.insert("x".into(), Value::from(arrow_body.pos.x));
            proj_map.insert("y".into(), Value::from(arrow_body.pos.y));
            proj_map.insert("a".into(), Value::from(arrow_body.angle));
            proj_map.insert("av".into(), Value::from(arrow_body.ang_vel));
            proj_map.insert("xv".into(), Value::from(arrow_body.vel.x));
            proj_map.insert("yv".into(), Value::from(arrow_body.vel.y));
            proj_map.insert("fte".into(), Value::from(remaining_lifetime - 1));
            proj_map.insert("did".into(), Value::from(vi(projectile_json, "did")));
            proj_map.insert(
                "type".into(),
                projectile_json
                    .get("type")
                    .cloned()
                    .unwrap_or_else(|| Value::from("arrow")),
            );
            proj_map.insert("team".into(), Value::from(vi(projectile_json, "team")));
            projs_out[projectile_index] = Value::Object(proj_map);
        }
    }
    for new_projectile in new_projectiles {
        projs_out.push(new_projectile);
    }
    set(&mut out, "projectiles", Value::Array(projs_out));

    // ---- Round reset (next map) ----
    if finish_timer_in == 0 || admin_player_count == Some(2) {
        let mut safe_ids: Option<Vec<usize>> = None;
        if game_settings.get("gt").and_then(Value::as_i64) == Some(1) {
            if let Some(map_options) = game_settings.get("maps").and_then(Value::as_array) {
                if map_options.len().saturating_sub(1) <= round_count_in as usize {
                    // Winner selection: reference takes the highest score(s).
                    let mut best_score = 0.0f64;
                    let mut winners: Vec<usize> = Vec::new();
                    for (i, score) in scores_in.iter().enumerate() {
                        let score_value = match score.as_f64() {
                            Some(v) => v,
                            None => continue,
                        };
                        if score_value > best_score {
                            best_score = score_value;
                            winners = vec![i];
                        }
                        if score_value == best_score {
                            winners.push(i);
                        }
                    }
                    safe_ids = Some(winners);
                }
            }
        }
        let players_state = out.get("players").cloned().unwrap_or(Value::Null);
        let mut new_state = create_new_state(
            &players_state,
            map,
            seed_in,
            safe_ids.as_deref(),
            game_settings,
            false,
            false,
        );
        set(&mut new_state, "dontInterpolate", Value::from(true));
        let mut carried_scores = scores_in.to_vec();
        if !teams_enabled {
            for (index, score) in carried_scores.iter_mut().enumerate() {
                if score.as_f64().map(|v| v >= 0.0).unwrap_or(false) && is_left(index) {
                    *score = Value::Null;
                }
            }
        }
        set(&mut new_state, "scores", Value::Array(carried_scores));
        set(&mut new_state, "lscr", Value::from(last_score_in));
        if rc_owned.is_some() {
            set(&mut new_state, "rc", Value::from(round_count_in + 1));
        } else {
            set(&mut new_state, "rc", Value::Null);
        }
        cache.scratch = StepScratch {
            map_bodies,
            joint_handles,
            engine_to_map,
            cap_zone_marks,
            discs,
        };
        return new_state;
    }

    if let Some(round_count_value) = rc_owned {
        set(&mut out, "rc", round_count_value);
    }
    if let Value::Object(map) = &mut out {
        map.retain(|key, _| {
            matches!(
                key.as_str(),
                "ms" | "mm"
                    | "shk"
                    | "discs"
                    | "capZones"
                    | "seed"
                    | "rl"
                    | "sts"
                    | "ftu"
                    | "physics"
                    | "discDeaths"
                    | "fte"
                    | "scores"
                    | "lscr"
                    | "players"
                    | "projectiles"
                    | "rc"
            )
        });
    }
    cache.scratch = StepScratch {
        map_bodies,
        joint_handles,
        engine_to_map,
        cap_zone_marks,
        discs,
    };
    cache.world = world;
    out
}
