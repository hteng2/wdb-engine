use super::*;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct SavedSession {
    #[serde(default)]
    pub(super) remember_token: String,
    #[serde(default)]
    pub(super) username: String,
    #[serde(default)]
    pub(super) avatars: Vec<Avatar>,
    #[serde(default)]
    pub(super) active_avatar: usize,
    #[serde(default = "default_bind_names")]
    pub(super) binds: [String; 6],
    #[serde(default = "default_framerate")]
    pub(super) framerate: u32,
}

pub(super) fn default_framerate() -> u32 {
    60
}

/// Configurable in-game controls, in the order the Controls screen lists them.
pub(super) const BIND_ACTIONS: [&str; 6] = [
    "Move left",
    "Move right",
    "Move up",
    "Move down",
    "Heavy / kick",
    "Special / grapple",
];

pub(super) fn default_binds() -> [KeyCode; 6] {
    [
        KeyCode::J,
        KeyCode::L,
        KeyCode::I,
        KeyCode::K,
        KeyCode::F,
        KeyCode::D,
    ]
}

pub(super) fn default_bind_names() -> [String; 6] {
    default_binds().map(|k| format!("{k:?}"))
}

pub(super) const BINDABLE_KEYS: &[KeyCode] = &[
    KeyCode::A,
    KeyCode::B,
    KeyCode::C,
    KeyCode::D,
    KeyCode::E,
    KeyCode::F,
    KeyCode::G,
    KeyCode::H,
    KeyCode::I,
    KeyCode::J,
    KeyCode::K,
    KeyCode::L,
    KeyCode::M,
    KeyCode::N,
    KeyCode::O,
    KeyCode::P,
    KeyCode::Q,
    KeyCode::R,
    KeyCode::S,
    KeyCode::T,
    KeyCode::U,
    KeyCode::V,
    KeyCode::W,
    KeyCode::X,
    KeyCode::Y,
    KeyCode::Z,
    KeyCode::Key0,
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
    KeyCode::Space,
    KeyCode::Enter,
    KeyCode::Tab,
    KeyCode::Backspace,
    KeyCode::Up,
    KeyCode::Down,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::LeftShift,
    KeyCode::RightShift,
    KeyCode::LeftControl,
    KeyCode::RightControl,
    KeyCode::LeftAlt,
    KeyCode::RightAlt,
    KeyCode::F1,
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
    KeyCode::F7,
    KeyCode::F8,
    KeyCode::F9,
    KeyCode::F10,
    KeyCode::F11,
    KeyCode::F12,
    KeyCode::Minus,
    KeyCode::Equal,
    KeyCode::Comma,
    KeyCode::Period,
    KeyCode::Slash,
    KeyCode::Semicolon,
    KeyCode::Apostrophe,
    KeyCode::LeftBracket,
    KeyCode::RightBracket,
    KeyCode::Backslash,
    KeyCode::GraveAccent,
];

pub(super) fn key_from_name(name: &str) -> Option<KeyCode> {
    BINDABLE_KEYS
        .iter()
        .copied()
        .find(|k| format!("{k:?}") == name)
}

pub(super) fn key_label(k: KeyCode) -> String {
    match k {
        KeyCode::Key0 => "0".into(),
        KeyCode::Key1 => "1".into(),
        KeyCode::Key2 => "2".into(),
        KeyCode::Key3 => "3".into(),
        KeyCode::Key4 => "4".into(),
        KeyCode::Key5 => "5".into(),
        KeyCode::Key6 => "6".into(),
        KeyCode::Key7 => "7".into(),
        KeyCode::Key8 => "8".into(),
        KeyCode::Key9 => "9".into(),
        other => format!("{other:?}"),
    }
}

/// Category selected from the host map picker dropdown. Mirrors the
/// reference Level Select window's category list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MapCategory {
    Picks,
    Hot,
    DeathArrows,
    MyMaps,
    MyFavs,
    B1TopRated,
    B1CommunityPicks,
    B1MyMaps,
    B1MyFavs,
    Local,
    Search,
}

/// Dropdown options in the reference window's order.
pub(super) const MAP_PICKER_CATEGORIES: [MapCategory; 10] = [
    MapCategory::Picks,
    MapCategory::Hot,
    MapCategory::DeathArrows,
    MapCategory::MyMaps,
    MapCategory::MyFavs,
    MapCategory::B1TopRated,
    MapCategory::B1CommunityPicks,
    MapCategory::B1MyMaps,
    MapCategory::B1MyFavs,
    MapCategory::Local,
];

impl MapCategory {
    pub(super) fn label(self) -> &'static str {
        match self {
            MapCategory::Picks => "PICKS",
            MapCategory::Hot => "HOT",
            MapCategory::DeathArrows => "DEATH ARROWS",
            MapCategory::MyMaps => "MY MAPS",
            MapCategory::MyFavs => "MY FAVS",
            MapCategory::B1TopRated => "BONK 1: TOP RATED",
            MapCategory::B1CommunityPicks => "BONK 1: COMMUNITY PICKS",
            MapCategory::B1MyMaps => "BONK 1: MY MAPS",
            MapCategory::B1MyFavs => "BONK 1: MY FAVS",
            MapCategory::Local => "LOCAL MAPS",
            MapCategory::Search => "SEARCH RESULTS",
        }
    }

    pub(super) fn needs_login(self) -> bool {
        matches!(
            self,
            MapCategory::MyMaps
                | MapCategory::MyFavs
                | MapCategory::B1MyMaps
                | MapCategory::B1MyFavs
        )
    }

    pub(super) fn is_b1(self) -> bool {
        matches!(
            self,
            MapCategory::B1TopRated
                | MapCategory::B1CommunityPicks
                | MapCategory::B1MyMaps
                | MapCategory::B1MyFavs
        )
    }

    pub(super) fn supports_hotness(self) -> bool {
        matches!(self, MapCategory::Hot | MapCategory::DeathArrows)
    }
}

#[derive(Clone)]
pub(super) enum MapPickerSource {
    Local(usize),
    Online { leveldata: String },
}

#[derive(Clone)]
pub(super) struct MapPickerItem {
    pub(super) name: String,
    pub(super) author: String,
    pub(super) mode: String,
    pub(super) votes: Option<(u32, u32)>,
    pub(super) date: String,
    pub(super) source: MapPickerSource,
    pub(super) preview_key: String,
}

pub(super) enum ApiResult {
    Login {
        register: bool,
        res: Result<Account, String>,
        remember: bool,
    },
    AutoLogin {
        res: Result<Account, String>,
    },
    SaveAvatar {
        slot: usize,
        res: Result<(), String>,
    },
    SetActive {
        slot: usize,
        res: Result<(), String>,
    },
    Rooms {
        res: Result<RoomList, String>,
    },
    Counts {
        res: Result<PlayerCounts, String>,
    },
    GameConnected {
        res: Result<GameClient, String>,
    },
    Friends {
        res: Result<serde_json::Value, String>,
    },
    MapList {
        res: Result<MapList, String>,
        page: u32,
        gen: u64,
    },
    Replays {
        res: Result<Vec<DecodedReplay>, String>,
    },
    Failed(String),
}

/// Convert a bonk2.io map list page into picker rows, skipping legacy
/// BONK 1 entries whose level format this client cannot decode.
pub(super) fn map_picker_items_from_list(list: MapList) -> Vec<MapPickerItem> {
    list.maps
        .into_iter()
        .filter(|m| !m.is_old_format() && !m.leveldata.trim().is_empty())
        .map(|m| {
            let id = m.id_string();
            let key = if id.is_empty() {
                format!("o:{}:{}:{}", m.name, m.authorname, m.leveldata.len())
            } else {
                format!("o:{}", id)
            };
            let vu = m.upvotes();
            let vd = m.downvotes();
            let votes = if vu == 0 && vd == 0 {
                None
            } else {
                Some((vu, vd))
            };
            MapPickerItem {
                name: if m.name.is_empty() {
                    "unnamed".to_string()
                } else {
                    m.name
                },
                author: if m.authorname.is_empty() {
                    "unknown".to_string()
                } else {
                    m.authorname
                },
                mode: String::new(),
                votes,
                date: m.publisheddate,
                source: MapPickerSource::Online {
                    leveldata: m.leveldata,
                },
                preview_key: key,
            }
        })
        .collect()
}

pub(super) fn session_file_path(write: bool) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if write && dir.is_dir() {
        dir.join("bonk2_session.json")
    } else if dir.join("bonk2_session.json").exists() {
        dir.join("bonk2_session.json")
    } else {
        PathBuf::from("bonk2_session.json")
    }
}

pub(super) fn read_saved_session() -> SavedSession {
    let path = session_file_path(false);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub(super) fn write_saved_session(s: &SavedSession) {
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(session_file_path(true), text);
    }
}

pub(super) const BG: Color = Color::new(0.045, 0.055, 0.075, 1.0);
pub(super) const PANEL: Color = Color::new(0.075, 0.09, 0.12, 0.96);
pub(super) const PANEL_BORDER: Color = Color::new(0.20, 0.25, 0.33, 0.9);
pub(super) const HUD_TEXT: Color = Color::new(0.92, 0.95, 0.98, 1.0);
pub(super) const HUD_DIM: Color = Color::new(0.62, 0.69, 0.78, 1.0);
pub(super) const ACCENT: Color = Color::new(1.0, 0.78, 0.28, 1.0);
pub(super) const SELECT_BG: Color = Color::new(0.16, 0.24, 0.36, 0.95);

pub(super) struct MapEntry {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) author: String,
    pub(super) mode: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    Login,
    Menu,
    Controls,
    Rooms,
    #[allow(dead_code)]
    Account,
    Skins,
    SkinEditor,
    Lobby,
    OnlineMatch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoginMode {
    Choose,
    Guest,
    Login,
    Register,
}

pub(super) const EDIT_PROPS: [&str; 9] = [
    "Shape",
    "X",
    "Y",
    "Scale",
    "Angle",
    "Flip X",
    "Flip Y",
    "Color",
    "Background",
];

/// Lightweight pre-rendered lobby map thumbnail geometry, kept in reference
/// layer order (circles and polygons interleaved).
pub(super) enum PreviewItem {
    Circle { pos: V2, r: f64, color: Color },
    Poly { pts: Vec<V2>, color: Color },
    Spawn { pos: V2, r: f64, colors: Vec<Color> },
}

#[derive(Default)]
pub(super) struct MapPreview {
    pub(super) min: V2,
    pub(super) max: V2,
    pub(super) items: Vec<PreviewItem>,
}

impl MapPreview {
    /// Build a thumbnail restricted to the reference map canvas: the visible
    /// 730 x 500 map-pixel region, i.e. simulation units
    /// `(0..730/ppm, 0..500/ppm)` after `build_physics`'s (+365,+250)/ppm shift.
    pub(super) fn from_map(map: &MapFile) -> Self {
        let ppm = if map.physics.ppm > 0.0 {
            map.physics.ppm as f64
        } else {
            12.0
        };
        let min = V2::new(0.0, 0.0);
        let max = V2::new(730.0 / ppm, 500.0 / ppm);
        let mp = build_physics(map);
        let draw_order = body_draw_order(map, &mp.body_map);
        let mut out = MapPreview {
            min,
            max,
            items: Vec::new(),
        };
        for ei in draw_order {
            let Some(b) = mp.world.bodies.get(ei) else {
                continue;
            };
            if !b.enabled {
                continue;
            }
            for f in &b.fixtures {
                match f.shape.as_ref() {
                    LocalShape::Circle { c, r } => {
                        let wc = b.pos + c.rotated(b.angle);
                        if wc.x + r < min.x
                            || wc.x - r > max.x
                            || wc.y + r < min.y
                            || wc.y - r > max.y
                        {
                            continue;
                        }
                        out.items.push(PreviewItem::Circle {
                            pos: wc,
                            r: *r,
                            color: world_color(f.color),
                        });
                    }
                    LocalShape::Box { .. } | LocalShape::Poly { .. } => {
                        let pts = world_poly(&f.shape, b.pos, b.angle);
                        if pts.is_empty() {
                            continue;
                        }
                        let mut bx0 = f64::INFINITY;
                        let mut by0 = f64::INFINITY;
                        let mut bx1 = f64::NEG_INFINITY;
                        let mut by1 = f64::NEG_INFINITY;
                        for &p in &pts {
                            bx0 = bx0.min(p.x);
                            by0 = by0.min(p.y);
                            bx1 = bx1.max(p.x);
                            by1 = by1.max(p.y);
                        }
                        if bx1 < min.x || bx0 > max.x || by1 < min.y || by0 > max.y {
                            continue;
                        }
                        out.items.push(PreviewItem::Poly {
                            pts,
                            color: world_color(f.color),
                        });
                    }
                }
            }
        }
        for sp in &map.spawns {
            let pos = V2::new((sp.x + 365.0) / ppm, (sp.y + 250.0) / ppm);
            // Spawn markers use the player disc radius (1.0 simulation unit).
            let r = 1.0;
            if pos.x + r < min.x || pos.x - r > max.x || pos.y + r < min.y || pos.y - r > max.y {
                continue;
            }
            // A spawn with every team box explicitly unchecked is unusable
            // (nobody can spawn there), so the reference thumbnail omits it.
            if sp.ffa == Some(false)
                && sp.red == Some(false)
                && sp.blue == Some(false)
                && sp.green == Some(false)
                && sp.yellow == Some(false)
            {
                continue;
            }
            let mut colors: Vec<Color> = Vec::new();
            if sp.ffa == Some(true) {
                colors.push(world_color(0x9aa0a6));
            }
            if sp.red == Some(true) {
                colors.push(world_color(team_color(0)));
            }
            if sp.blue == Some(true) {
                colors.push(world_color(team_color(1)));
            }
            if sp.green == Some(true) {
                colors.push(world_color(team_color(2)));
            }
            if sp.yellow == Some(true) {
                colors.push(world_color(team_color(3)));
            }
            if colors.is_empty() {
                // Missing flags (legacy maps) render as FFA grey in the
                // reference thumbnail, though gameplay treats them as unusable.
                colors.push(world_color(0x9aa0a6));
            }
            out.items.push(PreviewItem::Spawn { pos, r, colors });
        }
        out
    }
}
