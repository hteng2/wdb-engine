use super::*;

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

#[test]
fn football_matches_reference_physics_engine() {
    let path = std::path::Path::new("work/football_ref.json");
    if !path.exists() {
        return;
    }
    let data: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let players = data["players"].clone();
    let seed = data["seed"].as_i64().unwrap_or(0);
    let inputs_log = data["inputs"].as_array().unwrap();
    let frames = data["frames"].as_object().unwrap();
    let mut state = football_create_new_state(&players, seed);
    for (step_idx, bits) in inputs_log.iter().enumerate() {
        let n = players.as_array().map(|a| a.len()).unwrap_or(0);
        let mut inputs: Vec<Option<SimInput>> = vec![None; n];
        if let Some(arr) = bits.as_array() {
            for (i, b) in arr.iter().enumerate() {
                if let Some(b) = b.as_u64() {
                    inputs[i] = Some(SimInput::from_bits(b as u8));
                }
            }
        }
        state = football_step(&state, &inputs, &json!({}));
        let key = (step_idx + 1).to_string();
        if let Some(want) = frames.get(&key) {
            for k in [
                "goalHeight",
                "borderThickness",
                "borderThicknessXInner",
                "borderThicknessYInner",
                "ppm",
                "fte",
                "ftu",
                "lscr",
                "seed",
            ] {
                assert_eq!(
                    state.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN),
                    want.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN),
                    "frame {} {k}",
                    step_idx + 1
                );
            }
            let wscores = want["scores"].as_array().unwrap();
            let gscores = state["scores"].as_array().unwrap();
            for (i, (g, w)) in gscores.iter().zip(wscores.iter()).enumerate() {
                assert_eq!(
                    g.as_f64().unwrap(),
                    w.as_f64().unwrap(),
                    "frame {} score {i}",
                    step_idx + 1
                );
            }
            for k in ["x", "y", "xv", "yv"] {
                let g = num(&state["ball"], k);
                let w = num(&want["ball"], k);
                assert!(
                    (g - w).abs() < 1e-6,
                    "frame {} ball.{k}: {g} != {w}",
                    step_idx + 1
                );
            }
            let wdiscs = want["discs"].as_array().unwrap();
            let gdiscs = state["discs"].as_array().unwrap();
            for (i, wd) in wdiscs.iter().enumerate() {
                if !wd.is_object() {
                    continue;
                }
                let gd = &gdiscs[i];
                for k in ["x", "y", "xv", "yv"] {
                    let g = num(gd, k);
                    let w = num(wd, k);
                    assert!(
                        (g - w).abs() < 1e-6,
                        "frame {} disc {i}.{k}: {g} != {w}",
                        step_idx + 1
                    );
                }
                assert_eq!(
                    gd["team"],
                    wd["team"],
                    "frame {} disc {i} team",
                    step_idx + 1
                );
                assert_eq!(
                    gd["kickReady"],
                    wd["kickReady"],
                    "frame {} disc {i} kickReady",
                    step_idx + 1
                );
            }
        }
    }
}
