//! Typed gameplay state owned by V2.
//!
//! During the bootstrap milestone V2 reuses the exact engine's `SimState` model
//! as the canonical typed state. The wrapper is the seam where V2's own dense
//! state (and its wire adapter) will land as the tick pipeline is ported.

use crate::game::simulation::SimState;

/// Canonical typed gameplay state for V2.
#[derive(Clone, Debug, Default)]
pub struct V2State {
    canonical: SimState,
}

impl V2State {
    pub fn from_canonical(canonical: SimState) -> Self {
        Self { canonical }
    }

    pub fn as_canonical(&self) -> &SimState {
        &self.canonical
    }

    pub fn canonical_mut(&mut self) -> &mut SimState {
        &mut self.canonical
    }

    pub fn into_canonical(self) -> SimState {
        self.canonical
    }
}
