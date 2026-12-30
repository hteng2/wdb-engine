//! Mutable per-simulation state backed by a compiled map.
//!
//! This is the V2 equivalent of the exact engine's `StepCache`: immutable map
//! data lives in `CompiledMap`, while the persistent physics world, joint trig
//! cache, cap-zone marks, and per-tick scratch live here.

use super::{CompiledBody, CompiledJoint, CompiledMap};
use crate::game::v2::gameplay::runtime::StepScratch;
use crate::game::v2::physics::{LocalShape, World};
use std::sync::Arc;

#[derive(Clone, Copy, Default)]
pub struct LpjTrigCache {
    pub p_angle_bits: u64,
    pub body_angle_bits: u64,
    pub body_angle: f64,
    pub local_axis: crate::game::v2::physics::V2,
    /// Constant for a fixed map joint angle; independent of the body angle.
    pub endpoint: crate::game::v2::physics::V2,
}

pub struct MapRuntime {
    compiled: CompiledMap,
    pub(crate) bodies: Vec<Option<CompiledBody>>,
    pub(crate) joints: Vec<Option<CompiledJoint>>,
    /// `map fixture index -> (compiled body index, local fixture index)`.
    pub(crate) fixture_owner: Vec<Option<(usize, usize)>>,
    pub(crate) world: Option<Box<World>>,
    pub(crate) joint_trig_cache: Vec<Option<LpjTrigCache>>,
    pub(crate) disc_shapes: Vec<(u64, Arc<LocalShape>)>,
    pub(crate) map_bodies_built: bool,
    /// True when the persistent world's map-body tail already matches the
    /// typed `state.physics.bodies` tail (set after a synced step and cleared
    /// when the engine replaces the state on reset/restart).
    pub(crate) map_body_state_synced: bool,
    pub(crate) map_cap_marks: Vec<(usize, (i32, i32))>,
    pub(crate) goal_cap_marks: Vec<(usize, (i32, i32))>,
    pub(crate) goal_cap_pairs: Vec<(i32, usize, usize, usize)>,
    pub(crate) scratch: Option<Box<StepScratch>>,
}

impl MapRuntime {
    pub fn new(compiled: CompiledMap) -> Self {
        let joint_count = compiled.joints().len();
        let bodies = compiled.bodies().to_vec();
        let joints = compiled.joints().to_vec();
        let fixture_owner = (0..compiled.map_fixture_count())
            .map(|index| compiled.fixture_owner(index))
            .collect();
        Self {
            compiled,
            bodies,
            joints,
            fixture_owner,
            world: Some(Box::new(World::new())),
            joint_trig_cache: vec![None; joint_count],
            disc_shapes: Vec::new(),
            map_bodies_built: false,
            map_body_state_synced: false,
            map_cap_marks: Vec::new(),
            goal_cap_marks: Vec::new(),
            goal_cap_pairs: Vec::new(),
            scratch: None,
        }
    }

    pub fn compiled(&self) -> &CompiledMap {
        &self.compiled
    }

    pub(crate) fn disc_circle_shape(&mut self, radius: f64) -> Arc<LocalShape> {
        let key = radius.to_bits();
        if let Some((_, shape)) = self.disc_shapes.iter().find(|(k, _)| *k == key) {
            return shape.clone();
        }
        let shape = Arc::new(LocalShape::Circle {
            c: crate::game::v2::physics::V2::default(),
            r: radius,
        });
        self.disc_shapes.push((key, shape.clone()));
        shape
    }
}
