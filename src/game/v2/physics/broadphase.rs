//! Deterministic broadphase scaffolding.
//!
//! Correctness requires preserving the reference discovery order. The final
//! implementation will reproduce the reference dynamic-tree query traversal
//! (or an equivalent ordered index). These types keep static and dynamic
//! candidate lists separate so map/map pairs can be precomputed once.

use crate::game::v2::state::scratch::FixturePair;

/// Reusable broadphase candidate buffers.
#[derive(Clone, Debug, Default)]
pub struct BroadphaseWorkspace {
    /// Map/map candidate pairs precomputed from the compiled map. Their order
    /// is the reference discovery order.
    pub static_pairs: Vec<FixturePair>,
    /// Dynamic candidate pairs discovered during the current tick.
    pub dynamic_pairs: Vec<FixturePair>,
}

impl BroadphaseWorkspace {
    pub fn clear_dynamic(&mut self) {
        self.dynamic_pairs.clear();
    }
}
