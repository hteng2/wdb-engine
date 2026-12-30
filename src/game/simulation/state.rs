//! Typed simulation state used by the engine core.
//!
//! `SimState` is the canonical representation inside the simulation. JSON
//! conversion only happens in `from_value` / `to_value` at the API boundary.

use super::cache::{BodyKey, CachedJoint, StepCache};
use super::init::{vb, vf, vi};
use super::*;
use serde_json::{Map, Value};

/// A JSON number preserving the integer/float distinction used by serde_json
/// equality (the reference state preserves input number kinds for values it
/// does not rewrite).
#[derive(Clone, Copy, Debug)]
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
    /// Mirror `Value::as_i64`: floats are rejected.
    pub fn as_json_i64(self) -> Option<i64> {
        match self {
            Num::Int(i) => Some(i),
            Num::Float(_) => None,
        }
    }
    /// Mirror the helper `vi`: numbers are converted through `f64 as i64`.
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
            teams: vb(gs, "tea"),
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
                        .map(|p| (vi(p, "id") as usize, vi(p, "t")))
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
            respawn: vb(ms, "re"),
            no_collide: vb(ms, "nc"),
            physics_quality: vi(ms, "pq"),
            disc_force_boost: vb(ms, "fl"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SwingState {
    pub map_body: i64,
    pub local_anchor: [f64; 2],
    pub rope_length: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpawnTeamInfo {
    pub f: bool,
    pub r: bool,
    pub b: bool,
    pub gr: bool,
    pub ye: bool,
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

/// Cap zone state. Fields stay optional so missing keys can be defaulted at the
/// same point the reference does (after early fixture-mark scanning).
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

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerState {
    pub id: i64,
    pub team: i64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BodyState {
    pub p: V2,
    pub a: f64,
    pub lv: V2,
    pub av: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JointState {
    pub pms: f64,
    pub ms: f64,
    pub cs: i64,
    pub break_force: f64,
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
                            a: vf(b, "a"),
                            lv: pair_from_value(b.get("lv"), V2::default()),
                            av: vf(b, "av"),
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
                            pms: vf(j, "pms"),
                            ms: vf(def, "ms"),
                            cs: vi(j, "cs"),
                            break_force: vf(def, "bf"),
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

#[derive(Clone, Debug, Default)]
pub struct SimState {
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

fn pair_from_value(v: Option<&Value>, default: V2) -> V2 {
    v.and_then(Value::as_array)
        .map(|a| {
            V2::new(
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
            )
        })
        .unwrap_or(default)
}

impl SimState {
    pub fn from_value(state: &Value) -> Self {
        let empty = Value::Null;
        let physics_val = state.get("physics").unwrap_or(&empty);
        let physics = PhysicsState::from_value(physics_val);
        Self::from_value_with_physics(state, physics)
    }

    /// Parse a state while supplying already-compiled physics state (used by
    /// round resets that skip rebuilding the map physics JSON).
    pub fn from_value_with_physics(state: &Value, physics: PhysicsState) -> Self {
        let empty = Value::Null;
        let ms_val = state.get("ms").unwrap_or(&empty);
        let ms_present = state.get("ms").is_some();
        let ms = MapSettings::from_value(ms_val);
        let shk_val = state.get("shk").unwrap_or(&empty);
        let shk = V2::new(vf(shk_val, "x"), vf(shk_val, "y"));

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
                                map_body: vi(s, "b"),
                                local_anchor: [
                                    p.and_then(|a| a.first())
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0),
                                    p.and_then(|a| a.get(1))
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0),
                                ],
                                rope_length: vf(s, "l"),
                            })
                        });
                        let spawn_team_info_present = d.get("spawnTeamInfo").is_some();
                        let spawn_team_info = d.get("spawnTeamInfo").and_then(|s| {
                            if !s.is_object() {
                                return None;
                            }
                            Some(SpawnTeamInfo {
                                f: vb(s, "f"),
                                r: vb(s, "r"),
                                b: vb(s, "b"),
                                gr: vb(s, "gr"),
                                ye: vb(s, "ye"),
                            })
                        });
                        Some(DiscState {
                            x: vf(d, "x"),
                            y: vf(d, "y"),
                            xv: vf(d, "xv"),
                            yv: vf(d, "yv"),
                            a: vf(d, "a"),
                            av: vf(d, "av"),
                            stamina: vf(d, "a1a"),
                            team: vi(d, "team"),
                            a1: vb(d, "a1"),
                            a2: vb(d, "a2"),
                            ni: vb(d, "ni"),
                            sx: vf(d, "sx"),
                            sy: vf(d, "sy"),
                            sxv: vf(d, "sxv"),
                            syv: vf(d, "syv"),
                            draw_strength: vf(d, "ds"),
                            aim_angle: vf(d, "da"),
                            last_hit_id: vi(d, "lhid"),
                            last_hit_timer: vi(d, "lht"),
                            vtol_state: vi(d, "vt"),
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
                        i: vi(d, "i"),
                        x: vf(d, "x"),
                        y: vf(d, "y"),
                        xv: vf(d, "xv"),
                        yv: vf(d, "yv"),
                        f: vi(d, "f"),
                        m: vi(d, "m"),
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
                            x: vf(p, "x"),
                            y: vf(p, "y"),
                            a: vf(p, "a"),
                            av: vf(p, "av"),
                            xv: vf(p, "xv"),
                            yv: vf(p, "yv"),
                            fte: vi(p, "fte"),
                            did: vi(p, "did"),
                            team: vi(p, "team"),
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
                            id: vi(p, "id"),
                            team: vi(p, "team"),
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
            dont_interpolate: vb(state, "dontInterpolate"),
            discs,
            disc_deaths,
            cap_zones,
            projectiles,
            players,
            scores,
            physics,
        }
    }

    /// Reset this state to `src` in place, preserving vector capacities.
    pub fn reset_from(&mut self, src: &SimState) {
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

    /// Convert the typed state to serialized JSON, reusing `template` for the
    /// static map/body/settings fields.
    pub fn to_value(&self, template: &Value, cache: &StepCache) -> Value {
        let mut out = match template {
            Value::Object(m) => Value::Object(m.clone()),
            _ => Value::Object(Map::new()),
        };
        {
            let out_obj = out.as_object_mut().unwrap();
            // ms
            if self.ms_present {
                if !out_obj.contains_key("ms") {
                    out_obj.insert("ms".to_string(), Value::Object(Map::new()));
                }
            } else {
                out_obj.insert("ms".to_string(), Value::Object(Map::new()));
            }
            // shk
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
                    // Bodies: update dynamic fields, keep static fields/order.
                    match physics.get_mut("bodies") {
                        Some(Value::Array(bodies)) => {
                            for (i, b) in bodies.iter_mut().enumerate() {
                                let bs = self.physics.bodies.get(i).and_then(|x| *x);
                                let cached_body = cache.bodies.get(i).and_then(Option::as_ref);
                                match (bs, cached_body) {
                                    (Some(bs), Some(cached_body)) => {
                                        if !b.is_object() {
                                            *b = Value::Object(Map::new());
                                        }
                                        if let Value::Object(m) = b {
                                            if !cached_body.has_unknown_body_keys {
                                                for (value, key) in
                                                    m.values_mut().zip(cached_body.key_order.iter())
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
                    // Joints: rebuild/update from template joint objects.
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
                                    match cache.joints.get(i) {
                                        Some(Some(CachedJoint::Lpj { .. })) => {
                                            set_in_map(m, "pms", Value::from(js.pms));
                                        }
                                        Some(Some(CachedJoint::Prismatic { .. })) => {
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

pub(super) fn scores_to_value(scores: &[Option<Num>]) -> Value {
    Value::Array(
        scores
            .iter()
            .map(|s| s.map(Num::to_json).unwrap_or(Value::Null))
            .collect(),
    )
}

pub(super) fn players_to_value(players: &[Option<PlayerState>]) -> Value {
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
