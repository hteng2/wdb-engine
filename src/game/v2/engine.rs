//! V2 engine tick driver.
//!
//! The engine owns compiled map data, mutable map runtime state, typed
//! gameplay state, and the canonical wire template. `step` runs the V2 phase
//! pipeline directly; the exact engine is only referenced by tests as the
//! differential oracle.

use crate::game::input::SimInput;
use crate::game::map::MapFile;
use crate::game::v2::gameplay::init::create_new_state_core;
use crate::game::v2::gameplay::step_core::step_typed;
use crate::game::v2::map::{CompiledMap, MapRuntime};
use crate::game::v2::state::game_state::{players_to_value, scores_to_value};
use crate::game::v2::state::{
    AdminState, PhysicsState, RoundReset, SimSettings, StepOutcome, V2State,
};
use serde_json::Value;
use std::sync::Arc;

enum Fresh {
    NotFresh,
    Initial,
    /// Round-reset state after a round transition.
    Reset {
        state: Value,
        physics: Arc<Value>,
    },
}

/// Persistent V2 simulation engine.
pub struct V2Engine {
    runtime: MapRuntime,
    state: V2State,
    settings: SimSettings,
    admin: AdminState,
    template: Value,
    initial_state: V2State,
    game_settings: Value,
    physics_template: PhysicsState,
    fresh: Fresh,
}

impl V2Engine {
    pub fn new(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> Self {
        let compiled = CompiledMap::new(map);
        let physics_template = PhysicsState::from_value(compiled.normalized_physics());
        let runtime = MapRuntime::new(compiled);
        let state = V2State::from_value(initial);
        let settings = SimSettings::from_value(gs);
        let admin = AdminState::from_value(admin);
        Self {
            runtime,
            template: initial.clone(),
            initial_state: state.clone(),
            state,
            settings,
            admin,
            game_settings: gs.clone(),
            physics_template,
            fresh: Fresh::Initial,
        }
    }

    /// Advance one tick using the compiled map.
    pub fn step(&mut self, inputs: &[Option<SimInput>]) {
        match step_typed(
            &mut self.state,
            inputs,
            &self.admin,
            &self.settings,
            &mut self.runtime,
            false,
        ) {
            StepOutcome::Done => {
                self.fresh = Fresh::NotFresh;
            }
            StepOutcome::Reset(reset) => {
                let light = build_reset_state_core(
                    &reset,
                    self.runtime.compiled().map(),
                    &self.game_settings,
                );
                let physics = self.physics_template.clone();
                self.state = V2State::from_value_with_physics(&light, physics);
                self.runtime.map_body_state_synced = false;
                self.fresh = Fresh::Reset {
                    state: light,
                    physics: self.runtime.compiled().normalized_physics_arc(),
                };
            }
        }
    }

    pub fn compiled_map(&self) -> &CompiledMap {
        self.runtime.compiled()
    }

    pub fn state(&self) -> &V2State {
        &self.state
    }

    pub fn runtime(&self) -> &MapRuntime {
        &self.runtime
    }

    pub fn to_value(&self) -> Value {
        match &self.fresh {
            Fresh::Initial => self.template.clone(),
            Fresh::Reset { state, physics } => {
                let mut out = state.clone();
                if let Value::Object(obj) = &mut out {
                    obj.insert("physics".to_string(), (**physics).clone());
                }
                out
            }
            Fresh::NotFresh => self.state.to_value(&self.template, self.runtime.compiled()),
        }
    }

    pub fn has_new_death(&self) -> bool {
        self.state.disc_deaths.iter().any(|death| death.f == 0)
    }

    pub fn restart(&mut self) {
        self.state.reset_from(&self.initial_state);
        self.runtime.map_body_state_synced = false;
        self.fresh = Fresh::Initial;
    }
}

fn build_reset_state_core(reset: &RoundReset, map: &MapFile, game_settings: &Value) -> Value {
    let players_value = players_to_value(&reset.players);
    let mut new_state = create_new_state_core(
        &players_value,
        map,
        reset.seed,
        reset.safe_ids.as_deref(),
        game_settings,
        false,
        false,
    );
    if let Value::Object(obj) = &mut new_state {
        obj.insert("dontInterpolate".to_string(), Value::from(true));
        obj.insert("scores".to_string(), scores_to_value(&reset.scores));
        obj.insert("lscr".to_string(), Value::from(reset.lscr));
        let rc_value = reset.rc_new.map(|v| v.to_json()).unwrap_or(Value::Null);
        obj.insert("rc".to_string(), rc_value);
    }
    new_state
}
