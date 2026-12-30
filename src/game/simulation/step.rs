//! Shared per-tick runtime structures and the serialized-state adapter.

use super::cache::StepCache;
use super::runtime::{build_reset_state, ensure_cache_from_value};
use super::state::*;
use super::step_core::step_typed;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Disc {
    /// Shared stamina/ability resource (`a1a` in the state).
    pub(super) stamina: f64,
    pub(super) team: u32,
    /// Added to the emitted linear velocity (`xv`/`yv`).
    pub(super) extra_velocity_x: f64,
    pub(super) extra_velocity_y: f64,
    /// Emitted `ni` flag: renderers skip interpolation when true (respawn).
    pub(super) no_interpolation: bool,
    /// Heavy/action button held this tick (`a1` in the state).
    pub(super) heavy_pressed: bool,
    /// Special/action2 button held this tick (`a2` in the state).
    pub(super) special_pressed: bool,
    pub(super) radius: f64,
    /// Arrow draw charge 0..100 (`ds` in the state).
    pub(super) draw_strength: f64,
    /// Arrow aim angle in degrees (`da` in the state).
    pub(super) aim_angle_deg: f64,
    /// Last disc this disc collided with (`lhid` in the state).
    pub(super) last_hit_id: i64,
    /// Frames left on `last_hit_id` (`lht` in the state).
    pub(super) last_hit_timer: i64,
    /// VTOL thruster picture code 0..6 (`vt` in the state).
    pub(super) vtol_state: i64,
    /// Currently grappling (`swing` in the state).
    pub(super) grappling: bool,
    /// Seed of the death condition once the disc is eliminated.
    pub(super) death_reason: Option<i32>,
    /// Index of the disc body in `World::bodies`.
    pub(super) body_index: usize,
    /// Sum of disc-vs-map normal impulses this tick.
    pub(super) accumulated_impulse: f64,
    /// Grapple attachment created during this tick (`swing` in the next state).
    pub(super) pending_swing: Option<SwingNew>,
}

#[derive(Clone, Debug)]
pub(super) struct SwingNew {
    /// Map body id (not engine body index).
    pub(super) map_body: usize,
    /// Local anchor point on that body.
    pub(super) local_anchor: [f64; 2],
    /// Rope length from the disc to the anchor.
    pub(super) rope_length: f64,
}

#[derive(Default)]
pub(super) struct StepScratch {
    pub(super) map_bodies: Vec<Option<usize>>,
    pub(super) joint_handles: Vec<Option<JointHandle>>,
    pub(super) cap_zone_marks: Vec<(usize, (i32, i32))>,
    pub(super) discs: Vec<Option<Disc>>,
    pub(super) arrow_bodies: Vec<Option<usize>>,
    pub(super) new_projectiles: Vec<ProjectileState>,
    pub(super) cap_zone_events: Vec<(usize, u32, usize)>,
    pub(super) team_goal_events: Vec<i32>,
    pub(super) swing_destroyed: Vec<usize>,
    pub(super) broken: Vec<usize>,
    pub(super) grapple_candidates: Vec<(f64, usize, usize, V2)>,
    pub(super) cap_team_entries: Vec<(u32, i64, usize)>,
    pub(super) body_has_cap: Vec<bool>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum JointHandle {
    Distance(usize),
    Revolute(usize),
    Prismatic(usize),
    Gear,
}

/// Reference `BeginContact` listener effects for one touching contact.
pub(super) fn begin_contact_effects(
    world: &World,
    discs: &mut [Option<Disc>],
    swing_destroyed: &mut Vec<usize>,
    death_arrows: bool,
    a_idx: usize,
    fa_idx: usize,
    b_idx: usize,
    fb_idx: usize,
) {
    let a = &world.bodies[a_idx];
    let b = &world.bodies[b_idx];
    let fa = &a.fixtures[fa_idx];
    let fb = &b.fixtures[fb_idx];
    // disc vs phys death fixture
    if a.is_disc && b.grapple_target && fb.death {
        if let Some(Some(d)) = discs.get_mut(a.disc_id) {
            d.death_reason = Some(1);
        }
    }
    if b.is_disc && a.grapple_target && fa.death {
        if let Some(Some(d)) = discs.get_mut(b.disc_id) {
            d.death_reason = Some(1);
        }
    }
    // disc vs disc
    if a.is_disc && b.is_disc {
        let disc_a_id = a.disc_id;
        let disc_b_id = b.disc_id;
        let disc_a_grappling = discs
            .get(disc_a_id)
            .and_then(|d| d.as_ref())
            .map(|d| d.grappling)
            .unwrap_or(false);
        let disc_b_grappling = discs
            .get(disc_b_id)
            .and_then(|d| d.as_ref())
            .map(|d| d.grappling)
            .unwrap_or(false);
        if disc_a_grappling {
            swing_destroyed.push(disc_a_id);
        }
        if disc_b_grappling {
            swing_destroyed.push(disc_b_id);
        }
        if let Some(Some(disc_a)) = discs.get_mut(disc_a_id) {
            disc_a.last_hit_id = disc_b_id as i64;
            disc_a.last_hit_timer = 120;
        }
        if let Some(Some(disc_b)) = discs.get_mut(disc_b_id) {
            disc_b.last_hit_id = disc_a_id as i64;
            disc_b.last_hit_timer = 120;
        }
    }
    // arrow vs disc
    if (a.is_arrow && b.is_disc) || (b.is_arrow && a.is_disc) {
        let disc_id = if a.is_arrow { b.disc_id } else { a.disc_id };
        if death_arrows {
            if let Some(Some(d)) = discs.get_mut(disc_id) {
                d.death_reason = Some(1);
            }
        }
    }
}

/// Reference `GameState.step(state, inputs, admin, 30, game_settings, 1, tutorial, maps)`.
/// `inputs` is indexed by disc/player id (`None` = no input object yet).
pub fn step(
    state: &Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
) -> Value {
    let mut owned = state.clone();
    step_in_place(&mut owned, inputs, admin, map, game_settings)
}

/// In-place variant of [`step`]: consumes `state_slot` and returns the next
/// state. The persistent typed API (`V1Simulation`) avoids JSON entirely.
pub fn step_in_place(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
) -> Value {
    let mut cache = StepCache::default();
    step_in_place_cached(state_slot, inputs, admin, map, game_settings, &mut cache)
}

/// Cached variant of [`step_in_place`]: reuses compiled static map data across
/// ticks. The cache must be paired with the same map for its lifetime (it is
/// rebuilt automatically if the map identity changes).
pub fn step_in_place_cached(
    state_slot: &mut Value,
    inputs: &[Option<SimInput>],
    admin: &Value,
    map: &MapFile,
    game_settings: &Value,
    cache: &mut StepCache,
) -> Value {
    let previous = std::mem::replace(state_slot, Value::Null);
    ensure_cache_from_value(cache, map, &previous);
    let mut state = SimState::from_value(&previous);
    let settings = SimSettings::from_value(game_settings);
    let admin_state = AdminState::from_value(admin);
    match step_typed(
        &mut state,
        inputs,
        &admin_state,
        &settings,
        map,
        cache,
        false,
    ) {
        StepOutcome::Done => state.to_value(&previous, cache),
        StepOutcome::Reset(reset) => build_reset_state(&reset, map, game_settings),
    }
}
