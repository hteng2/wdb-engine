//! Runtime physics arena.
//!
//! The arena owns mutable bodies, fixture bindings, joints, and the persistent
//! contact table. Bodies reuse the exact engine's physics body type until the
//! V2 narrowphase/solver port replaces it; the arena boundary is what matters
//! here so phases do not rebuild containers per tick.

use super::contact_table::ContactTable;
use crate::game::v2::physics::Body;
use crate::game::v2::state::ids::{BodyId, FixtureId, JointId};
use crate::game::v2::state::Arena;

/// Fixture binding into a body's fixture list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixtureSlot {
    pub body: BodyId,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointKind {
    Distance,
    Revolute,
    Prismatic,
    Gear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointSlot {
    pub kind: JointKind,
    pub body_a: BodyId,
    pub body_b: Option<BodyId>,
}

/// Persistent per-contact solver data for the bootstrap arena.
#[derive(Clone, Copy, Debug, Default)]
pub struct RuntimeContact {
    pub normal_impulse: f64,
    pub tangent_impulses: [f64; 2],
}

/// Reusable physics storage for one simulation instance.
pub struct PhysicsArena {
    pub bodies: Arena<Body>,
    pub fixtures: Arena<FixtureSlot>,
    pub joints: Arena<JointSlot>,
    pub contacts: ContactTable<RuntimeContact>,
    pub step: u64,
}

impl Default for PhysicsArena {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PhysicsArena {
    pub fn new(fixture_count: usize) -> Self {
        Self {
            bodies: Arena::new(),
            fixtures: Arena::new(),
            joints: Arena::new(),
            contacts: ContactTable::new(fixture_count),
            step: 0,
        }
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
        self.fixtures.clear();
        self.joints.clear();
        self.contacts.begin_step();
        self.step = 0;
    }

    pub fn add_body(&mut self, body: Body) -> BodyId {
        BodyId::new(self.bodies.push(body))
    }

    pub fn add_fixture(&mut self, slot: FixtureSlot) -> FixtureId {
        FixtureId::new(self.fixtures.push(slot))
    }

    pub fn add_joint(&mut self, slot: JointSlot) -> JointId {
        JointId::new(self.joints.push(slot))
    }
}
