use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Account {
    pub id: u64,
    pub username: String,
    pub xp: u64,
    pub token: String,
    pub remember_token: String,
    /// Five skin slots; `active_avatar` indexes into this.
    pub avatars: Vec<Avatar>,
    pub active_avatar: usize,
    /// Raw serialized custom controls string from the API.
    pub controls: String,
    /// Raw `friends` payload from the login response.
    #[serde(default)]
    pub friends: Value,
    pub legacy_friends: String,
}

impl Account {
    pub fn avatar(&self) -> &Avatar {
        self.avatars
            .get(self.active_avatar)
            .or_else(|| self.avatars.first())
            .unwrap_or(&EMPTY_AVATAR)
    }

    pub fn avatar_mut(&mut self) -> &mut Avatar {
        if self.avatars.is_empty() {
            self.avatars.resize(5, Avatar::default());
        }
        let i = self.active_avatar.min(self.avatars.len() - 1);
        &mut self.avatars[i]
    }

    pub fn ensure_slots(&mut self) {
        while self.avatars.len() < 5 {
            self.avatars.push(Avatar::default());
        }
        self.avatars.truncate(5);
        self.active_avatar = self.active_avatar.min(4);
    }

    /// Reference `object.level`: `floor(sqrt(xp) / 10) + 1`.
    pub fn level(&self) -> u32 {
        ((self.xp as f64).sqrt() / 10.0).floor() as u32 + 1
    }

    pub(super) fn from_login(v: &Value) -> Result<Self, String> {
        check_result(v)?;
        let mut avatars = Vec::with_capacity(5);
        for i in 1..=5 {
            let key = format!("avatar{}", i);
            let s = jstr(v.get(&key));
            avatars.push(if s.is_empty() {
                Avatar::default()
            } else {
                Avatar::from_string(&s)
            });
        }
        // The primary `avatar` field overrides slot 1 when present.
        let primary = jstr(v.get("avatar"));
        if !primary.is_empty() {
            avatars[0] = Avatar::from_string(&primary);
        }
        let active = ju64(v.get("activeAvatarNumber")).saturating_sub(1).min(4) as usize;
        Ok(Account {
            id: ju64(v.get("id")),
            username: jstr(v.get("username")),
            xp: ju64(v.get("xp")),
            token: jstr(v.get("token")),
            remember_token: jstr(v.get("rememberToken")),
            avatars,
            active_avatar: active,
            controls: jstr(v.get("controls")),
            friends: v.get("friends").cloned().unwrap_or(Value::Null),
            legacy_friends: jstr(v.get("legacyFriends")),
        })
    }
}

static EMPTY_AVATAR: Avatar = Avatar {
    bc: 0x448aff,
    layers: Vec::new(),
};

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Room {
    #[serde(default)]
    pub id: Value,
    #[serde(default, deserialize_with = "null_default")]
    pub roomname: String,
    #[serde(default)]
    pub players: Value,
    #[serde(default)]
    pub maxplayers: Value,
    #[serde(default)]
    pub password: Value,
    #[serde(default, deserialize_with = "null_default")]
    pub mode_mo: String,
    #[serde(default, deserialize_with = "null_default")]
    pub mode_ga: String,
    #[serde(default)]
    pub minlevel: Value,
    #[serde(default)]
    pub maxlevel: Value,
    #[serde(default)]
    pub latitude: Value,
    #[serde(default)]
    pub longitude: Value,
    #[serde(default, deserialize_with = "null_default")]
    pub country: String,
    #[serde(default, deserialize_with = "null_default")]
    pub friends: Vec<String>,
    #[serde(default)]
    pub quick: Value,
    #[serde(default)]
    pub hidden: Value,
}

impl Room {
    pub fn id_string(&self) -> String {
        jstr(Some(&self.id))
    }
    pub fn players_u32(&self) -> u32 {
        ju64(Some(&self.players)) as u32
    }
    pub fn maxplayers_u32(&self) -> u32 {
        ju64(Some(&self.maxplayers)) as u32
    }
    pub fn password_required(&self) -> bool {
        ju64(Some(&self.password)) != 0
    }
    pub fn minlevel_u32(&self) -> u32 {
        ju64(Some(&self.minlevel)) as u32
    }
    pub fn maxlevel_u32(&self) -> u32 {
        ju64(Some(&self.maxlevel)) as u32
    }
    pub fn latitude_f64(&self) -> f64 {
        jf64(Some(&self.latitude))
    }
    pub fn longitude_f64(&self) -> f64 {
        jf64(Some(&self.longitude))
    }
    pub fn mode_label(&self) -> &'static str {
        match self.mode_mo.as_str() {
            "b" => "Classic",
            "bs" => "Simple",
            "sp" => "Grapple",
            "ar" => "Arrows",
            "ard" => "Death Arrows",
            "v" => "VTOL",
            "f" => "Football",
            _ => "Other",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct RoomFriend {
    #[serde(default)]
    pub roomid: Value,
    #[serde(default)]
    pub name: String,
}

impl RoomFriend {
    pub fn room_id_string(&self) -> String {
        jstr(Some(&self.roomid))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct RoomList {
    #[serde(default, deserialize_with = "null_default")]
    pub rooms: Vec<Room>,
    #[serde(default, deserialize_with = "null_default")]
    pub friends: Vec<RoomFriend>,
    #[serde(default)]
    pub lat: Value,
    #[serde(default)]
    pub long: Value,
    #[serde(default, deserialize_with = "null_default")]
    pub city: String,
    #[serde(default, deserialize_with = "null_default")]
    pub country: String,
    #[serde(default, deserialize_with = "null_default")]
    pub createserver: String,
}

impl RoomList {
    pub fn latitude(&self) -> f64 {
        jf64(Some(&self.lat))
    }

    pub fn longitude(&self) -> f64 {
        jf64(Some(&self.long))
    }

    /// Reference only overwrites the cached location when the server sends a
    /// non-empty `lat` / `long` string.
    pub fn lat_opt(&self) -> Option<f64> {
        match &self.lat {
            Value::Number(n) => n.as_f64(),
            Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn long_opt(&self) -> Option<f64> {
        match &self.long {
            Value::Number(n) => n.as_f64(),
            Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok(),
            _ => None,
        }
    }

    /// Reference room-list ordering: rooms with at least one friend first
    /// (`distanceSort -= 99999`), then ascending by rounded distance from the
    /// user's location.
    pub fn sorted_rooms(&self, lat: f64, long: f64, miles: bool) -> Vec<Room> {
        let mut items: Vec<(f64, usize, Room)> = self
            .rooms
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, mut r)| {
                let names: Vec<String> = self
                    .friends
                    .iter()
                    .filter(|f| f.room_id_string() == r.id_string())
                    .map(|f| f.name.clone())
                    .collect();
                if !names.is_empty() {
                    r.friends = names;
                }
                let dist = lat_lng_distance(lat, long, r.latitude_f64(), r.longitude_f64(), miles);
                let has_friend = !r.friends.is_empty();
                let sort = if has_friend { dist - 99999.0 } else { dist };
                (sort, i, r)
            })
            .collect();
        items.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
        items.into_iter().map(|(_, _, r)| r).collect()
    }
}

/// Reference `object.getLatLngDistance`: rounded great-circle distance in km
/// (or miles when the user's country is GB/US).
pub fn lat_lng_distance(lat1: f64, long1: f64, lat2: f64, long2: f64, miles: bool) -> f64 {
    let deg = std::f64::consts::PI / 180.0;
    let lat1 = lat1 * deg;
    let long1 = long1 * deg;
    let lat2 = lat2 * deg;
    let long2 = long2 * deg;
    let dlat = lat2 - lat1;
    let dlong = long2 - long1;
    let a = (dlat / 2.0).sin() * (dlat / 2.0).sin()
        + lat1.cos() * lat2.cos() * (dlong / 2.0).sin() * (dlong / 2.0).sin();
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    let d = 6372.797 * c;
    let d = if miles { d * 0.621371192 } else { d };
    d.round()
}

#[derive(Clone, Debug, Default)]
pub struct RoomAddress {
    pub id: String,
    pub address: String,
    pub server: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PlayerCounts {
    #[serde(default)]
    pub bonk: serde_json::Map<String, Value>,
    #[serde(default)]
    pub car: serde_json::Map<String, Value>,
}

impl PlayerCounts {
    pub fn bonk_count(&self, key: &str) -> u64 {
        self.bonk.get(key).map(|v| ju64(Some(v))).unwrap_or(0)
    }
    pub fn total_bonk(&self) -> u64 {
        [
            "quick_classic",
            "quick_arrows",
            "quick_grapple",
            "quick_simple",
            "custom",
        ]
        .iter()
        .map(|k| self.bonk_count(k))
        .sum()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MapEntry {
    #[serde(default)]
    pub id: Value,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub authorname: String,
    #[serde(default)]
    pub leveldata: String,
    #[serde(default)]
    pub publisheddate: String,
    #[serde(default)]
    pub vu: Value,
    #[serde(default)]
    pub vd: Value,
    #[serde(default)]
    pub published: Value,
    /// Map database version: 1 = legacy BONK 1 string format, 2 = current.
    #[serde(default)]
    pub dbv: Value,
}

impl MapEntry {
    pub fn id_string(&self) -> String {
        jstr(Some(&self.id))
    }
    pub fn is_published(&self) -> bool {
        ju64(Some(&self.published)) == 1
    }
    pub fn upvotes(&self) -> u32 {
        ju64(Some(&self.vu)) as u32
    }
    pub fn downvotes(&self) -> u32 {
        ju64(Some(&self.vd)) as u32
    }
    /// Legacy BONK 1 maps use a different (AMF) level format that this
    /// client cannot decode.
    pub fn is_old_format(&self) -> bool {
        ju64(Some(&self.dbv)) == 1
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MapList {
    #[serde(default)]
    pub maps: Vec<MapEntry>,
    #[serde(default)]
    pub more: Value,
}

impl MapList {
    pub fn has_more(&self) -> bool {
        match &self.more {
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_u64().unwrap_or(0) != 0,
            Value::String(s) => !s.is_empty() && s != "0" && s != "false",
            _ => false,
        }
    }
}
