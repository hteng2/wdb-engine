use super::geometry::*;
use super::*;

fn box_body(kind: BodyKind, pos: V2, half: V2) -> Body {
    let mut b = Body {
        kind,
        pos,
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::new_box(V2::default(), half, 0.0)),
        density: 0.3,
        ..Fixture::default()
    });
    b
}

#[test]
fn circle_box_collision() {
    let mut w = World::new();
    let floor = w.add_body(box_body(
        BodyKind::Static,
        V2::new(0.0, 2.0),
        V2::new(5.0, 0.5),
    ));
    let mut ball = Body {
        kind: BodyKind::Dynamic,
        pos: V2::new(0.0, 0.8),
        ..Body::default()
    };
    ball.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: 0.5,
        }),
        density: 1.0,
        restitution: 0.0,
        ..Fixture::default()
    });
    let ball_idx = w.add_body(ball);
    w.gravity = V2::new(0.0, 20.0);
    for _ in 0..240 {
        w.step(TICK_DT);
    }
    let b = &w.bodies[ball_idx];
    assert!(
        (b.pos.y - 1.0).abs() < 0.25,
        "ball should rest on the floor at y≈1.0, y={}",
        b.pos.y
    );
    let _ = w.bodies[floor].pos;
}

#[test]
fn dynamic_pair_exchange() {
    let mut w = World::new();
    w.gravity = V2::default();
    let mut a = Body {
        kind: BodyKind::Dynamic,
        pos: V2::new(-0.6, 0.0),
        vel: V2::new(4.0, 0.0),
        ..Body::default()
    };
    a.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: 0.5,
        }),
        density: 1.0,
        restitution: 1.0,
        friction: 0.0,
        ..Fixture::default()
    });
    let mut b = a.clone();
    b.pos = V2::new(0.6, 0.0);
    b.vel = V2::default();
    let ai = w.add_body(a);
    let bi = w.add_body(b);
    for _ in 0..10 {
        w.step(TICK_DT);
    }
    assert!(w.bodies[ai].vel.x < 0.5, "a: {:?}", w.bodies[ai].vel);
    assert!(w.bodies[bi].vel.x > 3.0, "b: {:?}", w.bodies[bi].vel);
}

#[test]
fn distance_joint_constrains() {
    let mut w = World::new();
    w.gravity = V2::default();
    let mut b = Body {
        kind: BodyKind::Dynamic,
        pos: V2::new(2.0, 0.0),
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: 0.5,
        }),
        ..Fixture::default()
    });
    let bi = w.add_body(b);
    w.distance_joints.push(DistanceJoint {
        a: bi,
        b: None,
        local_a: V2::default(),
        local_b: V2::default(),
        length: 1.0,
        frequency_hz: 0.0,
        damping_ratio: 0.0,
        collide_connected: false,
        impulse: 0.0,
        is_grapple: false,
        u: V2::default(),
        mass: 0.0,
        gamma: 0.0,
        bias: 0.0,
    });
    for _ in 0..240 {
        w.step(TICK_DT);
    }
    let dist = w.bodies[bi].pos.len();
    assert!((dist - 1.0).abs() < 0.1, "dist={}", dist);
}

#[test]
fn mass_and_heavy_scale() {
    let mut b = Body {
        kind: BodyKind::Dynamic,
        pos: V2::default(),
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: 1.0,
        }),
        density: 1.0 / std::f64::consts::PI,
        ..Fixture::default()
    });
    b.recompute_mass();
    assert!((b.mass - 1.0).abs() < 1e-3, "mass={}", b.mass);
    b.density_scale = 2.2;
    b.recompute_mass();
    assert!((b.mass - 2.2).abs() < 1e-3, "mass={}", b.mass);
}

#[test]
fn builds_world_from_map_json() {
    let json = r#"{
          "physics": {
            "ppm": 12,
            "shapes": [
              {"type": "bx", "w": 12, "h": 12, "c": [0, 0]},
              {"type": "ci", "r": 12, "c": [0, 0]}
            ],
            "fixtures": [
              {"sh": 0, "f": 111},
              {"sh": 1, "f": 222, "d": true}
            ],
            "bodies": [
              {"p": [0, 0], "fx": [0], "s": {"type": "s"}},
              {"p": [36, 0], "fx": [1], "s": {"type": "d", "de": 0.05}}
            ]
          },
          "spawns": [{"x": 12, "y": 0, "r": true}]
        }"#;
    let map = MapFile::load_str(json).unwrap();
    let mp = build_physics(&map);
    assert_eq!(mp.world.bodies.len(), 2);
    assert_eq!(mp.world.bodies[mp.body_map[1]].kind, BodyKind::Dynamic);
    assert!((mp.world.bodies[mp.body_map[1]].pos.x - 401.0 / 12.0).abs() < 1e-2);
    assert!(mp.world.bodies[mp.body_map[1]].fixtures[0].death);
}

#[test]
fn decodes_real_map_and_builds_physics() {
    let s = "ILDuJAhZIawhiQEVgGkCqAmANgFwGMBxADxwEkARAMSwFlVyAlAZgDVYMWmBPATQAaqGAEsArhACiAVlTRgACwASAEwDqTACoqlAKQUqkwAKahJCAMIgAHCgTngGSKGGJklV0a-efSByAA5NjVpMT41AEYcAC0LSE0AQyJqUGiBAHoAN3Sc3JyodIB2PLyWLJLc4CIAWwA2FQBzIzkCcDo6AT4ScmpIAGdBJmqAIxZdPF9J7wAFAGofbO90gAYALzp1zbpwKd29-YPJh2RJaBP5f2ALUGp4JEpgAHlPQ69Ic+BPNk1iahZh2CQaJeUCUO6vHxOT6XahcSAGLAAFkQQA";
    let map = super::super::codec::decode_map_string(s).unwrap();
    let mp = build_physics(&map);
    assert!(!mp.world.bodies.is_empty());
}

#[test]
fn direct_toi_foot_vs_floor() {
    let foot = Fixture {
        shape: std::sync::Arc::new(LocalShape::new_box(
            V2::new(1.0, 0.0),
            V2::new(0.3, 0.2),
            0.0,
        )),
        ..Fixture::default()
    };
    let floor = Fixture {
        shape: std::sync::Arc::new(LocalShape::new_box(
            V2::new(0.0, 0.0),
            V2::new(200.0, 1.0),
            0.0,
        )),
        ..Fixture::default()
    };
    let pa = DistanceProxy::from_fixture(&foot);
    let pb = DistanceProxy::from_fixture(&floor);
    let r = time_of_impact_exact(
        &pa,
        V2::new(0.129303984, -0.000878650),
        0.669659305,
        V2::new(0.161197977, -0.016201268),
        0.734797994,
        V2::default(),
        &pb,
        V2::new(0.0, 2.0),
        0.0,
        V2::new(0.0, 2.0),
        0.0,
        V2::default(),
        LINEAR_SLOP,
    );
    assert!((r - 0.7141379698473088).abs() < 1e-12, "TOI {}", r);
}

#[test]
fn draw_order_matches_reference_bro_reversal() {
    let mut map = MapFile::default();
    map.physics.draw_order = vec![2, 0, 1];
    let body_map = vec![10usize, 11, 12];
    assert_eq!(body_draw_order(&map, &body_map), vec![11, 10, 12]);
}
