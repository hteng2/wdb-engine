//! Semantic tick phases.
//!
//! Each phase is a boundary the differential harness can trace. The phase
//! order is part of the correctness contract: contacts are discovered before
//! `BeginContact` effects, joints and contacts are initialized in reference
//! order, and position correction/TOI run after velocity integration.

/// Ordered phases of one simulation tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickPhase {
    DecodeInputs,
    PrePhysicsGameplay,
    ResetPhysicsArena,
    DiscoverContacts,
    BeginContactEffects,
    InitializeJointsAndContacts,
    VelocityIterations,
    IntegratePositions,
    PositionIterations,
    ContinuousCollision,
    ResolveGameplayEvents,
    WriteNextState,
}

impl TickPhase {
    pub const ALL: [Self; 12] = [
        Self::DecodeInputs,
        Self::PrePhysicsGameplay,
        Self::ResetPhysicsArena,
        Self::DiscoverContacts,
        Self::BeginContactEffects,
        Self::InitializeJointsAndContacts,
        Self::VelocityIterations,
        Self::IntegratePositions,
        Self::PositionIterations,
        Self::ContinuousCollision,
        Self::ResolveGameplayEvents,
        Self::WriteNextState,
    ];
}
