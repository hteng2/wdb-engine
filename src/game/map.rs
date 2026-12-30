//! Complete bonk.io map model: JSON maps plus database maps decoded through
//! the binary codec in `codec.rs`.

use serde::Deserialize;
use std::path::Path;

pub const MAP_VERSION: i16 = 15;

#[derive(Debug, Clone, Copy, Default)]
pub struct MapPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Point {
    Arr([f64; 2]),
    Obj { x: f64, y: f64 },
}

impl Point {
    pub fn vec(&self) -> MapPoint {
        match self {
            Point::Arr([x, y]) => MapPoint { x: *x, y: *y },
            Point::Obj { x, y } => MapPoint { x: *x, y: *y },
        }
    }
    pub fn new(x: f64, y: f64) -> Self {
        Point::Arr([x, y])
    }
}

impl Default for Point {
    fn default() -> Self {
        Point::Arr([0.0, 0.0])
    }
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default)]
pub struct MapFile {
    pub version: i16,
    pub meta: Meta,
    pub settings: MapSettings,
    pub physics: Physics,
    pub spawns: Vec<Spawn>,
    pub cap_zones: Vec<CapZone>,
    /// Original JSON `m` / `s` values, preserved because the reference state
    /// copies them verbatim (without filling in missing keys).
    pub raw_meta: serde_json::Value,
    pub raw_settings: serde_json::Value,
    /// Lazily cached normalized map physics JSON (round-reset template).
    pub(crate) cached_normalized_physics: std::sync::OnceLock<std::sync::Arc<serde_json::Value>>,
    /// Lazily cached typed physics state for round resets.
    pub(crate) cached_reset_physics: std::sync::OnceLock<crate::game::simulation::PhysicsState>,
}

#[derive(Deserialize, Default)]
struct MapFileFields {
    #[serde(rename = "v", default)]
    version: i16,
    #[serde(rename = "m", default)]
    meta: Meta,
    #[serde(rename = "s", default)]
    settings: MapSettings,
    #[serde(default)]
    physics: Physics,
    #[serde(default)]
    spawns: Vec<Spawn>,
    #[serde(rename = "capZones", default)]
    cap_zones: Vec<CapZone>,
}

impl<'de> Deserialize<'de> for MapFile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        let f: MapFileFields =
            serde_json::from_value(raw.clone()).map_err(<D::Error as serde::de::Error>::custom)?;
        let raw_m = raw.get("m").cloned().unwrap_or(serde_json::Value::Null);
        let raw_s = raw.get("s").cloned().unwrap_or(serde_json::Value::Null);
        Ok(MapFile {
            version: f.version,
            meta: f.meta,
            settings: f.settings,
            physics: f.physics,
            spawns: f.spawns,
            cap_zones: f.cap_zones,
            raw_meta: raw_m,
            raw_settings: raw_s,
            cached_normalized_physics: std::sync::OnceLock::new(),
            cached_reset_physics: std::sync::OnceLock::new(),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Meta {
    #[serde(rename = "n", default)]
    pub name: String,
    #[serde(rename = "a", default)]
    pub author: String,
    #[serde(rename = "dbv", default)]
    pub db_version: i32,
    #[serde(rename = "dbid", default = "minus_one")]
    pub db_id: i32,
    #[serde(rename = "authid", default = "minus_one")]
    pub author_id: i32,
    #[serde(default)]
    pub date: String,
    #[serde(rename = "rxid", default)]
    pub remix_id: u32,
    #[serde(rename = "rxn", default)]
    pub remix_name: String,
    #[serde(rename = "rxa", default)]
    pub remix_author: String,
    #[serde(rename = "rxdb", default = "one_i16")]
    pub remix_db_version: i16,
    #[serde(rename = "cr", default)]
    pub contributors: Vec<String>,
    #[serde(rename = "pub", default)]
    pub published: bool,
    #[serde(rename = "mo", default)]
    pub mode: String,
    #[serde(rename = "vu", default)]
    pub upvotes: u32,
    #[serde(rename = "vd", default)]
    pub downvotes: u32,
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            name: String::new(),
            author: String::new(),
            db_version: 2,
            db_id: -1,
            author_id: -1,
            date: String::new(),
            remix_id: 0,
            remix_name: String::new(),
            remix_author: String::new(),
            remix_db_version: 1,
            contributors: Vec::new(),
            published: false,
            mode: String::new(),
            upvotes: 0,
            downvotes: 0,
        }
    }
}

fn minus_one() -> i32 {
    -1
}
fn one_i16() -> i16 {
    1
}

#[derive(Debug, Clone, Deserialize)]
pub struct MapSettings {
    /// Respawn after death is allowed (wire key `re`).
    #[serde(rename = "re", default)]
    pub respawn: bool,
    /// Players do not collide with each other (wire key `nc`).
    #[serde(rename = "nc", default)]
    pub no_collide: bool,
    /// Physics solver quality: 1 = 2/6 iterations, 2 = 15/15 (wire key `pq`).
    #[serde(rename = "pq", default = "one_i16")]
    pub physics_quality: i16,
    /// Editor grid snapping size (wire key `gd`).
    #[serde(rename = "gd", default = "default_gd")]
    pub grid_size: f64,
    /// Movement force is 20 instead of 12 (legacy `discAllForce == 20`, key `fl`).
    #[serde(rename = "fl", default)]
    pub disc_force_boost: bool,
}

fn default_gd() -> f64 {
    25.0
}

impl Default for MapSettings {
    fn default() -> Self {
        Self {
            respawn: false,
            no_collide: false,
            physics_quality: 1,
            grid_size: default_gd(),
            disc_force_boost: false,
        }
    }
}

fn default_ppm() -> f64 {
    12.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct Physics {
    #[serde(default = "default_ppm")]
    pub ppm: f64,
    #[serde(default)]
    pub shapes: Vec<Shape>,
    #[serde(default)]
    pub fixtures: Vec<Fixture>,
    #[serde(default)]
    pub bodies: Vec<Body>,
    /// Body draw order; first entry is drawn on top (wire key `bro`).
    #[serde(rename = "bro", default)]
    pub draw_order: Vec<i16>,
    #[serde(default)]
    pub joints: Vec<Joint>,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            ppm: default_ppm(),
            shapes: Vec::new(),
            fixtures: Vec::new(),
            bodies: Vec::new(),
            draw_order: Vec::new(),
            joints: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Shape {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(rename = "w", default)]
    pub width: f64,
    #[serde(rename = "h", default)]
    pub height: f64,
    #[serde(rename = "r", default)]
    pub radius: f64,
    #[serde(rename = "v", default)]
    pub vertices: Vec<Point>,
    #[serde(rename = "s", default = "one")]
    pub scale: f64,
    #[serde(rename = "a", default)]
    pub angle: f64,
    #[serde(rename = "c", default)]
    pub center: Point,
    #[serde(rename = "sk", default)]
    pub shrinks: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Fixture {
    #[serde(rename = "sh", default)]
    pub shape: i16,
    #[serde(rename = "n", default)]
    pub name: String,
    #[serde(rename = "f", default)]
    pub color: Option<u32>,
    #[serde(rename = "d", default)]
    pub death: bool,
    #[serde(rename = "np", default)]
    pub no_physics: bool,
    #[serde(rename = "ng", default)]
    pub no_grapple: bool,
    #[serde(rename = "ig", default)]
    pub inner_grapple: bool,
    #[serde(rename = "re", default)]
    pub restitution: Option<f64>,
    #[serde(rename = "fr", default)]
    pub friction: Option<f64>,
    #[serde(rename = "de", default)]
    pub density: Option<f64>,
    /// Fixture-player friction override (`fp`): inherits from body when absent.
    #[serde(rename = "fp", default)]
    pub friction_players: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct Body {
    pub position: Point,
    pub angle: f64,
    pub velocity: Point,
    pub angular_velocity: f64,
    pub constant_force: Option<ConstantForce>,
    pub fixtures: Vec<i16>,
    pub force_zone: ForceZone,
    pub props: BodyProps,
    /// Original JSON object, preserved so map normalization can mirror the
    /// reference's in-place mutation of the raw body structure (notably the
    /// untouched `s`/`fz` key sets).
    pub raw: serde_json::Value,
}

#[derive(Deserialize, Default)]
struct BodyFields {
    #[serde(rename = "p", default)]
    position: Point,
    #[serde(rename = "a", default)]
    angle: f64,
    #[serde(rename = "lv", default)]
    velocity: Point,
    #[serde(rename = "av", default)]
    angular_velocity: f64,
    #[serde(rename = "cf", default)]
    constant_force: Option<ConstantForce>,
    #[serde(rename = "fx", default)]
    fixtures: Vec<i16>,
    #[serde(rename = "fz", default)]
    force_zone: ForceZone,
    #[serde(rename = "s", default)]
    props: BodyProps,
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        let f: BodyFields =
            serde_json::from_value(raw.clone()).map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Body {
            position: f.position,
            angle: f.angle,
            velocity: f.velocity,
            angular_velocity: f.angular_velocity,
            constant_force: f.constant_force,
            fixtures: f.fixtures,
            force_zone: f.force_zone,
            props: f.props,
            raw,
        })
    }
}

/// Force zone applied to bodies inside a platform (map versions 14/15).
#[derive(Debug, Clone, Deserialize)]
pub struct ForceZone {
    #[serde(rename = "on", default)]
    pub enabled: bool,
    #[serde(rename = "x", default)]
    pub force_x: f64,
    #[serde(rename = "y", default)]
    pub force_y: f64,
    #[serde(rename = "d", default)]
    pub affects_discs: bool,
    #[serde(rename = "p", default)]
    pub affects_platforms: bool,
    #[serde(rename = "a", default)]
    pub affects_arrows: bool,
    /// 0 = constant, 1 = constant rotated with body, 2/3 = radial ±
    #[serde(rename = "t", default)]
    pub force_type: i16,
    /// Strength for radial force types.
    #[serde(rename = "cf", default)]
    pub radial_force: f64,
}

impl Default for ForceZone {
    fn default() -> Self {
        // Reference `Y.getNewBody()` defaults: `d`, `p` and `a` are true even
        // when the force zone is off.
        Self {
            enabled: false,
            force_x: 0.0,
            force_y: 0.0,
            affects_discs: true,
            affects_platforms: true,
            affects_arrows: true,
            force_type: 0,
            radial_force: 0.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ConstantForce {
    #[serde(rename = "x", default)]
    pub force_x: f64,
    #[serde(rename = "y", default)]
    pub force_y: f64,
    /// True = absolute world direction, false = relative to body angle.
    #[serde(rename = "w", default)]
    pub world_space: bool,
    #[serde(rename = "ct", default)]
    pub torque: f64,
}

fn default_body_kind() -> String {
    "s".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct BodyProps {
    #[serde(rename = "type", default = "default_body_kind")]
    pub kind: String,
    #[serde(rename = "n", default)]
    pub name: String,
    #[serde(rename = "de", default)]
    pub density: Option<f64>,
    #[serde(rename = "re", default)]
    pub restitution: Option<f64>,
    #[serde(rename = "fric", default)]
    pub friction: Option<f64>,
    #[serde(rename = "fricp", default)]
    pub friction_players: bool,
    #[serde(rename = "ld", default)]
    pub linear_damping: Option<f64>,
    #[serde(rename = "ad", default)]
    pub angular_damping: Option<f64>,
    #[serde(rename = "fr", default)]
    pub fixed_rotation: bool,
    #[serde(rename = "bu", default)]
    pub anti_tunnel: bool,
    #[serde(rename = "f_p", default)]
    pub collide_players: Option<bool>,
    #[serde(rename = "f_1", default)]
    pub collide_group_a: Option<bool>,
    #[serde(rename = "f_2", default)]
    pub collide_group_b: Option<bool>,
    #[serde(rename = "f_3", default)]
    pub collide_group_c: Option<bool>,
    #[serde(rename = "f_4", default)]
    pub collide_group_d: Option<bool>,
    #[serde(rename = "f_c", default)]
    pub collide_group: Option<i16>,
}

impl Default for BodyProps {
    fn default() -> Self {
        Self {
            kind: default_body_kind(),
            name: String::new(),
            density: None,
            restitution: None,
            friction: None,
            friction_players: false,
            linear_damping: None,
            angular_damping: None,
            fixed_rotation: false,
            anti_tunnel: false,
            collide_players: None,
            collide_group_a: None,
            collide_group_b: None,
            collide_group_c: None,
            collide_group_d: None,
            collide_group: None,
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct JointDef {
    #[serde(rename = "fh", default)]
    pub frequency_hz: f64,
    #[serde(rename = "dr", default)]
    pub damping_ratio: f64,
    #[serde(rename = "cc", default)]
    pub collide_connected: bool,
    #[serde(rename = "bf", default)]
    pub break_force: f64,
    /// Draw the joint line in the editor/renderer.
    #[serde(rename = "dl", default = "default_true")]
    pub draw_line: bool,
    #[serde(rename = "la", default)]
    pub lower_angle: f64,
    #[serde(rename = "ua", default)]
    pub upper_angle: f64,
    #[serde(rename = "mmt", default)]
    pub max_motor_torque: f64,
    #[serde(rename = "ms", default)]
    pub motor_speed: f64,
    #[serde(rename = "el", default)]
    pub enable_limit: bool,
    #[serde(rename = "em", default)]
    pub enable_motor: bool,
    /// Reverse motor direction at translation limits.
    #[serde(rename = "cd", default)]
    pub auto_reverse: bool,
    #[serde(rename = "lt", default)]
    pub lower_translation: f64,
    #[serde(rename = "ut", default)]
    pub upper_translation: f64,
    #[serde(rename = "mmf", default)]
    pub max_motor_force: f64,
}

impl Default for JointDef {
    fn default() -> Self {
        Self {
            frequency_hz: 0.0,
            damping_ratio: 0.0,
            collide_connected: false,
            break_force: 0.0,
            draw_line: true,
            lower_angle: 0.0,
            upper_angle: 0.0,
            max_motor_torque: 0.0,
            motor_speed: 0.0,
            enable_limit: false,
            enable_motor: false,
            auto_reverse: false,
            lower_translation: 0.0,
            upper_translation: 0.0,
            max_motor_force: 0.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Joint {
    pub kind: String,
    pub name: String,
    pub body_a: Option<i32>,
    pub body_b: Option<i32>,
    pub local_anchor_a: Point,
    pub local_anchor_b: Point,
    pub def: JointDef,
    pub p_anchor_x: f64,
    pub p_anchor_y: f64,
    pub p_angle: f64,
    pub p_max_motor_force: f64,
    pub p_lower_limit: f64,
    pub p_upper_limit: f64,
    pub p_half_length: f64,
    pub p_motor_speed: f64,
    pub s_anchor_x: f64,
    pub s_anchor_y: f64,
    pub s_max_motor_force: f64,
    pub s_half_length: f64,
    pub gear_joint_a: i16,
    pub gear_joint_b: i16,
    pub gear_ratio: f64,
    pub axis: Point,
    pub change_side: i32,
    /// Original JSON object, preserved so map normalization can mirror the
    /// reference's in-place mutation of the raw joint structure.
    pub raw: serde_json::Value,
}

impl<'de> Deserialize<'de> for Joint {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = serde_json::Value::deserialize(deserializer)?;
        let obj = raw
            .as_object()
            .ok_or_else(|| <D::Error as serde::de::Error>::custom("joint must be an object"))?;
        macro_rules! field {
            ($key:expr, $ty:ty, $default:expr) => {
                match obj.get($key) {
                    Some(v) if !v.is_null() => serde_json::from_value::<$ty>(v.clone())
                        .map_err(<D::Error as serde::de::Error>::custom)?,
                    _ => $default,
                }
            };
        }
        Ok(Joint {
            kind: field!("type", String, String::new()),
            name: field!("n", String, String::new()),
            body_a: field!("ba", Option<i32>, None),
            body_b: field!("bb", Option<i32>, None),
            local_anchor_a: field!("aa", Point, Point::default()),
            local_anchor_b: field!("ab", Point, Point::default()),
            def: field!("d", JointDef, JointDef::default()),
            p_anchor_x: field!("pax", f64, 0.0),
            p_anchor_y: field!("pay", f64, 0.0),
            p_angle: field!("pa", f64, 0.0),
            p_max_motor_force: field!("pf", f64, 0.0),
            p_lower_limit: field!("pl", f64, 0.0),
            p_upper_limit: field!("pu", f64, 0.0),
            p_half_length: field!("plen", f64, 0.0),
            p_motor_speed: field!("pms", f64, 0.0),
            s_anchor_x: field!("sax", f64, 0.0),
            s_anchor_y: field!("say", f64, 0.0),
            s_max_motor_force: field!("sf", f64, 0.0),
            s_half_length: field!("slen", f64, 0.0),
            gear_joint_a: field!("ja", i16, 0),
            gear_joint_b: field!("jb", i16, 0),
            gear_ratio: field!("r", f64, 0.0),
            axis: field!("axa", Point, Point::default()),
            change_side: field!("cs", i32, 0),
            raw,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Spawn {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub xv: f64,
    #[serde(default)]
    pub yv: f64,
    #[serde(default)]
    pub priority: f64,
    #[serde(rename = "r", default)]
    pub red: Option<bool>,
    #[serde(rename = "b", default)]
    pub blue: Option<bool>,
    #[serde(rename = "gr", default)]
    pub green: Option<bool>,
    #[serde(rename = "ye", default)]
    pub yellow: Option<bool>,
    #[serde(rename = "f", default)]
    pub ffa: Option<bool>,
    #[serde(rename = "n", default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CapZone {
    #[serde(rename = "n", default)]
    pub name: String,
    #[serde(rename = "ty", default = "one_i16")]
    pub zone_type: i16,
    #[serde(rename = "l", default = "ten")]
    pub capture_time: f64,
    #[serde(rename = "i", default = "minus_one")]
    pub fixture: i32,
}

fn ten() -> f64 {
    10.0
}

impl MapFile {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path.display(), e))?;
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {}", path.display(), e))
    }

    pub fn load_str(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// Database-format JSON object (reference `decodeFromDatabase` output /
    /// map JSON file shape). Lobby `informInLobby` sends this form in `gs.map`.
    pub fn to_db_json(&self) -> serde_json::Value {
        use serde_json::json;
        let mut shapes = Vec::with_capacity(self.physics.shapes.len());
        for s in &self.physics.shapes {
            let c = s.center.vec();
            let v = match s.kind.as_str() {
                "ci" => json!({
                    "type": "ci", "r": s.radius, "c": [c.x, c.y], "sk": s.shrinks,
                }),
                "po" => json!({
                    "type": "po",
                    "v": s.vertices.iter().map(|p| { let q = p.vec(); [q.x, q.y] }).collect::<Vec<_>>(),
                    "s": s.scale, "a": s.angle, "c": [c.x, c.y],
                }),
                "ch" => json!({
                    "type": "ch",
                    "v": s.vertices.iter().map(|p| { let q = p.vec(); [q.x, q.y] }).collect::<Vec<_>>(),
                    "s": s.scale, "a": s.angle, "c": [c.x, c.y], "l": false, "sk": s.shrinks,
                }),
                _ => json!({
                    "type": "bx", "w": s.width, "h": s.height, "c": [c.x, c.y], "a": s.angle, "sk": s.shrinks,
                }),
            };
            shapes.push(v);
        }
        let mut fixtures = Vec::with_capacity(self.physics.fixtures.len());
        for f in &self.physics.fixtures {
            fixtures.push(json!({
                "sh": f.shape,
                "n": f.name,
                "fr": f.friction,
                "fp": f.friction_players,
                "re": f.restitution,
                "de": f.density,
                "f": f.color.unwrap_or(0x4f7cac),
                "d": f.death,
                "np": f.no_physics,
                "ng": f.no_grapple,
                "ig": f.inner_grapple,
            }));
        }
        let bodies: Vec<serde_json::Value> = self
            .physics
            .bodies
            .iter()
            .map(|b| {
                if b.raw.is_object() {
                    b.raw.clone()
                } else {
                    json!({})
                }
            })
            .collect();
        let joints: Vec<serde_json::Value> = self
            .physics
            .joints
            .iter()
            .map(|j| {
                if j.raw.is_object() {
                    j.raw.clone()
                } else {
                    json!({})
                }
            })
            .collect();
        let spawns: Vec<serde_json::Value> = self
            .spawns
            .iter()
            .map(|s| {
                json!({
                    "x": s.x, "y": s.y, "xv": s.xv, "yv": s.yv,
                    "priority": s.priority,
                    "r": s.red.unwrap_or(false),
                    "b": s.blue.unwrap_or(false),
                    "gr": s.green.unwrap_or(false),
                    "ye": s.yellow.unwrap_or(false),
                    "f": s.ffa.unwrap_or(false),
                    "n": s.name,
                })
            })
            .collect();
        let cap_zones: Vec<serde_json::Value> = self
            .cap_zones
            .iter()
            .map(|c| json!({"n": c.name, "ty": c.zone_type, "l": c.capture_time, "i": c.fixture}))
            .collect();
        json!({
            "v": self.version,
            "s": {
                "re": self.settings.respawn,
                "nc": self.settings.no_collide,
                "pq": self.settings.physics_quality,
                "gd": self.settings.grid_size,
                "fl": self.settings.disc_force_boost,
            },
            "physics": {
                "shapes": shapes,
                "fixtures": fixtures,
                "bodies": bodies,
                "bro": self.physics.draw_order,
                "joints": joints,
                "ppm": self.physics.ppm,
            },
            "spawns": spawns,
            "capZones": cap_zones,
            "m": {
                "a": self.meta.author,
                "n": self.meta.name,
                "dbv": self.meta.db_version,
                "dbid": self.meta.db_id,
                "authid": self.meta.author_id,
                "date": self.meta.date,
                "rxid": self.meta.remix_id,
                "rxn": self.meta.remix_name,
                "rxa": self.meta.remix_author,
                "rxdb": self.meta.remix_db_version,
                "cr": self.meta.contributors,
                "pub": self.meta.published,
                "mo": self.meta.mode,
                "vu": self.meta.upvotes,
                "vd": self.meta.downvotes,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_arrays_and_objects() {
        let json = r#"{
            "v": 15,
            "m": {"n": "Test", "a": "me"},
            "physics": {
                "ppm": 12,
                "shapes": [
                    {"type": "bx", "w": 1, "h": 2, "c": [3, 4], "a": 0.5},
                    {"type": "ci", "r": 5, "c": {"x": 1, "y": 2}}
                ],
                "fixtures": [
                    {"sh": 0, "f": 123, "d": true},
                    {"sh": 1}
                ],
                "bodies": [
                    {"p": [10, 20], "fx": [0, 1], "s": {"type": "s", "n": "b"}}
                ],
                "joints": [{"type": "d", "ba": 0, "bb": -1, "aa": [1, 2], "ab": [0, 0]}]
            },
            "spawns": [{"x": 1, "y": 2, "r": true, "priority": 5}],
            "capZones": [{"n": "Cap", "ty": 2, "l": 5, "i": 1}]
        }"#;
        let map: MapFile = serde_json::from_str(json).unwrap();
        assert_eq!(map.physics.ppm, 12.0);
        assert_eq!(map.physics.shapes.len(), 2);
        assert_eq!(map.physics.shapes[0].width, 1.0);
        assert_eq!(map.physics.shapes[1].center.vec().x, 1.0);
        assert!(map.physics.fixtures[0].death);
        assert_eq!(map.physics.bodies[0].fixtures, vec![0, 1]);
        assert_eq!(map.spawns[0].x, 1.0);
        assert_eq!(map.cap_zones[0].zone_type, 2);
        assert_eq!(map.physics.joints.len(), 1);
        assert!(map.spawns[0].red == Some(true));
    }
}
