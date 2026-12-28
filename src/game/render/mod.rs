//! Native bonk client: main menu, map browser, settings, pause menu, in-game
//! rendering/HUD and the macroquad main loop.

use super::avatar::{Avatar, AvatarLayer, PALETTE};
use super::map::MapFile;
use super::physics::*;
use super::replay::{decode_replay, DecodedReplay, ReplaySim};
use super::session::*;
use crate::bonk2::{lat_lng_distance, Account, Bonk2Client, MapList, PlayerCounts, Room, RoomList};
use crate::game::countries::country_name;
use crate::gameserver::{ClientIdentity, GameClient, RoomOptions};
use macroquad::miniquad::{Backend, BlendFactor, BlendState, BlendValue, Equation, PrimitiveType};
use macroquad::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

mod app;
mod app_types;
mod game_view;
mod lobby;
mod login;
mod map_picker;
mod menu;
mod preview;
mod replay_view;
mod rooms;
mod skin_textures;
mod skins;
mod widgets;

use game_view::{draw_game, handle_online_match};
use lobby::{draw_lobby, handle_lobby};
use login::{draw_account, draw_login, handle_account, handle_login};
use map_picker::{draw_map_picker_popup, handle_map_picker};
use menu::{draw_controls, draw_menu, handle_controls, handle_menu};
use replay_view::draw_replay_scene;
use rooms::{draw_rooms, handle_rooms};
use skins::{draw_skin_editor, draw_skins, handle_skin_editor, handle_skins};

use app::*;
use app_types::*;
use skin_textures::*;
use widgets::*;

// ---------------------------------------------------------------------------
// Main loop & input routing
// ---------------------------------------------------------------------------

pub async fn game_loop() {
    let mut app = App::new();
    app.skins = SkinTextures::load().await;
    loop {
        let frame_start = std::time::Instant::now();
        app.poll_api();
        let (sw, sh) = (screen_width(), screen_height());
        let (mx, my) = mouse_position();

        match app.screen {
            Screen::Login => handle_login(&mut app),
            Screen::Menu => handle_menu(&mut app),
            Screen::Controls => handle_controls(&mut app),
            Screen::Rooms => handle_rooms(&mut app),
            Screen::Lobby => handle_lobby(&mut app),
            Screen::OnlineMatch => handle_online_match(&mut app),
            Screen::Account => handle_account(&mut app),
            Screen::Skins => handle_skins(&mut app),
            Screen::SkinEditor => handle_skin_editor(&mut app),
        }

        match app.screen {
            Screen::Login => draw_login(&app, sw, sh),
            Screen::Menu => draw_menu(&app, sw, sh),
            Screen::Controls => draw_controls(&app, sw, sh),
            Screen::Rooms => draw_rooms(&app, sw, sh),
            Screen::Lobby => draw_lobby(&app, sw, sh),
            Screen::OnlineMatch => draw_game(&app, sw, sh, mx, my),
            Screen::Account => draw_account(&app, sw, sh),
            Screen::Skins => draw_skins(&app, sw, sh),
            Screen::SkinEditor => draw_skin_editor(&app, sw, sh),
        }

        next_frame().await;

        // Cap the render loop at the configured framerate. Macroquad 0.4 has no
        // runtime target-FPS setter, so sleep for the unused part of the frame.
        let target_frame_secs = 1.0 / app.framerate.max(1) as f64;
        let elapsed = frame_start.elapsed().as_secs_f64();
        if elapsed < target_frame_secs {
            std::thread::sleep(std::time::Duration::from_secs_f64(
                target_frame_secs - elapsed,
            ));
        }
    }
}
// ---------------------------------------------------------------------------
// Headless validation mode
// ---------------------------------------------------------------------------

/// Run the simulation without a window and print a summary.
pub fn run_headless(map: Option<&str>, seconds: f32) {
    let settings = Settings::default();
    let mut session = match map {
        Some(path) => match MapFile::load(Path::new(path)) {
            Ok(m) => Session::from_map(&m, &settings),
            Err(e) => {
                eprintln!("bonk-game: failed to load map {}: {}", path, e);
                Session::arena(&settings)
            }
        },
        None => Session::arena(&settings),
    };
    let steps = (((seconds.max(0.0) as f64) / TICK_DT).round() as usize).min(120_000);
    println!(
        "map={:?} mode={} author={:?} players={} ball={:?} bounds=({:?},{:?}) bodies={} fixtures={}",
        session.map_name,
        session.mode.id(),
        session.map_author,
        session.players.len(),
        session.ball.is_some(),
        session.bounds.0,
        session.bounds.1,
        session.world.bodies.len(),
        session
            .world
            .bodies
            .iter()
            .map(|b| b.fixtures.len())
            .sum::<usize>(),
    );
    let controls = Controls::default();
    for _ in 0..steps {
        session.step(TICK_DT, &controls);
    }
    println!(
        "after {:.2}s: scores={:?} winner={:?} players={}",
        steps as f64 * TICK_DT,
        session.scores,
        session.winner,
        session.players.iter().filter(|p| p.alive).count()
    );
    if let Some(ball) = session.ball {
        let b = &session.world.bodies[ball];
        println!(
            "ball pos=({:.2},{:.2}) vel=({:.2},{:.2}) death={}",
            b.pos.x,
            b.pos.y,
            b.vel.x,
            b.vel.y,
            b.fixtures.iter().any(|f| f.death)
        );
    }
}
