//! V2 engine tick driver.
//!
//! During the bootstrap milestone the exact `Simulation` is kept as an oracle
//! bridge. Once a phase is ported to native V2 code it replaces the bridge
//! incrementally, with the differential tests checking every tick.

use crate::game::map::MapFile;
use crate::game::simulation::{SimInput, Simulation};
use crate::game::v2::map::CompiledMap;
use crate::game::v2::physics::PhysicsArena;
use crate::game::v2::state::{StepScratch, V2State};
use serde_json::Value;

/// Persistent V2 simulation engine.
pub struct V2Engine {
    compiled: CompiledMap,
    oracle: Simulation,
    state: V2State,
    scratch: StepScratch,
    arena: PhysicsArena,
}

impl V2Engine {
    pub fn new(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> Self {
        let compiled = CompiledMap::new(map);
        let oracle = Simulation::new(initial, map, gs, admin);
        let state = V2State::from_canonical(oracle.state().clone());
        let arena = PhysicsArena::new(compiled.fixture_count());
        Self {
            compiled,
            oracle,
            state,
            scratch: StepScratch::default(),
            arena,
        }
    }

    /// Advance one tick using the compiled map.
    pub fn step(&mut self, inputs: &[Option<SimInput>]) {
        self.scratch.clear();
        self.arena.contacts.begin_step();
        self.arena.step = self.arena.step.wrapping_add(1);

        self.oracle.step(inputs, self.compiled.map());
        *self.state.canonical_mut() = self.oracle.state().clone();
    }

    pub fn compiled_map(&self) -> &CompiledMap {
        &self.compiled
    }

    pub fn state(&self) -> &V2State {
        &self.state
    }

    pub fn scratch(&self) -> &StepScratch {
        &self.scratch
    }

    pub fn arena(&self) -> &PhysicsArena {
        &self.arena
    }

    pub fn to_value(&self) -> Value {
        self.oracle.to_value()
    }

    pub fn has_new_death(&self) -> bool {
        self.oracle.has_new_death()
    }

    pub fn restart(&mut self) {
        self.oracle.restart();
        *self.state.canonical_mut() = self.oracle.state().clone();
        self.scratch.clear();
        self.arena.clear();
    }
}
