//! Live-match netcode state model.
//!
//! Bridges the reference client's wire format (reference-shaped GameState
//! snapshots encoded through PSON → base64 → LZString → case-swap, see
//! `codec.rs`/`pson.rs`) with the native simulation in `simulation/` and render mirror in `session/`.
//!
//! The snapshot layout mirrors `GameState.createNewState` / `step`:
//! `discs`, `discDeaths`, `physics`, `capZones`, `seed`, `fte`, `ftu`,
//! `players`, `scores`, `lscr`, `mm`, `rl`, `projectiles`, `rc`, plus
//! per-step `shk`/`sts`.

use super::avatar::Avatar;
use super::map::*;
use super::physics::V2;
use super::session::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};

mod wire;
pub use wire::*;

pub fn mode_from_gs(gs: &Value) -> GameMode {
    let ga = gs.get("ga").and_then(Value::as_str).unwrap_or("b");
    let mo = gs.get("mo").and_then(Value::as_str).unwrap_or("b");
    if ga == "f" {
        GameMode::Football
    } else {
        GameMode::from_id(mo)
    }
}

pub fn settings_from_gs(gs: &Value) -> Settings {
    let wl = gs.get("wl").and_then(Value::as_u64).unwrap_or(5) as u32;
    Settings {
        rounds_to_win: wl.min(999),
        humans: 0,
        bots: 0,
        mode: mode_from_gs(gs),
    }
}

#[derive(Clone, Debug)]
pub struct NetPlayerMeta {
    pub id: usize,
    pub user_name: String,
    pub team: u32,
    pub avatar: Option<Avatar>,
}

#[derive(Clone, Debug, Default)]
pub struct AdminFrame {
    pub players_left: Vec<usize>,
    pub players_joined: Vec<(usize, u32)>,
    pub pc: Option<u32>,
}

impl AdminFrame {
    pub fn is_empty(&self) -> bool {
        self.players_left.is_empty() && self.players_joined.is_empty() && self.pc.is_none()
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        if !self.players_left.is_empty() {
            m.insert("playersLeft".into(), json!(self.players_left));
        }
        if !self.players_joined.is_empty() {
            let joined: Vec<Value> = self
                .players_joined
                .iter()
                .map(|(id, t)| json!({"id": id, "t": t}))
                .collect();
            m.insert("playersJoined".into(), Value::Array(joined));
        }
        if let Some(pc) = self.pc {
            m.insert("pc".into(), json!(pc));
        }
        Value::Object(m)
    }

    pub fn from_json(v: &Value) -> Self {
        let mut a = Self::default();
        if let Some(arr) = v.get("playersLeft").and_then(Value::as_array) {
            a.players_left = arr
                .iter()
                .filter_map(Value::as_u64)
                .map(|x| x as usize)
                .collect();
        }
        if let Some(arr) = v.get("playersJoined").and_then(Value::as_array) {
            a.players_joined = arr
                .iter()
                .filter_map(|p| {
                    let id = p.get("id").and_then(Value::as_u64)? as usize;
                    let t = p.get("t").and_then(Value::as_u64).unwrap_or(1) as u32;
                    Some((id, t))
                })
                .collect();
        }
        a.pc = v.get("pc").and_then(Value::as_u64).map(|x| x as u32);
        a
    }
}

// ---------------------------------------------------------------------------
// Input encoding / decoding (bitmask matching `object.encodeInputs`)
// ---------------------------------------------------------------------------

pub fn encode_inputs(i: &PlayerInput) -> u8 {
    i.to_bits()
}

pub fn decode_inputs(bits: u8, aim: V2, has_aim: bool) -> PlayerInput {
    PlayerInput::from_bits(bits, aim, has_aim)
}

// ---------------------------------------------------------------------------
// NetMatch
// ---------------------------------------------------------------------------

pub struct NetMatch {
    pub map: MapFile,
    pub game_settings: Value,
    pub mode: GameMode,
    pub rounds_to_win: u32,
    pub teams_enabled: bool,
    pub session: Session,
    pub lobby_to_session: HashMap<usize, usize>,
    pub session_to_lobby: Vec<usize>,
    pub metas: Vec<Option<NetPlayerMeta>>,
    pub present: Vec<bool>,
    pub local_id: usize,
    pub frame: u32,
    /// inputs[lobby_id][frame] = bitmask (first value wins, like the reference).
    pub inputs: Vec<Vec<Option<u8>>>,
    /// admin[frame] = player join/leave changes replicated to all clients.
    pub admin: Vec<Option<AdminFrame>>,
    /// Recent snapshots (frame, state JSON), every 30 frames.
    pub snapshots: VecDeque<(u32, Value)>,
    /// Reference-shaped GameState (the simulation state itself).
    pub state: Value,
    pub seed: i64,
    pub ftu: i64,
    pub fte: i64,
    pub rc: u32,
    pub lscr: i64,
    pub rl: i64,
    /// Input bits of the most recently stepped frame (per lobby id).
    pub last_input_bits: Vec<Option<u8>>,
    /// Compiled static map physics reused across ticks.
    sim_cache: super::simulation::StepCache,
}

fn players_for_state(metas: &[Option<NetPlayerMeta>], tea: bool) -> Value {
    let mut arr: Vec<Value> = vec![Value::Null; metas.len()];
    for (i, m) in metas.iter().enumerate() {
        if let Some(m) = m {
            if m.team == 0 {
                continue;
            }
            let mut team = m.team;
            if !tea && team > 1 {
                team = 1;
            }
            arr[i] = json!({"id": i, "team": team});
        }
    }
    Value::Array(arr)
}

impl NetMatch {
    /// Create a fresh host-side match using the reference `createNewState`.
    pub fn new_host(
        map: MapFile,
        gs: Value,
        metas: Vec<Option<NetPlayerMeta>>,
        seed: i64,
        local_id: usize,
    ) -> Result<Self, String> {
        let settings = settings_from_gs(&gs);
        let tea = gs.get("tea").and_then(Value::as_bool).unwrap_or(false);
        let players_val = players_for_state(&metas, tea);
        let football = settings.mode == GameMode::Football;
        let mut state = if football {
            super::simulation::football_create_new_state(&players_val, seed)
        } else {
            super::simulation::create_new_state(&players_val, &map, seed, None, &gs, true, false)
        };
        // Reference host start (`y7f`) sets `rc = 0` on the initial state right
        // after `createNewState`; the web client's renderer keys round builds
        // off `state.rc`, so it must be present from frame 0.
        if let Some(obj) = state.as_object_mut() {
            obj.insert("rc".into(), json!(0));
        }
        let mut session = if football {
            Session::football_pitch_roster(&settings, Some(&[]))
        } else {
            Session::from_map_roster(&map, &settings, Some(&[]))
        };
        session.mode = settings.mode;
        let mut m = Self {
            map,
            game_settings: gs,
            mode: settings.mode,
            rounds_to_win: settings.rounds_to_win,
            teams_enabled: tea,
            session,
            lobby_to_session: HashMap::new(),
            session_to_lobby: Vec::new(),
            metas,
            present: Vec::new(),
            local_id,
            frame: 0,
            inputs: Vec::new(),
            admin: Vec::new(),
            snapshots: VecDeque::new(),
            state,
            seed,
            ftu: 0,
            fte: -1,
            rc: 0,
            lscr: -1,
            rl: 0,
            last_input_bits: Vec::new(),
            sim_cache: super::simulation::StepCache::default(),
        };
        m.present = vec![false; m.metas.len()];
        for (i, meta) in m.metas.iter().enumerate() {
            if meta.is_some() {
                m.present[i] = true;
            }
        }
        m.inputs = vec![Vec::new(); m.metas.len()];
        m.sync_meta_fields();
        m.sync_session();
        let snap = m.snapshot();
        m.snapshots.push_back((0, snap));
        Ok(m)
    }

    /// Rebuild a match from a wire state snapshot (fresh start or
    /// join-in-progress base state).
    pub fn from_state(
        state: &Value,
        map: MapFile,
        gs: Value,
        metas: Vec<Option<NetPlayerMeta>>,
        local_id: usize,
    ) -> Result<Self, String> {
        let settings = settings_from_gs(&gs);
        let tea = gs.get("tea").and_then(Value::as_bool).unwrap_or(false);
        let state_players = state
            .get("players")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut metas = metas;
        if metas.len() < state_players.len() {
            metas.resize(state_players.len(), None);
        }
        let mut present_ids: Vec<usize> = Vec::new();
        for (i, p) in state_players.iter().enumerate() {
            if p.is_object() {
                let team = p.get("team").and_then(Value::as_u64).unwrap_or(1) as u32;
                present_ids.push(i);
                if metas[i].is_none() {
                    metas[i] = Some(NetPlayerMeta {
                        id: i,
                        user_name: format!("P{}", i),
                        team,
                        avatar: None,
                    });
                } else if let Some(m) = metas[i].as_mut() {
                    m.team = team;
                }
            }
        }
        let mut session = if settings.mode == GameMode::Football {
            Session::football_pitch_roster(&settings, Some(&[]))
        } else {
            Session::from_map_roster(&map, &settings, Some(&[]))
        };
        session.mode = settings.mode;
        let mut m = Self {
            map,
            game_settings: gs,
            mode: settings.mode,
            rounds_to_win: settings.rounds_to_win,
            teams_enabled: tea,
            session,
            lobby_to_session: HashMap::new(),
            session_to_lobby: Vec::new(),
            metas,
            present: Vec::new(),
            local_id,
            frame: 0,
            inputs: Vec::new(),
            admin: Vec::new(),
            snapshots: VecDeque::new(),
            state: state.clone(),
            seed: 0,
            ftu: 0,
            fte: -1,
            rc: 0,
            lscr: -1,
            rl: 0,
            last_input_bits: Vec::new(),
            sim_cache: super::simulation::StepCache::default(),
        };
        m.present = vec![false; m.metas.len()];
        for &id in &present_ids {
            if id < m.present.len() {
                m.present[id] = true;
            }
        }
        m.inputs = vec![Vec::new(); m.metas.len()];
        m.sync_meta_fields();
        m.sync_session();
        m.snapshots.push_back((0, m.snapshot()));
        Ok(m)
    }

    fn sync_meta_fields(&mut self) {
        self.seed = self.state.get("seed").and_then(Value::as_i64).unwrap_or(0);
        self.ftu = self.state.get("ftu").and_then(Value::as_i64).unwrap_or(-1);
        self.fte = self.state.get("fte").and_then(Value::as_i64).unwrap_or(-1);
        self.rc = self.state.get("rc").and_then(Value::as_i64).unwrap_or(0) as u32;
        self.lscr = self.state.get("lscr").and_then(Value::as_i64).unwrap_or(-1);
        self.rl = self.state.get("rl").and_then(Value::as_i64).unwrap_or(0);
    }

    /// Mirror the GameState into the native `Session` used for rendering.
    fn sync_session(&mut self) {
        if self.mode == GameMode::Football {
            self.sync_session_football();
            return;
        }
        let state = self.state.clone();
        apply_physics_bodies(&mut self.session, &self.map, &state);
        let discs = state
            .get("discs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let players_arr = state
            .get("players")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Ensure metadata for any disc player.
        if self.metas.len() < discs.len() {
            self.metas.resize(discs.len(), None);
        }
        for (id, d) in discs.iter().enumerate() {
            if !d.is_object() {
                continue;
            }
            if self.metas.get(id).map(|m| m.is_none()).unwrap_or(true) {
                let team = players_arr
                    .get(id)
                    .and_then(|p| p.get("team"))
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u32;
                self.metas[id] = Some(NetPlayerMeta {
                    id,
                    user_name: format!("P{}", id),
                    team,
                    avatar: None,
                });
            }
            // The disc's own team field is authoritative (teams may change after
            // `createNewState`); the lobby metadata is only a fallback.
            let ref_team = d
                .get("team")
                .and_then(Value::as_u64)
                .map(|t| t as u32)
                .unwrap_or_else(|| self.metas[id].as_ref().map(|m| m.team).unwrap_or(1));
            if let Some(m) = self.metas[id].as_mut() {
                m.team = ref_team;
            }
            let internal = if self.teams_enabled {
                ref_team_to_internal(ref_team)
            } else {
                0
            };
            let name = self.metas[id]
                .as_ref()
                .map(|m| m.user_name.clone())
                .unwrap_or_else(|| format!("P{}", id));
            let avatar = self.metas[id].as_ref().and_then(|m| m.avatar.clone());
            let si = if let Some(&si) = self.lobby_to_session.get(&id) {
                si
            } else {
                let si = self.session.add_net_player(name, internal, avatar);
                self.lobby_to_session.insert(id, si);
                self.session_to_lobby.push(id);
                si
            };
            if si >= self.session.players.len() {
                continue;
            }
            // Mirror the active grapple anchor into the render session so the
            // rope line can be drawn from the disc to the grappled point.
            let swing_info = d.get("swing").and_then(|sw| {
                if !sw.is_object() {
                    return None;
                }
                let b = sw.get("b").and_then(Value::as_i64)? as usize;
                let target = *self.session.map_body_map.get(b)?;
                let parr = sw.get("p").and_then(Value::as_array)?;
                let local_b = V2::new(
                    parr.first().and_then(Value::as_f64)? as f64,
                    parr.get(1).and_then(Value::as_f64)? as f64,
                );
                let length = sw.get("l").and_then(Value::as_f64)? as f64;
                Some(SwingInfo {
                    target,
                    local_b,
                    length,
                })
            });
            let p = &mut self.session.players[si];
            p.team = internal;
            p.alive = true;
            p.stamina = d.get("a1a").and_then(Value::as_f64).unwrap_or(1000.0) as f64;
            p.heavy = d.get("a1").and_then(Value::as_bool).unwrap_or(false);
            let ds = d.get("ds").and_then(Value::as_f64).unwrap_or(0.0) as f64;
            let a2 = d.get("a2").and_then(Value::as_bool).unwrap_or(false);
            p.charge = ds;
            p.drawing = ds > 0.0 || a2;
            p.aim_deg = d.get("da").and_then(Value::as_f64).unwrap_or(270.0) as f64;
            p.vt = d.get("vt").and_then(Value::as_i64).unwrap_or(0);
            p.swing_info = swing_info;
            p.spawn = V2::new(
                d.get("sx").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                d.get("sy").and_then(Value::as_f64).unwrap_or(0.0) as f64,
            );
            p.spawn_vel = V2::new(
                d.get("sxv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                d.get("syv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
            );
            let body_idx = p.body;
            if let Some(b) = self.session.world.bodies.get_mut(body_idx) {
                let bx = d.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                let by = d.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                let ba = d.get("a").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                b.set_transform(V2::new(bx, by), ba);
                b.vel = V2::new(
                    d.get("xv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                    d.get("yv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                );
                b.ang_vel = d.get("av").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                b.enabled = true;
            }
        }
        let present_discs: Vec<usize> = discs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| if d.is_object() { Some(i) } else { None })
            .collect();
        for (&id, &si) in self.lobby_to_session.iter() {
            if !present_discs.contains(&id) && si < self.session.players.len() {
                self.session.players[si].alive = false;
                let bi = self.session.players[si].body;
                if let Some(b) = self.session.world.bodies.get_mut(bi) {
                    b.enabled = false;
                }
            }
        }
        // Scores mirrored for the HUD / legacy helpers.
        if let Some(scores) = state.get("scores").and_then(Value::as_array) {
            if self.teams_enabled {
                for ref_t in 2u32..=5 {
                    let internal = ref_team_to_internal(ref_t);
                    self.session.scores[internal] = scores
                        .get(ref_t as usize)
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        .max(0.0) as u32;
                }
            } else if let Some(v) = scores.get(self.local_id).and_then(Value::as_f64) {
                self.session.scores[0] = v.max(0.0) as u32;
            }
        }
        self.session.winner = None;
        // Arrow projectiles (render mirror).
        self.session.projectiles.clear();
        let death = self
            .game_settings
            .get("mo")
            .and_then(Value::as_str)
            .unwrap_or("")
            == "ard";
        if let Some(projs) = state.get("projectiles").and_then(Value::as_array) {
            for pr in projs.iter().filter(|p| p.is_object()) {
                let pos = V2::new(
                    pr.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                    pr.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                );
                let angle = pr.get("a").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                let did = pr.get("did").and_then(Value::as_u64).unwrap_or(0) as usize;
                let ref_team = pr.get("team").and_then(Value::as_u64).unwrap_or(1) as u32;
                let color = self
                    .metas
                    .get(did)
                    .and_then(|m| m.as_ref())
                    .and_then(|m| m.avatar.as_ref())
                    .map(|av| teamify_color(av.bc, ref_team))
                    .unwrap_or(0xffffff);
                self.session.projectiles.push(super::session::ProjRender {
                    pos,
                    angle,
                    color,
                    death,
                });
            }
        }
    }

    /// Football render mirror: pitch session with discs and ball synced from
    /// the `PhysicsEngine` state.
    fn sync_session_football(&mut self) {
        let state = self.state.clone();
        let discs = state
            .get("discs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let players_arr = state
            .get("players")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if self.metas.len() < discs.len() {
            self.metas.resize(discs.len(), None);
        }
        let mut present_discs: Vec<usize> = Vec::new();
        for (id, d) in discs.iter().enumerate() {
            if !d.is_object() {
                continue;
            }
            present_discs.push(id);
            if self.metas.get(id).map(|m| m.is_none()).unwrap_or(true) {
                let team = players_arr
                    .get(id)
                    .and_then(|p| p.get("team"))
                    .and_then(Value::as_u64)
                    .unwrap_or(2) as u32;
                self.metas[id] = Some(NetPlayerMeta {
                    id,
                    user_name: format!("P{}", id),
                    team,
                    avatar: None,
                });
            }
            let ref_team = d
                .get("team")
                .and_then(Value::as_u64)
                .map(|t| t as u32)
                .unwrap_or_else(|| self.metas[id].as_ref().map(|m| m.team).unwrap_or(2));
            if let Some(m) = self.metas[id].as_mut() {
                m.team = ref_team;
            }
            let internal = ref_team_to_internal(ref_team);
            let name = self.metas[id]
                .as_ref()
                .map(|m| m.user_name.clone())
                .unwrap_or_else(|| format!("P{}", id));
            let avatar = self.metas[id].as_ref().and_then(|m| m.avatar.clone());
            let si = if let Some(&si) = self.lobby_to_session.get(&id) {
                si
            } else {
                let si = self.session.add_net_player(name, internal, avatar);
                self.lobby_to_session.insert(id, si);
                self.session_to_lobby.push(id);
                si
            };
            if si >= self.session.players.len() {
                continue;
            }
            let heavy = self
                .last_input_bits
                .get(id)
                .and_then(|b| *b)
                .map(|b| b & 16 != 0)
                .unwrap_or(false);
            let p = &mut self.session.players[si];
            p.team = internal;
            p.alive = true;
            p.heavy = heavy;
            p.stamina = 1000.0;
            p.swing_info = None;
            p.charge = 0.0;
            p.drawing = false;
            let body_idx = p.body;
            if let Some(b) = self.session.world.bodies.get_mut(body_idx) {
                let bx = d.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                let by = d.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f64;
                b.set_transform(V2::new(bx, by), 0.0);
                b.vel = V2::new(
                    d.get("xv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                    d.get("yv").and_then(Value::as_f64).unwrap_or(0.0) as f64,
                );
                b.ang_vel = 0.0;
                b.enabled = true;
            }
        }
        for (&id, &si) in self.lobby_to_session.iter() {
            if !present_discs.contains(&id) && si < self.session.players.len() {
                self.session.players[si].alive = false;
                let bi = self.session.players[si].body;
                if let Some(b) = self.session.world.bodies.get_mut(bi) {
                    b.enabled = false;
                }
            }
        }
        if let Some(ball) = self.session.ball {
            if let Some(b) = self.session.world.bodies.get_mut(ball) {
                let bx = state
                    .get("ball")
                    .and_then(|x| x.get("x"))
                    .and_then(Value::as_f64)
                    .unwrap_or(365.0 / 11.0) as f64;
                let by = state
                    .get("ball")
                    .and_then(|x| x.get("y"))
                    .and_then(Value::as_f64)
                    .unwrap_or(250.0 / 11.0) as f64;
                let vx = state
                    .get("ball")
                    .and_then(|x| x.get("xv"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f64;
                let vy = state
                    .get("ball")
                    .and_then(|x| x.get("yv"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f64;
                b.set_transform(V2::new(bx, by), 0.0);
                b.vel = V2::new(vx, vy);
                b.enabled = true;
            }
        }
        self.session.scores = [0; 4];
        if let Some(scores) = state.get("scores").and_then(Value::as_array) {
            for ref_t in 2u32..=5 {
                let internal = ref_team_to_internal(ref_t);
                self.session.scores[internal] = scores
                    .get(ref_t as usize)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    .max(0.0) as u32;
            }
        }
        let lscr = self.lscr;
        let wl = self
            .game_settings
            .get("wl")
            .and_then(Value::as_i64)
            .unwrap_or(5)
            .clamp(0, 999);
        self.session.winner = if lscr >= 2 && lscr <= 5 {
            let internal = ref_team_to_internal(lscr as u32);
            if self.session.scores[internal] as i64 >= wl {
                Some(internal)
            } else {
                None
            }
        } else {
            None
        };
    }

    pub fn encode_initial_state(&self) -> String {
        super::codec::encode_state_string(&self.state)
    }

    /// Build a full reference-shaped state snapshot of the current frame.
    pub fn snapshot(&self) -> Value {
        self.state.clone()
    }

    pub fn score_for(&self, key: usize) -> u32 {
        self.state
            .get("scores")
            .and_then(Value::as_array)
            .and_then(|a| a.get(key))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as u32
    }

    pub fn local_score(&self) -> u32 {
        if self.teams_enabled {
            let ref_team = self
                .metas
                .get(self.local_id)
                .and_then(|m| m.as_ref())
                .map(|m| m.team as usize)
                .unwrap_or(1);
            self.score_for(ref_team)
        } else {
            self.score_for(self.local_id)
        }
    }

    // -- inputs / admin ----------------------------------------------------

    /// Store an input from another player (or our own). Returns `true` when a
    /// new value was written. The caller must rewind/replay when the frame is
    /// in the past so late inputs are applied at their original frame instead
    /// of leaking in at the current frame.
    pub fn store_input(&mut self, lobby_id: usize, frame: u32, bits: u8) -> bool {
        if lobby_id >= self.inputs.len() {
            self.inputs.resize_with(lobby_id + 1, Vec::new);
        }
        let v = &mut self.inputs[lobby_id];
        let f = frame as usize;
        if v.len() <= f {
            v.resize(f + 1, None);
        }
        if v[f].is_none() && frame + 1800 > self.frame {
            v[f] = Some(bits);
            true
        } else {
            false
        }
    }

    pub fn store_input_overwrite(&mut self, lobby_id: usize, frame: u32, bits: u8) {
        if lobby_id >= self.inputs.len() {
            self.inputs.resize_with(lobby_id + 1, Vec::new);
        }
        let v = &mut self.inputs[lobby_id];
        let f = frame as usize;
        if v.len() <= f {
            v.resize(f + 1, None);
        }
        v[f] = Some(bits);
    }

    pub fn set_admin(&mut self, frame: u32, af: AdminFrame) {
        let f = frame as usize;
        if self.admin.len() <= f {
            self.admin.resize_with(f + 1, || None);
        }
        let slot = self.admin[f].get_or_insert_with(AdminFrame::default);
        for id in af.players_left {
            if !slot.players_left.contains(&id) {
                slot.players_left.push(id);
            }
        }
        for (id, t) in af.players_joined {
            if !slot.players_joined.iter().any(|(i, _)| *i == id) {
                slot.players_joined.push((id, t));
            }
        }
        if af.pc.is_some() {
            slot.pc = af.pc;
        }
    }

    pub fn apply_late_admin(&mut self, frame: u32, af: AdminFrame) {
        self.set_admin(frame, af.clone());
        if frame == self.frame {
            self.apply_admin(&af);
        } else if frame < self.frame {
            self.rewind_replay(frame);
        }
    }

    pub fn rewind_replay(&mut self, frame: u32) {
        let snap = self
            .snapshots
            .iter()
            .rev()
            .find(|(f, _)| *f <= frame)
            .cloned();
        let Some((sf, snap)) = snap else {
            return;
        };
        let old_frame = self.frame;
        let old_inputs = std::mem::take(&mut self.inputs);
        let old_admin = std::mem::take(&mut self.admin);
        let old_metas = self.metas.clone();
        let old_snaps: VecDeque<(u32, Value)> = self
            .snapshots
            .iter()
            .filter(|(f, _)| *f <= sf)
            .cloned()
            .collect();
        let map = self.map.clone();
        let gs = self.game_settings.clone();
        let local = self.local_id;
        match NetMatch::from_state(&snap, map, gs, old_metas, local) {
            Ok(mut nm) => {
                nm.frame = sf;
                nm.inputs = old_inputs;
                nm.admin = old_admin;
                nm.snapshots = old_snaps;
                nm.replay_to(old_frame);
                *self = nm;
            }
            Err(_) => {
                self.inputs = old_inputs;
                self.admin = old_admin;
            }
        }
    }

    pub fn inputs_at(&self, frame: u32) -> Vec<(usize, u8)> {
        let mut out = Vec::new();
        for (lobby_id, hist) in self.inputs.iter().enumerate() {
            if lobby_id >= self.present.len() || !self.present[lobby_id] {
                continue;
            }
            let max = frame as usize;
            if hist.is_empty() {
                continue;
            }
            let start = max.min(hist.len() - 1);
            let mut found = None;
            for f in (0..=start).rev() {
                if let Some(b) = hist[f] {
                    found = Some(b);
                    break;
                }
            }
            if let Some(b) = found {
                out.push((lobby_id, b));
            }
        }
        out
    }

    pub fn admin_at(&mut self, frame: u32) -> AdminFrame {
        let f = frame as usize;
        if frame >= self.frame && self.admin.len() <= f {
            self.admin.resize_with(f + 1, || None);
        }
        self.admin
            .get(f)
            .and_then(|a| a.as_ref())
            .cloned()
            .unwrap_or_default()
    }

    fn admin_mut(&mut self, frame: u32) -> &mut AdminFrame {
        let f = frame as usize;
        if self.admin.len() <= f {
            self.admin.resize_with(f + 1, || None);
        }
        self.admin[f].get_or_insert_with(AdminFrame::default)
    }

    pub fn note_player_left(&mut self, lobby_id: usize, frame: u32) {
        let a = self.admin_mut(frame);
        if !a.players_left.contains(&lobby_id) {
            a.players_left.push(lobby_id);
        }
        if frame <= self.frame {
            let af = AdminFrame {
                players_left: vec![lobby_id],
                ..Default::default()
            };
            self.apply_admin(&af);
        }
    }

    pub fn note_player_joined(&mut self, lobby_id: usize, ref_team: u32, count: u32, frame: u32) {
        let a = self.admin_mut(frame);
        if !a.players_joined.iter().any(|(id, _)| *id == lobby_id) {
            a.players_joined.push((lobby_id, ref_team));
        }
        a.pc = Some(count);
        if frame <= self.frame {
            let af = AdminFrame {
                players_joined: vec![(lobby_id, ref_team)],
                pc: Some(count),
                ..Default::default()
            };
            self.apply_admin(&af);
        }
    }

    /// Apply admin roster bookkeeping (the state update itself is done by
    /// `simulation::step` via the admin frame).
    pub fn apply_admin(&mut self, admin: &AdminFrame) {
        for &id in &admin.players_left {
            if id < self.present.len() {
                self.present[id] = false;
            }
            if let Some(&si) = self.lobby_to_session.get(&id) {
                if si < self.session.players.len() {
                    self.session.players[si].alive = false;
                    let body = self.session.players[si].body;
                    if let Some(b) = self.session.world.bodies.get_mut(body) {
                        b.enabled = false;
                    }
                }
            }
        }
        for &(id, ref_team) in &admin.players_joined {
            if id >= self.metas.len() {
                self.metas.resize_with(id + 1, || None);
            }
            if self.metas[id].is_none() {
                self.metas[id] = Some(NetPlayerMeta {
                    id,
                    user_name: format!("P{}", id),
                    team: ref_team,
                    avatar: None,
                });
            } else if let Some(m) = self.metas[id].as_mut() {
                m.team = ref_team;
            }
            if id >= self.present.len() {
                self.present.resize(id + 1, false);
            }
            self.present[id] = true;
            if id >= self.inputs.len() {
                self.inputs.resize_with(id + 1, Vec::new);
            }
        }
    }

    // -- stepping ----------------------------------------------------------

    pub fn step_frame(&mut self, inputs: &[(usize, u8)]) {
        let empty = AdminFrame::default().to_json();
        self.step_frame_with_admin(inputs, &empty);
    }

    pub fn step_frame_with_admin(&mut self, inputs: &[(usize, u8)], admin: &Value) {
        let n = self.metas.len().max(
            self.state
                .get("discs")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0),
        );
        let mut frame_inputs: Vec<Option<super::simulation::SimInput>> = vec![None; n];
        for &(lobby_id, bits) in inputs {
            if lobby_id < n {
                frame_inputs[lobby_id] = Some(super::simulation::SimInput::from_bits(bits));
            }
        }
        self.last_input_bits = vec![None; n];
        for &(lobby_id, bits) in inputs {
            if lobby_id < n {
                self.last_input_bits[lobby_id] = Some(bits);
            }
        }
        self.state = if self.mode == GameMode::Football {
            super::simulation::football_step(&self.state, &frame_inputs, admin)
        } else {
            super::simulation::step_in_place_cached(
                &mut self.state,
                &frame_inputs,
                admin,
                &self.map,
                &self.game_settings,
                &mut self.sim_cache,
            )
        };
        self.frame += 1;
        self.sync_meta_fields();
        self.sync_session();
        if self.frame % 30 == 0 {
            let snap = self.snapshot();
            self.snapshots.push_back((self.frame, snap));
            while self.snapshots.len() > 10 {
                self.snapshots.pop_front();
            }
        }
    }

    pub fn step_from_history(&mut self) {
        let f = self.frame;
        let admin = self
            .admin
            .get(f as usize)
            .and_then(|a| a.clone())
            .unwrap_or_default();
        if !admin.is_empty() {
            self.apply_admin(&admin);
        }
        let inputs = self.inputs_at(f);
        let admin_json = if admin.is_empty() {
            json!({})
        } else {
            admin.to_json()
        };
        self.step_frame_with_admin(&inputs, &admin_json);
    }

    pub fn replay_to(&mut self, target: u32) {
        while self.frame < target {
            self.step_from_history();
        }
    }

    pub fn recv_revert(&mut self, lobby_id: usize, frame: u32) {
        let removed = if let Some(hist) = self.inputs.get_mut(lobby_id) {
            if let Some(slot) = hist.get_mut(frame as usize) {
                if slot.is_some() {
                    *slot = None;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if removed && frame < self.frame {
            self.rewind_replay(frame);
        }
    }

    pub fn install_inputs(&mut self, list: &Value) {
        if let Some(arr) = list.as_array() {
            for v in arr {
                let p = v.get("p").and_then(Value::as_u64).unwrap_or(0) as usize;
                let f = v.get("f").and_then(Value::as_u64).unwrap_or(0) as u32;
                let bits = v.get("i").and_then(Value::as_u64).unwrap_or(0) as u8;
                if p >= self.inputs.len() {
                    self.inputs.resize_with(p + 1, Vec::new);
                }
                let hist = &mut self.inputs[p];
                let fi = f as usize;
                if hist.len() <= fi {
                    hist.resize(fi + 1, None);
                }
                if hist[fi].is_none() {
                    hist[fi] = Some(bits);
                }
            }
        }
    }

    pub fn install_admin(&mut self, list: &Value) {
        if let Some(arr) = list.as_array() {
            for v in arr {
                let f = v.get("f").and_then(Value::as_u64).unwrap_or(0) as u32;
                let a = v.get("a").cloned().unwrap_or(Value::Null);
                let f = f as usize;
                if self.admin.len() <= f {
                    self.admin.resize_with(f + 1, || None);
                }
                self.admin[f] = Some(AdminFrame::from_json(&a));
            }
        }
    }

    pub fn inputs_since(&self, base: u32) -> Vec<Value> {
        let mut out = Vec::new();
        'outer: for (lobby_id, hist) in self.inputs.iter().enumerate() {
            if lobby_id >= self.present.len() || !self.present[lobby_id] {
                continue;
            }
            if hist.is_empty() {
                continue;
            }
            let start = (self.frame as usize).min(hist.len().saturating_sub(1));
            for f in (0..=start).rev() {
                if let Some(bits) = hist[f] {
                    out.push(json!({"p": lobby_id, "f": f, "i": bits}));
                    if f <= base as usize {
                        continue 'outer;
                    }
                }
            }
        }
        out
    }

    pub fn admin_since(&self, base: u32) -> Vec<Value> {
        let mut out = Vec::new();
        if self.admin.is_empty() {
            return out;
        }
        let end = (self.frame as usize).min(self.admin.len().saturating_sub(1));
        for f in base as usize..=end {
            if let Some(Some(a)) = self.admin.get(f) {
                if !a.is_empty() {
                    out.push(json!({"f": f, "a": a.to_json()}));
                }
            }
        }
        out
    }

    pub fn join_snapshot(&self) -> (u32, Value) {
        let want = self.frame.saturating_sub(120);
        for (f, snap) in self.snapshots.iter().rev() {
            if *f <= want {
                return (*f, snap.clone());
            }
        }
        if let Some((f, snap)) = self.snapshots.front() {
            return (*f, snap.clone());
        }
        (0, self.snapshot())
    }

    pub fn winner(&self) -> Option<usize> {
        let lscr = self.lscr;
        if lscr < 0 {
            return None;
        }
        let wl = self
            .game_settings
            .get("wl")
            .and_then(Value::as_i64)
            .unwrap_or(5)
            .clamp(0, 999);
        let score = self.score_for(lscr as usize);
        if score as i64 >= wl {
            if self.teams_enabled {
                Some(ref_team_to_internal(lscr as u32))
            } else {
                Some(lscr as usize % 4)
            }
        } else {
            None
        }
    }
}

fn apply_physics_bodies(session: &mut Session, map: &MapFile, state: &Value) {
    let Some(bodies) = state
        .get("physics")
        .and_then(|p| p.get("bodies"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for (mi, m) in bodies.iter().enumerate() {
        let Some(&ei) = session.map_body_map.get(mi) else {
            continue;
        };
        let Some(eb) = session.world.bodies.get_mut(ei) else {
            continue;
        };
        // Only sync dynamic/kinematic map bodies; static positions never move.
        let is_dynamic = map
            .physics
            .bodies
            .get(mi)
            .map(|b| b.props.kind != "s")
            .unwrap_or(false);
        if !is_dynamic {
            continue;
        }
        let mut new_pos = eb.pos;
        let mut new_angle = eb.angle;
        if let Some(p) = m.get("p").and_then(Value::as_array) {
            if p.len() == 2 {
                new_pos = V2::new(
                    p[0].as_f64().unwrap_or(0.0) as f64,
                    p[1].as_f64().unwrap_or(0.0) as f64,
                );
            }
        }
        if let Some(a) = m.get("a").and_then(Value::as_f64) {
            new_angle = a as f64;
        }
        eb.set_transform(new_pos, new_angle);
        if let Some(lv) = m.get("lv").and_then(Value::as_array) {
            if lv.len() == 2 {
                eb.vel = V2::new(
                    lv[0].as_f64().unwrap_or(0.0) as f64,
                    lv[1].as_f64().unwrap_or(0.0) as f64,
                );
            }
        }
        if let Some(av) = m.get("av").and_then(Value::as_f64) {
            eb.ang_vel = av as f64;
        }
    }
}

#[cfg(test)]
mod net_tests;
#[cfg(test)]
mod tests;
