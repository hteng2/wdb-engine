//! Compiled immutable map data shared by all V2 ticks.
//!
//! This is the V2 equivalent of rebuilding the reference Box2D map world: the
//! normalized physics payload is decoded once into shapes, fixture templates,
//! body metadata/mass data, and joint definitions. The compiled order matches
//! the reference body/fixture/joint construction order.

use super::json::normalized_physics_arc;
use super::layout::MapLayout;
use super::queries::StaticQueryCache;
use crate::game::map::MapFile;
use crate::game::v2::physics::{
    convex_hull, floor_team_for_name, BodyKind, Fixture, LocalShape, V2,
};
use crate::game::v2::wire::value::{
    get_f64_or, get_i64_trunc, get_truthy, pair_from_value, truthy,
};
use serde_json::{Map, Value};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKey {
    P,
    A,
    Av,
    Lv,
    Other,
}

pub(crate) fn body_key_meta(body_object: &Map<String, Value>) -> (Vec<BodyKey>, bool) {
    let mut key_order = Vec::with_capacity(body_object.len());
    let mut has_unknown_body_keys = false;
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
    (key_order, has_unknown_body_keys)
}

#[derive(Clone, Copy, Debug)]
pub struct CompiledConstForce {
    pub x: f64,
    pub y: f64,
    pub world: bool,
    pub torque: f64,
}

#[derive(Clone, Debug)]
pub struct CompiledFixture {
    pub map_fixture_index: usize,
    pub shape_index: usize,
    pub density: f64,
    pub friction: f64,
    pub restitution: f64,
    pub death: bool,
    pub no_grapple: bool,
}

#[derive(Clone, Debug)]
pub struct CompiledBody {
    pub kind: BodyKind,
    pub fixed_rotation: bool,
    pub collide_players: bool,
    pub group_mask: u8,
    pub group: u8,
    pub damping_lin: f64,
    pub damping_ang: f64,
    pub bullet: bool,
    pub floor_team: u32,
    pub constant_force: Option<CompiledConstForce>,
    pub fixtures: Vec<CompiledFixture>,
    /// Prebuilt fixture templates (base/unshrunk shapes, uncapped).
    pub template_fixtures: Arc<[Fixture]>,
    pub static_position: V2,
    pub static_angle: f64,
    /// Precomputed rigid-body mass data (valid while shapes are unshrunk).
    pub mass: f64,
    pub inv_mass: f64,
    pub inertia: f64,
    pub inv_inertia: f64,
    pub local_center: V2,
    pub key_order: Vec<BodyKey>,
    pub has_unknown_body_keys: bool,
}

#[derive(Clone, Debug)]
pub enum CompiledJoint {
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

fn fixture_filter_bits(group: u8, group_mask: u8, collide_players: bool) -> (u32, u32) {
    let cat = (group as u32) << 2;
    let mut mask = 0xffffu32;
    if !collide_players {
        mask &= !1;
    }
    if (group_mask & 1) == 0 {
        mask &= !4;
    }
    if (group_mask & 2) == 0 {
        mask &= !8;
    }
    if (group_mask & 4) == 0 {
        mask &= !16;
    }
    if (group_mask & 8) == 0 {
        mask &= !32;
    }
    (cat, mask)
}

/// Immutable map data compiled once per map.
#[derive(Clone)]
pub struct CompiledMap {
    map: Arc<MapFile>,
    normalized_physics: Arc<Value>,
    layout: MapLayout,
    queries: StaticQueryCache,
    shapes: Vec<Option<Arc<LocalShape>>>,
    bodies: Vec<Option<CompiledBody>>,
    joints: Vec<Option<CompiledJoint>>,
    map_fixture_count: usize,
    /// `map fixture index -> (compiled body index, local fixture index)`.
    fixture_owner: Vec<Option<(usize, usize)>>,
}

impl CompiledMap {
    pub fn new(map: &MapFile) -> Self {
        let map = Arc::new(map.clone());
        let normalized_physics = normalized_physics_arc(&map);
        Self::from_physics(map, normalized_physics)
    }

    /// Compile from an explicit normalized physics payload (for states whose
    /// serialized physics differs from the map default).
    pub fn from_physics(map: Arc<MapFile>, physics: Arc<Value>) -> Self {
        let layout = MapLayout::from_map(&map);
        let queries = StaticQueryCache::from_map_and_layout(&map, &layout);
        let empty_obj = Value::Object(Map::new());
        let shapes_in: &[Value] = physics
            .get("shapes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let fixtures_in: &[Value] = physics
            .get("fixtures")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let bodies_in: &[Value] = physics
            .get("bodies")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let joints_in: &[Value] = physics
            .get("joints")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let map_fixture_count = fixtures_in.len();

        let mut shapes = Vec::with_capacity(shapes_in.len());
        for shape_json in shapes_in {
            if !shape_json.is_object() {
                shapes.push(None);
                continue;
            }
            let type_name = shape_json.get("type").and_then(Value::as_str).unwrap_or("");
            let center = pair_from_value(shape_json.get("c"), V2::default());
            let shape = match type_name {
                "bx" => {
                    let width = get_f64_or(shape_json, "w");
                    Some(LocalShape::new_box(
                        center,
                        V2::new(width / 2.0, get_f64_or(shape_json, "h") / 2.0),
                        get_f64_or(shape_json, "a"),
                    ))
                }
                "ci" => Some(LocalShape::Circle {
                    c: center,
                    r: get_f64_or(shape_json, "r"),
                }),
                "po" => {
                    let mut points: Vec<V2> = shape_json
                        .get("v")
                        .and_then(Value::as_array)
                        .map(|points| {
                            points
                                .iter()
                                .filter_map(|position| position.as_array())
                                .map(|position| {
                                    V2::new(
                                        position.first().and_then(Value::as_f64).unwrap_or(0.0),
                                        position.get(1).and_then(Value::as_f64).unwrap_or(0.0),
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
            shapes.push(shape.map(Arc::new));
        }

        let mut bodies: Vec<Option<CompiledBody>> = Vec::with_capacity(bodies_in.len());
        let mut fixture_owner: Vec<Option<(usize, usize)>> = vec![None; fixtures_in.len()];
        for (bi, map_body) in bodies_in.iter().enumerate() {
            if !map_body.is_object() {
                bodies.push(None);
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
                    .map(|fixture_json| !get_truthy(fixture_json, "np"))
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
            let static_position = pair_from_value(map_body.get("p"), V2::default());
            let static_angle = get_f64_or(map_body, "a");
            let (key_order, has_unknown_body_keys) = match map_body.as_object() {
                Some(body_object) => body_key_meta(body_object),
                None => (Vec::new(), false),
            };
            let mut fixed_rotation = get_truthy(props, "fr");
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
            let collide_players = props
                .get("f_p")
                .map(|value| truthy(Some(value)))
                .unwrap_or(true);
            let collide_group_a = props
                .get("f_1")
                .map(|value| truthy(Some(value)))
                .unwrap_or(true);
            let collide_group_b = props
                .get("f_2")
                .map(|value| truthy(Some(value)))
                .unwrap_or(true);
            let collide_group_c = props
                .get("f_3")
                .map(|value| truthy(Some(value)))
                .unwrap_or(true);
            let collide_group_d = props
                .get("f_4")
                .map(|value| truthy(Some(value)))
                .unwrap_or(true);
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
            let constant_force = map_body.get("cf").map(|cf| CompiledConstForce {
                x: get_f64_or(cf, "x"),
                y: get_f64_or(cf, "y"),
                world: get_truthy(cf, "w"),
                torque: get_f64_or(cf, "ct"),
            });
            let mut fixtures = Vec::new();
            let mut static_aabbs = Vec::new();
            for raw_fixture_index in &fixture_indices {
                let map_fixture_index = (*raw_fixture_index).max(0) as usize;
                let Some(fixture_json) = fixtures_in.get(map_fixture_index) else {
                    continue;
                };
                if get_truthy(fixture_json, "np") {
                    continue;
                }
                let shape_index = get_i64_trunc(fixture_json, "sh").max(0) as usize;
                if !matches!(shapes.get(shape_index), Some(Some(_))) {
                    continue;
                }
                let mut friction = match fixture_json.get("fr").and_then(Value::as_f64) {
                    Some(value) => value,
                    None => get_f64_or(props, "fric"),
                };
                let friction_players = fixture_json
                    .get("fp")
                    .map(|value| match value {
                        Value::Null => get_truthy(props, "fricp"),
                        other => truthy(Some(other)),
                    })
                    .unwrap_or_else(|| get_truthy(props, "fricp"));
                if friction_players {
                    friction = -friction;
                }
                let restitution = fixture_json
                    .get("re")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(|| get_f64_or(props, "re"));
                let mut density = fixture_json
                    .get("de")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(|| get_f64_or(props, "de"));
                if density <= 0.0 {
                    density = 0.0001;
                }
                let fixture_index = fixtures.len();
                fixtures.push(CompiledFixture {
                    map_fixture_index,
                    shape_index,
                    density,
                    friction,
                    restitution,
                    death: get_truthy(fixture_json, "d"),
                    no_grapple: get_truthy(fixture_json, "ng"),
                });
                let static_aabb = if kind == BodyKind::Static {
                    let shape = shapes[shape_index].as_ref().unwrap();
                    Some(shape.aabb(static_position, static_angle))
                } else {
                    None
                };
                if let Some(slot) = fixture_owner.get_mut(map_fixture_index) {
                    *slot = Some((bi, fixture_index));
                }
                static_aabbs.push(static_aabb);
            }

            let (filter_cat, filter_mask) = fixture_filter_bits(group, group_mask, collide_players);
            let template_fixtures_vec: Vec<Fixture> = fixtures
                .iter()
                .enumerate()
                .map(|(fixture_index, compiled_fixture)| {
                    let shape = shapes[compiled_fixture.shape_index]
                        .as_ref()
                        .unwrap()
                        .clone();
                    Fixture {
                        shape,
                        density: compiled_fixture.density,
                        friction: compiled_fixture.friction,
                        restitution: compiled_fixture.restitution,
                        death: compiled_fixture.death,
                        no_physics: false,
                        no_grapple: compiled_fixture.no_grapple,
                        collide_players,
                        density_scaled: false,
                        cap_zone: false,
                        cap_type: -1,
                        vtolwing: false,
                        filter_cat,
                        filter_mask,
                        static_aabb: static_aabbs[fixture_index],
                    }
                })
                .collect();
            let template_fixtures: Arc<[Fixture]> = template_fixtures_vec.into();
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
                    let (fixture_mass, fixture_center, fixture_inertia) = shapes
                        [fixture.shape_index]
                        .as_ref()
                        .unwrap()
                        .mass_data(density);
                    total_mass += fixture_mass;
                    center += fixture_center * fixture_mass;
                    total_inertia += fixture_inertia;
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
            let body_name = props.get("n").and_then(Value::as_str).unwrap_or("");
            bodies.push(Some(CompiledBody {
                kind,
                fixed_rotation,
                collide_players,
                group_mask,
                group,
                damping_lin: get_f64_or(props, "ld"),
                damping_ang: get_f64_or(props, "ad"),
                bullet: get_truthy(props, "bu"),
                floor_team: floor_team_for_name(body_name),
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
                key_order,
                has_unknown_body_keys,
            }));
        }

        let mut joints = Vec::with_capacity(joints_in.len());
        for joint_json in joints_in {
            if !joint_json.is_object() {
                joints.push(None);
                continue;
            }
            let joint_type = joint_json.get("type").and_then(Value::as_str).unwrap_or("");
            let ba = joint_json.get("ba").and_then(Value::as_i64).unwrap_or(-1);
            let bb = joint_json.get("bb").and_then(Value::as_i64).unwrap_or(-1);
            let joint_def = joint_json.get("d").unwrap_or(&empty_obj);
            let joint = match joint_type {
                "lpj" => Some(CompiledJoint::Lpj {
                    ba,
                    bb,
                    pa: get_f64_or(joint_json, "pa"),
                    pax: get_f64_or(joint_json, "pax"),
                    pay: get_f64_or(joint_json, "pay"),
                    plen: get_f64_or(joint_json, "plen"),
                    pf: get_f64_or(joint_json, "pf"),
                }),
                "lsj" => Some(CompiledJoint::Lsj {
                    ba,
                    bb,
                    sax: get_f64_or(joint_json, "sax"),
                    say: get_f64_or(joint_json, "say"),
                    slen: get_f64_or(joint_json, "slen"),
                    sf: get_f64_or(joint_json, "sf"),
                }),
                "rv" => Some(CompiledJoint::Revolute {
                    ba,
                    bb,
                    aa: pair_from_value(joint_json.get("aa"), V2::default()),
                    ab: pair_from_value(joint_json.get("ab"), V2::default()),
                    enable_limit: get_truthy(joint_def, "el"),
                    lower_angle: get_f64_or(joint_def, "la"),
                    upper_angle: get_f64_or(joint_def, "ua"),
                    enable_motor: get_truthy(joint_def, "em"),
                    max_motor_torque: get_f64_or(joint_def, "mmt"),
                    motor_speed: get_f64_or(joint_def, "ms"),
                    collide_connected: get_truthy(joint_def, "cc"),
                }),
                "p" => Some(CompiledJoint::Prismatic {
                    ba,
                    bb,
                    aa: pair_from_value(joint_json.get("aa"), V2::default()),
                    ab: pair_from_value(joint_json.get("ab"), V2::default()),
                    axa: pair_from_value(joint_json.get("axa"), V2::new(1.0, 0.0)),
                    lower_translation: get_f64_or(joint_def, "lt"),
                    upper_translation: get_f64_or(joint_def, "ut"),
                    enable_limit: get_truthy(joint_def, "el"),
                    enable_motor: get_truthy(joint_def, "em"),
                    max_motor_force: get_f64_or(joint_def, "mmf"),
                    collide_connected: get_truthy(joint_def, "cc"),
                    auto_reverse: get_truthy(joint_def, "cd"),
                }),
                "d" => Some(CompiledJoint::Distance {
                    ba,
                    bb,
                    aa: pair_from_value(joint_json.get("aa"), V2::default()),
                    ab: pair_from_value(joint_json.get("ab"), V2::default()),
                    len: get_f64_or(joint_json, "len"),
                    frequency_hz: get_f64_or(joint_def, "fh"),
                    damping_ratio: get_f64_or(joint_def, "dr"),
                    collide_connected: get_truthy(joint_def, "cc"),
                }),
                "g" => Some(CompiledJoint::Gear {
                    ja: get_i64_trunc(joint_json, "ja").max(0) as usize,
                    jb: get_i64_trunc(joint_json, "jb").max(0) as usize,
                    ratio: get_f64_or(joint_json, "r"),
                }),
                _ => None,
            };
            joints.push(joint);
        }

        Self {
            map,
            normalized_physics: physics,
            layout,
            queries,
            shapes,
            bodies,
            joints,
            map_fixture_count,
            fixture_owner,
        }
    }

    pub fn map(&self) -> &MapFile {
        &self.map
    }

    pub fn map_arc(&self) -> Arc<MapFile> {
        Arc::clone(&self.map)
    }

    pub fn normalized_physics(&self) -> &Value {
        &self.normalized_physics
    }

    pub fn normalized_physics_arc(&self) -> Arc<Value> {
        Arc::clone(&self.normalized_physics)
    }

    pub fn layout(&self) -> &MapLayout {
        &self.layout
    }

    pub fn queries(&self) -> &StaticQueryCache {
        &self.queries
    }

    pub fn shapes(&self) -> &[Option<Arc<LocalShape>>] {
        &self.shapes
    }

    pub fn bodies(&self) -> &[Option<CompiledBody>] {
        &self.bodies
    }

    pub fn joints(&self) -> &[Option<CompiledJoint>] {
        &self.joints
    }

    pub fn body(&self, index: usize) -> Option<&CompiledBody> {
        self.bodies.get(index).and_then(Option::as_ref)
    }

    pub fn joint(&self, index: usize) -> Option<&CompiledJoint> {
        self.joints.get(index).and_then(Option::as_ref)
    }

    pub fn map_fixture_count(&self) -> usize {
        self.map_fixture_count
    }

    pub fn fixture_owner(&self, map_fixture_index: usize) -> Option<(usize, usize)> {
        self.fixture_owner.get(map_fixture_index).copied().flatten()
    }

    pub fn body_count(&self) -> usize {
        self.layout.bodies.len()
    }

    pub fn fixture_count(&self) -> usize {
        self.layout.fixtures.len()
    }

    pub fn joint_count(&self) -> usize {
        self.layout.joints.len()
    }
}
