use super::*;
#[test]
fn arena_scores_on_goal() {
    let mut s = Session::arena(&Settings::default());
    let ball = s.ball.unwrap();
    s.world.bodies[ball].set_transform(V2::new(20.5, 0.0), 0.0);
    s.world.bodies[ball].vel = V2::default();
    s.step(TICK_DT, &Controls::default());
    assert_eq!(s.scores, [1, 0, 0, 0]);
    assert!(s.world.bodies[ball].pos.x.abs() < 1.0);
}

#[test]
fn players_rest_on_ground_and_respawn() {
    let mut s = Session::arena(&Settings::default());
    let controls = Controls::default();
    for _ in 0..240 {
        s.step(TICK_DT, &controls);
    }
    for p in &s.players {
        let b = &s.world.bodies[p.body];
        assert!(b.pos.y < 10.0, "player fell through: {:?}", b.pos);
        assert!(p.alive);
    }
}

#[test]
fn heavy_mass_and_simple_mode() {
    let mut s = Session::arena(&Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode: GameMode::Classic,
    });
    let pb = s.players[0].body;
    let mut c = Controls::default();
    c.p1_heavy = true;
    s.step(TICK_DT, &c);
    let m_heavy = s.world.bodies[pb].mass;
    assert!(m_heavy > 4.0, "classic heavy mass: {}", m_heavy);
    c.p1_heavy = false;
    s.step(TICK_DT, &c);
    assert!((s.world.bodies[pb].mass - 1.0).abs() < 0.1);

    let mut sim = Session::arena(&Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode: GameMode::Simple,
    });
    let pb2 = sim.players[0].body;
    let mut c2 = Controls::default();
    c2.p1_heavy = true;
    sim.step(TICK_DT, &c2);
    assert!((sim.world.bodies[pb2].mass - 1.0).abs() < 0.1);
}

#[test]
fn volleyball_mode_has_feet_and_no_fixed_rotation() {
    let mut s = Session::arena(&Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode: GameMode::Vtol,
    });
    let pb = s.players[0].body;
    assert!(!s.world.bodies[pb].fixed_rotation);
    assert_eq!(s.world.bodies[pb].fixtures.len(), 3);
    let mut c = Controls::default();
    c.p1_move = V2::new(0.0, -1.0);
    let before = s.world.bodies[pb].vel;
    s.step(TICK_DT, &c);
    let after = s.world.bodies[pb].vel;
    assert!(after.y < before.y, "vtol should thrust upward");
}

#[test]
fn arrows_spawn_on_release() {
    let mut s = Session::arena(&Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode: GameMode::Arrows,
    });
    let pb = s.players[0].body;
    s.world.bodies[pb].set_transform(V2::new(0.0, -4.0), 0.0);
    s.players[0].stamina = 1000.0;
    let mut c = Controls::default();
    c.p1_action2 = true;
    for _ in 0..10 {
        s.step(TICK_DT, &c);
    }
    assert!(s.players[0].charge >= 10.0);
    c.p1_action2 = false;
    s.step(TICK_DT, &c);
    assert_eq!(s.arrows.len(), 1);
    assert!(s.players[0].stamina <= 501.0);
    let ab = &s.world.bodies[s.arrows[0].body];
    assert!(ab.vel.len() > 20.0);
}

#[test]
fn football_has_no_gravity_and_kicks() {
    let mut s = Session::arena(&Settings {
        rounds_to_win: 5,
        humans: 1,
        bots: 0,
        mode: GameMode::Football,
    });
    let pb = s.players[0].body;
    let ball = s.ball.unwrap();
    assert!(s.world.gravity.len() < 0.01);
    assert!((s.world.bodies[ball].mass - 0.6).abs() < 0.05);
    let pb_body = &mut s.world.bodies[pb];
    pb_body.set_transform(V2::new(-1.5, 0.0), 0.0);
    let ball_body = &mut s.world.bodies[ball];
    ball_body.set_transform(V2::new(0.0, 0.0), 0.0);
    let mut c = Controls::default();
    c.p1_heavy = true;
    for _ in 0..5 {
        s.step(TICK_DT, &c);
    }
    assert!(s.world.bodies[ball].vel.x > 5.0);
}
