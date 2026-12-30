//! Second-generation simulation engine (V2).
//!
//! V2 is a clean-room execution layer around the reference game semantics.
//! The design and invariants live in `docs/V2_ENGINE.md`.
//!
//! The first milestone establishes the module boundaries and data model:
//!
//! - [`wire`] owns canonical JSON state/template handling.
//! - [`state`] owns typed gameplay state, dense ids, and step scratch.
//! - [`map`] owns compiled immutable map data and static query caches.
//! - [`physics`] owns the runtime physics arena, contact table, and solver
//!   scaffolding.
//! - [`gameplay`] owns gameplay events and the phase pipeline.
//! - [`engine`] owns the public tick loop.
//!
//! During the bootstrap milestone `engine::V2Engine` keeps the exact engine as
//! an oracle bridge while the individual phases are ported. The differential
//! tests compare V2 against the exact engine after every tick, so replacing the
//! bridge with native V2 phases is validated continuously.

pub mod engine;
pub mod gameplay;
pub mod map;
pub mod physics;
pub mod state;
pub mod wire;

pub use engine::V2Engine;
pub use wire::compat::V2Simulation;
