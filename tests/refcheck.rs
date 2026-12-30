use bonk_game::game::map::MapFile;
use bonk_game::game::simulation::{create_new_state, step, SimInput};
use serde_json::{json, Value};

fn map_for(floor_y: f64, anchor: bool) -> MapFile {
    let floor_py = floor_y * 12.0 - 250.0;
    let mut shapes = r#"{"type":"bx","w":4800,"h":24,"c":[0,0],"a":0,"sk":false}"#.to_string();
    let mut fixtures =
        r#"{"sh":0,"f":11184810,"fr":0.2,"re":0.65,"d":false,"np":false,"ng":false}"#.to_string();
    let mut bodies = format!(
        r#"{{"p":[-365,{floor_py}],"fx":[0],"s":{{"type":"s","n":"Floor","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}}"#
    );
    if anchor {
        shapes.push_str(r#",{"type":"ci","r":6,"c":[0,0],"sk":false}"#);
        fixtures
            .push_str(r#",{"sh":1,"f":1234567,"fr":0.2,"re":0.5,"d":false,"np":false,"ng":false}"#);
        bodies.push_str(&format!(
                r#",{{"p":[-365,{}],"fx":[1],"s":{{"type":"s","n":"Anchor","fric":0.3,"re":0.3,"de":0.3,"ld":0,"ad":0,"fr":false,"bu":false,"f_p":true,"f_1":true,"f_2":true,"f_3":true,"f_4":true,"f_c":1}}}}"#,
                -4.0 * 12.0 - 250.0
            ));
    }
    let json = format!(
        r#"{{
          "v":15,"m":{{"n":"parity","a":"native"}},
          "s":{{"re":false,"nc":false,"pq":1,"gd":25,"fl":false}},
          "physics":{{"ppm":12,"shapes":[{shapes}],"fixtures":[{fixtures}],"bodies":[{bodies}],"bro":[0],"joints":[]}},
          "spawns":[{{"x":-365,"y":-250,"xv":0,"yv":0,"priority":5,"r":true,"b":false,"f":true,"gr":false,"ye":false,"n":"Spawn"}}],
          "capZones":[]
        }}"#
    );
    MapFile::load_str(&json).unwrap()
}

fn run_mode(mode: &str, floor_y: f64, steps: usize, input: SimInput) -> Value {
    let map = map_for(floor_y, false);
    let gs = json!({"mo":mode,"ga":"b","tea":false,"bal":[]});
    let players = json!([{"id":0,"team":1}]);
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    for _ in 0..steps {
        st = step(&st, &[Some(input)], &json!({}), &map, &gs);
    }
    st
}

fn approx(got: f64, want: f64, tol: f64, name: &str) {
    assert!(
        (got - want).abs() <= tol,
        "{}: got {} want {} (tol {})",
        name,
        got,
        want,
        tol
    );
}

/// GameState port matches the reference Box2D harness metrics.
#[test]
fn check_against_ref_physics() {
    let zero = SimInput::default();
    let st = run_mode("b", 100.0, 10, zero);
    approx(
        st["discs"][0]["yv"].as_f64().unwrap(),
        6.65446,
        1e-3,
        "gravity_vy",
    );
    let st = run_mode("b", 2.0, 60, zero);
    approx(
        st["discs"][0]["y"].as_f64().unwrap(),
        -0.00226,
        1e-3,
        "rest_y",
    );
    approx(
        st["discs"][0]["yv"].as_f64().unwrap(),
        -0.00095,
        1e-3,
        "rest_vy",
    );
    let st = run_mode(
        "b",
        2.0,
        30,
        SimInput {
            right: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["x"].as_f64().unwrap(),
        6.17801,
        1e-3,
        "move_x",
    );
    approx(
        st["discs"][0]["xv"].as_f64().unwrap(),
        11.9382,
        1e-3,
        "move_vx",
    );
    let st = run_mode(
        "b",
        100.0,
        15,
        SimInput {
            right: true,
            up: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["xv"].as_f64().unwrap(),
        5.98402,
        1e-3,
        "diag_vx",
    );
    approx(
        st["discs"][0]["yv"].as_f64().unwrap(),
        3.98935,
        1e-3,
        "diag_vy",
    );
    let st = run_mode(
        "b",
        2.0,
        60,
        SimInput {
            right: true,
            action: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["x"].as_f64().unwrap(),
        4.39951,
        1e-3,
        "heavy_x",
    );
    approx(
        st["discs"][0]["xv"].as_f64().unwrap(),
        4.82073,
        1e-3,
        "heavy_vx",
    );
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        400.0,
        1e-4,
        "heavy_stamina",
    );
    let st = run_mode(
        "bs",
        2.0,
        60,
        SimInput {
            right: true,
            action: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["x"].as_f64().unwrap(),
        16.96291,
        1e-3,
        "bs heavy_x",
    );
    let st = run_mode(
        "ar",
        2.0,
        60,
        SimInput {
            right: true,
            action: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["x"].as_f64().unwrap(),
        3.95066,
        1e-3,
        "ar heavy_x",
    );
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        1000.0,
        1e-4,
        "ar heavy_stamina",
    );
    let st = run_mode(
        "ard",
        2.0,
        60,
        SimInput {
            right: true,
            action: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["x"].as_f64().unwrap(),
        4.96883,
        1e-3,
        "ard heavy_x",
    );
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        980.0,
        1e-4,
        "ard heavy_stamina",
    );
    let st = run_mode(
        "v",
        100.0,
        15,
        SimInput {
            up: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["yv"].as_f64().unwrap(),
        -11.86613,
        1e-3,
        "vtol_up_vy",
    );
    let st = run_mode(
        "v",
        100.0,
        15,
        SimInput {
            left: true,
            ..Default::default()
        },
    );
    approx(
        st["discs"][0]["xv"].as_f64().unwrap(),
        -7.45772,
        1e-3,
        "vtol_left_vx",
    );
    approx(
        st["discs"][0]["a"].as_f64().unwrap(),
        -2.35384,
        1e-3,
        "vtol_left_ang",
    );

    // Arrows: charge, release, flight, stamina.
    let map = map_for(100.0, false);
    let gs = json!({"mo":"ar","ga":"b","tea":false,"bal":[]});
    let players = json!([{"id":0,"team":1}]);
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    st["discs"][0]["a1a"] = json!(1000);
    for _ in 0..10 {
        st = step(
            &st,
            &[Some(SimInput {
                action2: true,
                ..Default::default()
            })],
            &json!({}),
            &map,
            &gs,
        );
    }
    approx(
        st["discs"][0]["ds"].as_f64().unwrap(),
        10.0,
        1e-6,
        "arrow_charge",
    );
    st = step(&st, &[Some(zero)], &json!({}), &map, &gs);
    let p = &st["projectiles"][0];
    approx(p["xv"].as_f64().unwrap(), 0.0, 1e-6, "arrow_spawn_vx");
    approx(p["yv"].as_f64().unwrap(), -25.0, 1e-6, "arrow_spawn_vy");
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        500.0,
        1e-6,
        "arrow stamina",
    );
    for _ in 0..20 {
        st = step(&st, &[Some(zero)], &json!({}), &map, &gs);
    }
    let projs = st["projectiles"].as_array().unwrap();
    let p2 = projs.iter().find(|p| p.is_object()).unwrap();
    approx(p2["yv"].as_f64().unwrap(), -11.6666666, 1e-4, "arrow_vy20");
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        660.0,
        1e-4,
        "arrow_stamina",
    );

    // Grapple (sp) swing attach.
    let map = map_for(100.0, true);
    let gs = json!({"mo":"sp","ga":"b","tea":false,"bal":[]});
    let players = json!([{"id":0,"team":1}]);
    let mut st = create_new_state(&players, &map, 0, None, &gs, false, false);
    st["ftu"] = json!(-1);
    for _ in 0..60 {
        st = step(
            &st,
            &[Some(SimInput {
                action2: true,
                ..Default::default()
            })],
            &json!({}),
            &map,
            &gs,
        );
    }
    approx(
        st["discs"][0]["y"].as_f64().unwrap(),
        0.12638,
        1e-3,
        "grapple_y",
    );
    approx(
        st["discs"][0]["a1a"].as_f64().unwrap(),
        764.0,
        1e-4,
        "grapple_stamina",
    );
    assert!(st["discs"][0].get("swing").is_some());
}
