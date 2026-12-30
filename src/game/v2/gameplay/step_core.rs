//! Typed simulation step operating directly on `SimState`.

use super::rays::*;
use super::runtime::{begin_contact_effects, Disc, JointHandle, StepScratch, SwingNew};
use crate::game::v2::physics::*;
use crate::game::input::SimInput;
use crate::game::v2::map::runtime::{LpjTrigCache, MapRuntime};
use crate::game::v2::map::CompiledJoint as CachedJoint;
use crate::game::v2::state::*;

fn norm_exact(v: V2) -> V2 {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l > 0.0 {
        V2::new(v.x / l, v.y / l)
    } else {
        V2::default()
    }
}

pub(crate) fn step_typed(
    state: &mut V2State,
    inputs: &[Option<SimInput>],
    admin: &AdminState,
    settings: &SimSettings,
    cache: &mut MapRuntime,
    fast_contacts: bool,
) -> StepOutcome {

    let mut scratch_box = cache
        .scratch
        .take()
        .unwrap_or_else(|| Box::<StepScratch>::default());
    let StepScratch {
        map_bodies,
        joint_handles,
        cap_zone_marks,
        discs,
        arrow_bodies,
        new_projectiles,
        cap_zone_events,
        team_goal_events,
        swing_destroyed,
        broken,
        grapple_candidates,
        cap_team_entries,
        body_has_cap,
    } = &mut *scratch_box;

    let mode = settings.mode;
    let teams_enabled = settings.teams;
    let unfreeze_timer_in = state.ftu;
    let finish_timer_in = state.fte;
    let round_count_in = state.rc.and_then(Num::as_json_i64).unwrap_or(0);
    let last_score_in = state.lscr;
    let round_ticks_in = state.rl;
    let seed_in = state.seed;
    let ppm = state.physics.ppm;
    let admin_player_count = admin.player_count;

    // ---- Build runtime disc list ----
    discs.clear();
    if discs.capacity() < state.discs.len() {
        discs.reserve(state.discs.len());
    }
    let balance = &settings.balance;
    for i in 0..state.discs.len() {
        let parse_disc = state.discs[i].as_ref();
        let Some(disc_json) = parse_disc else {
            discs.push(None);
            continue;
        };
        if admin.is_left(i) {
            discs.push(None);
            continue;
        }
        let mut radius = 1.0f64;
        if let Some(&balance_value) = balance.get(i) {
            if balance_value != 0.0 {
                let radius_offset = (balance_value / 100.0).clamp(-0.95, 1.0);
                radius += radius_offset;
            }
        }
        let input = inputs.get(i).copied().flatten();
        let heavy_pressed = input.map(|x| x.action).unwrap_or(false);
        let special_pressed = input.map(|x| x.action2).unwrap_or(false);
        let mut last_hit_id = disc_json.last_hit_id;
        let mut last_hit_timer = disc_json.last_hit_timer;
        if last_hit_timer != 0 {
            last_hit_timer -= 1;
        }
        if last_hit_timer == 0 {
            last_hit_id = -1;
        }
        let grappling = disc_json.swing.is_some() && input.is_some() && special_pressed;
        let mut stamina = disc_json.stamina;
        if mode.is_bonk_or_vtol() {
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
        if mode == Mode::Grapple {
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
        if unfreeze_timer_in == -1 && mode.is_arrows() {
            stamina += 8.0;
            if stamina > 1000.0 {
                stamina = 1000.0;
            }
        }
        let mut grappling_effective = grappling;
        if mode == Mode::Grapple && grappling_effective && stamina < 500.0 {
            grappling_effective = false;
        }
        discs.push(Some(Disc {
            stamina,
            team: disc_json.team as u32,
            extra_velocity_x: 0.0,
            extra_velocity_y: 0.0,
            no_interpolation: false,
            heavy_pressed,
            special_pressed,
            radius,
            draw_strength: disc_json.draw_strength,
            aim_angle_deg: disc_json.aim_angle,
            last_hit_id,
            last_hit_timer,
            vtol_state: disc_json.vtol_state,
            grappling: grappling_effective,
            death_reason: None,
            body_index: usize::MAX,
            accumulated_impulse: 0.0,
            pending_swing: None,
        }));
    }

    // ---- Map cap-zone marks (needed before deciding map body reuse) ----
    let fixtures_len = state.physics.fixtures_len;
    cap_zone_marks.clear();
    if cap_zone_marks.capacity() < state.cap_zones.len() {
        cap_zone_marks.reserve(state.cap_zones.len());
    }
    for (cap_zone_index, cap_zone) in state.cap_zones.iter().enumerate() {
        let Some(cap_zone) = cap_zone else {
            continue;
        };
        let fixture_index = cap_zone.raw_i();
        if fixture_index >= 0 && (fixture_index as usize) < fixtures_len {
            let key = fixture_index as usize;
            let value = (cap_zone_index as i32, cap_zone.raw_ty() as i32);
            if let Some(entry) = cap_zone_marks.iter_mut().find(|(k, _)| *k == key) {
                entry.1 = value;
            } else {
                cap_zone_marks.push((key, value));
            }
        }
    }

    // ---- Decide whether the persistent map body tail can be reused ----
    let bodies_len = state.physics.bodies.len();
    let map_body_count = cache.bodies.iter().filter(|b| b.is_some()).count();
    let live_disc_bodies = discs.iter().filter(|d| d.is_some()).count();
    let mut reuse_map_bodies = cache.map_bodies_built
        && cache.map_cap_marks.as_slice() == cap_zone_marks.as_slice()
        && state.projectiles.iter().all(Option::is_none)
        && cache.world.as_deref().expect("world").bodies.len()
            == 1 + live_disc_bodies + map_body_count;
    if reuse_map_bodies {
        let map_start = 1 + live_disc_bodies;
        if !cache.world.as_deref().expect("world").bodies[map_start..]
            .iter()
            .all(|b| b.grapple_target && !b.is_disc)
        {
            reuse_map_bodies = false;
        }
    }

    let reuse_disc_bodies = reuse_map_bodies
        && mode != Mode::Vtol
        && cache
            .world
            .as_deref()
            .expect("world")
            .bodies
            .get(0)
            .map_or(false, |b| b.kind == BodyKind::Static && !b.is_disc)
        && cache.world.as_deref().expect("world").bodies[1..1 + live_disc_bodies]
            .iter()
            .all(|b| b.is_disc);

    // ---- Build the physics world from state ----
    let mut world = cache.world.take().expect("world");
    world.fast_contacts = fast_contacts;
    if reuse_disc_bodies {
        world.reset_state_keep_bodies();
    } else if reuse_map_bodies {
        world.reset_reuse_keeping_tail(map_body_count);
    } else {
        world.reset_reuse();
    }
    world.gravity = V2::new(0.0, 20.0);
    world.teams_enabled = teams_enabled;
    world.disable_disc_collide = state.ms.no_collide;
    world.auto_joint_gameplay = false;
    if state.ms.physics_quality == 2 {
        world.velocity_iterations = 15;
        world.position_iterations = 15;
    }
    if fast_contacts {
        world.velocity_iterations = 2;
        world.position_iterations = 6;
    }
    let ground = if reuse_disc_bodies {
        0
    } else {
        let ground_fixtures = world.take_fixture_vec();
        world.add_body_in_place(move |body| {
            body.kind = BodyKind::Static;
            body.fixtures = FixtureList::Owned(ground_fixtures);
            body.recompute_mass();
        })
    };

    // Disc bodies.
    let mut disc_slot_cursor = 0usize;
    for i in 0..discs.len() {
        let Some(disc_ref) = discs[i].as_ref() else {
            continue;
        };
        let Some(disc_state) = state.discs.get(i).and_then(|d| d.as_ref()) else {
            continue;
        };
        let (disc_team, disc_radius, disc_stamina, disc_heavy, disc_draw_strength) = (
            disc_ref.team,
            disc_ref.radius,
            disc_ref.stamina,
            disc_ref.heavy_pressed,
            disc_ref.draw_strength,
        );
        let base_density = 1.0 / (std::f64::consts::PI * 1.0 * 1.0);
        let mut density = base_density;
        if disc_heavy && mode != Mode::Simple && !(disc_draw_strength > 0.0) {
            let heavy_extra = 3.7 * (disc_stamina / 1000.0) * base_density;
            density = base_density + heavy_extra;
        }
        let disc_body_index = if reuse_disc_bodies {
            let slot = 1 + disc_slot_cursor;
            disc_slot_cursor += 1;
            let body = &mut world.bodies[slot];
            body.pos = V2::new(disc_state.x, disc_state.y);
            if disc_state.a.to_bits() != body.angle.to_bits() {
                body.angle = disc_state.a;
                body.trig = Trig::from_angle(disc_state.a);
                body.center_offset = body.trig.rot(body.local_center);
            }
            body.vel = V2::new(disc_state.xv, disc_state.yv);
            body.ang_vel = disc_state.av;
            body.team = disc_team;
            let mut mass_dirty = false;
            let mut simple_disc_mass = false;
            if let FixtureList::Owned(fixtures) = &mut body.fixtures {
                let fixture_count = fixtures.len();
                if let Some(fixture) = fixtures.get_mut(0) {
                    if fixture.density != density {
                        let old_density = fixture.density;
                        fixture.density = density;
                        mass_dirty = true;
                        simple_disc_mass = fast_contacts
                            && body.fixed_rotation
                            && fixture_count == 1
                            && matches!(
                                fixture.shape.as_ref(),
                                LocalShape::Circle { c, .. } if c.x == 0.0 && c.y == 0.0
                            )
                            && old_density != 0.0
                            && body.mass > 0.0;
                        if simple_disc_mass {
                            let ratio = density / old_density;
                            body.mass *= ratio;
                            body.inv_mass = 1.0 / body.mass;
                        }
                    }
                }
            }
            if mass_dirty && !simple_disc_mass {
                body.recompute_mass();
            }
            body.center = body.pos + body.center_offset;
            slot
        } else {
            let disc_shape = cache.disc_circle_shape(disc_radius);
            let disc_fixtures = world.take_fixture_vec();
            world.add_body_in_place(move |body| {
                body.kind = BodyKind::Dynamic;
                body.fixtures = FixtureList::Owned(disc_fixtures);
                body.pos = V2::new(disc_state.x, disc_state.y);
                body.angle = disc_state.a;
                body.vel = V2::new(disc_state.xv, disc_state.yv);
                body.ang_vel = disc_state.av;
                body.damping_lin = 0.01;
                body.damping_ang = 3.4;
                body.fixed_rotation = mode != Mode::Vtol;
                body.bullet = true;
                body.is_disc = true;
                body.disc_id = i;
                body.team = disc_team;
                body.collide_players = true;
                body.fixtures.push(Fixture {
                    shape: disc_shape,
                    density,
                    friction: 0.001337,
                    restitution: 0.95,
                    death: false,
                    no_physics: false,
                    no_grapple: false,
                    collide_players: true,
                    density_scaled: false,
                    cap_zone: false,
                    cap_type: -1,
                    vtolwing: false,
                    filter_cat: 0,
                    filter_mask: 0,
                    static_aabb: None,
                });
                if mode == Mode::Vtol {
                    for wing_side in [-1.0f64, 1.0f64] {
                        body.fixtures.push(Fixture {
                            shape: std::sync::Arc::new(LocalShape::new_box(
                                V2::new(wing_side * disc_radius, 0.0),
                                V2::new(0.3 * disc_radius, 0.2 * disc_radius),
                                0.0,
                            )),
                            density: 0.2,
                            friction: 0.2,
                            restitution: 0.7,
                            death: false,
                            no_physics: false,
                            no_grapple: false,
                            collide_players: true,
                            density_scaled: false,
                            cap_zone: false,
                            cap_type: -1,
                            vtolwing: true,
                            filter_cat: 0,
                            filter_mask: 0,
                            static_aabb: None,
                        });
                    }
                }
                if body.fixtures.capacity() < if mode == Mode::Vtol { 3 } else { 1 } {
                    body.fixtures
                        .reserve(if mode == Mode::Vtol { 3 } else { 1 });
                }
                body.recompute_mass();
            })
        };
        discs[i].as_mut().unwrap().body_index = disc_body_index;
    }

    // ---- Map physics from cached static templates ----
    body_has_cap.clear();
    body_has_cap.resize(bodies_len, false);
    for &(map_fixture_index, _) in cap_zone_marks.iter() {
        if let Some((bi, _)) = cache.fixture_owner.get(map_fixture_index).copied().flatten() {
            if bi < body_has_cap.len() {
                body_has_cap[bi] = true;
            }
        }
    }
    map_bodies.clear();
    map_bodies.resize(bodies_len, None);
    let mut map_slot_cursor = 0usize;
    if reuse_map_bodies && cache.map_body_state_synced {
        // The persistent world tail was written back to the typed state and
        // is still valid: skip re-reading and rewriting every body transform,
        // velocity, and cached fixture, while still applying constant forces.
        for bi in 0..bodies_len {
            let Some(cached_body) = cache.bodies.get(bi).and_then(Option::as_ref) else {
                continue;
            };
            let slot = 1 + live_disc_bodies + map_slot_cursor;
            map_slot_cursor += 1;
            map_bodies[bi] = Some(slot);
            if unfreeze_timer_in == -1 {
                if let Some(constant_force) = &cached_body.constant_force {
                    if constant_force.x != 0.0 || constant_force.y != 0.0 {
                        let mut force_vector = V2::new(constant_force.x, constant_force.y);
                        if !constant_force.world {
                            let angle = world.bodies[slot].angle;
                            force_vector = force_vector.rotated(angle);
                        }
                        world.bodies[slot].vel += force_vector;
                    }
                    if constant_force.torque != 0.0 {
                        world.bodies[slot].ang_vel += constant_force.torque;
                    }
                }
            }
        }
    } else {
        let mut all_state_present = true;
        for bi in 0..bodies_len {
            let Some(cached_body) = cache.bodies.get(bi).and_then(Option::as_ref) else {
                continue;
            };
            let body_kind = cached_body.kind;
            if state
                .physics
                .bodies
                .get(bi)
                .and_then(Option::as_ref)
                .is_none()
            {
                all_state_present = false;
            }
            let bs = state.physics.bodies[bi].unwrap_or_default();
            let position = bs.p;
            let angle = bs.a;
            let (linear_velocity, angular_velocity) = if body_kind == BodyKind::Static {
                (V2::default(), 0.0)
            } else {
                (bs.lv, bs.av)
            };
            let use_cached_static_aabb = body_kind == BodyKind::Static
                && position == cached_body.static_position
                && angle == cached_body.static_angle;
            let needs_cap = body_has_cap.get(bi).copied().unwrap_or(false);
            let needs_static_override = body_kind == BodyKind::Static && !use_cached_static_aabb;
            let needs_override = needs_cap || needs_static_override;
            let engine_body_index = if reuse_map_bodies {
                let slot = 1 + live_disc_bodies + map_slot_cursor;
                map_slot_cursor += 1;
                let body = &mut world.bodies[slot];
                let transform_changed = body.pos.x.to_bits() != position.x.to_bits()
                    || body.pos.y.to_bits() != position.y.to_bits()
                    || angle.to_bits() != body.angle.to_bits();
                body.pos = position;
                if angle.to_bits() != body.angle.to_bits() {
                    body.angle = angle;
                    body.trig = Trig::from_angle(angle);
                    body.center_offset = body.trig.rot(body.local_center);
                }
                if needs_static_override {
                    // The map's cached static AABB was built at the map transform;
                    // if the serialized static body differs (typically by 1 ULP), a
                    // fresh build clones the template and recomputes static AABBs.
                    // Do the same once for the reused body, then keep it in place.
                    let mut converted = false;
                    if !matches!(body.fixtures, FixtureList::Owned(_)) {
                        if let FixtureList::Shared(template) = &body.fixtures {
                            body.fixtures = FixtureList::Owned(template.to_vec());
                            converted = true;
                        }
                    }
                    if let FixtureList::Owned(fixtures) = &mut body.fixtures {
                        if transform_changed
                            || converted
                            || fixtures
                                .iter()
                                .any(|f| !f.no_physics && f.static_aabb.is_none())
                        {
                            for f in fixtures.iter_mut() {
                                if !f.no_physics {
                                    f.static_aabb = Some(f.shape.aabb(position, angle));
                                }
                            }
                        }
                    }
                }
                if body_kind != BodyKind::Static {
                    body.vel = linear_velocity;
                    body.ang_vel = angular_velocity;
                } else {
                    body.vel = V2::default();
                    body.ang_vel = 0.0;
                }
                body.center = body.pos + body.center_offset;
                slot
            } else {
                let override_fixtures = if needs_override {
                    Some(world.take_fixture_vec())
                } else {
                    None
                };
                let template_fixtures = cached_body.template_fixtures.clone();
                world.add_body_in_place(|body| {
                    body.kind = body_kind;
                    body.pos = position;
                    body.angle = angle;
                    if body_kind != BodyKind::Static {
                        body.vel = linear_velocity;
                        body.ang_vel = angular_velocity;
                    }
                    body.mass = cached_body.mass;
                    body.inv_mass = cached_body.inv_mass;
                    body.inertia = cached_body.inertia;
                    body.inv_inertia = cached_body.inv_inertia;
                    body.local_center = cached_body.local_center;
                    body.damping_lin = cached_body.damping_lin;
                    body.damping_ang = cached_body.damping_ang;
                    body.fixed_rotation = cached_body.fixed_rotation;
                    body.bullet = cached_body.bullet;
                    body.collide_players = cached_body.collide_players;
                    body.grapple_target = true;
                    body.floor_team = cached_body.floor_team;
                    body.group_mask = cached_body.group_mask;
                    body.group = cached_body.group;
                    if let Some(fixtures) = override_fixtures {
                        body.fixtures = FixtureList::Owned(fixtures);
                        if body.fixtures.capacity() < cached_body.template_fixtures.len() {
                            body.fixtures.reserve(cached_body.template_fixtures.len());
                        }
                        for (fixture_index, cached_fixture) in
                            cached_body.fixtures.iter().enumerate()
                        {
                            let mut fixture = cached_body.template_fixtures[fixture_index].clone();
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
                            }
                            if needs_static_override {
                                fixture.static_aabb = None;
                            }
                            body.fixtures.push(fixture);
                        }
                    } else {
                        body.fixtures = FixtureList::Shared(template_fixtures);
                    }
                    if body_kind == BodyKind::Static
                        && body.fixtures.iter().any(|f| f.static_aabb.is_none())
                    {
                        if let FixtureList::Owned(fixtures) = &mut body.fixtures {
                            for fixture in fixtures.iter_mut() {
                                if !fixture.no_physics && fixture.static_aabb.is_none() {
                                    fixture.static_aabb =
                                        Some(fixture.shape.aabb(body.pos, body.angle));
                                }
                            }
                        }
                    }
                })
            };
            map_bodies[bi] = Some(engine_body_index);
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
        cache.map_body_state_synced = all_state_present;
    }

    if reuse_map_bodies {
        world.set_build_cursor(1 + live_disc_bodies + map_body_count);
    } else {
        cache.map_cap_marks.clear();
        cache.map_cap_marks.extend_from_slice(&cap_zone_marks);
        cache.map_bodies_built = true;
    }
    world.finish_bodies();

    // Joints (pass 1).
    joint_handles.clear();
    joint_handles.resize(cache.joints.len(), None);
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
        let joint_state = state
            .physics
            .joints
            .get(joint_index)
            .and_then(|j| *j)
            .unwrap_or_default();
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
                let p_angle = *pa;
                let engine_body_a_angle = world.bodies[engine_body_a].angle;
                let p_anchor_x = *pax;
                let p_anchor_y = *pay;
                let p_half_length = *plen;
                let p_angle_bits = p_angle.to_bits();
                let body_angle_bits = engine_body_a_angle.to_bits();
                let cached_trig = cache.joint_trig_cache.get(joint_index).copied().flatten();
                let (endpoint, local_axis) = match cached_trig {
                    Some(c) if c.p_angle_bits == p_angle_bits => {
                        let endpoint = c.endpoint;
                        let close =
                            fast_contacts && (c.body_angle - engine_body_a_angle).abs() < 1e-6;
                        if c.body_angle_bits == body_angle_bits || close {
                            (endpoint, c.local_axis)
                        } else {
                            let local_axis = V2::new(
                                safe_cos(p_angle - engine_body_a_angle),
                                safe_sin(p_angle - engine_body_a_angle),
                            );
                            if let Some(slot) = cache.joint_trig_cache.get_mut(joint_index) {
                                *slot = Some(LpjTrigCache {
                                    p_angle_bits,
                                    body_angle_bits,
                                    body_angle: engine_body_a_angle,
                                    local_axis,
                                    endpoint,
                                });
                            }
                            (endpoint, local_axis)
                        }
                    }
                    _ => {
                        let local_axis = V2::new(
                            safe_cos(p_angle - engine_body_a_angle),
                            safe_sin(p_angle - engine_body_a_angle),
                        );
                        let endpoint = V2::new(
                            p_anchor_x + safe_cos(p_angle) * (-p_half_length),
                            p_anchor_y + safe_sin(p_angle) * (-p_half_length),
                        );
                        if let Some(slot) = cache.joint_trig_cache.get_mut(joint_index) {
                            *slot = Some(LpjTrigCache {
                                p_angle_bits,
                                body_angle_bits,
                                body_angle: engine_body_a_angle,
                                local_axis,
                                endpoint,
                            });
                        }
                        (endpoint, local_axis)
                    }
                };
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
                    motor_speed: joint_state.pms,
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
                    motor_speed: joint_state.ms,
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
                        change_side: joint_state.cs as i32,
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
                    r_a: V2::default(),
                    r_b: V2::default(),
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
        let Some(swing_state) = state
            .discs
            .get(i)
            .and_then(|d| d.as_ref())
            .and_then(|d| d.swing.as_ref())
        else {
            continue;
        };
        let anchor_map_body_index = swing_state.map_body as usize;
        let Some(Some(map_body)) = map_bodies.get(anchor_map_body_index).copied() else {
            continue;
        };
        let local_anchor = V2::new(swing_state.local_anchor[0], swing_state.local_anchor[1]);
        let rope_length = swing_state.rope_length;
        let world_anchor =
            world.bodies[map_body].pos + world.bodies[map_body].trig.rot(local_anchor);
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
            frequency_hz,
            damping_ratio: 0.0,
            collide_connected: true,
            impulse: 0.0,
            is_grapple: true,
            u: V2::default(),
            r_a: V2::default(),
            r_b: V2::default(),
            mass: 0.0,
            gamma: 0.0,
            bias: 0.0,
        });
        world
            .joint_order
            .push(JointRef::Distance(distance_joint_index));
    }

    // Projectiles (arrows).
    arrow_bodies.clear();
    arrow_bodies.resize(state.projectiles.len(), None);
    for (projectile_index, projectile_state) in state.projectiles.iter().enumerate() {
        let Some(projectile_state) = projectile_state else {
            continue;
        };
        let velocity_x = projectile_state.xv;
        let velocity_y = projectile_state.yv;
        let speed = (velocity_x * velocity_x + velocity_y * velocity_y).sqrt();
        let (angle, angular_velocity) = if speed > 4.0 {
            (safe_atan2(velocity_y, velocity_x), 0.0)
        } else {
            (projectile_state.a, projectile_state.av)
        };
        let mut body = Body {
            kind: BodyKind::Dynamic,
            fixtures: FixtureList::Owned(world.take_fixture_vec()),
            pos: V2::new(projectile_state.x, projectile_state.y),
            angle,
            vel: V2::new(velocity_x, velocity_y),
            ang_vel: angular_velocity,
            damping_lin: 0.0,
            damping_ang: 0.0,
            fixed_rotation: false,
            bullet: true,
            is_arrow: true,
            arrow_owner: projectile_state.did as i32,
            arrow_team: projectile_state.team as u32,
            ..Body::default()
        };
        body.fixtures.push(Fixture {
            shape: std::sync::Arc::new(LocalShape::new_box(V2::default(), V2::new(0.5, 0.25), 0.0)),
            density: 2.5,
            friction: 0.5,
            restitution: 1.0,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: false,
            cap_zone: false,
            cap_type: -1,
            vtolwing: false,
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

    // ---- Per-disc input actions ----
    new_projectiles.clear();
    if unfreeze_timer_in == -1 {
        for i in 0..discs.len() {
            let Some(disc) = discs[i].as_mut() else {
                continue;
            };
            let Some(input) = inputs.get(i).copied().flatten() else {
                continue;
            };
            let disc_body_index = disc.body_index;
            let disc_pos = world.bodies[disc_body_index].pos;
            let disc_scale = (std::f64::consts::PI * disc.radius * disc.radius)
                / (std::f64::consts::PI * 1.0 * 1.0);
            let movement_mode = matches!(mode, Mode::Bonk | Mode::Simple | Mode::Grapple)
                || (mode.is_arrows() && disc.draw_strength == 0.0);
            if movement_mode {
                let mut move_force = 12.0f64;
                if state.ms.disc_force_boost {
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
            if mode == Mode::Vtol {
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
                        disc.vtol_state = 3;
                    }
                    "left" => {
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot2);
                        disc.vtol_state = 1;
                    }
                    "right" => {
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        disc.vtol_state = 2;
                    }
                    "downboth" => {
                        main_thrust = -main_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        disc.vtol_state = 4;
                    }
                    "downleft" => {
                        main_thrust = -main_thrust;
                        small_thrust = -small_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot2);
                        disc.vtol_state = 5;
                    }
                    "downright" => {
                        main_thrust = -main_thrust;
                        small_thrust = -small_thrust;
                        world.bodies[disc_body_index].apply_impulse_at(main_thrust, foot1);
                        world.bodies[disc_body_index].apply_impulse_at(small_thrust, foot2);
                        disc.vtol_state = 6;
                    }
                    "none" => {
                        disc.vtol_state = 0;
                    }
                    _ => {}
                }
            }
            if mode.is_arrows() {
                if input.action2 {
                    let disc_state = &mut *disc;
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
                    let disc_state = &mut *disc;
                    if disc_state.draw_strength != 0.0 {
                        let angle = disc_state.aim_angle_deg * (std::f64::consts::PI / 180.0);
                        let arrow_x = disc_pos.x + safe_cos(angle) * 1.0;
                        let arrow_y = disc_pos.y + safe_sin(angle) * 1.0;
                        let speed = 15.0 + disc_state.draw_strength;
                        new_projectiles.push(ProjectileState {
                            x: arrow_x,
                            y: arrow_y,
                            a: angle,
                            av: 0.0,
                            xv: safe_cos(angle) * speed,
                            yv: safe_sin(angle) * speed,
                            fte: 150,
                            did: i as i64,
                            team: disc_state.team as i64,
                            type_other: None,
                            av_int_zero: true,
                        });
                        disc_state.stamina = 500.0;
                        disc_state.draw_strength = 0.0;
                    }
                }
            }
            // Ray-cast boost when pressing up near a surface.
            if input.up && world.bodies[disc_body_index].vel.y.abs() < 4.0 {
                let ray_start = disc_pos;
                let ray_end = V2::new(disc_pos.x, disc_pos.y + (disc.radius + 0.15));
                let mut ray_hit = false;
                'ray: for body in world.bodies.iter() {
                    if !body.grapple_target {
                        continue;
                    }
                    for fixture in body.fixtures.iter() {
                        if fixture.cap_zone || fixture.death || !body.collide_players {
                            continue;
                        }
                        if fixture_is_floor_slab(fixture)
                            && floor_blocks_disc(disc.team, body.floor_team)
                        {
                            continue;
                        }
                        if let Some((lo, hi)) = fixture.static_aabb {
                            if ray_start.x < lo.x
                                || ray_start.x > hi.x
                                || ray_end.y < lo.y
                                || ray_start.y > hi.y
                            {
                                continue;
                            }
                        }
                        if ray_fixture_fraction(fixture, body.pos, body.trig, ray_start, ray_end)
                            .is_some()
                        {
                            ray_hit = true;
                            break 'ray;
                        }
                    }
                }
                if ray_hit {
                    world.bodies[disc_body_index].vel.y -= 10.0;
                }
            }
            // Grapple attach (sp).
            let no_swing = state
                .discs
                .get(i)
                .and_then(|d| d.as_ref())
                .map(|d| d.swing.is_none())
                .unwrap_or(false);
            if no_swing && input.action2 && mode == Mode::Grapple && disc.stamina > 500.0 {
                let disc_position = disc_pos;
                let grapple_range = 10.0f64;
                grapple_candidates.clear();
                for (body_index, body) in world.bodies.iter().enumerate() {
                    if !body.grapple_target {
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
                        if fixture_is_floor_slab(fixture)
                            && floor_blocks_disc(disc.team, body.floor_team)
                        {
                            continue;
                        }
                        match fixture.shape.as_ref() {
                            LocalShape::Circle { c, r } => {
                                let world_center = body.pos + body.trig.rot(*c);
                                let delta = world_center - disc_position;
                                let length = delta.len();
                                if length <= 0.0 {
                                    continue;
                                }
                                let world_point = disc_position + delta * ((length - *r) / length);
                                let distance = length - *r;
                                if distance < grapple_range {
                                    grapple_candidates.push((
                                        distance,
                                        body_index,
                                        fixture_index,
                                        world_point,
                                    ));
                                }
                            }
                            _ => {
                                let box_verts;
                                let vertices: &[V2] = match fixture.shape.as_ref() {
                                    LocalShape::Box { poly, .. } => {
                                        let v = &poly.verts;
                                        box_verts = [v[3], v[0], v[1], v[2]];
                                        &box_verts
                                    }
                                    LocalShape::Poly { poly, .. } => &poly.verts,
                                    LocalShape::Circle { .. } => unreachable!(),
                                };
                                for vertex_index in 0..vertices.len() {
                                    let segment_start =
                                        body.pos + body.trig.rot(vertices[vertex_index]);
                                    let segment_end = body.pos
                                        + body
                                            .trig
                                            .rot(vertices[(vertex_index + 1) % vertices.len()]);
                                    let world_point = closest_on_segment(
                                        disc_position,
                                        segment_start,
                                        segment_end,
                                    );
                                    let distance = (world_point - disc_position).len();
                                    if distance < grapple_range {
                                        grapple_candidates.push((
                                            distance,
                                            body_index,
                                            fixture_index,
                                            world_point,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                // Stable insertion sort by distance (matches slice::sort_by stability
                // without allocating).
                for a in 1..grapple_candidates.len() {
                    let mut j = a;
                    while j > 0 {
                        let ord = grapple_candidates[j - 1]
                            .0
                            .partial_cmp(&grapple_candidates[j].0)
                            .unwrap_or(std::cmp::Ordering::Equal);
                        if ord == std::cmp::Ordering::Greater {
                            grapple_candidates.swap(j - 1, j);
                            j -= 1;
                        } else {
                            break;
                        }
                    }
                }
                for candidate_index in 0..grapple_candidates.len() {
                    let (_distance, body_index, fixture_index, world_point) =
                        grapple_candidates[candidate_index];
                    let fixture = &world.bodies[body_index].fixtures[fixture_index];
                    let inside = fixture_test_point_trig(
                        fixture,
                        world.bodies[body_index].pos,
                        world.bodies[body_index].trig,
                        disc_position,
                    );
                    if !inside {
                        let local_anchor = world.bodies[body_index]
                            .trig
                            .rot_neg(world_point - world.bodies[body_index].pos);
                        let rope_length = (disc_position - world_point).len();
                        if let Some(map_body_id) =
                            map_bodies.iter().position(|&e| e == Some(body_index))
                        {
                            disc.pending_swing = Some(SwingNew {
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

    if cache.goal_cap_marks != *cap_zone_marks {
        cache.goal_cap_marks.clear();
        cache.goal_cap_marks.extend_from_slice(&cap_zone_marks);
        cache.goal_cap_pairs.clear();
        for &(map_fixture_index, (_cap_id, cap_type)) in cap_zone_marks.iter() {
            if cap_type == 1 {
                continue;
            }
            let Some((cap_map_body_index, cap_fixture_index)) = cache
                .fixture_owner
                .get(map_fixture_index)
                .copied()
                .flatten()
            else {
                continue;
            };
            let cap_cached = cache
                .bodies
                .get(cap_map_body_index)
                .and_then(Option::as_ref);
            for (other_bi, other_cached) in cache.bodies.iter().enumerate() {
                if other_bi == cap_map_body_index || other_cached.is_none() {
                    continue;
                }
                let other = other_cached.as_ref().unwrap();
                if let Some(cap) = cap_cached {
                    if cap.kind == BodyKind::Static && other.kind == BodyKind::Static {
                        continue;
                    }
                    if (cap.group_mask & other.group) == 0 || (other.group_mask & cap.group) == 0 {
                        continue;
                    }
                }
                cache.goal_cap_pairs.push((
                    cap_type,
                    cap_map_body_index,
                    cap_fixture_index,
                    other_bi,
                ));
            }
        }
    }

    // ---- Step the world (only when the match is running) ----
    world.mark_joints_fresh();
    let cache_ref: &MapRuntime = cache;
    cap_zone_events.clear();
    team_goal_events.clear();
    swing_destroyed.clear();
    if unfreeze_timer_in == -1 {
        let map_bodies_ref = &map_bodies;
        let discs_mut = &mut *discs;
        let cap_zone_events_ref = &mut *cap_zone_events;
        let team_goal_events_ref = &mut *team_goal_events;
        let swing_destroyed_ref = &mut *swing_destroyed;
        world.step_with_begin(
            TICK_DT,
            world.velocity_iterations,
            world.position_iterations,
            |world_state| {
                {
                    let world_ref: &World = world_state;
                    for contact in &world_ref.contacts {
                        begin_contact_effects(
                            world_ref,
                            discs_mut,
                            swing_destroyed_ref,
                            mode == Mode::DeathArrows,
                            contact.a,
                            contact.fa,
                            contact.b,
                            contact.fb,
                        );
                    }
                    for &body_index in &world_ref.raw_death_contacts {
                        let disc_id = world_ref.bodies[body_index].disc_id;
                        if let Some(Some(disc_state)) = discs_mut.get_mut(disc_id) {
                            disc_state.death_reason = Some(1);
                        }
                    }
                }
                for (map_fixture_index, (cap_id, cap_type)) in cap_zone_marks.iter() {
                    if *cap_type != 1 {
                        continue;
                    }
                    let Some((cap_map_body_index, cap_fixture_index)) = cache_ref
                        .fixture_owner
                        .get(*map_fixture_index)
                        .copied()
                        .flatten()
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
                for &(cap_type, cap_map_body_index, cap_fixture_index, other_map_body_index) in
                    cache_ref.goal_cap_pairs.iter()
                {
                    let Some(Some(cap_body)) = map_bodies_ref.get(cap_map_body_index).copied()
                    else {
                        continue;
                    };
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
                        team_goal_events_ref.push(cap_type);
                    }
                }
            },
        );
        for &(contact_index, fixture_a, contact_j, fixture_b) in &world.toi_begin_contacts {
            begin_contact_effects(
                &world,
                discs,
                swing_destroyed,
                mode == Mode::DeathArrows,
                contact_index,
                fixture_a,
                contact_j,
                fixture_b,
            );
        }
    }

    // ---- PostSolve events ----
    let mut shake = V2::default();
    {
        for post_impulse in &world.post_impulses {
            let body_a = &world.bodies[post_impulse.a];
            let body_b = &world.bodies[post_impulse.b];
            let a_disc = body_a.is_disc;
            let b_disc = body_b.is_disc;
            let a_arrow = body_a.is_arrow;
            let b_arrow = body_b.is_arrow;
            let a_phys = !a_disc && !a_arrow;
            let b_phys = !b_disc && !b_arrow;
            if (a_disc && b_phys) || (a_phys && b_disc) {
                if a_disc {
                    if let Some(Some(disc_state)) = discs.get_mut(body_a.disc_id) {
                        disc_state.accumulated_impulse += post_impulse.normal_impulse;
                    }
                } else if let Some(Some(disc_state)) = discs.get_mut(body_b.disc_id) {
                    disc_state.accumulated_impulse += post_impulse.normal_impulse;
                }
            }
            if (a_disc || b_disc) && !fast_contacts {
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
    for zone in state.cap_zones.iter_mut().flatten() {
        zone.apply_defaults();
    }
    for cap_zone_index in 0..state.cap_zones.len() {
        if state.cap_zones[cap_zone_index].is_none() {
            continue;
        }
        cap_team_entries.clear();
        for &(cap_id, team, disc_id) in cap_zone_events.iter() {
            if cap_id != cap_zone_index {
                continue;
            }
            if let Some(entry) = cap_team_entries.iter_mut().find(|(t, _, _)| *t == team) {
                entry.1 += 1;
            } else {
                cap_team_entries.push((team, 1, disc_id));
            }
        }
        if cap_team_entries.is_empty() {
            continue;
        }
        let Some(zone) = state.cap_zones[cap_zone_index].as_mut() else {
            continue;
        };
        if zone.f_i64() == -1 && !cap_team_entries.is_empty() {
            let mut occupying_groups = 0i64;
            let mut occupying_players = 0i64;
            let owner = zone.o_i64();
            let mut last_occupant: Option<usize> = None;
            let mut max_team = 0u32;
            for &(team_id, _, _) in cap_team_entries.iter() {
                max_team = max_team.max(team_id);
            }
            for team_id in 0..=max_team {
                if let Some(&(_, count, first_disc)) =
                    cap_team_entries.iter().find(|(t, _, _)| *t == team_id)
                {
                    if team_id == 1 {
                        occupying_groups += count;
                        occupying_players += count;
                        last_occupant = Some(first_disc);
                    } else {
                        occupying_groups += 1;
                        occupying_players += count;
                        last_occupant = Some(first_disc);
                    }
                }
            }
            if occupying_groups > 1 {
                if cap_team_entries.iter().any(|(t, _, _)| *t == 1) {
                    let owner_in = cap_zone_events.iter().any(|&(cap_id, team, disc_id)| {
                        cap_id == cap_zone_index && team == 1 && disc_id as i64 == owner
                    });
                    if !owner_in {
                        let progress = zone.p_f64() - occupying_players as f64;
                        zone.set_p_float(progress.max(0.0));
                    }
                }
            } else if occupying_groups == 1 {
                if let Some(player_id) = last_occupant {
                    let team = discs
                        .get(player_id)
                        .and_then(|d| d.as_ref())
                        .map(|d| d.team as i64)
                        .unwrap_or(1);
                    let owner_key: i64 = if team == 1 { player_id as i64 } else { team };
                    if owner == -1 {
                        zone.p = Some(Num::Int(1));
                        zone.set_o_int(owner_key);
                        zone.set_ot_int(team);
                    } else if owner_key != owner {
                        let decrease = if teams_enabled {
                            cap_team_entries
                                .iter()
                                .find(|(t, _, _)| *t == owner_key as u32)
                                .map(|(_, count, _)| *count)
                                .unwrap_or(1)
                        } else {
                            1
                        };
                        let mut progress = zone.p_f64() - decrease as f64;
                        if progress <= 0.0 {
                            progress = 0.0;
                            zone.set_o_int(owner_key);
                            zone.set_ot_int(team);
                        }
                        zone.set_p_float(progress);
                    } else {
                        let increase = if teams_enabled {
                            cap_team_entries
                                .iter()
                                .find(|(t, _, _)| *t == owner_key as u32)
                                .map(|(_, count, _)| *count)
                                .unwrap_or(1)
                        } else {
                            1
                        };
                        let mut progress = zone.p_f64() + increase as f64;
                        let limit = zone.l_f64();
                        if progress > limit {
                            progress = limit;
                        }
                        zone.set_p_float(progress);
                    }
                }
            }
        }
    }
    // Completion kills.
    for cap_zone_index in 0..state.cap_zones.len() {
        let Some(zone) = state.cap_zones[cap_zone_index].as_mut() else {
            continue;
        };
        if zone.p_f64() >= zone.l_f64() {
            let completion_timer = zone.f_i64();
            if completion_timer == -1 {
                zone.set_f_int(20);
            } else if completion_timer != 0 {
                zone.set_f_int(completion_timer - 1);
            } else {
                let owner_disc = zone.o_i64();
                let owner_team = zone.ot_i64();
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
    // Team goal kills.
    for team_id in team_goal_events.iter() {
        for disc in discs.iter_mut().flatten() {
            if disc.team as i64 != *team_id as i64 {
                disc.death_reason = Some(3);
            }
        }
    }

    // ---- Out-of-bounds deaths (type 4) ----
    let center = V2::new(365.0 / ppm, 250.0 / ppm);
    for disc in discs.iter_mut().flatten() {
        let pos = world.bodies[disc.body_index].pos;
        let too_low = pos.y > 500.0 / ppm;
        let too_far = (pos - center).len() > 850.0 / ppm;
        if too_low || too_far {
            disc.death_reason = Some(4);
        }
    }

    // ---- Round end / last team standing ----
    let respawn_enabled = state.ms.respawn;
    let is_alive = |disc: &Disc| match disc.death_reason {
        None => true,
        Some(reason) => respawn_enabled && reason != 3,
    };
    let mut last_alive: i64 = -1;
    let mut last_alive_team: i64 = -1;
    let mut alive = 0i64;
    let mut alive_groups = 0i64;
    for (i, disc) in discs.iter().enumerate() {
        let Some(disc_state) = disc else { continue };
        if is_alive(disc_state) {
            alive += 1;
            last_alive = i as i64;
            last_alive_team = disc_state.team as i64;
            let seen_before = discs
                .iter()
                .take(i)
                .flatten()
                .any(|prev| prev.team == disc_state.team && is_alive(prev));
            if !seen_before {
                alive_groups += 1;
            }
        }
    }
    let total = state.discs.iter().filter(|d| d.is_some()).count() as i64;
    let mut total_groups = 0i64;
    for (i, disc_json) in state.discs.iter().enumerate() {
        let Some(disc_json) = disc_json else {
            continue;
        };
        let team = disc_json.team;
        let seen_before = state
            .discs
            .iter()
            .take(i)
            .any(|prev| prev.as_ref().map(|d| d.team) == Some(team));
        if !seen_before {
            total_groups += 1;
        }
    }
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

    // ---- Round reset branch ----
    if finish_timer_in == 0 || admin_player_count == Some(2) {
        let scores_before: Vec<Option<Num>> = state.scores.clone();
        let mut safe_ids: Option<Vec<usize>> = None;
        if settings.gt == 1 {
            if let Some(maps_len) = settings.maps_len {
                if maps_len.saturating_sub(1) <= round_count_in as usize {
                    let mut best_score = 0.0f64;
                    let mut winners: Vec<usize> = Vec::new();
                    for (i, score) in scores_before.iter().enumerate() {
                        let score_value = match score {
                            Some(n) => n.as_f64(),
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
        for player in state.players.iter_mut() {
            if let Some(pl) = player {
                if admin.is_left(pl.id as usize) {
                    *player = None;
                }
            }
        }
        for &(player_id, team) in admin.players_joined.iter() {
            if state.players.len() <= player_id {
                state.players.resize(player_id + 1, None);
            }
            state.players[player_id] = Some(PlayerState {
                id: player_id as i64,
                team,
            });
        }
        let mut carried_scores = scores_before;
        if !teams_enabled {
            for (index, score) in carried_scores.iter_mut().enumerate() {
                if score.map(|n| n.as_f64() >= 0.0).unwrap_or(false) && admin.is_left(index) {
                    *score = None;
                }
            }
        }
        let rc_new = if state.rc_present {
            Some(Num::Int(round_count_in + 1))
        } else {
            None
        };
        let players = std::mem::take(&mut state.players);
        cache.scratch = Some(scratch_box);
        if fast_contacts {
            // Keep the fast world (and its reusable body/fixture buffers)
            // across round resets; map bodies are refreshed from the reset
            // state on the next tick.
            cache.world = Some(world);
        } else {
            cache.world = Some(Box::default());
        }
        return StepOutcome::Reset(RoundReset {
            players,
            scores: carried_scores,
            lscr: last_score_in,
            rc_present: state.rc_present,
            rc_new,
            seed: seed_in,
            safe_ids,
        });
    }

    // ---- Output state ----
    let mut unfreeze_timer_out = unfreeze_timer_in;
    if unfreeze_timer_out > -1 {
        unfreeze_timer_out -= 1;
    }
    state.shk = shake;
    state.rl = round_ticks_in + 1;
    state.ftu = unfreeze_timer_out;
    state.dont_interpolate = false;

    // Physics bodies output.
    for i in 0..state.physics.bodies.len() {
        let engine_body = if state.physics.bodies[i].is_some() {
            map_bodies.get(i).copied().flatten()
        } else {
            None
        };
        match engine_body {
            Some(engine_body_index) => {
                let body = &world.bodies[engine_body_index];
                state.physics.bodies[i] = Some(BodyState {
                    p: body.pos,
                    a: body.angle,
                    lv: body.vel,
                    av: body.ang_vel,
                });
            }
            None => state.physics.bodies[i] = None,
        }
    }

    // Physics joints output (update p/lpj state, then break force).
    for i in 0..state.physics.joints.len() {
        let handle = joint_handles.get(i).copied().flatten();
        match cache.joints.get(i) {
            Some(Some(CachedJoint::Lpj { .. })) => {
                if let (Some(js), Some(JointHandle::Prismatic(pi))) =
                    (state.physics.joints[i].as_mut(), handle)
                {
                    js.pms = world.prismatic_joints[pi].motor_speed;
                }
            }
            Some(Some(CachedJoint::Prismatic { .. })) => {
                if let (Some(js), Some(JointHandle::Prismatic(pi))) =
                    (state.physics.joints[i].as_mut(), handle)
                {
                    let prismatic_joint = &world.prismatic_joints[pi];
                    if let PrismaticGameplay::AutoReverse { change_side, .. } =
                        prismatic_joint.gameplay
                    {
                        js.cs = change_side as i64;
                    }
                    js.ms = prismatic_joint.motor_speed;
                }
            }
            _ => {}
        }
    }
    let inv_dt = 30.0f64;
    broken.clear();
    for i in 0..state.physics.joints.len() {
        let Some(js) = state.physics.joints[i].as_ref() else {
            continue;
        };
        if matches!(cache.joints.get(i), Some(Some(CachedJoint::Gear { .. }))) {
            continue;
        }
        let break_force = js.break_force;
        if break_force <= 0.0 {
            continue;
        }
        let Some(Some(handle)) = joint_handles.get(i).copied() else {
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
            broken.push(i);
        }
    }
    for &joint_index in broken.iter() {
        if joint_index < state.physics.joints.len() {
            state.physics.joints[joint_index] = None;
        }
    }
    for i in 0..state.physics.joints.len() {
        if state.physics.joints[i].is_none() {
            continue;
        }
        if let Some(Some(CachedJoint::Gear { ja, jb, .. })) = cache.joints.get(i) {
            if broken.contains(ja) || broken.contains(jb) {
                state.physics.joints[i] = None;
            }
        }
    }

    // ---- discs output + discDeaths ----
    state.disc_deaths.retain_mut(|d| {
        if d.f <= 90 {
            d.f += 1;
            true
        } else {
            false
        }
    });
    let mut last_included = 0usize;
    for i in 0..discs.len() {
        let Some(disc) = &discs[i] else {
            if i < state.discs.len() {
                state.discs[i] = None;
            }
            continue;
        };
        let death_reason = disc.death_reason;
        let include = death_reason.is_none() || (respawn_enabled && death_reason != Some(3));
        if include {
            last_included = last_included.max(i + 1);
            let Some(disc_state) = state.discs.get_mut(i).and_then(|d| d.as_mut()) else {
                continue;
            };
            let spawn = [disc_state.sx, disc_state.sy, disc_state.sxv, disc_state.syv];
            let disc_body = &world.bodies[disc.body_index];
            let respawn = death_reason.is_some() && respawn_enabled;
            let grapple_cancelled = disc.grappling
                && (swing_destroyed.contains(&i) || disc.accumulated_impulse >= 300.0);
            let x = if respawn { spawn[0] } else { disc_body.pos.x };
            let y = if respawn { spawn[1] } else { disc_body.pos.y };
            let xv = if respawn {
                spawn[2]
            } else {
                disc_body.vel.x + disc.extra_velocity_x
            };
            let yv = if respawn {
                spawn[3]
            } else {
                disc_body.vel.y + disc.extra_velocity_y
            };
            let ni = if respawn { true } else { disc.no_interpolation };
            disc_state.x = x;
            disc_state.y = y;
            disc_state.xv = xv;
            disc_state.yv = yv;
            disc_state.a = disc_body.angle;
            disc_state.av = disc_body.ang_vel;
            if grapple_cancelled {
                disc_state.stamina = 0.0;
                disc_state.stamina_int_zero = true;
            } else {
                disc_state.stamina = disc.stamina;
                disc_state.stamina_int_zero = false;
            }
            disc_state.team = disc.team as i64;
            disc_state.a1 = disc.heavy_pressed;
            disc_state.a2 = disc.special_pressed;
            disc_state.ni = ni;
            disc_state.draw_strength = disc.draw_strength;
            disc_state.aim_angle = disc.aim_angle_deg;
            disc_state.last_hit_id = disc.last_hit_id;
            disc_state.last_hit_timer = disc.last_hit_timer;
            disc_state.vtol_state = disc.vtol_state;
            if let Some(pending) = &disc.pending_swing {
                disc_state.swing = Some(SwingState {
                    map_body: pending.map_body as i64,
                    local_anchor: pending.local_anchor,
                    rope_length: pending.rope_length,
                });
            } else if disc.grappling && !grapple_cancelled {
                // Existing swing data stays in place.
            } else {
                disc_state.swing = None;
            }
            if respawn {
                disc_state.swing = None;
            }
        } else if i < state.discs.len() {
            state.discs[i] = None;
        }
        if let Some(death_code) = death_reason {
            let disc_body = &world.bodies[disc.body_index];
            let mut death_entry = DiscDeath {
                i: i as i64,
                x: disc_body.pos.x,
                y: disc_body.pos.y,
                xv: disc_body.vel.x,
                yv: disc_body.vel.y,
                f: 0,
                m: death_code as i64,
            };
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
                death_entry.x = clamped_x;
                death_entry.y = clamped_y;
                death_entry.xv = safe_cos(angle) * 20.0;
                death_entry.yv = safe_sin(angle) * 20.0;
            }
            state.disc_deaths.push(death_entry);
        }
    }
    state.discs.truncate(last_included);

    // ---- scores, finish timer, last score ----
    if !teams_enabled {
        for (index, score) in state.scores.iter_mut().enumerate() {
            let is_scored = score.map(|n| n.as_f64() >= 0.0).unwrap_or(false);
            if is_scored && admin.is_left(index) {
                *score = None;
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
                if state.scores.len() <= winner_index {
                    state.scores.resize(winner_index + 1, None);
                }
                let current_score = state.scores[winner_index].map(Num::as_f64).unwrap_or(0.0);
                let was_null = state.scores[winner_index].is_none();
                if current_score == 0.0 || was_null {
                    state.scores[winner_index] = Some(Num::Int(1));
                } else {
                    state.scores[winner_index] = Some(Num::Float(current_score + 1.0));
                }
                last_score_out = score_winner;
            } else {
                last_score_out = -1;
            }
        }
    }
    state.fte = finish_timer_out;
    state.lscr = last_score_out;

    // ---- players (+ joined) ----
    for player in state.players.iter_mut() {
        if let Some(pl) = player {
            if admin.is_left(pl.id as usize) {
                *player = None;
            }
        }
    }
    for &(player_id, team) in admin.players_joined.iter() {
        if state.players.len() <= player_id {
            state.players.resize(player_id + 1, None);
        }
        state.players[player_id] = Some(PlayerState {
            id: player_id as i64,
            team,
        });
        if state.scores.len() <= player_id {
            state.scores.resize(player_id + 1, None);
        }
        state.scores[player_id] = Some(Num::Int(0));
    }

    // ---- projectiles ----
    for index in 0..state.projectiles.len() {
        let entry = state.projectiles[index].take();
        let Some(mut proj) = entry else {
            continue;
        };
        let Some(Some(arrow_body_index)) = arrow_bodies.get(index).copied() else {
            state.projectiles[index] = None;
            continue;
        };
        let remaining_lifetime = proj.fte;
        if remaining_lifetime > 0 {
            let arrow_body = &world.bodies[arrow_body_index];
            proj.x = arrow_body.pos.x;
            proj.y = arrow_body.pos.y;
            proj.a = arrow_body.angle;
            proj.av = arrow_body.ang_vel;
            proj.xv = arrow_body.vel.x;
            proj.yv = arrow_body.vel.y;
            proj.fte = remaining_lifetime - 1;
            proj.av_int_zero = false;
            state.projectiles[index] = Some(proj);
        } else {
            state.projectiles[index] = None;
        }
    }
    state
        .projectiles
        .extend(new_projectiles.drain(..).map(Some));

    cache.scratch = Some(scratch_box);
    cache.world = Some(world);
    StepOutcome::Done
}
