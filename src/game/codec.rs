//! bonk.io database map codec (port of `Y.decodeFromDatabase` /
//! `Y.encodeToDatabase` / `work/decode_map.js`): LZString (URI-safe) → base64 →
//! big-endian binary. Also holds the LZString compressor and the state-string
//! framing (PSON → base64 → LZString → first-100-chars case swap) used by the
//! live-match netcode.

use super::map::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const KEY_URI: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+-$";

fn base_value(ch: u8) -> i32 {
    KEY_URI
        .iter()
        .position(|&c| c == ch)
        .map(|i| i as i32)
        .unwrap_or(0)
}

struct BitReader<'a> {
    input: &'a [u8],
    reset: i32,
    val: i32,
    position: i32,
    index: usize,
}

impl<'a> BitReader<'a> {
    fn new(input: &'a [u8], reset: i32) -> Self {
        let mut r = Self {
            input,
            reset,
            val: 0,
            position: reset,
            index: 0,
        };
        r.val = r.next_value(0);
        r.index = 1;
        r
    }
    fn next_value(&self, i: usize) -> i32 {
        self.input.get(i).map(|&c| base_value(c)).unwrap_or(0)
    }
    fn read_bits(&mut self, count: u32) -> i32 {
        let max = 1i32 << count;
        let mut bits = 0i32;
        let mut power = 1i32;
        while power != max {
            let resb = self.val & self.position;
            self.position >>= 1;
            if self.position == 0 {
                self.position = self.reset;
                self.val = self.next_value(self.index);
                self.index += 1;
            }
            if resb > 0 {
                bits |= power;
            }
            power <<= 1;
        }
        bits
    }
}

/// LZString.decompressFromEncodedURIComponent
pub fn lzstring_decompress_uri(input: &str) -> Option<Vec<u8>> {
    if input.is_empty() {
        return None;
    }
    let replaced: Vec<u8> = input
        .bytes()
        .map(|b| if b == b' ' { b'+' } else { b })
        .collect();
    let mut r = BitReader::new(&replaced, 32);
    let mut dictionary: Vec<Option<Vec<u8>>> =
        vec![Some(vec![0]), Some(vec![1]), Some(vec![2]), None];
    let mut enlarge_in: i32 = 4;
    let mut dict_size: usize = 4;
    let mut num_bits: u32 = 3;

    let first = r.read_bits(2);
    let c0 = match first {
        0 => vec![r.read_bits(8) as u8],
        1 => vec![r.read_bits(16) as u8],
        2 => return Some(Vec::new()),
        _ => return None,
    };
    dictionary[3] = Some(c0.clone());
    let mut w = c0.clone();
    let mut result = c0;

    loop {
        if r.index > replaced.len() {
            return Some(Vec::new());
        }
        let mut c = r.read_bits(num_bits);
        match c {
            0 => {
                let ch = r.read_bits(8) as u8;
                dictionary.push(Some(vec![ch]));
                c = dict_size as i32;
                dict_size += 1;
                enlarge_in -= 1;
            }
            1 => {
                let ch = r.read_bits(16) as u8;
                dictionary.push(Some(vec![ch]));
                c = dict_size as i32;
                dict_size += 1;
                enlarge_in -= 1;
            }
            2 => return Some(result),
            _ => {}
        }
        if enlarge_in == 0 {
            enlarge_in = 1 << num_bits;
            num_bits += 1;
        }
        let ci = c as usize;
        let entry = if let Some(Some(e)) = dictionary.get(ci) {
            e.clone()
        } else if ci == dict_size {
            let mut e = w.clone();
            e.push(w[0]);
            e
        } else {
            return None;
        };
        result.extend_from_slice(&entry);
        let mut new_entry = w.clone();
        new_entry.push(entry[0]);
        dictionary.push(Some(new_entry));
        dict_size += 1;
        enlarge_in -= 1;
        w = entry;
        if enlarge_in == 0 {
            enlarge_in = 1 << num_bits;
            num_bits += 1;
        }
    }
}

pub fn base64_decode(input: &[u8]) -> Result<Vec<u8>, String> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for &b in input {
        if b == b'=' {
            break;
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        let Some(v) = val(b) else {
            return Err(format!("invalid base64 byte {:?}", b as char));
        };
        buffer = (buffer << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Ok(out)
}

/// Standard base64 encode with padding (matches dcodeIO ByteBuffer.toBase64).
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0;
    while i + 2 < data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        out.push(ALPHABET[n as usize & 63] as char);
        i += 3;
    }
    let rem = data.len() - i;
    if rem == 1 {
        let n = (data[i] as u32) << 16;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        out.push('=');
    }
    out
}

struct BitWriter {
    out: Vec<u8>,
    val: u32,
    pos: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            val: 0,
            pos: 0,
        }
    }
    fn push_char(&mut self, idx: u32) {
        self.out.push(KEY_URI[(idx & 63) as usize]);
    }
    /// Write `bits` low bits of `value`, LSB first (matches LZString's inlined
    /// bit writer with bitsPerChar = 6).
    fn write(&mut self, mut value: u32, bits: u32) {
        for _ in 0..bits {
            self.val = (self.val << 1) | (value & 1);
            self.pos += 1;
            if self.pos == 6 {
                self.push_char(self.val);
                self.val = 0;
                self.pos = 0;
            }
            value >>= 1;
        }
    }
    /// Final padding identical to LZString `_compress`'s tail loop.
    fn finish(mut self) -> String {
        loop {
            self.val <<= 1;
            if self.pos == 5 {
                self.push_char(self.val);
                break;
            }
            self.pos += 1;
        }
        String::from_utf8(self.out).unwrap_or_default()
    }
}

/// LZString.compressToEncodedURIComponent. Input is treated as UTF-8 bytes
/// (all callers pass ASCII base64).
pub fn lzstring_compress_uri(input: &[u8]) -> String {
    if input.is_empty() {
        // Matches LZString: still writes the end marker + padding ("Q").
    }
    let mut dict: HashMap<Vec<u8>, u32> = HashMap::new();
    let mut to_create: HashSet<Vec<u8>> = HashSet::new();
    let mut w: Vec<u8> = Vec::new();
    let mut enlarge_in: i64 = 2;
    let mut dict_size: u32 = 3;
    let mut num_bits: u32 = 2;
    let mut bits = BitWriter::new();

    macro_rules! enlarge_step {
        () => {
            enlarge_in -= 1;
            if enlarge_in == 0 {
                enlarge_in = 1i64 << num_bits;
                let _ = enlarge_in;
                num_bits += 1;
            }
        };
    }
    macro_rules! emit_word {
        ($word:expr) => {{
            let word: &Vec<u8> = $word;
            if to_create.contains(word) {
                let code = if word.is_empty() { 0 } else { word[0] as u32 };
                if code < 256 {
                    bits.write(0, num_bits);
                    bits.write(code, 8);
                } else {
                    bits.write((1u32 << num_bits) - 1, num_bits);
                    bits.write(code, 16);
                }
                // LZString decrements enlarge_in once in the literal branch
                // and again via the common trailing step.
                enlarge_step!();
                to_create.remove(word);
                enlarge_step!();
            } else {
                let code = *dict.get(word).unwrap_or(&0);
                bits.write(code, num_bits);
                enlarge_step!();
            }
        }};
    }

    for &c in input {
        let single = vec![c];
        if !dict.contains_key(&single) {
            dict.insert(single.clone(), dict_size);
            dict_size += 1;
            to_create.insert(single.clone());
        }
        let mut wc = w.clone();
        wc.push(c);
        if dict.contains_key(&wc) {
            w = wc;
        } else {
            emit_word!(&w);
            dict.insert(wc, dict_size);
            dict_size += 1;
            w = single;
        }
    }
    if !w.is_empty() {
        emit_word!(&w);
    }
    // End marker = 2.
    bits.write(2, num_bits);
    bits.finish()
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn need(&self, n: usize) -> Result<(), String> {
        if self.pos + n > self.buf.len() {
            Err(format!(
                "unexpected end of map data at byte {} (need {})",
                self.pos, n
            ))
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }
    fn bool(&mut self) -> Result<bool, String> {
        Ok(self.u8()? == 1)
    }
    fn i16(&mut self) -> Result<i16, String> {
        self.need(2)?;
        let v = i16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn i32(&mut self) -> Result<i32, String> {
        self.need(4)?;
        let v = i32::from_be_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_be_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn f32(&mut self) -> Result<f32, String> {
        self.need(4)?;
        let v = f32::from_be_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn f64(&mut self) -> Result<f64, String> {
        self.need(8)?;
        let v = f64::from_be_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }
    fn utf(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        self.need(len)?;
        let s = String::from_utf8_lossy(&self.buf[self.pos..self.pos + len]).into_owned();
        self.pos += len;
        Ok(s)
    }
}

fn inherit(v: f64) -> Option<f64> {
    if v >= f64::MAX / 2.0 || v.is_nan() {
        None
    } else {
        Some(v)
    }
}

/// Decode a bonk.io database map string (dbv 2: LZString-encoded binary).
pub fn decode_map_string(encoded: &str) -> Result<MapFile, String> {
    let encoded = encoded.trim();
    if encoded.is_empty() {
        return Err("empty map string".into());
    }
    let b64 = lzstring_decompress_uri(encoded)
        .ok_or_else(|| "LZString decompression failed".to_string())?;
    let raw = base64_decode(&b64)?;
    let mut r = Reader::new(&raw);
    let mut map = MapFile::default();
    let ph = &mut map.physics;

    map.version = r.i16()?;
    if map.version > MAP_VERSION {
        return Err(format!(
            "future map version {} (max {})",
            map.version, MAP_VERSION
        ));
    }
    map.settings.respawn = r.bool()?;
    map.settings.no_collide = r.bool()?;
    if map.version >= 3 {
        map.settings.physics_quality = r.i16()?;
    }
    if (4..=12).contains(&map.version) {
        map.settings.grid_size = r.i16()? as f64;
    } else if map.version >= 13 {
        map.settings.grid_size = r.f32()? as f64;
    }
    if map.version >= 9 {
        map.settings.disc_force_boost = r.bool()?;
    }

    map.meta.remix_name = r.utf()?;
    map.meta.remix_author = r.utf()?;
    map.meta.remix_id = r.u32()?;
    map.meta.remix_db_version = r.i16()?;
    map.meta.name = r.utf()?;
    map.meta.author = r.utf()?;
    if map.version >= 10 {
        map.meta.upvotes = r.u32()?;
        map.meta.downvotes = r.u32()?;
    }
    if map.version >= 4 {
        let count = r.i16()?;
        for _ in 0..count {
            map.meta.contributors.push(r.utf()?);
        }
    }
    if map.version >= 5 {
        map.meta.mode = r.utf()?;
        map.meta.db_id = r.i32()?;
    }
    if map.version >= 7 {
        map.meta.published = r.bool()?;
    }
    if map.version >= 8 {
        map.meta.db_version = r.i32()?;
    }

    ph.ppm = r.i16()? as f64;
    let bro_count = r.i16()?;
    for _ in 0..bro_count {
        ph.draw_order.push(r.i16()?);
    }

    let shape_count = r.i16()?;
    for i in 0..shape_count {
        let ty = r.i16()?;
        let mut s = Shape::default();
        match ty {
            1 => {
                s.kind = "bx".into();
                s.width = r.f64()?;
                s.height = r.f64()?;
                s.center = Point::new(r.f64()?, r.f64()?);
                s.angle = r.f64()?;
                s.shrinks = r.bool()?;
            }
            2 => {
                s.kind = "ci".into();
                s.radius = r.f64()?;
                s.center = Point::new(r.f64()?, r.f64()?);
                s.shrinks = r.bool()?;
            }
            3 => {
                s.kind = "po".into();
                s.scale = r.f64()?;
                s.angle = r.f64()?;
                s.center = Point::new(r.f64()?, r.f64()?);
                let n = r.i16()?;
                for _ in 0..n {
                    s.vertices.push(Point::new(r.f64()?, r.f64()?));
                }
            }
            _ => return Err(format!("unknown shape type {} at index {}", ty, i)),
        }
        ph.shapes.push(s);
    }

    let fixture_count = r.i16()?;
    for _ in 0..fixture_count {
        let mut f = Fixture::default();
        f.shape = r.i16()?;
        f.name = r.utf()?;
        f.friction = inherit(r.f64()?);
        let fp = r.i16()?;
        f.friction_players = match fp {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        f.restitution = inherit(r.f64()?);
        f.density = inherit(r.f64()?);
        f.color = Some(r.u32()?);
        f.death = r.bool()?;
        f.no_physics = r.bool()?;
        if map.version >= 11 {
            f.no_grapple = r.bool()?;
        }
        if map.version >= 12 {
            f.inner_grapple = r.bool()?;
        }
        ph.fixtures.push(f);
    }

    let body_count = r.i16()?;
    for _ in 0..body_count {
        let mut b = Body::default();
        b.props.kind = r.utf()?;
        b.props.name = r.utf()?;
        b.position = Point::new(r.f64()?, r.f64()?);
        b.angle = r.f64()?;
        b.props.friction = Some(r.f64()?);
        b.props.friction_players = r.bool()?;
        b.props.restitution = Some(r.f64()?);
        b.props.density = Some(r.f64()?);
        b.velocity = Point::new(r.f64()?, r.f64()?);
        b.angular_velocity = r.f64()?;
        b.props.linear_damping = Some(r.f64()?);
        b.props.angular_damping = Some(r.f64()?);
        b.props.fixed_rotation = r.bool()?;
        b.props.anti_tunnel = r.bool()?;
        let cfx = r.f64()?;
        let cfy = r.f64()?;
        let cfct = r.f64()?;
        let cfw = r.bool()?;
        b.constant_force = Some(ConstantForce {
            force_x: cfx,
            force_y: cfy,
            world_space: cfw,
            torque: cfct,
        });
        b.props.collide_group = Some(r.i16()?);
        b.props.collide_group_a = Some(r.bool()?);
        b.props.collide_group_b = Some(r.bool()?);
        b.props.collide_group_c = Some(r.bool()?);
        b.props.collide_group_d = Some(r.bool()?);
        if map.version >= 2 {
            b.props.collide_players = Some(r.bool()?);
        }
        if map.version >= 14 {
            b.force_zone.enabled = r.bool()?;
            if b.force_zone.enabled {
                b.force_zone.force_x = r.f64()?;
                b.force_zone.force_y = r.f64()?;
                b.force_zone.affects_discs = r.bool()?;
                b.force_zone.affects_platforms = r.bool()?;
                b.force_zone.affects_arrows = r.bool()?;
                if map.version >= 15 {
                    b.force_zone.force_type = r.i16()?;
                    b.force_zone.radial_force = r.f64()?;
                }
            }
        }
        let fx_count = r.i16()?;
        for _ in 0..fx_count {
            b.fixtures.push(r.i16()?);
        }
        b.raw = body_raw_json(&b);
        ph.bodies.push(b);
    }

    let spawn_count = r.i16()?;
    for _ in 0..spawn_count {
        let mut s = Spawn::default();
        s.x = r.f64()?;
        s.y = r.f64()?;
        s.xv = r.f64()?;
        s.yv = r.f64()?;
        s.priority = r.i16()? as f64;
        s.red = Some(r.bool()?);
        s.ffa = Some(r.bool()?);
        s.blue = Some(r.bool()?);
        s.green = Some(r.bool()?);
        s.yellow = Some(r.bool()?);
        s.name = r.utf()?;
        map.spawns.push(s);
    }

    let cap_count = r.i16()?;
    for _ in 0..cap_count {
        let mut c = CapZone::default();
        c.name = r.utf()?;
        c.capture_time = r.f64()?;
        c.fixture = r.i16()? as i32;
        if map.version >= 6 {
            c.zone_type = r.i16()?;
        }
        map.cap_zones.push(c);
    }

    let joint_count = r.i16()?;
    for i in 0..joint_count {
        let ty = r.i16()?;
        let mut j = Joint::default();
        match ty {
            1 => {
                j.kind = "rv".into();
                j.def.lower_angle = r.f64()?;
                j.def.upper_angle = r.f64()?;
                j.def.max_motor_torque = r.f64()?;
                j.def.motor_speed = r.f64()?;
                j.def.enable_limit = r.bool()?;
                j.def.enable_motor = r.bool()?;
                j.local_anchor_a = Point::new(r.f64()?, r.f64()?);
            }
            2 => {
                j.kind = "d".into();
                j.def.frequency_hz = r.f64()?;
                j.def.damping_ratio = r.f64()?;
                j.local_anchor_a = Point::new(r.f64()?, r.f64()?);
                j.local_anchor_b = Point::new(r.f64()?, r.f64()?);
            }
            3 => {
                j.kind = "lpj".into();
                j.p_anchor_x = r.f64()?;
                j.p_anchor_y = r.f64()?;
                j.p_angle = r.f64()?;
                j.p_max_motor_force = r.f64()?;
                j.p_lower_limit = r.f64()?;
                j.p_upper_limit = r.f64()?;
                j.p_half_length = r.f64()?;
                j.p_motor_speed = r.f64()?;
            }
            4 => {
                j.kind = "lsj".into();
                j.s_anchor_x = r.f64()?;
                j.s_anchor_y = r.f64()?;
                j.s_max_motor_force = r.f64()?;
                j.s_half_length = r.f64()?;
            }
            5 => {
                j.kind = "g".into();
                j.name = r.utf()?;
                j.gear_joint_a = r.i16()?;
                j.gear_joint_b = r.i16()?;
                j.gear_ratio = r.f64()?;
            }
            _ => return Err(format!("unknown joint type {} at index {}", ty, i)),
        }
        if ty != 5 {
            let ba = r.i16()?;
            let bb = r.i16()?;
            j.body_a = if ba < 0 { None } else { Some(ba as i32) };
            j.body_b = if bb < 0 { None } else { Some(bb as i32) };
            j.def.collide_connected = r.bool()?;
            j.def.break_force = r.f64()?;
            j.def.draw_line = r.bool()?;
        }
        j.raw = joint_raw_json(&j);
        ph.joints.push(j);
    }

    Ok(map)
}

/// Reference `Y.getNewBody()` shape populated with decoded wire values.
fn body_raw_json(b: &Body) -> Value {
    let p = b.position.vec();
    let lv = b.velocity.vec();
    let cf = b.constant_force.clone().unwrap_or(ConstantForce {
        force_x: 0.0,
        force_y: 0.0,
        world_space: true,
        torque: 0.0,
    });
    serde_json::json!({
        "p": [p.x, p.y],
        "a": b.angle,
        "lv": [lv.x, lv.y],
        "av": b.angular_velocity,
        "cf": {"x": cf.force_x, "y": cf.force_y, "w": cf.world_space, "ct": cf.torque},
        "fx": b.fixtures,
        "fz": {
            "on": b.force_zone.enabled,
            "x": b.force_zone.force_x,
            "y": b.force_zone.force_y,
            "d": b.force_zone.affects_discs,
            "p": b.force_zone.affects_platforms,
            "a": b.force_zone.affects_arrows,
            "t": b.force_zone.force_type,
            "cf": b.force_zone.radial_force,
        },
        "s": {
            "type": b.props.kind,
            "n": b.props.name,
            "fric": b.props.friction.unwrap_or(0.3),
            "fricp": b.props.friction_players,
            "re": b.props.restitution.unwrap_or(0.8),
            "de": b.props.density.unwrap_or(0.3),
            "ld": b.props.linear_damping.unwrap_or(0.0),
            "ad": b.props.angular_damping.unwrap_or(0.0),
            "fr": b.props.fixed_rotation,
            "bu": b.props.anti_tunnel,
            "f_c": b.props.collide_group.unwrap_or(1),
            "f_p": b.props.collide_players.unwrap_or(true),
            "f_1": b.props.collide_group_a.unwrap_or(true),
            "f_2": b.props.collide_group_b.unwrap_or(true),
            "f_3": b.props.collide_group_c.unwrap_or(true),
            "f_4": b.props.collide_group_d.unwrap_or(true),
        },
    })
}

/// Reference `Y.getNew*Joint()` shape populated with decoded wire values.
fn joint_raw_json(j: &Joint) -> Value {
    let aa = j.local_anchor_a.vec();
    let ab = j.local_anchor_b.vec();
    let ba = j.body_a.unwrap_or(-1);
    let bb = j.body_b.unwrap_or(-1);
    match j.kind.as_str() {
        "rv" => serde_json::json!({
            "type": "rv",
            "d": {
                "la": j.def.lower_angle, "ua": j.def.upper_angle,
                "mmt": j.def.max_motor_torque, "ms": j.def.motor_speed,
                "el": j.def.enable_limit, "em": j.def.enable_motor,
                "cc": j.def.collide_connected, "bf": j.def.break_force, "dl": j.def.draw_line,
            },
            "ba": ba, "bb": bb,
            "aa": [aa.x, aa.y],
        }),
        "d" => serde_json::json!({
            "type": "d",
            "d": {
                "fh": j.def.frequency_hz, "dr": j.def.damping_ratio,
                "cc": j.def.collide_connected, "bf": j.def.break_force, "dl": j.def.draw_line,
            },
            "ba": ba, "bb": bb,
            "aa": [aa.x, aa.y],
            "ab": [ab.x, ab.y],
        }),
        "lpj" => serde_json::json!({
            "type": "lpj",
            "d": {"cc": j.def.collide_connected, "bf": j.def.break_force, "dl": j.def.draw_line},
            "ba": ba, "bb": bb,
            "pax": j.p_anchor_x, "pay": j.p_anchor_y, "pa": j.p_angle,
            "pf": j.p_max_motor_force, "pl": j.p_lower_limit, "pu": j.p_upper_limit,
            "plen": j.p_half_length, "pms": j.p_motor_speed,
        }),
        "lsj" => serde_json::json!({
            "type": "lsj",
            "d": {"cc": j.def.collide_connected, "bf": j.def.break_force, "dl": j.def.draw_line},
            "ba": ba, "bb": bb,
            "sax": j.s_anchor_x, "say": j.s_anchor_y,
            "sf": j.s_max_motor_force, "slen": j.s_half_length,
        }),
        "g" => serde_json::json!({
            "type": "g",
            "n": j.name, "ja": j.gear_joint_a, "jb": j.gear_joint_b, "r": j.gear_ratio,
        }),
        _ => Value::Object(Default::default()),
    }
}

// ---------------------------------------------------------------------------
// Map encoder (`Y.encodeToDatabase`)
// ---------------------------------------------------------------------------

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn bool(&mut self, b: bool) {
        self.u8(if b { 1 } else { 0 });
    }
    fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn utf(&mut self, s: &str) {
        let b = s.as_bytes();
        self.u16(b.len() as u16);
        self.buf.extend_from_slice(b);
    }
    fn opt_f64(&mut self, v: Option<f64>) {
        self.f64(v.unwrap_or(f64::MAX));
    }
}

/// Encode a map into the bonk.io database string format (map version 15).
pub fn encode_map_string(map: &MapFile) -> String {
    let ph = &map.physics;
    let mut w = Writer::new();
    w.i16(MAP_VERSION);
    w.bool(map.settings.respawn);
    w.bool(map.settings.no_collide);
    w.i16(map.settings.physics_quality);
    w.f32(map.settings.grid_size as f32);
    w.bool(map.settings.disc_force_boost);
    w.utf(&map.meta.remix_name);
    w.utf(&map.meta.remix_author);
    w.u32(map.meta.remix_id);
    w.i16(map.meta.remix_db_version);
    w.utf(&map.meta.name);
    w.utf(&map.meta.author);
    w.u32(map.meta.upvotes);
    w.u32(map.meta.downvotes);
    w.i16(map.meta.contributors.len() as i16);
    for c in &map.meta.contributors {
        w.utf(c);
    }
    w.utf(&map.meta.mode);
    w.i32(map.meta.db_id);
    w.bool(map.meta.published);
    w.i32(map.meta.db_version);
    w.i16(ph.ppm as i16);
    w.i16(ph.draw_order.len() as i16);
    for &b in &ph.draw_order {
        w.i16(b);
    }
    w.i16(ph.shapes.len() as i16);
    for s in &ph.shapes {
        match s.kind.as_str() {
            "bx" => {
                w.i16(1);
                w.f64(s.width);
                w.f64(s.height);
                let c = s.center.vec();
                w.f64(c.x);
                w.f64(c.y);
                w.f64(s.angle);
                w.bool(s.shrinks);
            }
            "ci" => {
                w.i16(2);
                w.f64(s.radius);
                let c = s.center.vec();
                w.f64(c.x);
                w.f64(c.y);
                w.bool(s.shrinks);
            }
            _ => {
                w.i16(3);
                w.f64(s.scale);
                w.f64(s.angle);
                let c = s.center.vec();
                w.f64(c.x);
                w.f64(c.y);
                w.i16(s.vertices.len() as i16);
                for p in &s.vertices {
                    let p = p.vec();
                    w.f64(p.x);
                    w.f64(p.y);
                }
            }
        }
    }
    w.i16(ph.fixtures.len() as i16);
    for f in &ph.fixtures {
        w.i16(f.shape);
        w.utf(&f.name);
        // Nullable fixture overrides use the reference `Number.MAX_VALUE`
        // sentinel (inherit from body `s`); writing defaults here would make a
        // map round-tripped through the wire behave differently on round 2.
        w.opt_f64(f.friction);
        match f.friction_players {
            None => w.i16(0),
            Some(false) => w.i16(1),
            Some(true) => w.i16(2),
        }
        w.opt_f64(f.restitution);
        w.opt_f64(f.density);
        w.u32(f.color.unwrap_or(0x4f7cac));
        w.bool(f.death);
        w.bool(f.no_physics);
        w.bool(f.no_grapple);
        w.bool(f.inner_grapple);
    }
    w.i16(ph.bodies.len() as i16);
    for b in &ph.bodies {
        w.utf(&b.props.kind);
        w.utf(&b.props.name);
        let p = b.position.vec();
        w.f64(p.x);
        w.f64(p.y);
        w.f64(b.angle);
        w.f64(b.props.friction.unwrap_or(0.3));
        w.bool(b.props.friction_players);
        w.opt_f64(Some(b.props.restitution.unwrap_or(0.8)));
        w.opt_f64(Some(b.props.density.unwrap_or(0.3)));
        let lv = b.velocity.vec();
        w.f64(lv.x);
        w.f64(lv.y);
        w.f64(b.angular_velocity);
        w.f64(b.props.linear_damping.unwrap_or(0.0));
        w.f64(b.props.angular_damping.unwrap_or(0.0));
        w.bool(b.props.fixed_rotation);
        w.bool(b.props.anti_tunnel);
        let cf = b.constant_force.clone().unwrap_or(ConstantForce {
            force_x: 0.0,
            force_y: 0.0,
            world_space: true,
            torque: 0.0,
        });
        w.f64(cf.force_x);
        w.f64(cf.force_y);
        w.f64(cf.torque);
        w.bool(cf.world_space);
        w.i16(b.props.collide_group.unwrap_or(1));
        w.bool(b.props.collide_group_a.unwrap_or(true));
        w.bool(b.props.collide_group_b.unwrap_or(true));
        w.bool(b.props.collide_group_c.unwrap_or(true));
        w.bool(b.props.collide_group_d.unwrap_or(true));
        w.bool(b.props.collide_players.unwrap_or(true));
        w.bool(b.force_zone.enabled);
        if b.force_zone.enabled {
            w.f64(b.force_zone.force_x);
            w.f64(b.force_zone.force_y);
            w.bool(b.force_zone.affects_discs);
            w.bool(b.force_zone.affects_platforms);
            w.bool(b.force_zone.affects_arrows);
            w.i16(b.force_zone.force_type);
            w.f64(b.force_zone.radial_force);
        }
        w.i16(b.fixtures.len() as i16);
        for &fx in &b.fixtures {
            w.i16(fx);
        }
    }
    w.i16(map.spawns.len() as i16);
    for s in &map.spawns {
        w.f64(s.x);
        w.f64(s.y);
        w.f64(s.xv);
        w.f64(s.yv);
        w.i16(s.priority as i16);
        w.bool(s.red.unwrap_or(false));
        w.bool(s.ffa.unwrap_or(false));
        w.bool(s.blue.unwrap_or(false));
        w.bool(s.green.unwrap_or(false));
        w.bool(s.yellow.unwrap_or(false));
        w.utf(&s.name);
    }
    w.i16(map.cap_zones.len() as i16);
    for c in &map.cap_zones {
        w.utf(&c.name);
        w.f64(c.capture_time);
        w.i16(c.fixture as i16);
        w.i16(c.zone_type);
    }
    w.i16(ph.joints.len() as i16);
    for j in &ph.joints {
        match j.kind.as_str() {
            "rv" => {
                w.i16(1);
                w.f64(j.def.lower_angle);
                w.f64(j.def.upper_angle);
                w.f64(j.def.max_motor_torque);
                w.f64(j.def.motor_speed);
                w.bool(j.def.enable_limit);
                w.bool(j.def.enable_motor);
                let aa = j.local_anchor_a.vec();
                w.f64(aa.x);
                w.f64(aa.y);
            }
            "d" => {
                w.i16(2);
                w.f64(j.def.frequency_hz);
                w.f64(j.def.damping_ratio);
                let aa = j.local_anchor_a.vec();
                w.f64(aa.x);
                w.f64(aa.y);
                let ab = j.local_anchor_b.vec();
                w.f64(ab.x);
                w.f64(ab.y);
            }
            "lpj" => {
                w.i16(3);
                w.f64(j.p_anchor_x);
                w.f64(j.p_anchor_y);
                w.f64(j.p_angle);
                w.f64(j.p_max_motor_force);
                w.f64(j.p_lower_limit);
                w.f64(j.p_upper_limit);
                w.f64(j.p_half_length);
                w.f64(j.p_motor_speed);
            }
            "lsj" => {
                w.i16(4);
                w.f64(j.s_anchor_x);
                w.f64(j.s_anchor_y);
                w.f64(j.s_max_motor_force);
                w.f64(j.s_half_length);
            }
            _ => {
                w.i16(5);
                w.utf(&j.name);
                w.i16(j.gear_joint_a);
                w.i16(j.gear_joint_b);
                w.f64(j.gear_ratio);
            }
        }
        if j.kind != "g" {
            w.i16(j.body_a.unwrap_or(-1) as i16);
            w.i16(j.body_b.unwrap_or(-1) as i16);
            w.bool(j.def.collide_connected);
            w.f64(j.def.break_force);
            w.bool(j.def.draw_line);
        }
    }
    let b64 = base64_encode(&w.buf);
    lzstring_compress_uri(b64.as_bytes())
}

// ---------------------------------------------------------------------------
// Netcode state string framing
// ---------------------------------------------------------------------------

/// Swap the case of ASCII letters in the first 100 characters (the reference
/// client does this on state/replay strings; it is an involution).
pub fn swap100(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        if i <= 100 && c.is_ascii_alphabetic() {
            if c.is_ascii_lowercase() {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c.to_ascii_lowercase());
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Decode a wire state string: swap → LZString → base64 → PSON.
pub fn decode_state_string(s: &str) -> Result<Value, String> {
    let unswapped = swap100(s);
    let b64 = lzstring_decompress_uri(&unswapped)
        .ok_or_else(|| "LZString decompression failed".to_string())?;
    let raw = base64_decode(&b64)?;
    crate::pson::decode(&raw)
}

/// Encode a state object to a wire state string.
pub fn encode_state_string(v: &Value) -> String {
    let raw = crate::pson::encode(v);
    let b64 = base64_encode(&raw);
    let lz = lzstring_compress_uri(b64.as_bytes());
    swap100(&lz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_database_map() {
        // "Simple 1v1" by GudStrat (dbv 2), embedded in alpha2.readable.js.
        let s = "ILDuJAhZIawhiQEVgGkCqAmANgFwGMBxADxwEkARAMSwFlVyAlAZgDVYMWmBPATQAaqGAEsArhACiAVlTRgACwASAEwDqTACoqlAKQUqkwAKahJCAMIgAHCgTngGSKGGJklV0a-efSByAA5NjVpMT41AEYcAC0LSE0AQyJqUGiBAHoAN3Sc3JyodIB2PLyWLJLc4CIAWwA2FQBzIzkCcDo6AT4ScmpIAGdBJmqAIxZdPF9J7wAFAGofbO90gAYALzp1zbpwKd29-YPJh2RJaBP5f2ALUGp4JEpgAHlPQ69Ic+BPNk1iahZh2CQaJeUCUO6vHxOT6XahcSAGLAAFkQQA";
        let map = decode_map_string(s).unwrap();
        assert_eq!(map.meta.name, "Simple 1v1");
        assert_eq!(map.meta.author, "GudStrat");
        assert_eq!(map.physics.ppm, 15.0);
        assert!(!map.physics.bodies.is_empty());
        assert!(!map.physics.shapes.is_empty());
        assert!(!map.spawns.is_empty());
        assert_eq!(map.meta.db_version, 2);
    }

    #[test]
    fn lzstring_compress_matches_reference() {
        for (input, expected) in [
            ("", "Q"),
            ("a", "IZA"),
            ("abc", "IYIwxkA"),
            ("YWJj", "JodQUgVkA"),
        ] {
            assert_eq!(
                lzstring_compress_uri(input.as_bytes()),
                expected,
                "LZString mismatch for {:?}",
                input
            );
        }
    }

    #[test]
    fn swap100_is_involution() {
        let s = "AbCdEf...xyz0987654321-_.!~*'()";
        assert_eq!(swap100(&swap100(s)), s);
        let long = "aB".repeat(80);
        let swapped = swap100(&long);
        assert_eq!(swap100(&swapped), long);
    }

    #[test]
    fn state_string_matches_reference_vectors() {
        let text = match std::fs::read_to_string("work/state_vectors.json") {
            Ok(t) => t,
            Err(_) => return,
        };
        let vectors: Vec<Value> = serde_json::from_str(&text).unwrap();
        for v in vectors {
            let state = v["state"].as_str().unwrap();
            let json = &v["json"];
            // Decoding the reference string must produce the same object.
            let decoded = decode_state_string(state).unwrap();
            assert_eq!(canonical(&decoded), canonical(json));
            // Re-encoding must reproduce the exact reference string.
            assert_eq!(encode_state_string(json), state);
        }
    }

    #[test]
    fn map_codec_preserves_collision_groups() {
        let path = std::path::Path::new("../wdb-experiments/WDB.json");
        if !path.exists() {
            return;
        }
        let map = MapFile::load(path).unwrap();
        let enc = encode_map_string(&map);
        let dec = decode_map_string(&enc).unwrap();
        assert_eq!(dec.physics.bodies.len(), map.physics.bodies.len());
        for (i, (a, b)) in map
            .physics
            .bodies
            .iter()
            .zip(dec.physics.bodies.iter())
            .enumerate()
        {
            assert_eq!(
                a.props.collide_group, b.props.collide_group,
                "body {i} collide_group"
            );
            assert_eq!(
                a.props.collide_group_a, b.props.collide_group_a,
                "body {i} group A"
            );
            assert_eq!(
                a.props.collide_group_b, b.props.collide_group_b,
                "body {i} group B"
            );
            assert_eq!(
                a.props.collide_group_c, b.props.collide_group_c,
                "body {i} group C"
            );
            assert_eq!(
                a.props.collide_group_d, b.props.collide_group_d,
                "body {i} group D"
            );
            assert_eq!(
                a.props.collide_players, b.props.collide_players,
                "body {i} players"
            );
        }
        // Nullable fixture overrides must survive the wire round trip; losing
        // them changes physics on round 2 (which rebuilds from the decoded map).
        for (i, (a, b)) in map
            .physics
            .fixtures
            .iter()
            .zip(dec.physics.fixtures.iter())
            .enumerate()
        {
            assert_eq!(a.friction, b.friction, "fixture {i} friction");
            assert_eq!(
                a.friction_players, b.friction_players,
                "fixture {i} friction_players"
            );
            assert_eq!(a.restitution, b.restitution, "fixture {i} restitution");
            assert_eq!(a.density, b.density, "fixture {i} density");
        }
        let pa = crate::game::netmatch::normalized_physics(&map).0;
        let pb = crate::game::netmatch::normalized_physics(&dec).0;
        fn same(a: &Value, b: &Value) -> bool {
            match (a, b) {
                (Value::Number(x), Value::Number(y)) => x.as_f64().unwrap() == y.as_f64().unwrap(),
                (Value::Array(x), Value::Array(y)) => {
                    x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| same(u, v))
                }
                (Value::Object(x), Value::Object(y)) => {
                    x.len() == y.len()
                        && x.iter()
                            .all(|(k, v)| y.get(k).map(|w| same(v, w)).unwrap_or(false))
                }
                _ => a == b,
            }
        }
        if !same(&pa, &pb) {
            let mut paths = Vec::new();
            fn diff(a: &Value, b: &Value, p: &str, out: &mut Vec<String>) {
                if out.len() >= 30 {
                    return;
                }
                match (a, b) {
                    (Value::Number(x), Value::Number(y)) => {
                        if x.as_f64() != y.as_f64() {
                            out.push(format!("{p}: {x} != {y}"));
                        }
                    }
                    (Value::Object(ma), Value::Object(mb)) => {
                        for (k, va) in ma {
                            match mb.get(k) {
                                Some(vb) => diff(va, vb, &format!("{p}.{k}"), out),
                                None => out.push(format!("{p}.{k} missing in decoded")),
                            }
                        }
                        for k in mb.keys() {
                            if !ma.contains_key(k) {
                                out.push(format!("{p}.{k} extra in decoded"));
                            }
                        }
                    }
                    (Value::Array(xa), Value::Array(xb)) => {
                        if xa.len() != xb.len() {
                            out.push(format!("{p} len {} != {}", xa.len(), xb.len()));
                        }
                        for (i, (va, vb)) in xa.iter().zip(xb.iter()).enumerate() {
                            diff(va, vb, &format!("{p}[{i}]"), out);
                        }
                    }
                    _ => {
                        if a != b {
                            out.push(format!("{p}: {a} != {b}"));
                        }
                    }
                }
            }
            diff(&pa, &pb, "", &mut paths);
            panic!("normalized physics differs:\n{}", paths.join("\n"));
        }
    }

    #[test]
    fn map_codec_preserves_normalized_physics() {
        let dir = std::path::Path::new("maps");
        if !dir.is_dir() {
            return;
        }
        fn same(a: &Value, b: &Value) -> bool {
            match (a, b) {
                (Value::Number(x), Value::Number(y)) => x.as_f64().unwrap() == y.as_f64().unwrap(),
                (Value::Array(x), Value::Array(y)) => {
                    x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| same(u, v))
                }
                (Value::Object(x), Value::Object(y)) => {
                    x.len() == y.len()
                        && x.iter()
                            .all(|(k, v)| y.get(k).map(|w| same(v, w)).unwrap_or(false))
                }
                _ => a == b,
            }
        }
        let mut count = 0usize;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let map: MapFile = match serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
            {
                Ok(m) => m,
                Err(_) => continue,
            };
            let enc = encode_map_string(&map);
            let dec = decode_map_string(&enc).unwrap();
            let pa = crate::game::netmatch::normalized_physics(&map).0;
            let pb = crate::game::netmatch::normalized_physics(&dec).0;
            assert!(
                same(&pa, &pb),
                "normalized physics differs after codec roundtrip for {}",
                path.display()
            );
            count += 1;
        }
        assert!(count > 100, "only {count} maps checked");
    }

    #[test]
    fn map_codec_roundtrip_all_maps() {
        let dir = std::path::Path::new("maps");
        if !dir.is_dir() {
            return;
        }
        let mut count = 0usize;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(_) => continue,
            };
            let map: MapFile = match serde_json::from_str(&text) {
                Ok(m) => m,
                Err(e) => panic!("parse {}: {}", path.display(), e),
            };
            let encoded = encode_map_string(&map);
            let decoded = decode_map_string(&encoded)
                .unwrap_or_else(|e| panic!("decode {}: {}", path.display(), e));
            let reencoded = encode_map_string(&decoded);
            assert_eq!(
                reencoded,
                encoded,
                "map encoding is not idempotent for {}",
                path.display()
            );
            assert_eq!(
                decoded.meta.name,
                map.meta.name,
                "name changed for {}",
                path.display()
            );
            assert_eq!(
                decoded.meta.author,
                map.meta.author,
                "author changed for {}",
                path.display()
            );
            assert_eq!(
                decoded.physics.bodies.len(),
                map.physics.bodies.len(),
                "body count changed for {}",
                path.display()
            );
            assert_eq!(
                decoded.spawns.len(),
                map.spawns.len(),
                "spawn count changed for {}",
                path.display()
            );
            assert_eq!(
                decoded.physics.joints.len(),
                map.physics.joints.len(),
                "joint count changed for {}",
                path.display()
            );
            count += 1;
        }
        assert!(
            count > 100,
            "expected to round-trip the mirrored maps, got {}",
            count
        );
    }

    fn canonical(v: &Value) -> String {
        match v {
            Value::Number(n) => format!("{}", n.as_f64().unwrap_or(0.0)),
            Value::Array(a) => format!(
                "[{}]",
                a.iter().map(canonical).collect::<Vec<_>>().join(",")
            ),
            Value::Object(m) => {
                let mut keys: Vec<_> = m.keys().cloned().collect();
                keys.sort();
                format!(
                    "{{{}}}",
                    keys.into_iter()
                        .map(|k| format!("{}:{}", k, canonical(&m[&k])))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
            Value::String(s) => format!("{:?}", s),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".into(),
        }
    }
}
