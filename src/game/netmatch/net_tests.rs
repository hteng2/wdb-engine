use super::*;
fn metas() -> Vec<Option<NetPlayerMeta>> {
    vec![
        Some(NetPlayerMeta {
            id: 0,
            user_name: "Red".into(),
            team: 2,
            avatar: None,
        }),
        Some(NetPlayerMeta {
            id: 1,
            user_name: "Blue".into(),
            team: 3,
            avatar: None,
        }),
    ]
}

#[test]
fn late_remote_input_rewinds_to_its_frame() {
    let gs = json!({
        "map": null, "gt": 2, "wl": 3, "q": false, "tl": false,
        "tea": true, "ga": "f", "mo": "f", "bal": []
    });
    // Reference match: remote input for frame 5 is available before stepping.
    let mut expected = NetMatch::new_host(MapFile::default(), gs.clone(), metas(), 42, 0).unwrap();
    expected.store_input(1, 5, 2);
    for _ in 0..20 {
        expected.step_from_history();
    }
    // Late match: input arrives after frame 5 has already been stepped.
    let mut late = NetMatch::new_host(MapFile::default(), gs, metas(), 42, 0).unwrap();
    for _ in 0..20 {
        late.step_from_history();
    }
    assert!(late.store_input(1, 5, 2));
    late.rewind_replay(5);
    assert_eq!(late.frame, 20);
    assert_eq!(late.snapshot(), expected.snapshot());
}

#[test]
fn football_host_state_and_session_sync() {
    let gs = json!({
        "map": null, "gt": 2, "wl": 3, "q": false, "tl": false,
        "tea": true, "ga": "f", "mo": "f", "bal": []
    });
    let mut m = NetMatch::new_host(MapFile::default(), gs.clone(), metas(), 42, 0).unwrap();
    assert_eq!(m.mode, GameMode::Football);
    assert_eq!(m.state["ppm"], json!(11));
    assert!(m.state["physics"].is_null());
    assert!(m.state["ball"].is_object());
    assert!(m.state["discs"][0].is_object());
    assert!(m.state["discs"][1].is_object());
    assert_eq!(m.session.mode, GameMode::Football);
    assert_eq!(m.session.players.len(), 2);
    // Pass the start countdown and let both players move.
    for f in 0..150u32 {
        let bits = if f >= 122 { 2u8 } else { 0u8 };
        m.store_input(0, f, bits);
        m.store_input(1, f, 1u8);
        m.step_from_history();
    }
    // Disc/session positions stay in sync.
    for (id, si) in [(0usize, 0usize), (1usize, 1usize)] {
        let d = &m.state["discs"][id];
        let b = &m.session.world.bodies[m.session.players[si].body];
        assert!((d["x"].as_f64().unwrap() - b.pos.x).abs() < 1e-9);
        assert!((d["y"].as_f64().unwrap() - b.pos.y).abs() < 1e-9);
    }
    let ball = m.session.ball.unwrap();
    let bb = &m.session.world.bodies[ball];
    assert!((m.state["ball"]["x"].as_f64().unwrap() - bb.pos.x).abs() < 1e-9);
    assert!((m.state["ball"]["y"].as_f64().unwrap() - bb.pos.y).abs() < 1e-9);
    // Rebuild from a snapshot (join-in-progress path).
    let snap = m.snapshot();
    let joiner = NetMatch::from_state(&snap, MapFile::default(), gs, metas(), 1).unwrap();
    assert_eq!(joiner.mode, GameMode::Football);
    assert_eq!(joiner.session.mode, GameMode::Football);
    assert_eq!(joiner.session.players.len(), 2);
    // Next step matches the host exactly.
    let mut host2 = m;
    host2.store_input(0, 150, 2);
    host2.store_input(1, 150, 1);
    host2.step_from_history();
    let mut join2 = joiner;
    join2.frame = host2.frame - 1;
    join2.store_input(0, 150, 2);
    join2.store_input(1, 150, 1);
    join2.step_from_history();
    assert_eq!(host2.snapshot(), join2.snapshot());
}
