//! bonk.io avatar/skin data: the 5-slot skin format, its base64/URI-encoded
//! binary serialization (matching the reference client's `Avatar` class) and
//! validation rules.

use serde::{Deserialize, Serialize};

/// Default background colour used by the reference client (`0x448aff`).
pub const DEFAULT_BG: u32 = 0x448aff;
pub const MAX_LAYERS: usize = 16;
pub const MAX_LAYER_ID: u32 = 115;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvatarLayer {
    pub id: u32,
    pub scale: f32,
    pub angle: f32,
    pub x: f32,
    pub y: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub color: u32,
}

impl Default for AvatarLayer {
    fn default() -> Self {
        Self {
            id: 1,
            scale: 0.25,
            angle: 0.0,
            x: 0.0,
            y: 0.0,
            flip_x: false,
            flip_y: false,
            color: 0x4db6ac,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Avatar {
    pub bc: u32,
    pub layers: Vec<AvatarLayer>,
}

impl Default for Avatar {
    fn default() -> Self {
        Self {
            bc: DEFAULT_BG,
            layers: Vec::new(),
        }
    }
}

/// bonk.io skin colour palette (material light/medium tones used by the editor).
pub const PALETTE: [u32; 48] = [
    0xef9a9a, 0xf48fb1, 0xce93d8, 0xb39ddb, 0x9fa8da, 0x90caf9, 0x81d4fa, 0x80deea, 0x80cbc4,
    0xa5d6a7, 0xc5e1a5, 0xe6ee9c, 0xfff59d, 0xffe082, 0xffcc80, 0xffab91, 0xe57373, 0xf06292,
    0xba68c8, 0x9575cd, 0x7986cb, 0x64b5f6, 0x4fc3f7, 0x4dd0e1, 0x4db6ac, 0x81c784, 0xaed581,
    0xdce775, 0xfff176, 0xffd54f, 0xffb74d, 0xff8a65, 0xef5350, 0xec407a, 0xab47bc, 0x7e57c2,
    0x5c6bc0, 0x42a5f5, 0x29b6f6, 0x26c6da, 0x26a69a, 0x66bb6a, 0x9ccc65, 0xd4e157, 0xffee58,
    0xffca28, 0xffa726, 0xff7043,
];

impl Avatar {
    pub fn new(bc: u32) -> Self {
        Self {
            bc,
            layers: Vec::new(),
        }
    }

    /// Clamp/validate all fields like the reference client's `makeSafe`.
    pub fn make_safe(&mut self) {
        if self.bc > 0xffffff {
            self.bc = DEFAULT_BG;
        }
        let mut out = Vec::with_capacity(self.layers.len().min(MAX_LAYERS));
        for mut l in self.layers.drain(..) {
            if !(1..=MAX_LAYER_ID).contains(&l.id) {
                l.id = 1;
            }
            if !(l.x >= -99999.0 && l.x <= 99999.0) {
                l.x = 0.0;
            }
            if !(l.y >= -99999.0 && l.y <= 99999.0) {
                l.y = 0.0;
            }
            if !(l.scale >= -10.0 && l.scale <= 10.0) {
                l.scale = 0.25;
            }
            if !(l.angle >= -9999.0 && l.angle <= 9999.0) {
                l.angle = 0.0;
            }
            if l.color > 0xffffff {
                l.color = 0;
            }
            if out.len() < MAX_LAYERS {
                out.push(l);
            }
        }
        self.layers = out;
    }

    /// Decode a JSON avatar object as stored in replays / lobby metadata
    /// (reference `c9T.fromObject`).
    pub fn from_value(v: &serde_json::Value) -> Self {
        let mut av = Avatar {
            bc: v
                .get("bc")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(DEFAULT_BG as u64) as u32,
            layers: Vec::new(),
        };
        if let Some(arr) = v.get("layers").and_then(serde_json::Value::as_array) {
            for l in arr {
                if !l.is_object() {
                    continue;
                }
                let g = |k: &str| l.get(k).and_then(serde_json::Value::as_f64);
                av.layers.push(AvatarLayer {
                    id: l.get("id").and_then(serde_json::Value::as_u64).unwrap_or(1) as u32,
                    scale: g("scale").unwrap_or(0.25) as f32,
                    angle: g("angle").unwrap_or(0.0) as f32,
                    x: g("x").unwrap_or(0.0) as f32,
                    y: g("y").unwrap_or(0.0) as f32,
                    flip_x: l
                        .get("flipX")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                    flip_y: l
                        .get("flipY")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                    color: l
                        .get("color")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as u32,
                });
            }
        }
        av.make_safe();
        av
    }

    /// Decode a bonk.io avatar string (URL-encoded base64 binary).
    pub fn from_string(raw: &str) -> Self {
        if raw.is_empty() {
            return Self::default();
        }
        let decoded = percent_decode(raw);
        let Some(bytes) = base64_decode(&decoded) else {
            return Self::default();
        };
        let mut r = Reader::new(&bytes);
        match Self::parse(&mut r) {
            Some(av) => av,
            None => Self::default(),
        }
    }

    fn parse(r: &mut Reader) -> Option<Self> {
        // Header: 0a 07 03 61, short version, byte 09, byte count*2+1, byte 01
        let _ = r.u8()?;
        let _ = r.u8()?;
        let _ = r.u8()?;
        let _ = r.u8()?;
        let version = r.u16()?;
        let _ = r.u8()?;
        let count_byte = r.u8()?;
        let count = (count_byte.saturating_sub(1) / 2) as usize;
        let mut layers: Vec<Option<AvatarLayer>> = Vec::new();
        let mut token = r.u8()?;
        while token != 1 {
            let mut idx = 0usize;
            if token == 3 {
                idx = (r.u8()? as usize).wrapping_sub(48);
            } else if token == 5 {
                let a = (r.u8()? as usize).wrapping_sub(48);
                let b = (r.u8()? as usize).wrapping_sub(48);
                idx = a * 10 + b;
            }
            let layer = read_layer(r)?;
            if idx < MAX_LAYERS {
                if layers.len() <= idx {
                    layers.resize(idx + 1, None);
                }
                layers[idx] = Some(layer);
            }
            token = r.u8()?;
        }
        for i in 0..count.min(MAX_LAYERS) {
            let layer = read_layer(r)?;
            if i < layers.len() {
                layers[i] = Some(layer);
            } else {
                layers.push(Some(layer));
            }
        }
        let mut bc = DEFAULT_BG;
        if version >= 2 {
            bc = r.u32().unwrap_or(DEFAULT_BG);
        }
        let mut av = Avatar {
            bc,
            layers: layers.into_iter().flatten().collect(),
        };
        av.make_safe();
        Some(av)
    }

    /// Encode this avatar exactly like the reference client's `toString`.
    pub fn to_string(&self) -> String {
        let mut w = Writer::new();
        w.u8(0x0a);
        w.u8(0x07);
        w.u8(0x03);
        w.u8(0x61);
        w.u16(0x02);
        w.u8(0x09);
        w.u8((self.layers.len() * 2 + 1) as u8);
        w.u8(0x01);
        for (i, l) in self.layers.iter().enumerate() {
            w.u8(0x0a);
            if i == 0 {
                w.u8(0x07);
                w.u8(0x05);
                w.u8(0x61);
                w.u8(0x6c);
            } else {
                w.u8(0x05);
            }
            w.u16(1);
            w.u16(l.id as u16);
            w.f32(l.scale);
            w.f32(l.angle);
            w.f32(l.x);
            w.f32(l.y);
            w.bool(l.flip_x);
            w.bool(l.flip_y);
            w.u32(l.color);
        }
        w.u32(self.bc);
        percent_encode_uri_component(&base64_encode(&w.buf))
    }
}

fn read_layer(r: &mut Reader) -> Option<AvatarLayer> {
    let head = r.u8()?;
    if head != 0x0a {
        return None;
    }
    let kind = r.u8()?;
    if kind == 0x07 {
        let _ = r.u8()?;
        let _ = r.u8()?;
        let _ = r.u8()?;
    }
    let _flags = r.u16()?;
    let id = r.u16()? as u32;
    let scale = r.f32()?;
    let angle = r.f32()?;
    let x = r.f32()?;
    let y = r.f32()?;
    let flip_x = r.u8()? != 0;
    let flip_y = r.u8()? != 0;
    let color = r.u32()?;
    Some(AvatarLayer {
        id,
        scale,
        angle,
        x,
        y,
        flip_x,
        flip_y,
        color,
    })
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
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
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.u32()?))
    }
}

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
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    fn bool(&mut self, v: bool) {
        self.u8(if v { 1 } else { 0 });
    }
}

// ---------------------------------------------------------------------------
// Base64 / URI percent encoding
// ---------------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0;
    while i < data.len() {
        let a = data[i] as u32;
        let b = if i + 1 < data.len() {
            data[i + 1] as u32
        } else {
            0
        };
        let c = if i + 2 < data.len() {
            data[i + 2] as u32
        } else {
            0
        };
        let n = (a << 16) | (b << 8) | c;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        if i + 1 < data.len() {
            out.push(B64[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < data.len() {
            out.push(B64[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' => vals.push(b - b'A'),
            b'a'..=b'z' => vals.push(b - b'a' + 26),
            b'0'..=b'9' => vals.push(b - b'0' + 52),
            b'+' | b'-' => vals.push(62),
            b'/' | b'_' => vals.push(63),
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        }
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    let mut i = 0;
    while i + 4 <= vals.len() {
        let n = ((vals[i] as u32) << 18)
            | ((vals[i + 1] as u32) << 12)
            | ((vals[i + 2] as u32) << 6)
            | (vals[i + 3] as u32);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
        i += 4;
    }
    let rem = vals.len() - i;
    if rem >= 2 {
        let n = ((vals[i] as u32) << 18) | ((vals[i + 1] as u32) << 12);
        out.push(((n >> 16) & 0xff) as u8);
        if rem == 3 {
            let n = n | ((vals[i + 2] as u32) << 6);
            out.push(((n >> 8) & 0xff) as u8);
        }
    }
    Some(out)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Match JavaScript's `encodeURIComponent` for base64 output.
pub fn percent_encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_avatar_roundtrip() {
        let av = Avatar::default();
        let s = av.to_string();
        assert!(!s.is_empty());
        assert_eq!(Avatar::from_string(&s), av);
    }

    #[test]
    fn layered_avatar_roundtrip() {
        let av = Avatar {
            bc: 0x123456,
            layers: vec![
                AvatarLayer {
                    id: 34,
                    scale: 0.5,
                    angle: 45.0,
                    x: -1.25,
                    y: 2.5,
                    flip_x: true,
                    flip_y: false,
                    color: 0xff0000,
                },
                AvatarLayer {
                    id: 115,
                    scale: 0.1,
                    angle: -90.0,
                    x: 3.0,
                    y: -4.0,
                    flip_x: false,
                    flip_y: true,
                    color: 0x00ff00,
                },
            ],
        };
        let s = av.to_string();
        let back = Avatar::from_string(&s);
        assert_eq!(back.bc, av.bc);
        assert_eq!(back.layers.len(), 2);
        assert_eq!(back.layers[0].id, 34);
        assert_eq!(back.layers[0].scale, 0.5);
        assert_eq!(back.layers[0].angle, 45.0);
        assert_eq!(back.layers[0].color, 0xff0000);
        assert!(back.layers[0].flip_x);
        assert_eq!(back.layers[1].id, 115);
        assert!(back.layers[1].flip_y);
    }

    #[test]
    fn invalid_avatar_string_falls_back() {
        let av = Avatar::from_string("not a valid avatar!!");
        assert_eq!(av.bc, DEFAULT_BG);
        assert!(av.layers.is_empty());
    }

    #[test]
    fn base64_roundtrip() {
        for data in [&b""[..], b"a", b"ab", b"abc", &[0u8, 255, 1, 2, 3][..]] {
            let enc = base64_encode(data);
            assert_eq!(base64_decode(&enc).unwrap(), data);
        }
    }
}
