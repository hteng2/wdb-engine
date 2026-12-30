//! Persistent typed simulation driver and round-reset construction.

use super::cache::StepCache;
use super::init::set;
use super::state::*;
use super::step_core::step_typed;
use super::*;

/// Ensure `cache` is built from the physics payload of a serialized state
/// (mirrors the reference's per-tick `cache.ensure(...)`).
pub(super) fn ensure_cache_from_value(cache: &mut StepCache, map: &MapFile, state: &Value) {
    let null = Value::Null;
    let physics = state.get("physics").unwrap_or(&null);
    cache.ensure(
        map,
        physics.get("shapes").unwrap_or(&null),
        physics.get("fixtures").unwrap_or(&null),
        physics.get("bodies").unwrap_or(&null),
        physics.get("joints").unwrap_or(&null),
    );
}

fn build_reset_state_core(reset: &RoundReset, map: &MapFile, gs: &Value) -> Value {
    let players_value = players_to_value(&reset.players);
    let mut new_state = super::init::create_new_state_core(
        &players_value,
        map,
        reset.seed,
        reset.safe_ids.as_deref(),
        gs,
        false,
        false,
    );
    set(&mut new_state, "dontInterpolate", Value::from(true));
    set(&mut new_state, "scores", scores_to_value(&reset.scores));
    set(&mut new_state, "lscr", Value::from(reset.lscr));
    let rc_value = reset.rc_new.map(Num::to_json).unwrap_or(Value::Null);
    set(&mut new_state, "rc", rc_value);
    new_state
}

pub(super) fn build_reset_state(reset: &RoundReset, map: &MapFile, gs: &Value) -> Value {
    let mut new_state = build_reset_state_core(reset, map, gs);
    if let Value::Object(obj) = &mut new_state {
        let physics = super::map_json::normalized_physics_arc(map);
        obj.insert("physics".to_string(), (*physics).clone());
    }
    new_state
}

/// Persistent typed simulation. The JSON template is only used when
/// serializing (`to_value`) or resetting a round.
enum Fresh {
    NotFresh,
    Initial,
    /// Round-reset state without the map physics payload materialized yet.
    Reset {
        state: Value,
        physics: std::sync::Arc<Value>,
    },
}

pub struct Simulation {
    state: SimState,
    cache: StepCache,
    template: Value,
    settings: SimSettings,
    admin: AdminState,
    game_settings: Value,
    initial_state: SimState,
    fresh: Fresh,
    fast_contacts: bool,
}

impl Simulation {
    pub fn new(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> Self {
        let mut cache = StepCache::default();
        ensure_cache_from_value(&mut cache, map, initial);
        let state = SimState::from_value(initial);
        let settings = SimSettings::from_value(gs);
        let admin = AdminState::from_value(admin);
        Self {
            state: state.clone(),
            cache,
            template: initial.clone(),
            settings,
            admin,
            game_settings: gs.clone(),
            initial_state: state,
            fresh: Fresh::Initial,
            fast_contacts: false,
        }
    }

    /// Select the fast-engine broadphase (direct category AABB checks) instead
    /// of the exact reference dynamic-tree broadphase.
    pub fn set_fast_contacts(&mut self, fast: bool) {
        self.fast_contacts = fast;
    }

    pub fn is_fast_contacts(&self) -> bool {
        self.fast_contacts
    }

    /// Advance one tick using the settings/admin captured at construction.
    pub fn step(&mut self, inputs: &[Option<SimInput>], map: &MapFile) {
        match step_typed(
            &mut self.state,
            inputs,
            &self.admin,
            &self.settings,
            map,
            &mut self.cache,
            self.fast_contacts,
        ) {
            StepOutcome::Done => {
                self.fresh = Fresh::NotFresh;
            }
            StepOutcome::Reset(reset) => {
                let light = build_reset_state_core(&reset, map, &self.game_settings);
                let physics = super::map_json::reset_physics_state(map).clone();
                self.state = SimState::from_value_with_physics(&light, physics);
                self.fresh = Fresh::Reset {
                    state: light,
                    physics: super::map_json::normalized_physics_arc(map),
                };
            }
        }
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
            Fresh::NotFresh => self.state.to_value(&self.template, &self.cache),
        }
    }

    pub fn has_new_death(&self) -> bool {
        self.state.disc_deaths.iter().any(|d| d.f == 0)
    }

    pub fn state(&self) -> &SimState {
        &self.state
    }

    /// Restart to the initial state supplied to `new` (benchmark round reset).
    pub fn restart(&mut self) {
        self.state.reset_from(&self.initial_state);
        self.fresh = Fresh::Initial;
    }
}

/// Separate fast-engine simulation handle. Uses the direct-detection broadphase
/// path instead of the exact reference dynamic-tree broadphase; all other
/// state/narrowphase/solver behavior is shared.
pub struct FastSimulation {
    inner: Simulation,
}

impl FastSimulation {
    pub fn new(initial: &Value, map: &MapFile, gs: &Value, admin: &Value) -> Self {
        let mut inner = Simulation::new(initial, map, gs, admin);
        inner.set_fast_contacts(true);
        Self { inner }
    }

    pub fn step(&mut self, inputs: &[Option<SimInput>], map: &MapFile) {
        self.inner.step(inputs, map);
    }

    pub fn to_value(&self) -> Value {
        self.inner.to_value()
    }

    pub fn has_new_death(&self) -> bool {
        self.inner.has_new_death()
    }

    pub fn state(&self) -> &SimState {
        self.inner.state()
    }

    pub fn restart(&mut self) {
        self.inner.restart();
    }
}
