//! Game modes, input/team helpers, and the legacy `Session` simulation used
//! for headless validation and as the live-match render mirror.
//!
//! Modes (bonk ids): `b` Classic, `bs` Simple, `sp` Grapple, `ar` Arrows,
//! `ard` Death Arrows, `v` VTOL, `f` Football.
//! Physics constants come from `builds/alpha2.readable.js` (GameState step and
//! PhysicsEngine step).

use super::avatar::Avatar;
use super::map::MapFile;
use super::physics::*;
use std::f64::consts::PI;

mod step;

#[cfg(test)]
mod grapple_tests;
#[cfg(test)]
mod tests;

pub const GRAPPLE_RANGE: f64 = 10.0;
const PLAYER_RADIUS: f64 = 1.0;
const BASE_DENSITY: f64 = 1.0 / PI;
pub const HEAVY_SCALE: f64 = 3.7; // mass multiplier extra at stamina 1000
const RESPAWN_TIME: f64 = 1.3;
const ARROW_LIFETIME: i32 = 150;

pub fn team_name(t: usize) -> &'static str {
    match t {
        0 => "RED",
        1 => "BLUE",
        2 => "GREEN",
        _ => "YELLOW",
    }
}

pub fn team_color(t: usize) -> u32 {
    match t {
        0 => 0xe5484d,
        1 => 0x4d8ee5,
        2 => 0x3fb950,
        _ => 0xe3b341,
    }
}

/// Reference `object.teamify(color, team)`: hue-shift a base color by team.
pub fn teamify_color(color: u32, ref_team: u32) -> u32 {
    match ref_team {
        2 => hueify_color(color, 4.0),
        3 => hueify_color(color, 207.0),
        4 => hueify_color(color, 122.0),
        5 => hueify_color(color, 54.0),
        _ => color,
    }
}

/// Reference `HSLToHex` + hex→HSL round trip used by `hueify`/`teamify`.
pub fn hueify_color(color: u32, hue: f64) -> u32 {
    let r = ((color >> 16) & 255) as f64 / 255.0;
    let g = ((color >> 8) & 255) as f64 / 255.0;
    let b = (color & 255) as f64 / 255.0;
    let mn = r.min(g).min(b);
    let mx = r.max(g).max(b);
    let d = mx - mn;
    let l = (mx + mn) / 2.0;
    let mut s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    s = (s * 100.0 * 10.0).round() / 10.0;
    let l = (l * 100.0 * 10.0).round() / 10.0;
    hsl_to_hex(hue, s, l)
}

fn hsl_to_hex(h: f64, s_pct: f64, l_pct: f64) -> u32 {
    let s = s_pct / 100.0;
    let l = l_pct / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if (0.0..60.0).contains(&h) {
        (c, x, 0.0)
    } else if (60.0..120.0).contains(&h) {
        (x, c, 0.0)
    } else if (120.0..180.0).contains(&h) {
        (0.0, c, x)
    } else if (180.0..240.0).contains(&h) {
        (0.0, x, c)
    } else if (240.0..300.0).contains(&h) {
        (x, 0.0, c)
    } else if (300.0..360.0).contains(&h) {
        (c, 0.0, x)
    } else {
        (0.0, 0.0, 0.0)
    };
    let rr = (((r1 + m) * 255.0).round() as i64).clamp(0, 255) as u32;
    let gg = (((g1 + m) * 255.0).round() as i64).clamp(0, 255) as u32;
    let bb = (((b1 + m) * 255.0).round() as i64).clamp(0, 255) as u32;
    (rr << 16) | (gg << 8) | bb
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Classic,
    Vtol,
    Grapple,
    Arrows,
    DeathArrows,
    Simple,
    Football,
}

impl GameMode {
    pub const ALL: [GameMode; 7] = [
        GameMode::Classic,
        GameMode::Vtol,
        GameMode::Grapple,
        GameMode::Arrows,
        GameMode::DeathArrows,
        GameMode::Simple,
        GameMode::Football,
    ];
    pub fn id(self) -> &'static str {
        match self {
            GameMode::Classic => "b",
            GameMode::Vtol => "v",
            GameMode::Grapple => "sp",
            GameMode::Arrows => "ar",
            GameMode::DeathArrows => "ard",
            GameMode::Simple => "bs",
            GameMode::Football => "f",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GameMode::Classic => "Classic",
            GameMode::Vtol => "VTOL",
            GameMode::Grapple => "Grapple",
            GameMode::Arrows => "Arrows",
            GameMode::DeathArrows => "Death Arrows",
            GameMode::Simple => "Simple",
            GameMode::Football => "Football",
        }
    }
    pub fn from_id(s: &str) -> GameMode {
        match s {
            "v" => GameMode::Vtol,
            "sp" => GameMode::Grapple,
            "ar" => GameMode::Arrows,
            "ard" => GameMode::DeathArrows,
            "bs" => GameMode::Simple,
            "f" => GameMode::Football,
            _ => GameMode::Classic,
        }
    }
    pub fn from_map_mo(mo: &str) -> GameMode {
        match mo {
            "sp" => GameMode::Grapple,
            "ar" => GameMode::Arrows,
            "ard" => GameMode::DeathArrows,
            "v" => GameMode::Vtol,
            "bs" => GameMode::Simple,
            "f" => GameMode::Football,
            _ => GameMode::Classic,
        }
    }
    pub fn next(self) -> GameMode {
        let i = GameMode::ALL.iter().position(|m| *m == self).unwrap_or(0);
        GameMode::ALL[(i + 1) % GameMode::ALL.len()]
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub rounds_to_win: u32,
    pub humans: u8,
    pub bots: u8,
    pub mode: GameMode,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            rounds_to_win: 5,
            humans: 2,
            bots: 2,
            mode: GameMode::Classic,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Controls {
    pub p1_move: V2,
    pub p1_heavy: bool,
    pub p1_action2: bool,
    pub p1_grapple: bool,
    pub p1_aim: V2,
    pub p2_move: V2,
    pub p2_heavy: bool,
    pub p2_action2: bool,
    pub p2_grapple: bool,
}

/// Per-player input for one simulation tick. Used by the online lockstep
/// layer and converted from local `Controls` for offline play.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub heavy: bool,
    pub action2: bool,
    pub aim: V2,
    pub has_aim: bool,
}

impl PlayerInput {
    /// Wire bitmask matching the reference GameState input encoding.
    pub fn to_bits(&self) -> u8 {
        let mut b = 0u8;
        if self.left {
            b |= 1;
        }
        if self.right {
            b |= 2;
        }
        if self.up {
            b |= 4;
        }
        if self.down {
            b |= 8;
        }
        if self.heavy {
            b |= 16;
        }
        if self.action2 {
            b |= 32;
        }
        b
    }

    pub fn from_bits(bits: u8, aim: V2, has_aim: bool) -> Self {
        Self {
            left: bits & 1 != 0,
            right: bits & 2 != 0,
            up: bits & 4 != 0,
            down: bits & 8 != 0,
            heavy: bits & 16 != 0,
            action2: bits & 32 != 0,
            aim,
            has_aim,
        }
    }

    pub fn from_move(mv: V2, heavy: bool, action2: bool, aim: Option<V2>) -> Self {
        Self {
            left: mv.x < -0.5,
            right: mv.x > 0.5,
            up: mv.y < -0.5,
            down: mv.y > 0.5,
            heavy,
            action2,
            aim: aim.unwrap_or_default(),
            has_aim: aim.is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    P1,
    P2,
    Bot,
    /// A remote human player driven by per-player online inputs.
    Online,
}

#[derive(Clone, Copy, Debug)]
pub struct SwingInfo {
    pub target: usize,
    pub local_b: V2,
    pub length: f64,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub body: usize,
    pub team: usize,
    pub name: String,
    pub slot: Slot,
    pub alive: bool,
    pub respawn: f64,
    pub heavy: bool,
    pub kick_cd: f64,
    pub kick_ready: bool,
    pub grapple: Option<usize>,
    /// Reference state `swing` (`{b,p,l}`): present while the disc is swinging.
    pub swing_info: Option<SwingInfo>,
    /// Swing attached during this frame (becomes the state swing next frame).
    pub pending_swing: Option<SwingInfo>,
    /// Whether the swing joint constrained the body during the current step.
    pub swing_active: bool,
    pub spawn: V2,
    pub spawn_vel: V2,
    pub stamina: f64,
    pub charge: f64,
    pub aim_deg: f64,
    /// VTOL thrust state (reference disc `vt`, 0 = idle, 1..6 thrust dirs).
    pub vt: i64,
    pub drawing: bool,
    /// Optional skin shown in-game (local account avatar / online peers).
    pub avatar: Option<Avatar>,
}

#[derive(Clone, Debug)]
pub struct ArrowProjectile {
    pub body: usize,
    /// Index into `Session::players` of the player that fired this arrow.
    pub owner: usize,
    pub life: i32,
    pub death: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug)]
pub struct GoalZones {
    pub axis: GoalAxis,
    pub min: f64,
    pub max: f64,
    pub depth: f64,
}

impl GoalZones {
    pub fn check(&self, p: V2) -> Option<usize> {
        match self.axis {
            GoalAxis::Horizontal => {
                if p.x <= self.min + self.depth {
                    Some(1)
                } else if p.x >= self.max - self.depth {
                    Some(0)
                } else {
                    None
                }
            }
            GoalAxis::Vertical => {
                if p.y <= self.min + self.depth {
                    Some(1)
                } else if p.y >= self.max - self.depth {
                    Some(0)
                } else {
                    None
                }
            }
        }
    }
    pub fn marker(&self, span_min: V2, span_max: V2) -> ((V2, V2), (V2, V2)) {
        match self.axis {
            GoalAxis::Horizontal => (
                (
                    V2::new(span_min.x, span_min.y),
                    V2::new(span_min.x + self.depth, span_max.y),
                ),
                (
                    V2::new(span_max.x - self.depth, span_min.y),
                    V2::new(span_max.x, span_max.y),
                ),
            ),
            GoalAxis::Vertical => (
                (
                    V2::new(span_min.x, span_min.y),
                    V2::new(span_max.x, span_min.y + self.depth),
                ),
                (
                    V2::new(span_min.x, span_max.y - self.depth),
                    V2::new(span_max.x, span_max.y),
                ),
            ),
        }
    }
}

/// Render-only projectile mirror (live-match state projectiles).
#[derive(Clone, Copy, Debug)]
pub struct ProjRender {
    pub pos: V2,
    pub angle: f64,
    pub color: u32,
    pub death: bool,
}

pub struct Session {
    pub world: World,
    pub players: Vec<Player>,
    pub arrows: Vec<ArrowProjectile>,
    pub projectiles: Vec<ProjRender>,
    pub ball: Option<usize>,
    pub ball_radius: f64,
    pub ball_home: V2,
    pub scores: [u32; 4],
    pub winner: Option<usize>,
    pub rounds_to_win: u32,
    /// Mapping from map body index to engine body index (for netcode state sync).
    pub map_body_map: Vec<usize>,
    /// Engine body indices in reference draw order (bottom-most first).
    pub draw_order: Vec<usize>,
    /// Map spawn points (position, team) used to place late-joining players.
    pub map_spawns: Vec<(V2, usize)>,
    pub map_name: String,
    pub map_author: String,
    pub map_mode: String,
    pub mode: GameMode,
    /// True for the reference football pitch (730x500 / 11).
    pub is_pitch: bool,
    pub map_fl: bool,
    pub bounds: (V2, V2),
    pub goal: GoalZones,
    pub time: f64,
    accumulator: f64,
    pub events: Vec<String>,
}

fn player_body(pos: V2, vel: V2, mode: GameMode) -> Body {
    let football = mode == GameMode::Football;
    let mut b = Body {
        kind: BodyKind::Dynamic,
        name: "Player".into(),
        pos,
        vel,
        angle: 0.0,
        fixed_rotation: mode != GameMode::Vtol,
        damping_lin: if football { 2.4 } else { 0.01 },
        damping_ang: 3.4,
        is_player: true,
        bullet: true,
        collide_players: true,
        group_mask: 0b1111,
        group: 0b0001,
        ..Body::default()
    };
    let density = if football {
        1.05 / (PI * PLAYER_RADIUS * PLAYER_RADIUS)
    } else {
        BASE_DENSITY
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r: PLAYER_RADIUS,
        }),
        color: 0xffffff,
        density,
        friction: if football { 0.0 } else { 0.001337 },
        restitution: if football { 0.4 } else { 0.95 },
        death: false,
        no_physics: false,
        no_grapple: false,
        collide_players: true,
        density_scaled: true,
        inner_grapple: false,
        cap_zone: false,
        cap_type: -1,
        cap_id: -1,
        vtolwing: false,
        cat_bits: if football { 2 } else { 0 },
        mask_bits: if football { 0xffff } else { 0 },
        filter_cat: 0,
        filter_mask: 0,
        static_aabb: None,
    });
    if mode == GameMode::Vtol {
        // Two foot boxes: SetAsOrientedBox(0.3, 0.2, (+-1, 0), 0)
        for sx in [-1.0f64, 1.0f64] {
            b.fixtures.push(Fixture {
                shape: std::sync::Arc::new(LocalShape::new_box(
                    V2::new(sx, 0.0),
                    V2::new(0.3, 0.2),
                    0.0,
                )),
                color: 0x8899aa,
                density: 0.2,
                friction: 0.2,
                restitution: 0.7,
                death: false,
                no_physics: false,
                no_grapple: true,
                collide_players: true,
                density_scaled: false,
                inner_grapple: false,
                cap_zone: false,
                cap_type: -1,
                cap_id: -1,
                vtolwing: false,
                cat_bits: 0,
                mask_bits: 0,
                filter_cat: 0,
                filter_mask: 0,
                static_aabb: None,
            });
        }
    }
    b
}

fn ball_body(pos: V2, football: bool) -> Body {
    if football {
        let r = 0.7f64;
        let mut b = Body {
            kind: BodyKind::Dynamic,
            name: "Ball".into(),
            pos,
            angle: 0.0,
            fixed_rotation: true,
            damping_lin: 0.6,
            bullet: true,
            collide_players: true,
            group_mask: 0b1111,
            group: 0b0010,
            ..Body::default()
        };
        b.fixtures.push(Fixture {
            shape: std::sync::Arc::new(LocalShape::Circle {
                c: V2::default(),
                r,
            }),
            color: 0xffffff,
            density: 0.6 / (PI * r * r),
            friction: 0.0,
            restitution: 0.4,
            death: false,
            no_physics: false,
            no_grapple: false,
            collide_players: true,
            density_scaled: true,
            inner_grapple: false,
            cap_zone: false,
            cap_type: -1,
            cap_id: -1,
            vtolwing: false,
            cat_bits: 4,
            mask_bits: 0xffff,
            filter_cat: 0,
            filter_mask: 0,
            static_aabb: None,
        });
        return b;
    }
    let r = 1.4f64;
    let mass = 0.5f64;
    let mut b = Body {
        kind: BodyKind::Dynamic,
        name: "Ball".into(),
        pos,
        angle: 0.0,
        damping_lin: 0.08,
        damping_ang: 0.25,
        bullet: true,
        collide_players: true,
        group_mask: 0b1111,
        group: 0b0001,
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::Circle {
            c: V2::default(),
            r,
        }),
        color: 0xffffff,
        density: mass / (PI * r * r),
        friction: 0.2,
        restitution: 0.55,
        death: false,
        no_physics: false,
        no_grapple: false,
        collide_players: true,
        density_scaled: true,
        inner_grapple: false,
        cap_zone: false,
        cap_type: -1,
        cap_id: -1,
        vtolwing: false,
        cat_bits: 0,
        mask_bits: 0,
        filter_cat: 0,
        filter_mask: 0,
        static_aabb: None,
    });
    b
}

fn arrow_body(pos: V2, angle: f64, vel: V2) -> Body {
    let mut b = Body {
        kind: BodyKind::Dynamic,
        name: std::sync::Arc::from("Arrow"),
        pos,
        angle,
        vel,
        ang_vel: 0.0,
        damping_lin: 0.0,
        damping_ang: 0.0,
        fixed_rotation: false,
        bullet: true,
        collide_players: true,
        group_mask: 0b1111,
        group: 0b0001,
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::new_box(V2::default(), V2::new(0.5, 0.25), 0.0)),
        color: 0xffd34d,
        density: 2.5,
        friction: 0.5,
        restitution: 0.5,
        death: false,
        no_physics: false,
        no_grapple: true,
        collide_players: true,
        density_scaled: true,
        inner_grapple: false,
        cap_zone: false,
        cap_type: -1,
        cap_id: -1,
        vtolwing: false,
        cat_bits: 0,
        mask_bits: 0,
        filter_cat: 0,
        filter_mask: 0,
        static_aabb: None,
    });
    b
}

fn static_box(world: &mut World, center: V2, half: V2, color: u32) -> usize {
    let mut b = Body {
        kind: BodyKind::Static,
        name: "Wall".into(),
        pos: center,
        ..Body::default()
    };
    b.fixtures.push(Fixture {
        shape: std::sync::Arc::new(LocalShape::new_box(V2::default(), half, 0.0)),
        color,
        friction: 0.2,
        restitution: 0.65,
        ..Fixture::default()
    });
    world.add_body(b)
}

fn make_goals(bounds: (V2, V2)) -> GoalZones {
    let (min, max) = bounds;
    let sx = max.x - min.x;
    let sy = max.y - min.y;
    if sx >= sy {
        let depth = (sx * 0.06).max(1.5).min(sx * 0.25);
        GoalZones {
            axis: GoalAxis::Horizontal,
            min: min.x,
            max: max.x,
            depth,
        }
    } else {
        let depth = (sy * 0.06).max(1.5).min(sy * 0.25);
        GoalZones {
            axis: GoalAxis::Vertical,
            min: min.y,
            max: max.y,
            depth,
        }
    }
}

impl Session {
    /// Reference football pitch (`PhysicsEngine` arena): 730x500 canvas at
    /// `ppm = 11`, border 5, inner margins 25/70, goal height 13.
    pub fn football_pitch_roster(settings: &Settings, roster: Option<&[String]>) -> Self {
        let ppm = 11.0f64;
        let mut world = World::new();
        world.gravity = V2::default();
        let border = 5.0f64;
        let inner_x = 25.0f64;
        let inner_y = 70.0f64;
        let gh = 13.0f64;
        let w = (730.0 - border * 2.0 - inner_x * 2.0) / ppm;
        let h = (500.0 - border * 2.0 - inner_y * 2.0) / ppm;
        let t = border / ppm;
        let r = 8.0 / ppm;
        let hw = w / 2.0;
        let hh = h / 2.0;
        let mk_fx = |shape: LocalShape, rest: f64, mask: u32, color: u32| Fixture {
            shape: std::sync::Arc::new(shape),
            color,
            density: 0.0,
            friction: 0.0,
            restitution: rest,
            cat_bits: 1,
            mask_bits: mask,
            filter_cat: 0,
            filter_mask: 0,
            ..Fixture::default()
        };
        let polys: [Vec<V2>; 6] = [
            vec![
                V2::new(hw + t, -hh),
                V2::new(-hw - t, -hh),
                V2::new(-hw - t, -hh - t),
                V2::new(hw + t, -hh - t),
            ],
            vec![
                V2::new(hw + t, hh + t),
                V2::new(-hw - t, hh + t),
                V2::new(-hw - t, hh),
                V2::new(hw + t, hh),
            ],
            vec![
                V2::new(-hw, -gh / 2.0),
                V2::new(-hw - t, -gh / 2.0),
                V2::new(-hw - t, -hh),
                V2::new(-hw, -hh),
            ],
            vec![
                V2::new(hw, -hh),
                V2::new(hw + t, -hh),
                V2::new(hw + t, -gh / 2.0),
                V2::new(hw, -gh / 2.0),
            ],
            vec![
                V2::new(-hw, hh),
                V2::new(-hw - t, hh),
                V2::new(-hw - t, gh / 2.0),
                V2::new(-hw, gh / 2.0),
            ],
            vec![
                V2::new(hw, gh / 2.0),
                V2::new(hw + t, gh / 2.0),
                V2::new(hw + t, hh),
                V2::new(hw, hh),
            ],
        ];
        let mut arena = Body {
            kind: BodyKind::Static,
            name: "Pitch".into(),
            pos: V2::new(365.0 / ppm, 250.0 / ppm),
            ..Body::default()
        };
        for pts in polys {
            arena
                .fixtures
                .push(mk_fx(LocalShape::new_poly(pts), 0.8, 4, 0x5a7f64));
        }
        for c in [
            V2::new(-hw, -gh / 2.0),
            V2::new(hw, -gh / 2.0),
            V2::new(-hw, gh / 2.0),
            V2::new(hw, gh / 2.0),
        ] {
            arena
                .fixtures
                .push(mk_fx(LocalShape::Circle { c, r }, 0.9, 6, 0x5a7f64));
        }
        world.add_body(arena);
        let ball_home = V2::new(365.0 / ppm, 250.0 / ppm);
        let ball = world.add_body(ball_body(ball_home, true));
        let bounds = (V2::new(0.0, 0.0), V2::new(730.0 / ppm, 500.0 / ppm));
        // Reference spawn order: red (ref team 2) right, blue (ref team 3) left.
        let mut spawns: Vec<(V2, usize)> = Vec::new();
        for internal in 0..2usize {
            let ref_team = if internal == 0 { 2 } else { 3 };
            for count in 0..4usize {
                let x_px = 365.0 + if ref_team == 3 { -250.0 } else { 250.0 };
                let mut y_off = ((count as f64 / 2.0).ceil()) * 80.0;
                if ref_team == 2 {
                    if count % 2 == 0 {
                        y_off = -y_off;
                    }
                } else if count % 2 == 1 {
                    y_off = -y_off;
                }
                let y_px = 250.0 + y_off;
                spawns.push((V2::new(x_px / ppm, y_px / ppm), internal));
            }
        }
        let world_body_count = world.bodies.len();
        let mut s = Self {
            world,
            players: Vec::new(),
            arrows: Vec::new(),
            projectiles: Vec::new(),
            ball: Some(ball),
            ball_radius: 0.7,
            ball_home,
            scores: [0; 4],
            winner: None,
            rounds_to_win: settings.rounds_to_win.min(999),
            map_body_map: Vec::new(),
            draw_order: (0..world_body_count).collect(),
            map_spawns: spawns.clone(),
            map_name: "Football".into(),
            map_author: String::new(),
            map_mode: "f".into(),
            mode: GameMode::Football,
            is_pitch: true,
            map_fl: false,
            bounds,
            goal: make_goals(bounds),
            time: 0.0,
            accumulator: 0.0,
            events: Vec::new(),
        };
        s.spawn_players_roster(&spawns, settings, roster);
        s
    }

    fn arena_common_roster(settings: &Settings, football: bool, roster: Option<&[String]>) -> Self {
        let mut world = World::new();
        world.gravity = if football {
            V2::new(0.0, 0.0)
        } else {
            V2::new(0.0, 20.0)
        };
        let wall = 0x2c2f36;
        let half_w: f64 = 20.0;
        let half_h: f64 = 10.0;
        let goal_h: f64 = 3.0;
        static_box(
            &mut world,
            V2::new(0.0, -half_h - 0.5),
            V2::new(half_w + 1.0, 0.5),
            wall,
        );
        static_box(
            &mut world,
            V2::new(0.0, half_h + 0.5),
            V2::new(half_w + 1.0, 0.5),
            wall,
        );
        static_box(
            &mut world,
            V2::new(-half_w - 0.5, -6.75),
            V2::new(0.5, 3.75),
            wall,
        );
        static_box(
            &mut world,
            V2::new(-half_w - 0.5, 6.75),
            V2::new(0.5, 3.75),
            wall,
        );
        static_box(
            &mut world,
            V2::new(-half_w - 2.5, 0.0),
            V2::new(0.5, goal_h),
            wall,
        );
        static_box(
            &mut world,
            V2::new(half_w + 0.5, -6.75),
            V2::new(0.5, 3.75),
            wall,
        );
        static_box(
            &mut world,
            V2::new(half_w + 0.5, 6.75),
            V2::new(0.5, 3.75),
            wall,
        );
        static_box(
            &mut world,
            V2::new(half_w + 2.5, 0.0),
            V2::new(0.5, goal_h),
            wall,
        );
        let ball_home = V2::new(0.0, 0.0);
        let ball = world.add_body(ball_body(ball_home, football));
        let world_body_count = world.bodies.len();
        let bounds = (
            V2::new(-half_w - 3.0, -half_h - 1.0),
            V2::new(half_w + 3.0, half_h + 1.0),
        );
        let mut s = Self {
            world,
            players: Vec::new(),
            arrows: Vec::new(),
            projectiles: Vec::new(),
            ball: Some(ball),
            ball_radius: if football { 0.7 } else { 1.4 },
            ball_home,
            scores: [0; 4],
            winner: None,
            rounds_to_win: settings.rounds_to_win.min(999),
            map_body_map: Vec::new(),
            draw_order: (0..world_body_count).collect(),
            map_spawns: Vec::new(),
            map_name: if football {
                "football pitch".into()
            } else {
                "bonk arena".into()
            },
            map_author: "built-in".into(),
            map_mode: settings.mode.id().to_string(),
            mode: settings.mode,
            is_pitch: false,
            map_fl: false,
            bounds,
            goal: make_goals(bounds),
            time: 0.0,
            accumulator: 0.0,
            events: Vec::new(),
        };
        let spawns = [
            (V2::new(-10.0, 0.0), 0usize),
            (V2::new(10.0, 0.0), 1usize),
            (V2::new(-10.0, -5.0), 0usize),
            (V2::new(10.0, 5.0), 1usize),
        ];
        s.map_spawns = spawns.to_vec();
        s.spawn_players_roster(&spawns, settings, roster);
        s
    }

    /// Built-in arena with the selected mode's physics.
    pub fn arena(settings: &Settings) -> Self {
        Self::arena_common_roster(settings, settings.mode == GameMode::Football, None)
    }

    /// Built-in arena with an explicit online roster (all slots `Slot::Online`).
    pub fn arena_roster(settings: &Settings, roster: &[String]) -> Self {
        Self::arena_common_roster(settings, settings.mode == GameMode::Football, Some(roster))
    }

    pub fn from_map(map: &MapFile, settings: &Settings) -> Self {
        Self::from_map_roster(map, settings, None)
    }

    /// Load a map with an explicit online roster (all slots `Slot::Online`).
    pub fn from_map_roster(map: &MapFile, settings: &Settings, roster: Option<&[String]>) -> Self {
        if settings.mode == GameMode::Football {
            return Self::football_pitch_roster(settings, roster);
        }
        let mp = build_physics(map);
        let world = mp.world;
        let map_body_map = mp.body_map.clone();
        let draw_order = super::physics::body_draw_order(map, &map_body_map);
        let ppm = if (2.0..=300.0).contains(&map.physics.ppm) {
            map.physics.ppm as f64
        } else {
            15.0
        };
        let inv_ppm = 1.0 / ppm;

        let mut spawn_list: Vec<(V2, usize)> = Vec::new();
        let mut sorted: Vec<&super::map::Spawn> = map.spawns.iter().collect();
        sorted.sort_by(|a, b| {
            b.priority
                .partial_cmp(&a.priority)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for sp in &sorted {
            let p = V2::new(
                (sp.x as f64 + 365.0) * inv_ppm,
                (sp.y as f64 + 250.0) * inv_ppm,
            );
            let teams: Vec<usize> = if sp.ffa == Some(true) {
                vec![0, 1]
            } else {
                let mut v = Vec::new();
                if sp.red == Some(true) {
                    v.push(0);
                }
                if sp.blue == Some(true) {
                    v.push(1);
                }
                if sp.green == Some(true) {
                    v.push(2);
                }
                if sp.yellow == Some(true) {
                    v.push(3);
                }
                v
            };
            for t in teams {
                spawn_list.push((p, t));
            }
        }

        let spawn_pts: Vec<V2> = spawn_list.iter().map(|(p, _)| *p).collect();
        // The reference client always shows the 730x500 map canvas, shifted
        // by (+365, +250) and divided by ppm. Do not derive the camera from
        // arbitrary dynamic bodies (some maps place spinners far off-canvas).
        let _ = &spawn_pts;
        let bounds = (V2::new(0.0, 0.0), V2::new(730.0 / ppm, 500.0 / ppm));
        let center = (bounds.0 + bounds.1) * 0.5;
        let home = center;
        let ball: Option<usize> = None;
        let ball_radius = 1.4;

        let mut session = Self {
            world,
            players: Vec::new(),
            arrows: Vec::new(),
            projectiles: Vec::new(),
            ball,
            ball_radius,
            ball_home: home,
            scores: [0; 4],
            winner: None,
            rounds_to_win: settings.rounds_to_win.min(999),
            map_body_map,
            draw_order,
            map_spawns: Vec::new(),
            map_name: map.meta.name.clone(),
            map_author: map.meta.author.clone(),
            map_mode: map.meta.mode.clone(),
            mode: settings.mode,
            is_pitch: false,
            map_fl: map.settings.disc_force_boost,
            bounds,
            goal: make_goals(bounds),
            time: 0.0,
            accumulator: 0.0,
            events: Vec::new(),
        };

        session.map_spawns = spawn_list.clone();
        let mut spawns = spawn_list;
        let span_x = bounds.1.x - bounds.0.x;
        let span_y = bounds.1.y - bounds.0.y;
        let red_fallback = if span_x >= span_y {
            V2::new(bounds.0.x + span_x * 0.25, center.y)
        } else {
            V2::new(center.x, bounds.1.y - span_y * 0.25)
        };
        let blue_fallback = if span_x >= span_y {
            V2::new(bounds.1.x - span_x * 0.25, center.y)
        } else {
            V2::new(center.x, bounds.0.y + span_y * 0.25)
        };
        for team in 0..4usize {
            if !spawns.iter().any(|(_, t)| *t == team) {
                let p = if team == 0 {
                    red_fallback
                } else if team == 1 {
                    blue_fallback
                } else {
                    center
                };
                spawns.push((p, team));
            }
        }
        session.spawn_players_roster(&spawns, settings, roster);
        session
    }

    fn spawn_players_roster(
        &mut self,
        spawns: &[(V2, usize)],
        settings: &Settings,
        roster: Option<&[String]>,
    ) {
        let entries: Vec<(Slot, String)> = match roster {
            Some(names) => names
                .iter()
                .take(8)
                .cloned()
                .map(|name| (Slot::Online, name))
                .collect(),
            None => {
                let humans = settings.humans.clamp(1, 2) as usize;
                let bots = settings.bots.min((4 - humans) as u8) as usize;
                (0..humans + bots)
                    .map(|i| match i {
                        0 => (Slot::P1, "P1".to_string()),
                        1 if humans >= 2 => (Slot::P2, "P2".to_string()),
                        _ => (Slot::Bot, format!("BOT{}", i + 1)),
                    })
                    .collect()
            }
        };
        let total = entries.len();
        let mut taken = vec![false; spawns.len()];
        let mut team_counts = [0usize; 2];
        let stamina0 = match self.mode {
            GameMode::Arrows => 750.0,
            GameMode::DeathArrows => 500.0,
            _ => 1000.0,
        };

        for i in 0..total {
            let (slot, name) = entries[i].clone();
            let team = i % 2;
            let (spawn, svel) = spawns
                .iter()
                .enumerate()
                .find(|(idx, (_, t))| *t == team && !taken[*idx])
                .or_else(|| spawns.iter().enumerate().find(|(idx, _)| !taken[*idx]))
                .map(|(idx, (p, _))| {
                    taken[idx] = true;
                    (*p, V2::default())
                })
                .unwrap_or_else(|| {
                    (
                        V2::new(
                            if team == 0 { -4.0 } else { 4.0 } * (team_counts[team] as f64 + 1.0),
                            0.0,
                        ),
                        V2::default(),
                    )
                });
            team_counts[team] += 1;
            let body = self.world.add_body(player_body(spawn, svel, self.mode));
            self.players.push(Player {
                body,
                team,
                name,
                slot,
                alive: true,
                respawn: 0.0,
                heavy: false,
                kick_cd: 0.0,
                kick_ready: true,
                grapple: None,
                swing_info: None,
                pending_swing: None,
                swing_active: false,
                spawn,
                spawn_vel: svel,
                stamina: stamina0,
                charge: 0.0,
                aim_deg: 270.0,
                vt: 0,
                drawing: false,
                avatar: None,
            });
        }
    }

    /// Add a player mid-match (netcode join-in-progress). Picks a free spawn
    /// matching the team when possible. Returns the session player index.
    pub fn add_net_player(&mut self, name: String, team: usize, avatar: Option<Avatar>) -> usize {
        let used: Vec<V2> = self
            .players
            .iter()
            .filter(|p| p.alive)
            .map(|p| p.spawn)
            .collect();
        let spawn = self
            .map_spawns
            .iter()
            .find(|(p, t)| *t == team && !used.iter().any(|u| (*u - *p).len() < 0.01))
            .or_else(|| {
                self.map_spawns
                    .iter()
                    .find(|(p, _)| !used.iter().any(|u| (*u - *p).len() < 0.01))
            })
            .map(|(p, _)| *p)
            .unwrap_or_else(|| V2::new(if team % 2 == 0 { -4.0 } else { 4.0 }, 0.0));
        let stamina0 = match self.mode {
            GameMode::Arrows => 750.0,
            GameMode::DeathArrows => 500.0,
            _ => 1000.0,
        };
        let body = self
            .world
            .add_body(player_body(spawn, V2::default(), self.mode));
        self.players.push(Player {
            body,
            team,
            name,
            slot: Slot::Online,
            alive: true,
            respawn: 0.0,
            heavy: false,
            kick_cd: 0.0,
            kick_ready: true,
            grapple: None,
            swing_info: None,
            pending_swing: None,
            swing_active: false,
            spawn,
            spawn_vel: V2::default(),
            stamina: stamina0,
            charge: 0.0,
            aim_deg: 270.0,
            vt: 0,
            drawing: false,
            avatar,
        });
        self.players.len() - 1
    }

    pub fn team_score(&self, team: usize) -> u32 {
        *self.scores.get(team).unwrap_or(&0)
    }

    pub fn reset_match(&mut self) {
        self.scores = [0; 4];
        self.winner = None;
        self.time = 0.0;
        self.reset_round();
    }

    pub fn reset_round(&mut self) {
        for p in &mut self.players {
            let b = &mut self.world.bodies[p.body];
            b.set_transform(p.spawn, 0.0);
            b.vel = p.spawn_vel;
            b.ang_vel = 0.0;
            b.enabled = true;
            b.force = V2::default();
            b.torque = 0.0;
            self.world.set_density_scale(p.body, 1.0);
            p.alive = true;
            p.heavy = false;
            p.respawn = 0.0;
            p.kick_cd = 0.0;
            p.kick_ready = true;
            p.grapple = None;
            p.swing_info = None;
            p.pending_swing = None;
            p.swing_active = false;
            p.stamina = match self.mode {
                GameMode::Arrows => 750.0,
                GameMode::DeathArrows => 500.0,
                _ => 1000.0,
            };
            p.charge = 0.0;
            p.aim_deg = 270.0;
            p.vt = 0;
            p.drawing = false;
        }
        let mut jidx = self.world.distance_joints.len();
        while jidx > 0 {
            jidx -= 1;
            if self.world.distance_joints[jidx].is_grapple {
                self.world.remove_distance_joint(jidx);
            }
        }
        for p in &mut self.players {
            p.grapple = None;
            p.swing_info = None;
            p.pending_swing = None;
            p.swing_active = false;
        }
        for a in &mut self.arrows {
            if let Some(b) = self.world.bodies.get_mut(a.body) {
                b.enabled = false;
            }
        }
        self.arrows.clear();
        if let Some(bi) = self.ball {
            let b = &mut self.world.bodies[bi];
            b.set_transform(self.ball_home, 0.0);
            b.vel = V2::default();
            b.set_angle(0.0);
            b.ang_vel = 0.0;
            b.enabled = true;
        }
    }

    pub fn update(&mut self, real_dt: f64, controls: &Controls) {
        self.accumulator += real_dt.clamp(0.0, 0.1);
        let mut steps = 0;
        while self.accumulator >= TICK_DT && steps < 4 {
            self.step(TICK_DT, controls);
            self.accumulator -= TICK_DT;
            steps += 1;
        }
        if steps == 4 {
            self.accumulator = 0.0;
        }
    }

    pub fn step(&mut self, dt: f64, controls: &Controls) {
        let inputs: Vec<PlayerInput> = self
            .players
            .iter()
            .map(|p| match p.slot {
                Slot::P1 => PlayerInput::from_move(
                    controls.p1_move,
                    controls.p1_heavy,
                    controls.p1_action2,
                    Some(controls.p1_aim),
                ),
                Slot::P2 => PlayerInput::from_move(
                    controls.p2_move,
                    controls.p2_heavy,
                    controls.p2_action2,
                    None,
                ),
                Slot::Bot | Slot::Online => PlayerInput::default(),
            })
            .collect();
        self.step_inputs(dt, &inputs);
    }
}
