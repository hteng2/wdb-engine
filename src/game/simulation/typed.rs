//! Typed, persistent state for map-only simulation (no discs/projectiles).
//!
//! The generic simulator is defined over the serialized `Value` state. For the
//! common "map physics only" workload (the WDB throughput benchmark) that means
//! re-reading every body/joint field from string-keyed JSON each tick and
//! rebuilding the whole JSON state afterwards. `MapSim` keeps the mutable
//! simulation state in typed Rust fields and only converts to JSON at the
//! boundary (`to_value`). Unsupported state shapes return `None` so callers can
//! fall back to the generic simulator.

use super::cache::CachedJoint;
use super::init::{vf, vi};
use super::*;
use serde_json::Value;
use std::sync::{Arc, LazyLock};

fn ground_name() -> Arc<str> {
    static NAME: LazyLock<Arc<str>> = LazyLock::new(|| Arc::from("Ground"));
    NAME.clone()
}

#[derive(Clone, Copy, Default)]
pub struct SimBody {
    pub p: V2,
    pub a: f64,
    pub lv: V2,
    pub av: f64,
}

pub struct MapSim {
    cache: StepCache,
    world: World,
    bodies: Vec<SimBody>,
    /// Per map body: finalized fixture templates (cap marks/static AABBs baked).
    fixture_templates: Vec<Option<Vec<Fixture>>>,
    joint_pms: Vec<f64>,
    joint_prismatic: Vec<Option<usize>>,
    map_bodies: Vec<Option<usize>>,
    teams_enabled: bool,
    disable_disc_collide: bool,
    velocity_iterations: usize,
    position_iterations: usize,
    ftu: i64,
    fte: i64,
    rl: i64,
    lscr: i64,
    base_state: Value,
    bodies_initialized: bool,
    fixed_pairs_configured: bool,
}

fn pair_value(v: Option<&Value>) -> V2 {
    v.and_then(Value::as_array)
        .map(|a| {
            V2::new(
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.5),
            )
        })
        .unwrap_or_default()
}

fn set_pair(value: &mut Value, x: f64, y: f64) {
    if let Value::Array(pair) = value {
        if pair.len() == 2 {
            pair[0] = Value::from(x);
            pair[1] = Value::from(y);
            return;
        }
    }
    *value = Value::Array(vec![Value::from(x), Value::from(y)]);
}

fn set_in_map(map: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = map.get_mut(key) {
        *slot = value;
    } else {
        map.insert(key.to_string(), value);
    }
}

impl MapSim {
    /// Build a typed simulator from an initial state, or `None` if the state
    /// uses features not handled by the typed path (players/discs/projectiles,
    /// shrink shapes, force zones, non-LPJ joints, ...).
    pub fn new(state: &Value, map: &MapFile, game_settings: &Value, admin: &Value) -> Option<Self> {
        let top = state.as_object()?;
        if !top.get("discs")?.as_array()?.is_empty() {
            return None;
        }
        if !top.get("discDeaths")?.as_array()?.is_empty() {
            return None;
        }
        if !top.get("projectiles")?.as_array()?.is_empty() {
            return None;
        }
        if !top.get("players")?.as_array()?.is_empty() {
            return None;
        }
        if !top.get("scores")?.as_array()?.is_empty() {
            return None;
        }
        if top.get("rc").map(|v| !v.is_null()).unwrap_or(false) {
            return None;
        }
        if top.get("fte").and_then(Value::as_i64).unwrap_or(-1) != -1 {
            return None;
        }
        let physics = top.get("physics")?.as_object()?;
        if physics
            .get("ss")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
        {
            return None;
        }
        let bodies_in = physics.get("bodies")?.as_array()?;
        let joints_in = physics.get("joints")?.as_array()?;

        if admin
            .get("playersLeft")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
        {
            return None;
        }
        if admin.get("playersJoined").is_some() {
            return None;
        }
        if admin.get("pc").and_then(Value::as_i64) == Some(2) {
            return None;
        }

        let mut cache = StepCache::default();
        let null_value = Value::Null;
        cache.ensure(
            map,
            physics.get("shapes").unwrap_or(&null_value),
            physics.get("fixtures").unwrap_or(&null_value),
            &Value::Array(bodies_in.clone()),
            &Value::Array(joints_in.clone()),
        );
        if !cache.shrink_shapes.is_empty() {
            return None;
        }
        if cache.bodies.len() != bodies_in.len() || cache.joints.len() != joints_in.len() {
            return None;
        }
        // Typed path currently supports maps whose joints are all LPJ (or none),
        // and no active force zones.
        for joint in &cache.joints {
            match joint {
                None => {}
                Some(CachedJoint::Lpj { .. }) => {}
                _ => return None,
            }
        }
        for body in cache.bodies.iter().flatten() {
            if body.has_force_zone && body.force_zone.enabled {
                return None;
            }
        }

        let map_settings = top.get("ms").cloned().unwrap_or(Value::Null);
        let teams_enabled = game_settings
            .get("tea")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let disable_disc_collide = map_settings
            .get("nc")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let pq = map_settings.get("pq").and_then(Value::as_i64).unwrap_or(1);
        let (velocity_iterations, position_iterations) = if pq == 2 { (15, 15) } else { (2, 6) };

        // Cap-zone fixture marks (state capZones are static without discs).
        let mut cap_marks: Vec<(usize, (i32, i32))> = Vec::new();
        let fixtures_len = physics
            .get("fixtures")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if let Some(caps) = top.get("capZones").and_then(Value::as_array) {
            for (cap_zone_index, cap_zone) in caps.iter().enumerate() {
                if !cap_zone.is_object() {
                    continue;
                }
                let fixture_index = vi(cap_zone, "i");
                if fixture_index >= 0 && (fixture_index as usize) < fixtures_len {
                    let key = fixture_index as usize;
                    let value = (cap_zone_index as i32, vi(cap_zone, "ty") as i32);
                    if let Some(entry) = cap_marks.iter_mut().find(|(k, _)| *k == key) {
                        entry.1 = value;
                    } else {
                        cap_marks.push((key, value));
                    }
                }
            }
        }

        let mut bodies = Vec::with_capacity(bodies_in.len());
        let mut fixture_templates = Vec::with_capacity(bodies_in.len());
        for (bi, cached_body) in cache.bodies.iter().enumerate() {
            let Some(cached_body) = cached_body else {
                bodies.push(SimBody::default());
                fixture_templates.push(None);
                continue;
            };
            let body_json = bodies_in.get(bi)?;
            let p = pair_value(body_json.get("p"));
            let a = vf(body_json, "a");
            let (lv, av) = if cached_body.kind == BodyKind::Static {
                (V2::default(), 0.0)
            } else {
                (pair_value(body_json.get("lv")), vf(body_json, "av"))
            };
            bodies.push(SimBody { p, a, lv, av });

            let mut fixtures = cached_body.template_fixtures.clone();
            for (fi, fixture) in fixtures.iter_mut().enumerate() {
                let cached_fixture = &cached_body.fixtures[fi];
                if !cap_marks.is_empty() {
                    let (cap_id, cap_type) = cap_marks
                        .iter()
                        .rev()
                        .find(|(fixture_index, _)| {
                            *fixture_index == cached_fixture.map_fixture_index
                        })
                        .map(|(_, (id, ty))| (*id, *ty))
                        .unwrap_or((-1, -1));
                    fixture.cap_zone = cap_id >= 0;
                    fixture.cap_type = cap_type;
                    fixture.cap_id = cap_id;
                }
                if cached_body.kind == BodyKind::Static {
                    fixture.static_aabb = Some(fixture.shape.aabb(p, a));
                }
            }
            fixture_templates.push(Some(fixtures));
        }

        let mut joint_pms = Vec::with_capacity(joints_in.len());
        for joint_json in joints_in {
            joint_pms.push(vf(joint_json, "pms"));
        }

        Some(Self {
            cache,
            world: World::new(),
            bodies,
            fixture_templates,
            joint_pms,
            joint_prismatic: vec![None; joints_in.len()],
            map_bodies: Vec::new(),
            teams_enabled,
            disable_disc_collide,
            velocity_iterations,
            position_iterations,
            ftu: top.get("ftu").and_then(Value::as_i64).unwrap_or(-1),
            fte: -1,
            rl: top.get("rl").and_then(Value::as_i64).unwrap_or(0),
            lscr: top.get("lscr").and_then(Value::as_i64).unwrap_or(-1),
            base_state: state.clone(),
            bodies_initialized: false,
            fixed_pairs_configured: false,
        })
    }

    pub fn step(&mut self, _inputs: &[SimInput]) {
        let unfreeze_in = self.ftu;
        if unfreeze_in == -1 {
            self.build_and_step();
        }
        self.rl += 1;
        if self.ftu > -1 {
            self.ftu -= 1;
        }
    }

    fn init_world_bodies(&mut self) {
        let world = &mut self.world;
        let ground_body = Body {
            kind: BodyKind::Static,
            name: ground_name(),
            fixtures: world.take_fixture_vec(),
            ..Body::default()
        };
        world.add_body(ground_body);
        self.map_bodies.clear();
        self.map_bodies.resize(self.cache.bodies.len(), None);
        for (bi, cached_body) in self.cache.bodies.iter().enumerate() {
            let Some(cached_body) = cached_body else {
                continue;
            };
            let bs = self.bodies[bi];
            let mut body = Body {
                kind: cached_body.kind,
                name: cached_body.name.clone(),
                fixtures: world.take_fixture_vec(),
                pos: bs.p,
                angle: bs.a,
                vel: if cached_body.kind == BodyKind::Static {
                    V2::default()
                } else {
                    bs.lv
                },
                ang_vel: if cached_body.kind == BodyKind::Static {
                    0.0
                } else {
                    bs.av
                },
                mass: cached_body.mass,
                inv_mass: cached_body.inv_mass,
                inertia: cached_body.inertia,
                inv_inertia: cached_body.inv_inertia,
                local_center: cached_body.local_center,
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
            if let Some(template) = &self.fixture_templates[bi] {
                body.fixtures.extend_from_slice(template);
            }
            let engine_body_index = world.add_body_precomputed(body);
            self.map_bodies[bi] = Some(engine_body_index);
        }
        self.bodies_initialized = true;
    }

    fn build_and_step(&mut self) {
        if !self.bodies_initialized {
            self.init_world_bodies();
        }
        let world = &mut self.world;
        world.reset_step_state();
        world.gravity = V2::new(0.0, 20.0);
        world.teams_enabled = self.teams_enabled;
        world.disable_disc_collide = self.disable_disc_collide;
        world.auto_joint_gameplay = false;
        world.velocity_iterations = self.velocity_iterations;
        world.position_iterations = self.position_iterations;

        // Reapply map constant forces to the persistent dynamic bodies.
        for (bi, cached_body) in self.cache.bodies.iter().enumerate() {
            let Some(cached_body) = cached_body else {
                continue;
            };
            let Some(Some(engine_body_index)) = self.map_bodies.get(bi).copied() else {
                continue;
            };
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
        let ground = 0usize;

        self.joint_prismatic.clear();
        self.joint_prismatic.resize(self.cache.joints.len(), None);
        let resolve_body = |map_body_id: i64| -> usize {
            if map_body_id < 0 {
                ground
            } else {
                self.map_bodies
                    .get(map_body_id as usize)
                    .copied()
                    .flatten()
                    .unwrap_or(ground)
            }
        };
        for (joint_index, cached_joint) in self.cache.joints.iter().enumerate() {
            let Some(CachedJoint::Lpj {
                ba,
                bb,
                pa,
                pax,
                pay,
                plen,
                pf,
            }) = cached_joint
            else {
                continue;
            };
            let engine_body_a = resolve_body(*ba);
            let engine_body_b = resolve_body(*bb);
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
                motor_speed: self.joint_pms[joint_index],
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
            self.joint_prismatic[joint_index] = Some(engine_joint_index);
            world
                .joint_order
                .push(JointRef::Prismatic(engine_joint_index));
        }

        if !self.fixed_pairs_configured {
            world.configure_fixed_pairs();
            self.fixed_pairs_configured = true;
        }
        world.step_with_begin(
            TICK_DT,
            world.velocity_iterations,
            world.position_iterations,
            |_| {},
        );

        for (bi, cached_body) in self.cache.bodies.iter().enumerate() {
            let Some(cached_body) = cached_body else {
                continue;
            };
            let Some(Some(engine_body_index)) = self.map_bodies.get(bi).copied() else {
                continue;
            };
            let b = &world.bodies[engine_body_index];
            let bs = &mut self.bodies[bi];
            bs.p = b.pos;
            bs.a = b.angle;
            if cached_body.kind == BodyKind::Static {
                bs.lv = V2::default();
                bs.av = 0.0;
            } else {
                bs.lv = b.vel;
                bs.av = b.ang_vel;
            }
        }
        for (joint_index, handle) in self.joint_prismatic.iter().enumerate() {
            if let Some(pi) = handle {
                self.joint_pms[joint_index] = world.prismatic_joints[*pi].motor_speed;
            }
        }
    }

    /// Convert the typed state back to the serialized JSON state shape.
    pub fn to_value(&self) -> Value {
        let mut out = self.base_state.clone();
        if let Some(obj) = out.as_object_mut() {
            set_in_map(obj, "rl", Value::from(self.rl));
            set_in_map(obj, "ftu", Value::from(self.ftu));
            set_in_map(obj, "fte", Value::from(self.fte));
            set_in_map(obj, "lscr", Value::from(self.lscr));
            if let Some(Value::Object(shake)) = obj.get_mut("shk") {
                set_in_map(shake, "x", Value::from(0.0));
                set_in_map(shake, "y", Value::from(0.0));
            } else {
                let mut shake = Map::with_capacity(2);
                shake.insert("x".into(), Value::from(0.0));
                shake.insert("y".into(), Value::from(0.0));
                obj.insert("shk".to_string(), Value::Object(shake));
            }
            set_in_map(obj, "sts", Value::Null);
        }
        if let Some(Value::Object(physics)) = out.get_mut("physics") {
            set_in_map(physics, "ss", Value::Array(Vec::new()));
            if let Some(Value::Array(bodies)) = physics.get_mut("bodies") {
                for (bi, body) in bodies.iter_mut().enumerate() {
                    let Some(Some(cached_body)) = self.cache.bodies.get(bi).map(Option::as_ref)
                    else {
                        *body = Value::Null;
                        continue;
                    };
                    let bs = &self.bodies[bi];
                    if let Value::Object(map) = body {
                        if let Some(v) = map.get_mut("p") {
                            set_pair(v, bs.p.x, bs.p.y);
                        } else {
                            map.insert(
                                "p".into(),
                                Value::Array(vec![Value::from(bs.p.x), Value::from(bs.p.y)]),
                            );
                        }
                        set_in_map(map, "a", Value::from(bs.a));
                        set_in_map(
                            map,
                            "av",
                            Value::from(if cached_body.kind == BodyKind::Static {
                                0.0
                            } else {
                                bs.av
                            }),
                        );
                        let lv = if cached_body.kind == BodyKind::Static {
                            V2::default()
                        } else {
                            bs.lv
                        };
                        if let Some(v) = map.get_mut("lv") {
                            set_pair(v, lv.x, lv.y);
                        } else {
                            map.insert(
                                "lv".into(),
                                Value::Array(vec![Value::from(lv.x), Value::from(lv.y)]),
                            );
                        }
                    }
                }
            }
            if let Some(Value::Array(joints)) = physics.get_mut("joints") {
                for (ji, joint) in joints.iter_mut().enumerate() {
                    if let Some(Value::Object(map)) = Some(joint) {
                        if matches!(
                            self.cache.joints.get(ji),
                            Some(Some(CachedJoint::Lpj { .. }))
                        ) {
                            if let Some(pms) = self.joint_pms.get(ji) {
                                set_in_map(map, "pms", Value::from(*pms));
                            }
                        }
                    }
                }
            }
        }
        out
    }
}
