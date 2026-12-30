//! Reusable per-tick scratch buffers.
//!
//! Scratch capacity survives across ticks; each phase clears only the buffers
//! it owns. Ordering is deterministic because all buffers are append-only
//! `Vec`s.

use super::ids::{BodyId, ContactId, FixtureId, JointId};
use crate::game::v2::gameplay::events::V2Event;

/// Ordered fixture pair produced by the broadphase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixturePair {
    pub first: FixtureId,
    pub second: FixtureId,
}

/// One solver island scratch entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IslandSeed {
    pub body: BodyId,
    pub contact: ContactId,
    pub joint: JointId,
}

/// Reusable scratch arena for one simulation tick.
#[derive(Clone, Debug, Default)]
pub struct StepScratch {
    pub body_pairs: Vec<(BodyId, BodyId)>,
    pub fixture_pairs: Vec<FixturePair>,
    pub contact_order: Vec<ContactId>,
    pub island_seeds: Vec<IslandSeed>,
    pub events: Vec<V2Event>,
}

impl StepScratch {
    pub fn clear(&mut self) {
        self.body_pairs.clear();
        self.fixture_pairs.clear();
        self.contact_order.clear();
        self.island_seeds.clear();
        self.events.clear();
    }
}
