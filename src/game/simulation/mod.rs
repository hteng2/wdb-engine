//! Direct port of the reference `GameState` (`createNewState` + `step`).
//!
//! The reference keeps no physics world between ticks: every `step` rebuilds
//! bodies, fixtures and joints from the serialized state, runs one Box2D
//! `Step` (or none while `ftu != -1`), and returns the next serialized state.
//! This module mirrors that structure on `serde_json::Value` so the wire state
//! is the simulation state.

use super::map::MapFile;
use super::physics::*;
use serde_json::{json, Map, Value};

mod cache;
mod football;
mod init;
mod map_json;
mod rays;
mod runtime;
mod state;
mod step;
mod step_core;
mod typed;

pub use map_json::*;

pub use cache::StepCache;
pub use football::{football_create_new_state, football_step, is_football_gs};
pub use init::create_new_state;
pub use runtime::Simulation;
pub use state::*;
pub use step::{step, step_in_place, step_in_place_cached};
pub use typed::MapSim;

#[cfg(test)]
mod football_tests;
#[cfg(test)]
mod refcheck;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default)]
pub struct SimInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub action: bool,
    pub action2: bool,
}

impl SimInput {
    pub fn from_bits(bits: u8) -> Self {
        Self {
            left: bits & 1 != 0,
            right: bits & 2 != 0,
            up: bits & 4 != 0,
            down: bits & 8 != 0,
            action: bits & 16 != 0,
            action2: bits & 32 != 0,
        }
    }
}
