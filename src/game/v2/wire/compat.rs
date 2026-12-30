//! Compatibility facade matching the exact engine's public surface.

use crate::game::map::MapFile;
use crate::game::simulation::SimInput;
use crate::game::v2::engine::V2Engine;
use crate::game::v2::state::V2State;
use serde_json::Value;

/// Public V2 simulation handle.
///
/// The API intentionally mirrors `Simulation`: callers can swap engines without
/// changing their harness, while the internal crate boundary stays V2-owned.
pub struct V2Simulation {
    engine: V2Engine,
}

impl V2Simulation {
    pub fn new(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> Self {
        Self {
            engine: V2Engine::new(initial, map, gs, admin),
        }
    }

    /// Advance one tick. `map` is accepted for API compatibility; V2 uses its
    /// compiled copy captured at construction.
    pub fn step(&mut self, inputs: &[Option<SimInput>], _map: &MapFile) {
        self.engine.step(inputs);
    }

    pub fn to_value(&self) -> Value {
        self.engine.to_value()
    }

    pub fn has_new_death(&self) -> bool {
        self.engine.has_new_death()
    }

    pub fn state(&self) -> &V2State {
        self.engine.state()
    }

    pub fn engine(&self) -> &V2Engine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut V2Engine {
        &mut self.engine
    }

    pub fn restart(&mut self) {
        self.engine.restart();
    }
}
