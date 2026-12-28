//! Native Rust bonk client (macroquad).
//!
//! Usage:
//!   bonk-game
//!   bonk-game [--map FILE.json] --headless [SECONDS]
//!   bonk-game --mode-metrics | --joint-metrics
//!
//! The interactive client is online-only: it starts on a mandatory sign-in
//! screen (bonk2.io account or guest) and plays through bonk.io's real rooms.
//! Offline local gameplay has been removed; `--headless` remains as a
//! simulation/validation harness.

use bonk_game::game::render;
use macroquad::prelude::Conf;

fn usage() {
    println!(
        "Usage:\n\
         \x20 bonk-game\n\
         \x20 bonk-game [--map FILE.json] --headless [SECONDS]\n\
         \x20 bonk-game --mode-metrics | --joint-metrics\n\
         \n\
         Online: sign in (bonk2.io account or guest) -> main menu -> Rooms / Account / Skins."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut map: Option<String> = None;
    let mut headless = false;
    let mut seconds = 2.0f32;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--map" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    map = Some(v.clone());
                }
            }
            a if a.starts_with("--map=") => {
                map = Some(a["--map=".len()..].to_string());
            }
            "--mode-metrics" | "--joint-metrics" => {}
            a if a.starts_with("--mode=") => {}
            "--headless" => {
                headless = true;
                if let Some(v) = args.get(i + 1) {
                    if let Ok(s) = v.parse::<f32>() {
                        seconds = s;
                        i += 1;
                    }
                }
            }
            "--help" | "-h" => {
                usage();
                return;
            }
            other => {
                eprintln!("unknown argument: {}", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }

    if args.iter().any(|a| a == "--mode-metrics") {
        print!("{}", bonk_game::game::parity::mode_metrics());
        return;
    }
    if args.iter().any(|a| a == "--joint-metrics") {
        print!("{}", bonk_game::game::parity::joint_metrics());
        return;
    }
    if headless {
        render::run_headless(map.as_deref(), seconds);
        return;
    }
    macroquad::Window::from_config(window_conf(), render::game_loop());
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Bonk.io".to_owned(),
        window_width: 1280,
        window_height: 720,
        fullscreen: true,
        high_dpi: true,
        ..Default::default()
    }
}
