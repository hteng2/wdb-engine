//! Narrowphase manifold types.
//!
//! Geometry and manifold generation are ported from the reference Box2D
//! behavior; these public V2 types define the phase boundary.

use crate::game::v2::physics::V2;
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifoldKind {
    Circles,
    FaceA,
    FaceB,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ManifoldPoint {
    pub local_point: V2,
    pub normal_impulse: f64,
    pub tangent_impulse: f64,
    /// Packed `b2ContactID.key` (reference edge / incident edge / vertex / flip).
    pub id: u32,
}

#[derive(Clone, Debug)]
pub struct Manifold {
    pub kind: ManifoldKind,
    pub local_normal: V2,
    pub local_point: V2,
    pub points: SmallVec<[ManifoldPoint; 2]>,
}

impl Default for Manifold {
    fn default() -> Self {
        Self {
            kind: ManifoldKind::Circles,
            local_normal: V2::default(),
            local_point: V2::default(),
            points: SmallVec::new(),
        }
    }
}
