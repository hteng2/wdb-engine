//! Compiled static map physics reused across ticks.
//!
//! The reference rebuilds its Box2D world from the serialized map physics every
//! tick. Most of that serialized data (shapes, fixtures, body properties, joint
//! definitions, layer order) never changes during a match, so parsing it once
//! and reusing the result is a pure performance win: the simulation still builds
//! a fresh `World` in the exact same order every tick.
//!
//! Only fields that the simulation itself mutates are read back from the state
//! each tick (body `p`/`a`/`lv`/`av`, joints' `cs`/`ms`/`pms`, shrinking shapes'
//! `ss`, and cap-zone marks from `capZones`).

use super::init::{truthy, vb, vf, vi};
use super::*;
use crate::game::map::ForceZone;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct ShapeEntry {
    /// Base (unshrunk) shape; shrinking maps recompute this per tick.
    pub shape: Arc<LocalShape>,
    pub sk: bool,
}

pub(super) struct ShrinkShape {
    pub index: usize,
    pub is_circle: bool,
    pub base: f64,
}

pub(super) struct CachedFixture {
    pub map_fixture_index: usize,
    pub shape_index: usize,
    pub color: u32,
    pub density: f64,
    pub friction: f64,
    pub restitution: f64,
    pub death: bool,
    pub no_grapple: bool,
    pub inner_grapple: bool,
}

pub(super) struct CachedConstForce {
    pub x: f64,
    pub y: f64,
    pub world: bool,
    pub torque: f64,
}

#[derive(Clone, Copy)]
pub(super) enum BodyKey {
    P,
    A,
    Av,
    Lv,
    Other,
}

pub(super) struct CachedBody {
    pub kind: BodyKind,
    pub name: std::sync::Arc<str>,
    pub fixed_rotation: bool,
    pub collide_players: bool,
    pub group_mask: u8,
    pub group: u8,
    pub damping_lin: f64,
    pub damping_ang: f64,
    pub bullet: bool,
    pub force_zone: ForceZone,
    pub has_force_zone: bool,
    pub constant_force: Option<CachedConstForce>,
    pub fixtures: Vec<CachedFixture>,
    /// Prebuilt fixture templates (base/unshrunk shapes, uncapped); per-tick
    /// rebuilds clone these instead of reconstructing every field.
    pub template_fixtures: Vec<Fixture>,

    /// Static body transform (constant for a map).
    pub static_position: V2,
    pub static_angle: f64,
    /// Precomputed rigid-body mass data (valid while shapes are unshrunk).
    pub mass: f64,
    pub inv_mass: f64,
    pub inertia: f64,
    pub inv_inertia: f64,
    pub local_center: V2,
    pub has_shrink_shape: bool,
    /// Order of the body object's keys in the serialized state.
    pub key_order: Vec<BodyKey>,
    pub has_unknown_body_keys: bool,
}

pub(super) enum CachedJoint {
    Lpj {
        ba: i64,
        bb: i64,
        pa: f64,
        pax: f64,
        pay: f64,
        plen: f64,
        pf: f64,
    },
    Lsj {
        ba: i64,
        bb: i64,
        sax: f64,
        say: f64,
        slen: f64,
        sf: f64,
    },
    Revolute {
        ba: i64,
        bb: i64,
        aa: V2,
        ab: V2,
        enable_limit: bool,
        lower_angle: f64,
        upper_angle: f64,
        enable_motor: bool,
        max_motor_torque: f64,
        motor_speed: f64,
        collide_connected: bool,
    },
    Prismatic {
        ba: i64,
        bb: i64,
        aa: V2,
        ab: V2,
        axa: V2,
        lower_translation: f64,
        upper_translation: f64,
        enable_limit: bool,
        enable_motor: bool,
        max_motor_force: f64,
        collide_connected: bool,
        auto_reverse: bool,
    },
    Distance {
        ba: i64,
        bb: i64,
        aa: V2,
        ab: V2,
        len: f64,
        frequency_hz: f64,
        damping_ratio: f64,
        collide_connected: bool,
    },
    Gear {
        ja: usize,
        jb: usize,
        ratio: f64,
    },
}

#[derive(Default)]
pub struct StepCache {
    map_ptr: usize,
    initialized: bool,
    pub(super) shapes: Vec<Option<ShapeEntry>>,
    pub(super) shrink_shapes: Vec<ShrinkShape>,
    pub(super) bodies: Vec<Option<CachedBody>>,
    pub(super) joints: Vec<Option<CachedJoint>>,
    pub(super) fixture_owner: HashMap<usize, (usize, usize)>,
    pub(super) world: World,
    pub(super) scratch: super::step::StepScratch,
}

pub(super) fn pair(value: Option<&Value>, default: V2) -> V2 {
    value
        .and_then(Value::as_array)
        .map(|pair| {
            V2::new(
                pair[0].as_f64().unwrap_or(0.0),
                pair[1].as_f64().unwrap_or(0.0),
            )
        })
        .unwrap_or(default)
}

impl StepCache {
    /// Rebuild the compiled map if it was never built or the map changed.
    pub(super) fn ensure(
        &mut self,
        map: &MapFile,
        shapes_val: &Value,
        fixtures_val: &Value,
        bodies_val: &Value,
        joints_val: &Value,
    ) {
        let map_ptr = map as *const MapFile as usize;
        if self.initialized && self.map_ptr == map_ptr {
            return;
        }
        self.rebuild(shapes_val, fixtures_val, bodies_val, joints_val);
        self.map_ptr = map_ptr;
        self.initialized = true;
    }

    fn rebuild(
        &mut self,
        shapes_val: &Value,
        fixtures_val: &Value,
        bodies_val: &Value,
        joints_val: &Value,
    ) {
        let empty_obj = Value::Object(Map::new());
        let shapes_in: &[Value] = shapes_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let fixtures_in: &[Value] = fixtures_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let bodies_in: &[Value] = bodies_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let joints_in: &[Value] = joints_val.as_array().map(Vec::as_slice).unwrap_or(&[]);

        self.shapes.clear();
        self.shapes.reserve(shapes_in.len());
        self.shrink_shapes.clear();
        for (shape_index, shape_json) in shapes_in.iter().enumerate() {
            if !shape_json.is_object() {
                self.shapes.push(None);
                continue;
            }
            let type_name = shape_json.get("type").and_then(Value::as_str).unwrap_or("");
            let center = pair(shape_json.get("c"), V2::default());
            let sk = vb(shape_json, "sk");
            let shape = match type_name {
                "bx" => {
                    let width = vf(shape_json, "w");
                    if sk {
                        self.shrink_shapes.push(ShrinkShape {
                            index: shape_index,
                            is_circle: false,
                            base: width,
                        });
                    }
                    Some(LocalShape::new_box(
                        center,
                        V2::new(width / 2.0, vf(shape_json, "h") / 2.0),
                        vf(shape_json, "a"),
                    ))
                }
                "ci" => {
                    let radius = vf(shape_json, "r");
                    if sk {
                        self.shrink_shapes.push(ShrinkShape {
                            index: shape_index,
                            is_circle: true,
                            base: radius,
                        });
                    }
                    Some(LocalShape::Circle {
                        c: center,
                        r: radius,
                    })
                }
                "po" => {
                    let mut points: Vec<V2> = shape_json
                        .get("v")
                        .and_then(Value::as_array)
                        .map(|pair| {
                            pair.iter()
                                .filter_map(|position| position.as_array())
                                .map(|position| {
                                    V2::new(
                                        position[0].as_f64().unwrap_or(0.0),
                                        position[1].as_f64().unwrap_or(0.0),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if points.len() >= 3 {
                        points = convex_hull(&points);
                        Some(LocalShape::new_poly(points))
                    } else {
                        Some(LocalShape::Circle {
                            c: V2::default(),
                            r: 2.0,
                        })
                    }
                }
                _ => None,
            };
            self.shapes.push(shape.map(|shape| ShapeEntry {
                shape: Arc::new(shape),
                sk,
            }));
        }

        self.bodies.clear();
        self.bodies.reserve(bodies_in.len());
        self.fixture_owner.clear();
        for (bi, map_body) in bodies_in.iter().enumerate() {
            if !map_body.is_object() {
                self.bodies.push(None);
                continue;
            }
            let fixture_indices: Vec<i64> = map_body
                .get("fx")
                .and_then(Value::as_array)
                .map(|pair| pair.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default();
            let has_physics = fixture_indices.iter().any(|&fixture_index| {
                fixtures_in
                    .get(fixture_index.max(0) as usize)
                    .map(|fixture_json| !vb(fixture_json, "np"))
                    .unwrap_or(false)
            });
            let props = map_body.get("s").unwrap_or(&empty_obj);
            let body_type = props.get("type").and_then(Value::as_str).unwrap_or("s");
            let kind = if body_type == "s" || !has_physics {
                BodyKind::Static
            } else if body_type == "d" {
                BodyKind::Dynamic
            } else if body_type == "k" {
                BodyKind::Kinematic
            } else {
                BodyKind::Static
            };
            let static_position = pair(map_body.get("p"), V2::default());
            let static_angle = vf(map_body, "a");
            let mut key_order = Vec::new();
            let mut has_unknown_body_keys = false;
            if let Some(body_object) = map_body.as_object() {
                for key in body_object.keys() {
                    let body_key = match key.as_str() {
                        "p" => BodyKey::P,
                        "a" => BodyKey::A,
                        "av" => BodyKey::Av,
                        "lv" => BodyKey::Lv,
                        _ => {
                            if !matches!(key.as_str(), "cf" | "fx" | "fz" | "s") {
                                has_unknown_body_keys = true;
                            }
                            BodyKey::Other
                        }
                    };
                    key_order.push(body_key);
                }
            }
            let mut fixed_rotation = vb(props, "fr");
            if fixed_rotation {
                for joint_json in joints_in {
                    if !joint_json.is_object() {
                        continue;
                    }
                    if joint_json.get("ba").and_then(Value::as_i64) == Some(bi as i64)
                        || joint_json.get("bb").and_then(Value::as_i64) == Some(bi as i64)
                    {
                        fixed_rotation = false;
                        break;
                    }
                }
            }
            let collide_players = props.get("f_p").map(|v| truthy(Some(v))).unwrap_or(true);
            let collide_group_a = props.get("f_1").map(|v| truthy(Some(v))).unwrap_or(true);
            let collide_group_b = props.get("f_2").map(|v| truthy(Some(v))).unwrap_or(true);
            let collide_group_c = props.get("f_3").map(|v| truthy(Some(v))).unwrap_or(true);
            let collide_group_d = props.get("f_4").map(|v| truthy(Some(v))).unwrap_or(true);
            let mut group_mask = 0u8;
            if collide_group_a {
                group_mask |= 0b0001;
            }
            if collide_group_b {
                group_mask |= 0b0010;
            }
            if collide_group_c {
                group_mask |= 0b0100;
            }
            if collide_group_d {
                group_mask |= 0b1000;
            }
            let collide_group = props.get("f_c").and_then(Value::as_i64).unwrap_or(1);
            let group = match collide_group {
                1..=4 => 1u8 << (collide_group - 1),
                _ => 0b0001,
            };
            let force_zone_json = map_body.get("fz");
            let force_zone = match force_zone_json {
                Some(force_zone_json) => ForceZone {
                    enabled: vb(force_zone_json, "on"),
                    force_x: vf(force_zone_json, "x"),
                    force_y: vf(force_zone_json, "y"),
                    affects_discs: vb(force_zone_json, "d"),
                    affects_platforms: vb(force_zone_json, "p"),
                    affects_arrows: vb(force_zone_json, "a"),
                    force_type: vi(force_zone_json, "t") as i16,
                    radial_force: vf(force_zone_json, "cf"),
                },
                None => ForceZone::default(),
            };
            let constant_force = map_body.get("cf").map(|cf| CachedConstForce {
                x: vf(cf, "x"),
                y: vf(cf, "y"),
                world: vb(cf, "w"),
                torque: vf(cf, "ct"),
            });
            let mut fixtures = Vec::new();
            let mut static_aabbs = Vec::new();
            for raw_fixture_index in &fixture_indices {
                let map_fixture_index = (*raw_fixture_index).max(0) as usize;
                let Some(fixture_json) = fixtures_in.get(map_fixture_index) else {
                    continue;
                };
                if vb(fixture_json, "np") {
                    continue;
                }
                let shape_index = vi(fixture_json, "sh").max(0) as usize;
                if !matches!(self.shapes.get(shape_index), Some(Some(_))) {
                    continue;
                }
                let mut friction = match fixture_json.get("fr").and_then(Value::as_f64) {
                    Some(v) => v,
                    None => vf(props, "fric"),
                };
                let friction_players = fixture_json
                    .get("fp")
                    .map(|v| match v {
                        Value::Null => vb(props, "fricp"),
                        other => truthy(Some(other)),
                    })
                    .unwrap_or_else(|| vb(props, "fricp"));
                if friction_players {
                    friction = -friction;
                }
                let restitution = fixture_json
                    .get("re")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(|| vf(props, "re"));
                let mut density = fixture_json
                    .get("de")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(|| vf(props, "de"));
                if density <= 0.0 {
                    density = 0.0001;
                }
                let fixture_index = fixtures.len();
                fixtures.push(CachedFixture {
                    map_fixture_index,
                    shape_index,
                    color: fixture_json
                        .get("f")
                        .and_then(Value::as_u64)
                        .unwrap_or(0x4f7cac) as u32,
                    density,
                    friction,
                    restitution,
                    death: vb(fixture_json, "d"),
                    no_grapple: vb(fixture_json, "ng"),
                    inner_grapple: vb(fixture_json, "ig"),
                });
                let static_aabb = if kind == BodyKind::Static {
                    let entry = self.shapes[shape_index].as_ref().unwrap();
                    if entry.sk {
                        None
                    } else {
                        Some(entry.shape.aabb(static_position, static_angle))
                    }
                } else {
                    None
                };
                self.fixture_owner
                    .insert(map_fixture_index, (bi, fixture_index));
                static_aabbs.push(static_aabb);
            }
            let has_shrink_shape = fixtures.iter().any(|fixture| {
                self.shapes
                    .get(fixture.shape_index)
                    .and_then(Option::as_ref)
                    .map(|entry| entry.sk)
                    .unwrap_or(false)
            });
            let template_fixtures: Vec<Fixture> = fixtures
                .iter()
                .enumerate()
                .map(|(fixture_index, cached_fixture)| {
                    let shape = self.shapes[cached_fixture.shape_index]
                        .as_ref()
                        .unwrap()
                        .shape
                        .clone();
                    Fixture {
                        shape,
                        color: cached_fixture.color,
                        density: cached_fixture.density,
                        friction: cached_fixture.friction,
                        restitution: cached_fixture.restitution,
                        death: cached_fixture.death,
                        no_physics: false,
                        no_grapple: cached_fixture.no_grapple,
                        collide_players,
                        density_scaled: false,
                        inner_grapple: cached_fixture.inner_grapple,
                        cap_zone: false,
                        cap_type: -1,
                        cap_id: -1,
                        vtolwing: false,
                        cat_bits: 0,
                        mask_bits: 0,
                        filter_cat: 0,
                        filter_mask: 0,
                        static_aabb: static_aabbs[fixture_index],
                    }
                })
                .collect();
            let mut mass = 0.0;
            let mut inv_mass = 0.0;
            let mut inertia = 0.0;
            let mut inv_inertia = 0.0;
            let mut local_center = V2::default();
            if kind == BodyKind::Dynamic {
                let mut total_mass = 0.0;
                let mut center = V2::default();
                let mut total_inertia = 0.0;
                for fixture in fixtures.iter().rev() {
                    let density = fixture.density;
                    if density == 0.0 {
                        continue;
                    }
                    let (m, c, i) = self.shapes[fixture.shape_index]
                        .as_ref()
                        .unwrap()
                        .shape
                        .mass_data(density);
                    total_mass += m;
                    center += c * m;
                    total_inertia += i;
                }
                if total_mass > 0.0 {
                    inv_mass = 1.0 / total_mass;
                    center = center * inv_mass;
                } else {
                    total_mass = 1.0;
                    inv_mass = 1.0;
                }
                if total_inertia > 0.0 && !fixed_rotation {
                    total_inertia -= total_mass * (center.x * center.x + center.y * center.y);
                    inertia = total_inertia;
                    inv_inertia = 1.0 / total_inertia;
                } else {
                    inertia = 0.0;
                    inv_inertia = 0.0;
                }
                mass = total_mass;
                local_center = center;
            }
            self.bodies.push(Some(CachedBody {
                kind,
                name: Arc::from(props.get("n").and_then(Value::as_str).unwrap_or("")),
                fixed_rotation,
                collide_players,
                group_mask,
                group,
                damping_lin: vf(props, "ld"),
                damping_ang: vf(props, "ad"),
                bullet: vb(props, "bu"),
                force_zone,
                has_force_zone: force_zone_json.is_some(),
                constant_force,
                fixtures,
                template_fixtures,
                static_position,
                static_angle,
                mass,
                inv_mass,
                inertia,
                inv_inertia,
                local_center,
                has_shrink_shape,
                key_order,
                has_unknown_body_keys,
            }));
        }

        self.joints.clear();
        self.joints.reserve(joints_in.len());
        for joint_json in joints_in {
            if !joint_json.is_object() {
                self.joints.push(None);
                continue;
            }
            let joint_type = joint_json.get("type").and_then(Value::as_str).unwrap_or("");
            let ba = joint_json.get("ba").and_then(Value::as_i64).unwrap_or(-1);
            let bb = joint_json.get("bb").and_then(Value::as_i64).unwrap_or(-1);
            let joint_def = joint_json.get("d").unwrap_or(&empty_obj);
            let joint = match joint_type {
                "lpj" => Some(CachedJoint::Lpj {
                    ba,
                    bb,
                    pa: vf(joint_json, "pa"),
                    pax: vf(joint_json, "pax"),
                    pay: vf(joint_json, "pay"),
                    plen: vf(joint_json, "plen"),
                    pf: vf(joint_json, "pf"),
                }),
                "lsj" => Some(CachedJoint::Lsj {
                    ba,
                    bb,
                    sax: vf(joint_json, "sax"),
                    say: vf(joint_json, "say"),
                    slen: vf(joint_json, "slen"),
                    sf: vf(joint_json, "sf"),
                }),
                "rv" => Some(CachedJoint::Revolute {
                    ba,
                    bb,
                    aa: pair(joint_json.get("aa"), V2::default()),
                    ab: pair(joint_json.get("ab"), V2::default()),
                    enable_limit: vb(joint_def, "el"),
                    lower_angle: vf(joint_def, "la"),
                    upper_angle: vf(joint_def, "ua"),
                    enable_motor: vb(joint_def, "em"),
                    max_motor_torque: vf(joint_def, "mmt"),
                    motor_speed: vf(joint_def, "ms"),
                    collide_connected: vb(joint_def, "cc"),
                }),
                "p" => Some(CachedJoint::Prismatic {
                    ba,
                    bb,
                    aa: pair(joint_json.get("aa"), V2::default()),
                    ab: pair(joint_json.get("ab"), V2::default()),
                    axa: pair(joint_json.get("axa"), V2::new(1.0, 0.0)),
                    lower_translation: vf(joint_def, "lt"),
                    upper_translation: vf(joint_def, "ut"),
                    enable_limit: vb(joint_def, "el"),
                    enable_motor: vb(joint_def, "em"),
                    max_motor_force: vf(joint_def, "mmf"),
                    collide_connected: vb(joint_def, "cc"),
                    auto_reverse: vb(joint_def, "cd"),
                }),
                "d" => Some(CachedJoint::Distance {
                    ba,
                    bb,
                    aa: pair(joint_json.get("aa"), V2::default()),
                    ab: pair(joint_json.get("ab"), V2::default()),
                    len: vf(joint_json, "len"),
                    frequency_hz: vf(joint_def, "fh"),
                    damping_ratio: vf(joint_def, "dr"),
                    collide_connected: vb(joint_def, "cc"),
                }),
                "g" => Some(CachedJoint::Gear {
                    ja: vi(joint_json, "ja").max(0) as usize,
                    jb: vi(joint_json, "jb").max(0) as usize,
                    ratio: vf(joint_json, "r"),
                }),
                _ => None,
            };
            self.joints.push(joint);
        }
    }

    /// Read the current shrinking-shape overrides from `physics.ss`.
    pub(super) fn shrink_values(&self, ss_val: &Value) -> HashMap<usize, f64> {
        let mut shrink_values = HashMap::new();
        if self.shrink_shapes.is_empty() {
            return shrink_values;
        }
        let shrink_states_in: &[Value] = ss_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
        for shrink_entry in shrink_states_in {
            if let Some(arr) = shrink_entry.as_array() {
                if arr.len() >= 2 {
                    if let Some(shape_index) = arr[0].as_f64() {
                        if let Some(shrink_value) = arr[1].as_f64() {
                            shrink_values.insert(shape_index as usize, shrink_value);
                        }
                    }
                }
            }
        }
        shrink_values
    }

    /// Effective shape for a fixture this tick (applies `ss` shrinking).
    pub(super) fn shape_for(
        &self,
        shape_index: usize,
        shrink_values: &HashMap<usize, f64>,
    ) -> Option<Arc<LocalShape>> {
        let entry = self.shapes.get(shape_index)?.as_ref()?;
        if entry.sk {
            if let Some(&value) = shrink_values.get(&shape_index) {
                return Some(Arc::new(match entry.shape.as_ref() {
                    LocalShape::Box { c, half, a, .. } => {
                        LocalShape::new_box(*c, V2::new(value / 2.0, half.y), *a)
                    }
                    LocalShape::Circle { c, .. } => LocalShape::Circle { c: *c, r: value },
                    other => other.clone(),
                }));
            }
        }
        Some(entry.shape.clone())
    }
}
