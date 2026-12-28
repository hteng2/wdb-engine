use super::*;

// ---------------------------------------------------------------------------
// Map → engine conversion
// ---------------------------------------------------------------------------

pub(super) fn groups_from_props(props: &crate::game::map::BodyProps) -> (bool, u8, u8) {
    let any = props.collide_players.is_some()
        || props.collide_group_a.is_some()
        || props.collide_group_b.is_some()
        || props.collide_group_c.is_some()
        || props.collide_group_d.is_some();
    let collide_players = if any {
        props.collide_players.unwrap_or(false)
    } else {
        true
    };
    let groups = [
        props.collide_group_a.unwrap_or(!any),
        props.collide_group_b.unwrap_or(!any),
        props.collide_group_c.unwrap_or(!any),
        props.collide_group_d.unwrap_or(!any),
    ];
    let mut mask = 0u8;
    for (i, v) in groups.iter().enumerate() {
        if *v {
            mask |= 1 << i;
        }
    }
    let group = match props.collide_group {
        Some(c @ 1..=4) => 1u8 << (c - 1),
        _ => 0b0001,
    };
    (collide_players, mask, group)
}

/// Convert a parsed map into engine bodies + joints. Returns the world, the
/// mapping from map body index → engine body index, and the mapping from map
/// fixture index → (body index, fixture index).
pub struct MapPhysics {
    pub world: World,
    pub body_map: Vec<usize>,
    pub fixture_map: Vec<(usize, usize)>,
}

/// Reference map draw order. `physics.bro` is the layer list; the renderer
/// iterates it last-to-first (PIXI appends children in iteration order, so the
/// first `bro` entry ends up on top). Any body missing from `bro` is appended
/// in map order so maps without a layer list still render.
pub fn body_draw_order(map: &MapFile, body_map: &[usize]) -> Vec<usize> {
    let mut order = Vec::with_capacity(body_map.len());
    let mut seen = vec![false; body_map.len()];
    for &raw in map.physics.draw_order.iter().rev() {
        if raw < 0 {
            continue;
        }
        let bi = raw as usize;
        if bi < body_map.len() && !seen[bi] {
            seen[bi] = true;
            order.push(body_map[bi]);
        }
    }
    for (bi, &ei) in body_map.iter().enumerate() {
        if !seen[bi] {
            order.push(ei);
        }
    }
    order
}

pub fn build_physics(map: &MapFile) -> MapPhysics {
    let ppm = if map.physics.ppm > 0.0 {
        map.physics.ppm as f64
    } else {
        12.0
    };
    let inv_ppm = 1.0 / ppm;
    let mut world = World::new();
    world.gravity = V2::new(0.0, 20.0);

    let mut body_map: Vec<usize> = Vec::new();
    let mut fixture_map: Vec<(usize, usize)> = Vec::new();

    for (bi, mb) in map.physics.bodies.iter().enumerate() {
        let p = mb.position.vec();
        let lv = mb.velocity.vec();
        let (collide_players, group_mask, group) = groups_from_props(&mb.props);
        let has_physics = mb.fixtures.iter().any(|&fi| {
            map.physics
                .fixtures
                .get(fi.max(0) as usize)
                .map(|fx| !fx.no_physics)
                .unwrap_or(false)
        });
        let kind = if !has_physics {
            BodyKind::Static
        } else {
            match mb.props.kind.as_str() {
                "d" => BodyKind::Dynamic,
                "k" => BodyKind::Kinematic,
                _ => BodyKind::Static,
            }
        };
        let mut fixed_rotation = mb.props.fixed_rotation;
        if fixed_rotation {
            for j in &map.physics.joints {
                if j.body_a == Some(bi as i32) || j.body_b == Some(bi as i32) {
                    fixed_rotation = false;
                    break;
                }
            }
        }
        let is_static = kind == BodyKind::Static;
        let mut body = Body {
            kind,
            name: std::sync::Arc::from(mb.props.name.as_str()),
            pos: V2::new(
                (p.x as f64 + 365.0) * inv_ppm,
                (p.y as f64 + 250.0) * inv_ppm,
            ),
            angle: mb.angle as f64,
            vel: if is_static {
                V2::default()
            } else {
                // Reference map bodies keep map `lv` as world units (m/s).
                V2::new(lv.x as f64, lv.y as f64)
            },
            ang_vel: if is_static {
                0.0
            } else {
                mb.angular_velocity as f64
            },
            damping_lin: mb.props.linear_damping.unwrap_or(0.0) as f64,
            damping_ang: mb.props.angular_damping.unwrap_or(0.0) as f64,
            fixed_rotation,
            bullet: mb.props.anti_tunnel,
            constant_force: if is_static {
                V2::default()
            } else {
                mb.constant_force
                    .as_ref()
                    .map(|c| V2::new(c.force_x as f64, c.force_y as f64))
                    .unwrap_or_default()
            },
            collide_players,
            grapple_target: true,
            force_zone: mb.force_zone.clone(),
            group_mask,
            group,
            ..Body::default()
        };

        for &mfi in &mb.fixtures {
            let mfi_usize = mfi.max(0) as usize;
            let Some(fx) = map.physics.fixtures.get(mfi_usize) else {
                continue;
            };
            let Some(shape) = map.physics.shapes.get(fx.shape.max(0) as usize) else {
                continue;
            };
            let density = fx
                .density
                .or(mb.props.density)
                .map(|v| v as f64)
                .unwrap_or(0.3);
            let density = if density <= 0.0 { 0.0001 } else { density };
            let mut friction = fx
                .friction
                .or(mb.props.friction)
                .map(|v| v as f64)
                .unwrap_or(0.3);
            // Reference: a fixture/body marked `fp` (frictionless player contact)
            // negates its friction, which the modified mixer interprets specially.
            if fx.friction_players.unwrap_or(mb.props.friction_players) {
                friction = -friction;
            }
            let restitution = fx
                .restitution
                .or(mb.props.restitution)
                .map(|v| v as f64)
                .unwrap_or(0.8);
            let local_shape = match shape.kind.as_str() {
                "bx" => {
                    let c = shape.center.vec();
                    LocalShape::new_box(
                        V2::new(c.x as f64, c.y as f64) * inv_ppm,
                        V2::new(
                            (shape.width as f64 * 0.5 * inv_ppm).abs(),
                            (shape.height as f64 * 0.5 * inv_ppm).abs(),
                        ),
                        shape.angle as f64,
                    )
                }
                "ci" => {
                    let c = shape.center.vec();
                    LocalShape::Circle {
                        c: V2::new(c.x as f64, c.y as f64) * inv_ppm,
                        r: (shape.radius as f64 * inv_ppm).abs().max(0.02),
                    }
                }
                "po" => {
                    let c = shape.center.vec();
                    let mut pts: Vec<V2> = Vec::with_capacity(shape.vertices.len());
                    for p in &shape.vertices {
                        let pv = p.vec();
                        let v_scaled = V2::new(
                            pv.x as f64 * shape.scale as f64,
                            pv.y as f64 * shape.scale as f64,
                        ) * inv_ppm;
                        let c_norm = V2::new(c.x as f64, c.y as f64) * inv_ppm;
                        pts.push(v_scaled.rotated(shape.angle as f64) + c_norm);
                    }
                    let hull = convex_hull(&pts);
                    LocalShape::new_poly(hull)
                }
                _ => continue,
            };
            let fixture = Fixture {
                shape: std::sync::Arc::new(local_shape),
                color: fx.color.unwrap_or(0xcccccc),
                density,
                friction,
                restitution,
                death: fx.death,
                no_physics: fx.no_physics,
                no_grapple: fx.no_grapple,
                collide_players: fx.friction_players.unwrap_or(collide_players),
                density_scaled: true,
                inner_grapple: fx.inner_grapple,
                cap_zone: map
                    .cap_zones
                    .iter()
                    .any(|cz| cz.fixture == mfi_usize as i32),
                cap_type: map
                    .cap_zones
                    .iter()
                    .find(|cz| cz.fixture == mfi_usize as i32)
                    .map(|cz| cz.zone_type as i32)
                    .unwrap_or(-1),
                cap_id: map
                    .cap_zones
                    .iter()
                    .position(|cz| cz.fixture == mfi_usize as i32)
                    .map(|x| x as i32)
                    .unwrap_or(-1),
                vtolwing: false,
                cat_bits: 0,
                mask_bits: 0,
                filter_cat: 0,
                filter_mask: 0,
                static_aabb: None,
            };
            let fi = body.fixtures.len();
            body.fixtures.push(fixture);
            fixture_map.push((bi, fi));
        }
        let engine_idx = world.add_body(body);
        body_map.push(engine_idx);
    }

    // Ground body used by map joints whose body reference is -1. Only add it
    // when the map actually has joints so jointless worlds keep the same body
    // list as the map.
    let ground_idx = if map.physics.joints.is_empty() {
        0
    } else {
        world.add_body(Body {
            kind: BodyKind::Static,
            name: std::sync::Arc::from("Ground"),
            ..Body::default()
        })
    };
    let resolve = |b: Option<i32>| -> (usize, bool) {
        match b {
            Some(x) if x >= 0 => (
                body_map.get(x as usize).copied().unwrap_or(ground_idx),
                false,
            ),
            _ => (ground_idx, true),
        }
    };

    // Joints (pass 1: distance, revolute, prismatic).
    let mut joint_refs: Vec<Option<GearRef>> = vec![None; map.physics.joints.len()];
    let ppm_f = ppm;
    for (ji, j) in map.physics.joints.iter().enumerate() {
        match j.kind.as_str() {
            "d" => {
                let (a, a_is_ground) = resolve(j.body_a);
                if a_is_ground {
                    continue;
                }
                let bb = match j.body_b {
                    Some(b) if b >= 0 => body_map.get(b as usize).copied(),
                    _ => None,
                };
                let aa = j.local_anchor_a.vec();
                let ab = j.local_anchor_b.vec();
                let local_a = V2::new(aa.x as f64, aa.y as f64) * inv_ppm;
                let mut local_b = V2::new(ab.x as f64, ab.y as f64) * inv_ppm;
                if bb.is_none() {
                    local_b += V2::new(365.0 * inv_ppm, 250.0 * inv_ppm);
                }
                let anchor_a = world.bodies[a].pos + local_a.rotated(world.bodies[a].angle);
                let anchor_b = match bb {
                    Some(b) => world.bodies[b].pos + local_b.rotated(world.bodies[b].angle),
                    None => local_b,
                };
                let length = (anchor_b - anchor_a).len().max(0.01);
                let frequency_hz = if j.def.frequency_hz == 0.0 {
                    10000.0
                } else {
                    (1.0 / j.def.frequency_hz) as f64
                };
                let idx = world.distance_joints.len();
                world.distance_joints.push(DistanceJoint {
                    a,
                    b: bb,
                    local_a,
                    local_b,
                    length,
                    frequency_hz,
                    damping_ratio: j.def.damping_ratio as f64,
                    collide_connected: j.def.collide_connected,
                    impulse: 0.0,
                    is_grapple: false,
                    u: V2::default(),
                    mass: 0.0,
                    gamma: 0.0,
                    bias: 0.0,
                });
                world.joint_order.push(JointRef::Distance(idx));
                let _ = idx;
                joint_refs[ji] = None;
            }
            "rv" => {
                let (a, _) = resolve(j.body_a);
                let (b, _) = resolve(j.body_b);
                let aa = j.local_anchor_a.vec();
                let aa_raw = V2::new(aa.x as f64, aa.y as f64) * inv_ppm;
                let body_a = &world.bodies[a];
                let world_anchor = body_a.pos + aa_raw;
                let local_a = aa_raw.rotated(-body_a.angle);
                let body_b = &world.bodies[b];
                let local_b = (world_anchor - body_b.pos).rotated(-body_b.angle);
                let mut lower = -(j.def.lower_angle as f64);
                let mut upper = -(j.def.upper_angle as f64);
                if lower > upper {
                    std::mem::swap(&mut lower, &mut upper);
                }
                let idx = world.revolute_joints.len();
                world.revolute_joints.push(RevoluteJoint {
                    a,
                    b,
                    local_a,
                    local_b,
                    reference_angle: 0.0,
                    enable_limit: j.def.enable_limit,
                    lower_angle: lower,
                    upper_angle: upper,
                    enable_motor: j.def.enable_motor,
                    max_motor_torque: j.def.max_motor_torque as f64,
                    motor_speed: -(j.def.motor_speed as f64),
                    collide_connected: j.def.collide_connected,
                    impulse: [0.0; 3],
                    motor_impulse: 0.0,
                    limit_state: LimitState::Inactive,
                    mass: [[0.0; 3]; 3],
                    motor_mass: 0.0,
                });
                world.joint_order.push(JointRef::Revolute(idx));
                joint_refs[ji] = Some(GearRef::Revolute(idx));
            }
            "lpj" => {
                let (a, a_is_ground) = resolve(j.body_a);
                if a_is_ground {
                    continue;
                }
                let (b, _) = resolve(j.body_b);
                let body_a_pos = world.bodies[a].pos;
                let body_a_angle = world.bodies[a].angle;
                let pa = j.p_angle as f64;
                let plen = j.p_half_length as f64 * inv_ppm;
                let pax = body_a_pos.x;
                let pay = body_a_pos.y;
                let local_axis = V2::new(safe_cos(pa - body_a_angle), safe_sin(pa - body_a_angle));
                let idx = world.prismatic_joints.len();
                let endpoint = V2::new(pax + safe_cos(pa) * (-plen), pay + safe_sin(pa) * (-plen));
                world.prismatic_joints.push(PrismaticJoint {
                    a,
                    b,
                    local_anchor_a: V2::default(),
                    local_anchor_b: V2::new(pax, pay),
                    local_axis_a: local_axis,
                    reference_angle: -body_a_angle,
                    enable_limit: true,
                    lower_translation: -plen,
                    upper_translation: plen,
                    enable_motor: true,
                    max_motor_force: j.p_max_motor_force as f64 / (ppm_f * ppm_f),
                    motor_speed: j.p_motor_speed as f64 * inv_ppm,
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
                        half_length: plen,
                    },
                });
                world.joint_order.push(JointRef::Prismatic(idx));
                joint_refs[ji] = Some(GearRef::Prismatic(idx));
            }
            "lsj" => {
                let (a, a_is_ground) = resolve(j.body_a);
                if a_is_ground {
                    continue;
                }
                let (b, _) = resolve(j.body_b);
                let body_a_pos = world.bodies[a].pos;
                let body_a_angle = world.bodies[a].angle;
                let sax = body_a_pos.x;
                let say = body_a_pos.y;
                let slen = j.s_half_length as f64 * inv_ppm;
                let sf = j.s_max_motor_force as f64 / (ppm_f * ppm_f);
                let idx = world.prismatic_joints.len();
                world.prismatic_joints.push(PrismaticJoint {
                    a,
                    b,
                    local_anchor_a: V2::default(),
                    local_anchor_b: V2::new(sax, say),
                    local_axis_a: V2::new(0.0, 1.0),
                    reference_angle: -body_a_angle,
                    enable_limit: false,
                    lower_translation: -slen,
                    upper_translation: slen,
                    enable_motor: true,
                    max_motor_force: sf,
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
                        anchor_x: sax,
                        anchor_y: say,
                        half_length: slen,
                        max_motor_force: sf,
                    },
                });
                world.joint_order.push(JointRef::Prismatic(idx));
                joint_refs[ji] = Some(GearRef::Prismatic(idx));
            }
            "p" => {
                let (a, a_is_ground) = resolve(j.body_a);
                let (b, _) = resolve(j.body_b);
                let aa = j.local_anchor_a.vec();
                let ab = j.local_anchor_b.vec();
                let local_anchor_a = V2::new(aa.x as f64, aa.y as f64) * inv_ppm;
                let local_anchor_b = V2::new(ab.x as f64, ab.y as f64) * inv_ppm;
                let axa = j.axis.vec();
                let local_axis = if !a_is_ground {
                    let body_angle = world.bodies[a].angle;
                    let ang = safe_atan2(axa.y as f64, axa.x as f64) - body_angle;
                    V2::new(1.0, safe_tan(ang))
                } else {
                    V2::new(axa.x as f64, axa.y as f64)
                };
                let lower = j.def.lower_translation as f64 * inv_ppm;
                let upper = j.def.upper_translation as f64 * inv_ppm;
                let motor_speed = j.def.motor_speed as f64 * inv_ppm * 12.0;
                let max_motor_force =
                    j.def.max_motor_force as f64 / (ppm_f * ppm_f * ppm_f) * 17280.0;
                let idx = world.prismatic_joints.len();
                world.prismatic_joints.push(PrismaticJoint {
                    a,
                    b,
                    local_anchor_a,
                    local_anchor_b,
                    local_axis_a: local_axis,
                    reference_angle: 0.0,
                    enable_limit: j.def.enable_limit,
                    lower_translation: lower,
                    upper_translation: upper,
                    enable_motor: j.def.enable_motor,
                    max_motor_force,
                    motor_speed,
                    collide_connected: j.def.collide_connected,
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
                        auto_reverse: j.def.auto_reverse,
                        enable_limit: j.def.enable_limit,
                        change_side: 0,
                        lower_translation: lower,
                        upper_translation: upper,
                    },
                });
                world.joint_order.push(JointRef::Prismatic(idx));
                joint_refs[ji] = Some(GearRef::Prismatic(idx));
            }
            "g" => {}
            _ => {}
        }
    }

    // Joints (pass 2: gear joints; they reference previously created joints).
    for (ji, j) in map.physics.joints.iter().enumerate() {
        if j.kind != "g" {
            continue;
        }
        let ja = j.gear_joint_a.max(0) as usize;
        let jb = j.gear_joint_b.max(0) as usize;
        let (Some(r1), Some(r2)) = (
            joint_refs.get(ja).copied().flatten(),
            joint_refs.get(jb).copied().flatten(),
        ) else {
            continue;
        };
        let (body_a, ground1, local_anchor1) = match r1 {
            GearRef::Revolute(i) => (
                world.revolute_joints[i].a,
                world.revolute_joints[i].b,
                world.revolute_joints[i].local_a,
            ),
            GearRef::Prismatic(i) => (
                world.prismatic_joints[i].a,
                world.prismatic_joints[i].b,
                world.prismatic_joints[i].local_anchor_a,
            ),
        };
        let (body_b, ground2, local_anchor2) = match r2 {
            GearRef::Revolute(i) => (
                world.revolute_joints[i].a,
                world.revolute_joints[i].b,
                world.revolute_joints[i].local_a,
            ),
            GearRef::Prismatic(i) => (
                world.prismatic_joints[i].a,
                world.prismatic_joints[i].b,
                world.prismatic_joints[i].local_anchor_a,
            ),
        };
        let ratio = j.gear_ratio as f64;
        let c1 = world.gear_coord_inverse(r1);
        let c2 = world.gear_coord_inverse(r2);
        let constant = c1 + ratio * c2;
        world.gear_joints.push(GearJoint {
            joint1: r1,
            joint2: r2,
            ratio,
            constant,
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
        world
            .joint_order
            .push(JointRef::Gear(world.gear_joints.len() - 1));
        joint_refs[ji] = None;
    }

    MapPhysics {
        world,
        body_map,
        fixture_map,
    }
}

/// Convert a `Point` (used by editor/codec helpers).
pub fn point_to_v2(p: Point) -> V2 {
    let p = p.vec();
    V2::new(p.x as f64, p.y as f64)
}
