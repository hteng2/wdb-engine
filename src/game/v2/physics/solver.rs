//! Solver configuration matching the reference constants.

/// Reference `b2_velocityIterations` / `b2_positionIterations` for `pq = 1`.
pub const VELOCITY_ITERATIONS: usize = 2;
pub const POSITION_ITERATIONS: usize = 6;
/// High-quality solver (`pq = 2`).
pub const HIGH_QUALITY_VELOCITY_ITERATIONS: usize = 15;
pub const HIGH_QUALITY_POSITION_ITERATIONS: usize = 15;

pub const LINEAR_SLOP: f64 = 0.005;
pub const ANGULAR_SLOP: f64 = 2.0 / 180.0 * std::f64::consts::PI;
pub const MAX_ANGULAR_CORRECTION: f64 = 8.0 / 180.0 * std::f64::consts::PI;
pub const POLY_RADIUS: f64 = LINEAR_SLOP;
pub const PENETRATION_PERCENT: f64 = 0.2;
pub const MAX_LINEAR_CORRECTION: f64 = 0.2;
pub const RESTITUTION_THRESHOLD: f64 = 0.0001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolverConfig {
    pub velocity_iterations: usize,
    pub position_iterations: usize,
}

impl SolverConfig {
    pub fn from_physics_quality(quality: i64) -> Self {
        if quality == 2 {
            Self {
                velocity_iterations: HIGH_QUALITY_VELOCITY_ITERATIONS,
                position_iterations: HIGH_QUALITY_POSITION_ITERATIONS,
            }
        } else {
            Self {
                velocity_iterations: VELOCITY_ITERATIONS,
                position_iterations: POSITION_ITERATIONS,
            }
        }
    }
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            velocity_iterations: VELOCITY_ITERATIONS,
            position_iterations: POSITION_ITERATIONS,
        }
    }
}
