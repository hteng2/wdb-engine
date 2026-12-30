//! Observable gameplay events produced by a tick.

use crate::game::v2::state::ids::BodyId;

/// Events emitted by the step pipeline. The differential oracle compares these
/// against the exact engine's state transitions.
#[derive(Clone, Debug, PartialEq)]
pub enum V2Event {
    DiscDeath {
        disc_index: usize,
        reason: i32,
    },
    CapZone {
        cap_index: usize,
        team: u32,
        body: BodyId,
    },
    TeamGoal {
        team: i32,
    },
    Shake {
        x: f64,
        y: f64,
    },
    ProjectileSpawned {
        projectile_index: usize,
    },
    RoundReset,
}
