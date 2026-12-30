//! Typed gameplay state, stable dense ids, and reusable scratch buffers.

pub mod game_state;
pub mod ids;
pub mod scratch;

pub use game_state::{
    AdminState, BodyState, CapZoneState, DiscDeath, DiscState, JointState, MapSettings, Mode, Num,
    PhysicsState, PlayerState, ProjectileState, RoundReset, SimSettings, SpawnTeamInfo,
    StepOutcome, SwingState, V2State,
};
pub use ids::{Arena, BodyId, ContactId, FixtureId, JointId, MapBodyId, MapFixtureId};
pub use scratch::StepScratch;
