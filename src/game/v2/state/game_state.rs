//! Typed gameplay state owned by V2.
//!
//! This mirrors the reference `GameState` semantics while keeping the wire
//! conversion explicitly at the boundary. State construction/order and JSON
//! formatting intentionally match the exact engine so differential tests can
//! compare canonical output after every tick.

use crate::game::simulation as exact;
use crate::game::v2::map::compiled::body_key_meta;
use crate::game::v2::map::{BodyKey, CompiledJoint, CompiledMap};
use crate::game::v2::physics::V2;
use crate::game::v2::wire::value::{get_f64_or, get_i64_trunc, get_truthy, pair_from_value};
use serde_json::{Map, Value};

/// A JSON number preserving the integer/float distinction used by serde_json
/// equality.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn from_json(v: &Value) -> Option<Self> {
        let Value::Number(n) = v else { return None };
        if let Some(i) = n.as_i64() {
            Some(Num::Int(i))
        } else if let Some(u) = n.as_u64() {
            Some(Num::Int(u as i64))
        } else {
            n.as_f64().map(Num::Float)
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    pub fn as_json_i64(self) -> Option<i64> {
        match self {
            Num::Int(i) => Some(i),
            Num::Float(_) => None,
        }
    }

    pub fn trunc_i64(self) -> i64 {
        self.as_f64() as i64
    }

    pub fn to_json(self) -> Value {
        match self {
            Num::Int(i) => Value::from(i),
            Num::Float(f) => Value::from(f),
        }
    }
}

impl From<exact::Num> for Num {
    fn from(value: exact::Num) -> Self {
        match value {
            exact::Num::Int(i) => Num::Int(i),
            exact::Num::Float(f) => Num::Float(f),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Bonk,
    Simple,
    Grapple,
    Arrows,
    DeathArrows,
    Vtol,
    Other,
}

impl Mode {
    pub fn from_str(s: &str) -> Self {
        match s {
            "b" => Mode::Bonk,
            "bs" => Mode::Simple,
            "sp" => Mode::Grapple,
            "ar" => Mode::Arrows,
            "ard" => Mode::DeathArrows,
            "v" => Mode::Vtol,
            _ => Mode::Other,
        }
    }

    pub fn is_bonk_or_vtol(self) -> bool {
        matches!(self, Mode::Bonk | Mode::Vtol)
    }

    pub fn is_arrows(self) -> bool {
        matches!(self, Mode::Arrows | Mode::DeathArrows)
    }
}

impl Default for Mode {
    fn default() -> Self {
        Mode::Other
    }
}

impl From<exact::Mode> for Mode {
    fn from(value: exact::Mode) -> Self {
        match value {
            exact::Mode::Bonk => Mode::Bonk,
            exact::Mode::Simple => Mode::Simple,
            exact::Mode::Grapple => Mode::Grapple,
            exact::Mode::Arrows => Mode::Arrows,
            exact::Mode::DeathArrows => Mode::DeathArrows,
            exact::Mode::Vtol => Mode::Vtol,
            exact::Mode::Other => Mode::Other,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SimSettings {
    pub mode: Mode,
    pub teams: bool,
    pub balance: Vec<f64>,
    pub gt: i64,
    pub maps_len: Option<usize>,
}

impl SimSettings {
    pub fn from_value(gs: &Value) -> Self {
        Self {
            mode: Mode::from_str(gs.get("mo").and_then(Value::as_str).unwrap_or("b")),
            teams: get_truthy(gs, "tea"),
            balance: gs
                .get("bal")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or_default(),
            gt: gs.get("gt").and_then(Value::as_i64).unwrap_or(0),
            maps_len: gs.get("maps").and_then(Value::as_array).map(|a| a.len()),
        }
    }
}

impl From<&exact::SimSettings> for SimSettings {
    fn from(value: &exact::SimSettings) -> Self {
        Self {
            mode: value.mode.into(),
            teams: value.teams,
            balance: value.balance.clone(),
            gt: value.gt,
            maps_len: value.maps_len,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AdminState {
    pub players_left: Vec<usize>,
    pub players_joined: Vec<(usize, i64)>,
    pub player_count: Option<i64>,
}

impl AdminState {
    pub fn from_value(admin: &Value) -> Self {
        Self {
            players_left: admin
                .get("playersLeft")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_u64)
                        .map(|x| x as usize)
                        .collect()
                })
                .unwrap_or_default(),
            players_joined: admin
                .get("playersJoined")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|p| (get_i64_trunc(p, "id") as usize, get_i64_trunc(p, "t")))
                        .collect()
                })
                .unwrap_or_default(),
            player_count: admin.get("pc").and_then(Value::as_i64),
        }
    }

    pub fn is_left(&self, id: usize) -> bool {
        self.players_left.contains(&id)
    }
}

impl From<&exact::AdminState> for AdminState {
    fn from(value: &exact::AdminState) -> Self {
        Self {
            players_left: value.players_left.clone(),
            players_joined: value.players_joined.clone(),
            player_count: value.player_count,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MapSettings {
    pub respawn: bool,
    pub no_collide: bool,
    pub physics_quality: i64,
    pub disc_force_boost: bool,
}

impl MapSettings {
    fn from_value(ms: &Value) -> Self {
        Self {
            respawn: get_truthy(ms, "re"),
            no_collide: get_truthy(ms, "nc"),
            physics_quality: get_i64_trunc(ms, "pq"),
            disc_force_boost: get_truthy(ms, "fl"),
        }
    }
}

impl From<exact::MapSettings> for MapSettings {
    fn from(value: exact::MapSettings) -> Self {
        Self {
            respawn: value.respawn,
            no_collide: value.no_collide,
            physics_quality: value.physics_quality,
            disc_force_boost: value.disc_force_boost,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SwingState {
    pub map_body: i64,
    pub local_anchor: [f64; 2],
    pub rope_length: f64,
}

impl From<&exact::SwingState> for SwingState {
    fn from(value: &exact::SwingState) -> Self {
        Self {
            map_body: value.map_body,
            local_anchor: value.local_anchor,
            rope_length: value.rope_length,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpawnTeamInfo {
    pub f: bool,
    pub r: bool,
    pub b: bool,
    pub gr: bool,
    pub ye: bool,
}

impl From<exact::SpawnTeamInfo> for SpawnTeamInfo {
    fn from(value: exact::SpawnTeamInfo) -> Self {
        Self {
            f: value.f,
            r: value.r,
            b: value.b,
            gr: value.gr,
            ye: value.ye,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiscState {
    pub x: f64,
    pub y: f64,
    pub xv: f64,
    pub yv: f64,
    pub a: f64,
    pub av: f64,
    pub stamina: f64,
    pub team: i64,
    pub a1: bool,
    pub a2: bool,
    pub ni: bool,
    pub sx: f64,
    pub sy: f64,
    pub sxv: f64,
    pub syv: f64,
    pub draw_strength: f64,
    pub aim_angle: f64,
    pub last_hit_id: i64,
    pub last_hit_timer: i64,
    pub vtol_state: i64,
    pub spawn_team_info_present: bool,
    pub spawn_team_info: Option<SpawnTeamInfo>,
    pub swing: Option<SwingState>,
    /// Transient output marker: write `a1a` as integer `0` (grapple cancel).
    pub stamina_int_zero: bool,
}

impl From<&exact::DiscState> for DiscState {
    fn from(value: &exact::DiscState) -> Self {
        Self {
            x: value.x,
            y: value.y,
            xv: value.xv,
            yv: value.yv,
            a: value.a,
            av: value.av,
            stamina: value.stamina,
            team: value.team,
            a1: value.a1,
            a2: value.a2,
            ni: value.ni,
            sx: value.sx,
            sy: value.sy,
            sxv: value.sxv,
            syv: value.syv,
            draw_strength: value.draw_strength,
            aim_angle: value.aim_angle,
            last_hit_id: value.last_hit_id,
            last_hit_timer: value.last_hit_timer,
            vtol_state: value.vtol_state,
            spawn_team_info_present: value.spawn_team_info_present,
            spawn_team_info: value.spawn_team_info.map(Into::into),
            swing: value.swing.as_ref().map(Into::into),
            stamina_int_zero: value.stamina_int_zero,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DiscDeath {
    pub i: i64,
    pub x: f64,
    pub y: f64,
    pub xv: f64,
    pub yv: f64,
    pub f: i64,
    pub m: i64,
}

impl From<&exact::DiscDeath> for DiscDeath {
    fn from(value: &exact::DiscDeath) -> Self {
        Self {
            i: value.i,
            x: value.x,
            y: value.y,
            xv: value.xv,
            yv: value.yv,
            f: value.f,
            m: value.m,
        }
    }
}

/// Cap zone state. Fields stay optional so missing keys can be defaulted at the
/// same point the reference does.
#[derive(Clone, Copy, Debug, Default)]
pub struct CapZoneState {
    pub ty: Option<Num>,
    pub p: Option<Num>,
    pub l: Option<Num>,
    pub i: Option<Num>,
    pub o: Option<Num>,
    pub ot: Option<Num>,
    pub f: Option<Num>,
}

impl CapZoneState {
    fn parse(v: &Value) -> Self {
        let field = |key: &str| v.get(key).and_then(Num::from_json);
        Self {
            ty: field("ty"),
            p: field("p"),
            l: field("l"),
            i: field("i"),
            o: field("o"),
            ot: field("ot"),
            f: field("f"),
        }
    }

    fn raw_vi(v: Option<Num>) -> i64 {
        v.map(Num::trunc_i64).unwrap_or(0)
    }

    pub fn raw_i(&self) -> i64 {
        Self::raw_vi(self.i)
    }

    pub fn raw_ty(&self) -> i64 {
        Self::raw_vi(self.ty)
    }

    pub fn apply_defaults(&mut self) {
        fn set(slot: &mut Option<Num>, default: f64) {
            if slot.is_none() {
                *slot = Some(Num::Float(default));
            }
        }
        set(&mut self.ty, 1.0);
        set(&mut self.p, 0.0);
        set(&mut self.l, 300.0);
        set(&mut self.i, -1.0);
        set(&mut self.o, -1.0);
        set(&mut self.ot, -1.0);
        set(&mut self.f, -1.0);
    }

    pub fn p_f64(&self) -> f64 {
        self.p.map(Num::as_f64).unwrap_or(0.0)
    }

    pub fn l_f64(&self) -> f64 {
        self.l.map(Num::as_f64).unwrap_or(0.0)
    }

    pub fn o_i64(&self) -> i64 {
        Self::raw_vi(self.o)
    }

    pub fn ot_i64(&self) -> i64 {
        Self::raw_vi(self.ot)
    }

    pub fn f_i64(&self) -> i64 {
        Self::raw_vi(self.f)
    }

    pub fn set_p_float(&mut self, v: f64) {
        self.p = Some(Num::Float(v));
    }

    pub fn set_o_int(&mut self, v: i64) {
        self.o = Some(Num::Int(v));
    }

    pub fn set_ot_int(&mut self, v: i64) {
        self.ot = Some(Num::Int(v));
    }

    pub fn set_f_int(&mut self, v: i64) {
        self.f = Some(Num::Int(v));
    }
}

impl From<exact::CapZoneState> for CapZoneState {
    fn from(value: exact::CapZoneState) -> Self {
        let convert = |v: Option<exact::Num>| v.map(Into::into);
        Self {
            ty: convert(value.ty),
            p: convert(value.p),
            l: convert(value.l),
            i: convert(value.i),
            o: convert(value.o),
            ot: convert(value.ot),
            f: convert(value.f),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProjectileState {
    pub x: f64,
    pub y: f64,
    pub a: f64,
    pub av: f64,
    pub xv: f64,
    pub yv: f64,
    pub fte: i64,
    pub did: i64,
    pub team: i64,
    /// `None` means `"arrow"`; other type strings are preserved.
    pub type_other: Option<String>,
    /// Transient output marker: newly spawned arrows serialize `av` as integer 0.
    pub av_int_zero: bool,
}

impl From<&exact::ProjectileState> for ProjectileState {
    fn from(value: &exact::ProjectileState) -> Self {
        Self {
            x: value.x,
            y: value.y,
            a: value.a,
            av: value.av,
            xv: value.xv,
            yv: value.yv,
            fte: value.fte,
            did: value.did,
            team: value.team,
            type_other: value.type_other.clone(),
            av_int_zero: value.av_int_zero,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerState {
    pub id: i64,
    pub team: i64,
}

impl From<exact::PlayerState> for PlayerState {
    fn from(value: exact::PlayerState) -> Self {
        Self {
            id: value.id,
            team: value.team,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BodyState {
    pub p: V2,
    pub a: f64,
    pub lv: V2,
    pub av: f64,
}

impl From<exact::BodyState> for BodyState {
    fn from(value: exact::BodyState) -> Self {
        Self {
            p: V2::new(value.p.x, value.p.y),
            a: value.a,
            lv: V2::new(value.lv.x, value.lv.y),
            av: value.av,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JointState {
    pub pms: f64,
    pub ms: f64,
    pub cs: i64,
    pub break_force: f64,
}

impl From<exact::JointState> for JointState {
    fn from(value: exact::JointState) -> Self {
        Self {
            pms: value.pms,
            ms: value.ms,
            cs: value.cs,
            break_force: value.break_force,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PhysicsState {
    pub bodies: Vec<Option<BodyState>>,
    pub joints: Vec<Option<JointState>>,
    pub ppm: f64,
    pub fixtures_len: usize,
}

impl Default for PhysicsState {
    fn default() -> Self {
        Self {
            bodies: Vec::new(),
            joints: Vec::new(),
            ppm: 15.0,
            fixtures_len: 0,
        }
    }
}

impl PhysicsState {
    pub fn from_value(physics_val: &Value) -> Self {
        let empty = Value::Null;
        let bodies = physics_val
            .get("bodies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|b| {
                        if !b.is_object() {
                            return None;
                        }
                        Some(BodyState {
                            p: pair_from_value(b.get("p"), V2::default()),
                            a: get_f64_or(b, "a"),
                            lv: pair_from_value(b.get("lv"), V2::default()),
                            av: get_f64_or(b, "av"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let joints = physics_val
            .get("joints")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|j| {
                        if !j.is_object() {
                            return None;
                        }
                        let def = j.get("d").unwrap_or(&empty);
                        Some(JointState {
                            pms: get_f64_or(j, "pms"),
                            ms: get_f64_or(def, "ms"),
                            cs: get_i64_trunc(j, "cs"),
                            break_force: get_f64_or(def, "bf"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ppm = physics_val
            .get("ppm")
            .and_then(Value::as_f64)
            .unwrap_or(15.0);
        let fixtures_len = physics_val
            .get("fixtures")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        Self {
            bodies,
            joints,
            ppm,
            fixtures_len,
        }
    }
}

impl From<&exact::PhysicsState> for PhysicsState {
    fn from(value: &exact::PhysicsState) -> Self {
        Self {
            bodies: value
                .bodies
                .iter()
                .map(|body| body.map(Into::into))
                .collect(),
            joints: value
                .joints
                .iter()
                .map(|joint| joint.map(Into::into))
                .collect(),
            ppm: value.ppm,
            fixtures_len: value.fixtures_len,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct V2State {
    pub ms_present: bool,
    pub ms: MapSettings,
    pub shk: V2,
    pub rl: i64,
    pub seed_present: bool,
    pub seed: i64,
    pub ftu: i64,
    pub fte: i64,
    pub lscr: i64,
    pub rc_present: bool,
    pub rc: Option<Num>,
    pub dont_interpolate: bool,
    pub discs: Vec<Option<DiscState>>,
    pub disc_deaths: Vec<DiscDeath>,
    pub cap_zones: Vec<Option<CapZoneState>>,
    pub projectiles: Vec<Option<ProjectileState>>,
    pub players: Vec<Option<PlayerState>>,
    pub scores: Vec<Option<Num>>,
    pub physics: PhysicsState,
}

#[derive(Clone, Debug, Default)]
pub struct RoundReset {
    pub players: Vec<Option<PlayerState>>,
    pub scores: Vec<Option<Num>>,
    pub lscr: i64,
    pub rc_present: bool,
    pub rc_new: Option<Num>,
    pub seed: i64,
    pub safe_ids: Option<Vec<usize>>,
}

pub enum StepOutcome {
    Done,
    Reset(RoundReset),
}

impl V2State {
    pub fn from_value(state: &Value) -> Self {
        let empty = Value::Null;
        let physics_val = state.get("physics").unwrap_or(&empty);
        let physics = PhysicsState::from_value(physics_val);
        Self::from_value_with_physics(state, physics)
    }

    /// Parse a state while supplying already-compiled physics state.
    pub fn from_value_with_physics(state: &Value, physics: PhysicsState) -> Self {
        let empty = Value::Null;
        let ms_val = state.get("ms").unwrap_or(&empty);
        let ms_present = state.get("ms").is_some();
        let ms = MapSettings::from_value(ms_val);
        let shk_val = state.get("shk").unwrap_or(&empty);
        let shk = V2::new(get_f64_or(shk_val, "x"), get_f64_or(shk_val, "y"));

        let discs = state
            .get("discs")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|d| {
                        if !d.is_object() {
                            return None;
                        }
                        let swing = d.get("swing").and_then(|s| {
                            if !s.is_object() {
                                return None;
                            }
                            let p = s.get("p").and_then(Value::as_array);
                            Some(SwingState {
                                map_body: get_i64_trunc(s, "b"),
                                local_anchor: [
                                    p.and_then(|a| a.first())
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0),
                                    p.and_then(|a| a.get(1))
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0),
                                ],
                                rope_length: get_f64_or(s, "l"),
                            })
                        });
                        let spawn_team_info_present = d.get("spawnTeamInfo").is_some();
                        let spawn_team_info = d.get("spawnTeamInfo").and_then(|s| {
                            if !s.is_object() {
                                return None;
                            }
                            Some(SpawnTeamInfo {
                                f: get_truthy(s, "f"),
                                r: get_truthy(s, "r"),
                                b: get_truthy(s, "b"),
                                gr: get_truthy(s, "gr"),
                                ye: get_truthy(s, "ye"),
                            })
                        });
                        Some(DiscState {
                            x: get_f64_or(d, "x"),
                            y: get_f64_or(d, "y"),
                            xv: get_f64_or(d, "xv"),
                            yv: get_f64_or(d, "yv"),
                            a: get_f64_or(d, "a"),
                            av: get_f64_or(d, "av"),
                            stamina: get_f64_or(d, "a1a"),
                            team: get_i64_trunc(d, "team"),
                            a1: get_truthy(d, "a1"),
                            a2: get_truthy(d, "a2"),
                            ni: get_truthy(d, "ni"),
                            sx: get_f64_or(d, "sx"),
                            sy: get_f64_or(d, "sy"),
                            sxv: get_f64_or(d, "sxv"),
                            syv: get_f64_or(d, "syv"),
                            draw_strength: get_f64_or(d, "ds"),
                            aim_angle: get_f64_or(d, "da"),
                            last_hit_id: get_i64_trunc(d, "lhid"),
                            last_hit_timer: get_i64_trunc(d, "lht"),
                            vtol_state: get_i64_trunc(d, "vt"),
                            spawn_team_info_present,
                            spawn_team_info,
                            swing,
                            stamina_int_zero: false,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let disc_deaths = state
            .get("discDeaths")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|d| d.is_object())
                    .map(|d| DiscDeath {
                        i: get_i64_trunc(d, "i"),
                        x: get_f64_or(d, "x"),
                        y: get_f64_or(d, "y"),
                        xv: get_f64_or(d, "xv"),
                        yv: get_f64_or(d, "yv"),
                        f: get_i64_trunc(d, "f"),
                        m: get_i64_trunc(d, "m"),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let cap_zones = state
            .get("capZones")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|c| {
                        if c.is_object() {
                            Some(CapZoneState::parse(c))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let projectiles = state
            .get("projectiles")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|p| {
                        if !p.is_object() {
                            return None;
                        }
                        let type_other = p.get("type").and_then(Value::as_str).and_then(|t| {
                            if t == "arrow" {
                                None
                            } else {
                                Some(t.to_string())
                            }
                        });
                        Some(ProjectileState {
                            x: get_f64_or(p, "x"),
                            y: get_f64_or(p, "y"),
                            a: get_f64_or(p, "a"),
                            av: get_f64_or(p, "av"),
                            xv: get_f64_or(p, "xv"),
                            yv: get_f64_or(p, "yv"),
                            fte: get_i64_trunc(p, "fte"),
                            did: get_i64_trunc(p, "did"),
                            team: get_i64_trunc(p, "team"),
                            type_other,
                            av_int_zero: false,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let players = state
            .get("players")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|p| {
                        if !p.is_object() {
                            return None;
                        }
                        Some(PlayerState {
                            id: get_i64_trunc(p, "id"),
                            team: get_i64_trunc(p, "team"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let scores = state
            .get("scores")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(Num::from_json).collect())
            .unwrap_or_default();

        let rc_present = state.get("rc").is_some();
        let rc = state.get("rc").and_then(Num::from_json);

        Self {
            ms_present,
            ms,
            shk,
            rl: state.get("rl").and_then(Value::as_i64).unwrap_or(0),
            seed_present: state.get("seed").is_some(),
            seed: state.get("seed").and_then(Value::as_i64).unwrap_or(0),
            ftu: state.get("ftu").and_then(Value::as_i64).unwrap_or(-1),
            fte: state.get("fte").and_then(Value::as_i64).unwrap_or(-1),
            lscr: state.get("lscr").and_then(Value::as_i64).unwrap_or(-1),
            rc_present,
            rc,
            dont_interpolate: get_truthy(state, "dontInterpolate"),
            discs,
            disc_deaths,
            cap_zones,
            projectiles,
            players,
            scores,
            physics,
        }
    }

    /// Bridge conversion from the exact engine's typed state.
    pub fn from_canonical(value: &exact::SimState) -> Self {
        Self {
            ms_present: value.ms_present,
            ms: value.ms.into(),
            shk: V2::new(value.shk.x, value.shk.y),
            rl: value.rl,
            seed_present: value.seed_present,
            seed: value.seed,
            ftu: value.ftu,
            fte: value.fte,
            lscr: value.lscr,
            rc_present: value.rc_present,
            rc: value.rc.map(Into::into),
            dont_interpolate: value.dont_interpolate,
            discs: value
                .discs
                .iter()
                .map(|disc| disc.as_ref().map(Into::into))
                .collect(),
            disc_deaths: value.disc_deaths.iter().map(Into::into).collect(),
            cap_zones: value
                .cap_zones
                .iter()
                .map(|zone| zone.map(Into::into))
                .collect(),
            projectiles: value
                .projectiles
                .iter()
                .map(|p| p.as_ref().map(Into::into))
                .collect(),
            players: value.players.iter().map(|p| p.map(Into::into)).collect(),
            scores: value.scores.iter().map(|s| s.map(Into::into)).collect(),
            physics: (&value.physics).into(),
        }
    }

    /// Reset this state to `src` in place, preserving vector capacities.
    pub fn reset_from(&mut self, src: &V2State) {
        self.ms_present = src.ms_present;
        self.ms = src.ms;
        self.shk = src.shk;
        self.rl = src.rl;
        self.seed_present = src.seed_present;
        self.seed = src.seed;
        self.ftu = src.ftu;
        self.fte = src.fte;
        self.lscr = src.lscr;
        self.rc_present = src.rc_present;
        self.rc = src.rc;
        self.dont_interpolate = src.dont_interpolate;
        self.discs.clear();
        self.discs.extend_from_slice(&src.discs);
        self.disc_deaths.clear();
        self.disc_deaths.extend_from_slice(&src.disc_deaths);
        self.cap_zones.clear();
        self.cap_zones.extend_from_slice(&src.cap_zones);
        self.projectiles.clear();
        self.projectiles.extend_from_slice(&src.projectiles);
        self.players.clear();
        self.players.extend_from_slice(&src.players);
        self.scores.clear();
        self.scores.extend_from_slice(&src.scores);
        self.physics.bodies.clear();
        self.physics.bodies.extend_from_slice(&src.physics.bodies);
        self.physics.joints.clear();
        self.physics.joints.extend_from_slice(&src.physics.joints);
        self.physics.ppm = src.physics.ppm;
        self.physics.fixtures_len = src.physics.fixtures_len;
    }

    /// Convert the typed state to canonical JSON, reusing `template` for static
    /// map/body/settings fields and `compiled` for body/fixture/joint layout.
    pub fn to_value(&self, template: &Value, compiled: &CompiledMap) -> Value {
        let mut out = match template {
            Value::Object(m) => Value::Object(m.clone()),
            _ => Value::Object(Map::new()),
        };
        {
            let out_obj = out.as_object_mut().unwrap();
            if self.ms_present {
                if !out_obj.contains_key("ms") {
                    out_obj.insert("ms".to_string(), Value::Object(Map::new()));
                }
            } else {
                out_obj.insert("ms".to_string(), Value::Object(Map::new()));
            }
            let shk_val = out_obj
                .entry("shk".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(shk) = shk_val {
                shk.insert("x".to_string(), Value::from(self.shk.x));
                shk.insert("y".to_string(), Value::from(self.shk.y));
            } else {
                let mut m = Map::with_capacity(2);
                m.insert("x".to_string(), Value::from(self.shk.x));
                m.insert("y".to_string(), Value::from(self.shk.y));
                *shk_val = Value::Object(m);
            }
            out_obj.insert("capZones".to_string(), cap_zones_to_value(&self.cap_zones));
            out_obj.insert("rl".to_string(), Value::from(self.rl));
            out_obj.insert("sts".to_string(), Value::Null);
            out_obj.insert("ftu".to_string(), Value::from(self.ftu));
            out_obj.insert("fte".to_string(), Value::from(self.fte));
            out_obj.insert("lscr".to_string(), Value::from(self.lscr));
            out_obj.insert("scores".to_string(), scores_to_value(&self.scores));
            out_obj.insert("players".to_string(), players_to_value(&self.players));
            out_obj.insert(
                "projectiles".to_string(),
                projectiles_to_value(&self.projectiles),
            );
            out_obj.insert("discs".to_string(), discs_to_value(&self.discs));
            out_obj.insert(
                "discDeaths".to_string(),
                disc_deaths_to_value(&self.disc_deaths),
            );
            if self.seed_present {
                out_obj.insert("seed".to_string(), Value::from(self.seed));
            } else {
                out_obj.remove("seed");
            }
            if self.rc_present {
                out_obj.insert(
                    "rc".to_string(),
                    self.rc.map(Num::to_json).unwrap_or(Value::Null),
                );
            } else {
                out_obj.remove("rc");
            }

            match out_obj.get_mut("physics") {
                Some(Value::Object(physics)) => {
                    // Mirror the exact engine's per-step refresh of body key
                    // order from the template bodies array.
                    let template_bodies: Option<&Vec<Value>> =
                        physics.get("bodies").and_then(Value::as_array);
                    let refreshed_keys = template_bodies.and_then(|bodies| {
                        if bodies.len() != compiled.bodies().len() {
                            return None;
                        }
                        let mut keys = Vec::with_capacity(bodies.len());
                        for (i, body_val) in bodies.iter().enumerate() {
                            let cached = compiled.body(i);
                            let meta = cached.map(|cached| match body_val.as_object() {
                                Some(obj) => body_key_meta(obj),
                                None => (cached.key_order.clone(), cached.has_unknown_body_keys),
                            });
                            keys.push(meta);
                        }
                        Some(keys)
                    });
                    match physics.get_mut("bodies") {
                        Some(Value::Array(bodies)) => {
                            for (i, b) in bodies.iter_mut().enumerate() {
                                let bs = self.physics.bodies.get(i).and_then(|x| *x);
                                let cached_body = compiled.body(i);
                                match (bs, cached_body) {
                                    (Some(bs), Some(cached_body)) => {
                                        if !b.is_object() {
                                            *b = Value::Object(Map::new());
                                        }
                                        let (key_order, has_unknown_body_keys) = refreshed_keys
                                            .as_ref()
                                            .and_then(|keys| keys.get(i))
                                            .and_then(|meta| meta.clone())
                                            .unwrap_or_else(|| {
                                                (
                                                    cached_body.key_order.clone(),
                                                    cached_body.has_unknown_body_keys,
                                                )
                                            });
                                        if let Value::Object(m) = b {
                                            if !has_unknown_body_keys {
                                                for (value, key) in
                                                    m.values_mut().zip(key_order.iter())
                                                {
                                                    match key {
                                                        BodyKey::P => {
                                                            set_pair_value(value, bs.p.x, bs.p.y)
                                                        }
                                                        BodyKey::A => *value = Value::from(bs.a),
                                                        BodyKey::Av => *value = Value::from(bs.av),
                                                        BodyKey::Lv => {
                                                            set_pair_value(value, bs.lv.x, bs.lv.y)
                                                        }
                                                        BodyKey::Other => {}
                                                    }
                                                }
                                            } else {
                                                set_pair_in_map(m, "p", bs.p.x, bs.p.y);
                                                set_in_map(m, "a", Value::from(bs.a));
                                                set_in_map(m, "av", Value::from(bs.av));
                                                set_pair_in_map(m, "lv", bs.lv.x, bs.lv.y);
                                                m.retain(|key, _| {
                                                    matches!(
                                                        key.as_str(),
                                                        "p" | "a"
                                                            | "av"
                                                            | "lv"
                                                            | "cf"
                                                            | "fx"
                                                            | "fz"
                                                            | "s"
                                                    )
                                                });
                                            }
                                        }
                                    }
                                    _ => *b = Value::Null,
                                }
                            }
                        }
                        Some(_) => {}
                        None => {
                            physics.insert("bodies".to_string(), Value::Null);
                        }
                    }
                    let template_joints = physics
                        .get("joints")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let mut joints_out: Vec<Value> = Vec::with_capacity(template_joints.len());
                    for (i, template_joint) in template_joints.into_iter().enumerate() {
                        match self.physics.joints.get(i).and_then(|x| *x) {
                            Some(js) => {
                                let mut j = match template_joint {
                                    Value::Object(m) => Value::Object(m),
                                    _ => Value::Object(Map::new()),
                                };
                                if let Value::Object(m) = &mut j {
                                    match compiled.joint(i) {
                                        Some(CompiledJoint::Lpj { .. }) => {
                                            set_in_map(m, "pms", Value::from(js.pms));
                                        }
                                        Some(CompiledJoint::Prismatic { .. }) => {
                                            set_in_map(m, "cs", Value::from(js.cs));
                                            if let Some(Value::Object(d)) = m.get_mut("d") {
                                                set_in_map(d, "ms", Value::from(js.ms));
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                joints_out.push(j);
                            }
                            None => joints_out.push(Value::Null),
                        }
                    }
                    physics.insert("joints".to_string(), Value::Array(joints_out));
                    physics.insert("ss".to_string(), Value::Array(Vec::new()));
                }
                Some(_) => {}
                None => {
                    out_obj.insert("physics".to_string(), Value::Null);
                }
            }

            out_obj.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "ms" | "mm"
                        | "shk"
                        | "discs"
                        | "capZones"
                        | "seed"
                        | "rl"
                        | "sts"
                        | "ftu"
                        | "physics"
                        | "discDeaths"
                        | "fte"
                        | "scores"
                        | "lscr"
                        | "players"
                        | "projectiles"
                        | "rc"
                )
            });
            if self.dont_interpolate {
                out_obj.insert("dontInterpolate".to_string(), Value::from(true));
            } else {
                out_obj.remove("dontInterpolate");
            }
        }
        out
    }
}

fn set_in_map(map: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = map.get_mut(key) {
        *slot = value;
    } else {
        map.insert(key.to_string(), value);
    }
}

fn set_pair_value(value: &mut Value, x: f64, y: f64) {
    if let Value::Array(pair) = value {
        if pair.len() == 2 {
            pair[0] = Value::from(x);
            pair[1] = Value::from(y);
            return;
        }
    }
    *value = Value::Array(vec![Value::from(x), Value::from(y)]);
}

fn set_pair_in_map(map: &mut Map<String, Value>, key: &str, x: f64, y: f64) {
    if let Some(Value::Array(pair)) = map.get_mut(key) {
        if pair.len() == 2 {
            pair[0] = Value::from(x);
            pair[1] = Value::from(y);
            return;
        }
    }
    map.insert(
        key.to_string(),
        Value::Array(vec![Value::from(x), Value::from(y)]),
    );
}

pub fn scores_to_value(scores: &[Option<Num>]) -> Value {
    Value::Array(
        scores
            .iter()
            .map(|s| s.map(Num::to_json).unwrap_or(Value::Null))
            .collect(),
    )
}

pub fn players_to_value(players: &[Option<PlayerState>]) -> Value {
    Value::Array(
        players
            .iter()
            .map(|p| match p {
                Some(p) => {
                    let mut m = Map::with_capacity(2);
                    m.insert("id".to_string(), Value::from(p.id));
                    m.insert("team".to_string(), Value::from(p.team));
                    Value::Object(m)
                }
                None => Value::Null,
            })
            .collect(),
    )
}

fn disc_deaths_to_value(deaths: &[DiscDeath]) -> Value {
    Value::Array(
        deaths
            .iter()
            .map(|d| {
                let mut m = Map::with_capacity(7);
                m.insert("i".to_string(), Value::from(d.i));
                m.insert("x".to_string(), Value::from(d.x));
                m.insert("y".to_string(), Value::from(d.y));
                m.insert("xv".to_string(), Value::from(d.xv));
                m.insert("yv".to_string(), Value::from(d.yv));
                m.insert("f".to_string(), Value::from(d.f));
                m.insert("m".to_string(), Value::from(d.m));
                Value::Object(m)
            })
            .collect(),
    )
}

fn cap_zones_to_value(zones: &[Option<CapZoneState>]) -> Value {
    Value::Array(
        zones
            .iter()
            .map(|z| match z {
                Some(z) => {
                    let mut defaults = *z;
                    defaults.apply_defaults();
                    let mut m = Map::with_capacity(7);
                    m.insert("ty".to_string(), defaults.ty.unwrap().to_json());
                    m.insert("p".to_string(), defaults.p.unwrap().to_json());
                    m.insert("l".to_string(), defaults.l.unwrap().to_json());
                    m.insert("i".to_string(), defaults.i.unwrap().to_json());
                    m.insert("o".to_string(), defaults.o.unwrap().to_json());
                    m.insert("ot".to_string(), defaults.ot.unwrap().to_json());
                    m.insert("f".to_string(), defaults.f.unwrap().to_json());
                    Value::Object(m)
                }
                None => Value::Null,
            })
            .collect(),
    )
}

fn projectiles_to_value(projectiles: &[Option<ProjectileState>]) -> Value {
    Value::Array(
        projectiles
            .iter()
            .map(|p| match p {
                Some(p) => {
                    let mut m = Map::with_capacity(10);
                    m.insert("x".to_string(), Value::from(p.x));
                    m.insert("y".to_string(), Value::from(p.y));
                    m.insert("a".to_string(), Value::from(p.a));
                    m.insert(
                        "av".to_string(),
                        if p.av_int_zero {
                            Value::from(0)
                        } else {
                            Value::from(p.av)
                        },
                    );
                    m.insert("xv".to_string(), Value::from(p.xv));
                    m.insert("yv".to_string(), Value::from(p.yv));
                    m.insert("fte".to_string(), Value::from(p.fte));
                    m.insert("did".to_string(), Value::from(p.did));
                    m.insert(
                        "type".to_string(),
                        Value::from(p.type_other.as_deref().unwrap_or("arrow")),
                    );
                    m.insert("team".to_string(), Value::from(p.team));
                    Value::Object(m)
                }
                None => Value::Null,
            })
            .collect(),
    )
}

fn discs_to_value(discs: &[Option<DiscState>]) -> Value {
    Value::Array(
        discs
            .iter()
            .map(|d| match d {
                Some(d) => {
                    let mut m = Map::with_capacity(22);
                    m.insert("x".to_string(), Value::from(d.x));
                    m.insert("y".to_string(), Value::from(d.y));
                    m.insert("xv".to_string(), Value::from(d.xv));
                    m.insert("yv".to_string(), Value::from(d.yv));
                    m.insert("a".to_string(), Value::from(d.a));
                    m.insert("av".to_string(), Value::from(d.av));
                    m.insert(
                        "a1a".to_string(),
                        if d.stamina_int_zero {
                            Value::from(0)
                        } else {
                            Value::from(d.stamina)
                        },
                    );
                    m.insert("team".to_string(), Value::from(d.team));
                    m.insert("a1".to_string(), Value::from(d.a1));
                    m.insert("a2".to_string(), Value::from(d.a2));
                    m.insert("ni".to_string(), Value::from(d.ni));
                    m.insert("sx".to_string(), Value::from(d.sx));
                    m.insert("sy".to_string(), Value::from(d.sy));
                    m.insert("sxv".to_string(), Value::from(d.sxv));
                    m.insert("syv".to_string(), Value::from(d.syv));
                    m.insert("ds".to_string(), Value::from(d.draw_strength));
                    m.insert("da".to_string(), Value::from(d.aim_angle));
                    m.insert("lhid".to_string(), Value::from(d.last_hit_id));
                    m.insert("lht".to_string(), Value::from(d.last_hit_timer));
                    m.insert("vt".to_string(), Value::from(d.vtol_state));
                    if d.spawn_team_info_present {
                        match d.spawn_team_info {
                            Some(info) => {
                                let mut s = Map::with_capacity(5);
                                s.insert("f".to_string(), Value::from(info.f));
                                s.insert("r".to_string(), Value::from(info.r));
                                s.insert("b".to_string(), Value::from(info.b));
                                s.insert("gr".to_string(), Value::from(info.gr));
                                s.insert("ye".to_string(), Value::from(info.ye));
                                m.insert("spawnTeamInfo".to_string(), Value::Object(s));
                            }
                            None => {
                                m.insert("spawnTeamInfo".to_string(), Value::Null);
                            }
                        }
                    }
                    if let Some(sw) = &d.swing {
                        let mut s = Map::with_capacity(3);
                        s.insert("b".to_string(), Value::from(sw.map_body));
                        s.insert(
                            "p".to_string(),
                            Value::Array(vec![
                                Value::from(sw.local_anchor[0]),
                                Value::from(sw.local_anchor[1]),
                            ]),
                        );
                        s.insert("l".to_string(), Value::from(sw.rope_length));
                        m.insert("swing".to_string(), Value::Object(s));
                    }
                    Value::Object(m)
                }
                None => Value::Null,
            })
            .collect(),
    )
}
