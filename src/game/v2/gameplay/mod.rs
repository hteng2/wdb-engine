//! Gameplay input handling and event resolution.

pub mod events;
pub mod init;
pub mod rays;
pub(crate) mod runtime;
pub mod step;
pub(crate) mod step_core;

pub use events::V2Event;
pub use step::TickPhase;
