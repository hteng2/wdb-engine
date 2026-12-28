//! Main-menu background replays: decode the database replay format and step
//! each replay through the reference GameState machine.
//!
//! Wire format (reference `r2z.fromDatabase` + `halfUnserialize`):
//! `replaydata` → first-100-chars case swap → LZString → base64 → PSON,
//! then `inputs` is base64 big-endian `(u16 player, u32 frame, u8 bits)*`.

use super::avatar::Avatar;
use super::codec::{base64_decode, decode_state_string};
use super::map::MapFile;
use super::netmatch::{AdminFrame, NetPlayerMeta};
use super::simulation::{self, SimInput};
use serde_json::{json, Value};

/// One entry returned by `scripts/replay_get.php`.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct ReplayListEntry {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub replaydata: String,
    #[serde(default)]
    pub mapid: Value,
}

pub struct DecodedReplay {
    pub id: i64,
    /// Map name / author credits (`mn`, `ma`).
    pub mn: String,
    pub ma: String,
    /// Original map credits (`rxn`, `rxa`) when the map is a remix.
    pub rxn: String,
    pub rxa: String,
    /// End frame / map id recorded in the database entry.
    pub es: i64,
    pub mid: i64,
    /// Starting GameState (includes the map physics).
    pub state: Value,
    pub map: MapFile,
    pub game_settings: Value,
    pub metas: Vec<Option<NetPlayerMeta>>,
    /// inputs[lobby_id][frame] = bitmask (already `halfUnserialize`d).
    pub inputs: Vec<Vec<Option<u8>>>,
    pub admin_inputs: Vec<Option<AdminFrame>>,
}

struct BeReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BeReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        if end > self.buf.len() {
            return None;
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn decode_replay_inputs(s: &str) -> Result<Vec<Vec<Option<u8>>>, String> {
    let raw = base64_decode(s.as_bytes())?;
    let mut r = BeReader::new(&raw);
    let count = r.u16().ok_or("truncated replay inputs")? as usize;
    let mut out: Vec<Vec<Option<u8>>> = Vec::new();
    for _ in 0..count {
        let player = r.u16().ok_or("truncated replay inputs")? as usize;
        let frame = r.u32().ok_or("truncated replay inputs")? as usize;
        let bits = r.u8().ok_or("truncated replay inputs")?;
        if out.len() <= player {
            out.resize_with(player + 1, Vec::new);
        }
        if out[player].len() <= frame {
            out[player].resize(frame + 1, None);
        }
        out[player][frame] = Some(bits);
    }
    Ok(out)
}

fn map_from_state(state: &Value) -> Result<MapFile, String> {
    let doc = json!({
        "v": 15,
        "m": state.get("mm").cloned().unwrap_or_else(|| json!({})),
        "s": state.get("ms").cloned().unwrap_or_else(|| json!({})),
        "physics": state.get("physics").cloned().unwrap_or_else(|| json!({})),
        "spawns": [],
    });
    MapFile::load_str(&doc.to_string())
}

fn limited_credit(v: &Value, key: &str, fallback: &str) -> String {
    match v.get(key).and_then(Value::as_str) {
        Some(s) if s.chars().count() < 30 => s.to_string(),
        _ => fallback.to_string(),
    }
}

/// Decode one `replaydata` string, validating the same limits as the
/// reference client's background replay loader.
pub fn decode_replay(id: i64, replaydata: &str) -> Result<DecodedReplay, String> {
    let v = decode_state_string(replaydata)?;
    let state = v
        .get("startingState")
        .cloned()
        .filter(Value::is_object)
        .ok_or_else(|| "replay has no startingState".to_string())?;

    // Reference sanity checks: ppm in range, player names limited, <= 8 discs.
    let ppm = state
        .get("physics")
        .and_then(|p| p.get("ppm"))
        .and_then(Value::as_f64)
        .unwrap_or(15.0);
    if !(5.0..=30.0).contains(&ppm) {
        return Err(format!("replay ppm {} out of range", ppm));
    }
    let players = v
        .get("playerArray")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut metas: Vec<Option<NetPlayerMeta>> = Vec::with_capacity(players.len());
    for (i, p) in players.iter().enumerate() {
        if !p.is_object() {
            metas.push(None);
            continue;
        }
        let name = p
            .get("userName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if name.chars().count() > 25 {
            return Err("replay player name too long".into());
        }
        let team = p.get("team").and_then(Value::as_u64).unwrap_or(1) as u32;
        let avatar = match p.get("avatar") {
            Some(a) if a.is_object() => Avatar::from_value(a),
            _ => Avatar::default(),
        };
        metas.push(Some(NetPlayerMeta {
            id: i,
            user_name: name,
            team,
            avatar: Some(avatar),
        }));
    }
    let disc_count = state
        .get("discs")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|d| d.is_object()).count())
        .unwrap_or(0);
    if disc_count > 8 {
        return Err("replay has too many discs".into());
    }

    let inputs = match v.get("inputs") {
        Some(Value::String(s)) if !s.is_empty() => decode_replay_inputs(s)?,
        _ => Vec::new(),
    };
    let mut admin_inputs: Vec<Option<AdminFrame>> = Vec::new();
    if let Some(arr) = v.get("adminInputs").and_then(Value::as_array) {
        admin_inputs.resize_with(arr.len(), || None);
        for (i, a) in arr.iter().enumerate() {
            if a.is_object() {
                admin_inputs[i] = Some(AdminFrame::from_json(a));
            }
        }
    }

    let map = map_from_state(&state)?;
    let gs = v.get("gameSettings").cloned().unwrap_or_else(|| json!({}));

    Ok(DecodedReplay {
        id,
        mn: limited_credit(&v, "mn", "Unknown"),
        ma: limited_credit(&v, "ma", "Unknown"),
        rxn: limited_credit(&v, "rxn", ""),
        rxa: limited_credit(&v, "rxa", ""),
        es: v.get("es").and_then(Value::as_i64).unwrap_or(0),
        mid: v.get("mid").and_then(Value::as_i64).unwrap_or(-1),
        state,
        map,
        game_settings: gs,
        metas,
        inputs,
        admin_inputs,
    })
}

/// A replay being stepped at 30 Hz for the menu/login background.
///
/// The starting state's `physics` is already in normalized world units
/// (unlike a raw map file), so the state is stepped and drawn directly
/// instead of going through `MapFile` → `build_physics`.
pub struct ReplaySim {
    pub state: Value,
    pub game_settings: Value,
    pub metas: Vec<Option<NetPlayerMeta>>,
    pub map: MapFile,
    pub inputs: Vec<Vec<Option<u8>>>,
    pub admin_inputs: Vec<Option<AdminFrame>>,
    pub frame: u32,
    pub fte: i64,
    pub es: i64,
}

impl ReplaySim {
    pub fn new(rep: &DecodedReplay) -> Result<Self, String> {
        let fte = rep.state.get("fte").and_then(Value::as_i64).unwrap_or(-1);
        Ok(Self {
            state: rep.state.clone(),
            game_settings: rep.game_settings.clone(),
            metas: rep.metas.clone(),
            map: rep.map.clone(),
            inputs: rep.inputs.clone(),
            admin_inputs: rep.admin_inputs.clone(),
            frame: 0,
            fte,
            es: rep.es,
        })
    }

    /// Reference `D0j(frame)`: for each player the most recent input at or
    /// before `frame` stays held.
    fn inputs_at(&self, frame: u32, n: usize) -> Vec<Option<SimInput>> {
        let mut out = vec![None; n];
        for (p, hist) in self.inputs.iter().enumerate() {
            if p >= n || hist.is_empty() {
                continue;
            }
            let start = (frame as usize).min(hist.len() - 1);
            for f in (0..=start).rev() {
                if let Some(bits) = hist[f] {
                    out[p] = Some(SimInput::from_bits(bits));
                    break;
                }
            }
        }
        out
    }

    pub fn step(&mut self) {
        let n = self
            .state
            .get("discs")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        let inputs = self.inputs_at(self.frame, n);
        let admin = self
            .admin_inputs
            .get(self.frame as usize)
            .and_then(|a| a.as_ref())
            .map(|a| a.to_json())
            .unwrap_or_else(|| json!({}));
        self.state = simulation::step(&self.state, &inputs, &admin, &self.map, &self.game_settings);
        self.frame += 1;
        self.fte = self.state.get("fte").and_then(Value::as_i64).unwrap_or(-1);
    }

    /// Reference ends a replay when the state animation reports `fte == 0`
    /// or the recorded end frame `es` is reached.
    pub fn finished(&self) -> bool {
        self.fte == 0 || (self.es > 0 && self.frame as i64 >= self.es)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_reference_replay_fixture() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("work/replays_sample.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let v: Value = serde_json::from_str(&text).unwrap();
        let entries: Vec<ReplayListEntry> = serde_json::from_value(v["replays"].clone()).unwrap();
        assert!(!entries.is_empty());
        let first = decode_replay(entries[0].id, &entries[0].replaydata).unwrap();
        assert_eq!(first.mn, "Arrows Warzone #1");
        assert_eq!(first.ma, "GudStrat");
        assert_eq!(first.mid, 89168);
        assert_eq!(first.metas.len(), 3);
        assert!(first.metas[0].as_ref().unwrap().avatar.is_some());
        assert!(!first.inputs.is_empty());
        for e in &entries {
            let rep = decode_replay(e.id, &e.replaydata).unwrap();
            let mut sim = ReplaySim::new(&rep).unwrap();
            for _ in 0..10 {
                sim.step();
            }
            assert_eq!(sim.frame, 10);
        }
    }
}
