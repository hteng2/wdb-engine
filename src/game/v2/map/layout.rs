//! Reference-ordered immutable map layout.
//!
//! Body, fixture, and joint indices match the normalized map payload used by
//! the exact engine, so any later optimized path can refer to them without
//! reordering solver/discovery inputs.

use crate::game::map::{MapFile, Physics};
use crate::game::v2::state::ids::{MapBodyId, MapFixtureId};
use crate::game::v2::state::Arena;

#[derive(Clone, Debug)]
pub struct MapBodyLayout {
    pub name: String,
    pub kind: String,
    pub has_physics: bool,
    pub dynamic: bool,
    pub kinematic: bool,
    pub fixtures: Vec<MapFixtureId>,
}

#[derive(Clone, Debug)]
pub struct MapFixtureLayout {
    pub body: Option<MapBodyId>,
    pub shape_index: usize,
    pub no_physics: bool,
    pub no_grapple: bool,
    pub death: bool,
}

#[derive(Clone, Debug)]
pub struct MapJointLayout {
    pub kind: String,
    pub body_a: Option<MapBodyId>,
    pub body_b: Option<MapBodyId>,
}

#[derive(Clone, Debug)]
pub struct MapLayout {
    pub ppm: f64,
    pub bodies: Arena<MapBodyLayout>,
    pub fixtures: Arena<MapFixtureLayout>,
    pub joints: Arena<MapJointLayout>,
    /// Raw `physics.bro` order with invalid entries filtered out.
    pub draw_order: Vec<MapBodyId>,
}

impl MapLayout {
    pub fn from_physics(physics: &Physics) -> Self {
        let ppm = if physics.ppm > 0.0 {
            physics.ppm as f64
        } else {
            15.0
        };

        let mut owner: Vec<Option<MapBodyId>> = vec![None; physics.fixtures.len()];
        let mut bodies = Arena::with_capacity(physics.bodies.len());
        for (body_index, body) in physics.bodies.iter().enumerate() {
            let body_id = MapBodyId::new(body_index as u32);
            let mut fixture_ids = Vec::new();
            for &raw_fixture in &body.fixtures {
                if raw_fixture < 0 {
                    continue;
                }
                let fixture_index = raw_fixture as usize;
                if fixture_index >= physics.fixtures.len() {
                    continue;
                }
                let fixture_id = MapFixtureId::new(fixture_index as u32);
                if !fixture_ids.contains(&fixture_id) {
                    fixture_ids.push(fixture_id);
                }
                if owner[fixture_index].is_none() {
                    owner[fixture_index] = Some(body_id);
                }
            }
            let has_physics = fixture_ids.iter().any(|fixture_id| {
                physics
                    .fixtures
                    .get(fixture_id.index())
                    .map(|fixture| !fixture.no_physics)
                    .unwrap_or(false)
            });
            let kind = body.props.kind.clone();
            bodies.push(MapBodyLayout {
                name: body.props.name.clone(),
                dynamic: has_physics && kind == "d",
                kinematic: has_physics && kind == "k",
                has_physics,
                kind,
                fixtures: fixture_ids,
            });
        }

        let mut fixtures = Arena::with_capacity(physics.fixtures.len());
        for (fixture_index, fixture) in physics.fixtures.iter().enumerate() {
            fixtures.push(MapFixtureLayout {
                body: owner[fixture_index],
                shape_index: fixture.shape.max(0) as usize,
                no_physics: fixture.no_physics,
                no_grapple: fixture.no_grapple,
                death: fixture.death,
            });
        }

        let mut joints = Arena::with_capacity(physics.joints.len());
        for joint in &physics.joints {
            let resolve = |raw: Option<i32>| -> Option<MapBodyId> {
                raw.and_then(|value| {
                    if value >= 0 && (value as usize) < physics.bodies.len() {
                        Some(MapBodyId::new(value as u32))
                    } else {
                        None
                    }
                })
            };
            joints.push(MapJointLayout {
                kind: joint.kind.clone(),
                body_a: resolve(joint.body_a),
                body_b: resolve(joint.body_b),
            });
        }

        let mut draw_order = Vec::with_capacity(physics.bodies.len());
        for &raw in &physics.draw_order {
            if raw < 0 {
                continue;
            }
            let body_id = MapBodyId::new(raw as u32);
            if body_id.index() < physics.bodies.len() && !draw_order.contains(&body_id) {
                draw_order.push(body_id);
            }
        }
        for body_index in 0..physics.bodies.len() {
            let body_id = MapBodyId::new(body_index as u32);
            if !draw_order.contains(&body_id) {
                draw_order.push(body_id);
            }
        }

        Self {
            ppm,
            bodies,
            fixtures,
            joints,
            draw_order,
        }
    }

    pub fn from_map(map: &MapFile) -> Self {
        Self::from_physics(&map.physics)
    }
}
