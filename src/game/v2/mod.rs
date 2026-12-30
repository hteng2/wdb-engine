//! Second-generation simulation engine (V2).
//!
//! V2 is a clean-room execution layer around the reference game semantics.
//! The design and invariants live in `docs/V2_ENGINE.md`.
//!
//! Module boundaries and data model:
//!
//! - [`wire`] owns canonical JSON state/template handling.
//! - [`state`] owns typed gameplay state, dense ids, and step scratch.
//! - [`map`] owns compiled immutable map data and static query caches.
//! - [`physics`] owns the runtime physics arena, contact table, and solver
//!   scaffolding.
//! - [`gameplay`] owns gameplay events, input/action handling, and the phase
//!   pipeline.
//! - [`engine`] owns the public tick loop and reset lifecycle.
//!
//! `engine::V2Engine` runs the native V2 tick pipeline. The exact engine is
//! kept as the differential oracle in tests; replay and input-log parity are
//! checked bit-for-bit against it.

pub mod engine;
pub mod gameplay;
pub mod map;
pub mod physics;
pub mod state;
pub mod wire;

pub use crate::game::input::SimInput;
pub use engine::V2Engine;
pub use wire::compat::V2Simulation;
