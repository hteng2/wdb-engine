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
pub use init::create_new_state;
pub use runtime::{FastSimulation, Simulation};
pub use state::*;
pub use step::{step, step_in_place, step_in_place_cached};
pub use typed::MapSim;

pub use crate::game::input::SimInput;
