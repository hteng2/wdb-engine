use super::*;
/// Local `Session` grapple must match reference `GameState.step` snapshots
/// (attach timing, taut spring, release and re-attach).
#[test]
fn local_grapple_matches_reference() {
    if !std::path::Path::new("work/grapple_ref.json").exists()
        || !std::path::Path::new("work/grapple_map.json").exists()
    {
        return;
    }
    let ref_data: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string("work/grapple_ref.json").unwrap()).unwrap();
    let inputs: Vec<u8> = ref_data["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    let frames = &ref_data["frames"];
    let map = MapFile::load(std::path::Path::new("work/grapple_map.json")).unwrap();
    let settings = Settings {
        rounds_to_win: 3,
        humans: 1,
        bots: 0,
        mode: GameMode::Grapple,
    };
    let mut s = Session::from_map(&map, &settings);
    let pb = s.players[0].body;
    for (frame, bits) in inputs.iter().enumerate() {
        let f = frame + 1;
        if f < 62 {
            continue;
        }
        let mut inp = PlayerInput::default();
        inp.left = bits & 1 != 0;
        inp.right = bits & 2 != 0;
        inp.up = bits & 4 != 0;
        inp.down = bits & 8 != 0;
        inp.heavy = bits & 16 != 0;
        inp.action2 = bits & 32 != 0;
        s.step_inputs(TICK_DT, &[inp]);
        // The swing joint only constrains the frame after the attach is
        // recorded in the state.
        if f == 62 {
            assert!(s.players[0].swing_info.is_some());
            assert!(s.players[0].grapple.is_none());
        }
        if f == 63 {
            assert!(s.players[0].grapple.is_some());
        }
        if let Some(want) = frames.get(&f.to_string()) {
            let w = &want["discs"][0];
            let b = &s.world.bodies[pb];
            let eps = 1e-9;
            for (key, got) in [
                ("x", b.pos.x),
                ("y", b.pos.y),
                ("xv", b.vel.x),
                ("yv", b.vel.y),
                ("a1a", s.players[0].stamina),
            ] {
                let exp = w[key].as_f64().unwrap();
                assert!(
                    (got - exp).abs() < eps,
                    "local grapple frame {f} {key}: {got} != {exp}"
                );
            }
            assert_eq!(
                w.get("swing").map(|v| !v.is_null()).unwrap_or(false),
                s.players[0].swing_info.is_some(),
                "local grapple frame {f} swing presence"
            );
        }
    }
}
