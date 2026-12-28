//! PSON codec (port of `js/pson/PSON.min.js` + the subset of dcodeIO
//! ByteBuffer it uses) with the static string dictionary from the bonk client
//! (`local11["dict"]` in `builds/alpha2.readable.js`).
//!
//! Used by the live-match netcode: game states, starting states and desync
//! snapshots are PSON-encoded → base64 → LZString (URI-safe) → case-swapped.

use serde_json::{Map, Number, Value};
use std::collections::HashMap;

/// Static dictionary shared by the reference client's `PSON.StaticPair`.
/// Duplicate entries are intentional (the JS encoder overwrites earlier
/// indices in its lookup map with the later index).
pub const PSON_DICT: &[&str] = &[
    "physics",
    "shapes",
    "fixtures",
    "bodies",
    "bro",
    "joints",
    "ppm",
    "lights",
    "spawns",
    "lasers",
    "capZones",
    "type",
    "w",
    "h",
    "c",
    "a",
    "v",
    "l",
    "s",
    "sh",
    "fr",
    "re",
    "de",
    "sn",
    "fc",
    "fm",
    "f",
    "d",
    "n",
    "bg",
    "lv",
    "av",
    "ld",
    "ad",
    "fr",
    "bu",
    "cf",
    "rv",
    "p",
    "d",
    "bf",
    "ba",
    "bb",
    "aa",
    "ab",
    "axa",
    "dr",
    "em",
    "mmt",
    "mms",
    "ms",
    "ut",
    "lt",
    "New body",
    "Box Shape",
    "Circle Shape",
    "Polygon Shape",
    "EdgeChain Shape",
    "priority",
    "Light",
    "Laser",
    "Cap Zone",
    "BG Shape",
    "Background Layer",
    "Rotate Joint",
    "Slider Joint",
    "Rod Joint",
    "Gear Joint",
    "65535",
    "16777215",
];

const T_ZERO_MAX: u8 = 239;
const T_NULL: u8 = 240;
const T_TRUE: u8 = 241;
const T_FALSE: u8 = 242;
const T_EOBJECT: u8 = 243;
const T_EARRAY: u8 = 244;
const T_ESTRING: u8 = 245;
const T_OBJECT: u8 = 246;
const T_ARRAY: u8 = 247;
const T_INTEGER: u8 = 248;
const T_LONG: u8 = 249;
const T_FLOAT: u8 = 250;
const T_DOUBLE: u8 = 251;
const T_STRING: u8 = 252;
const T_STRING_ADD: u8 = 253;
const T_STRING_GET: u8 = 254;
const T_BINARY: u8 = 255;

fn zigzag_encode32(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

fn zigzag_decode32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

fn write_varint32(out: &mut Vec<u8>, mut v: u32) {
    while v >= 128 {
        out.push((v & 127) as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

fn write_vstring(out: &mut Vec<u8>, s: &str) {
    write_varint32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

struct Encoder {
    dict: HashMap<&'static str, u32>,
}

impl Encoder {
    fn new() -> Self {
        let mut dict = HashMap::new();
        for (i, s) in PSON_DICT.iter().enumerate() {
            dict.insert(*s, i as u32);
        }
        Self { dict }
    }

    fn encode(&self, v: &Value, out: &mut Vec<u8>) {
        match v {
            Value::Null => out.push(T_NULL),
            Value::Bool(true) => out.push(T_TRUE),
            Value::Bool(false) => out.push(T_FALSE),
            Value::String(s) => self.encode_string(s, out),
            Value::Number(n) => self.encode_number(n, out),
            Value::Array(arr) => {
                if arr.is_empty() {
                    out.push(T_EARRAY);
                } else {
                    out.push(T_ARRAY);
                    write_varint32(out, arr.len() as u32);
                    for item in arr {
                        self.encode(item, out);
                    }
                }
            }
            Value::Object(map) => {
                if map.is_empty() {
                    out.push(T_EOBJECT);
                } else {
                    out.push(T_OBJECT);
                    write_varint32(out, map.len() as u32);
                    for (k, val) in map {
                        if let Some(&idx) = self.dict.get(k.as_str()) {
                            out.push(T_STRING_GET);
                            write_varint32(out, idx);
                        } else {
                            out.push(T_STRING);
                            write_vstring(out, k);
                        }
                        self.encode(val, out);
                    }
                }
            }
        }
    }

    fn encode_string(&self, s: &str, out: &mut Vec<u8>) {
        if s.is_empty() {
            out.push(T_ESTRING);
        } else if let Some(&idx) = self.dict.get(s) {
            out.push(T_STRING_GET);
            write_varint32(out, idx);
        } else {
            out.push(T_STRING);
            write_vstring(out, s);
        }
    }

    fn encode_number(&self, n: &Number, out: &mut Vec<u8>) {
        // JS: parseInt(a) === a -> integer path (zigzag32).
        if let Some(i) = n.as_i64() {
            if (i32::MIN as i64..=i32::MAX as i64).contains(&i) {
                let z = zigzag_encode32(i as i32);
                if z <= T_ZERO_MAX as u32 {
                    out.push(z as u8);
                } else {
                    out.push(T_INTEGER);
                    write_varint32(out, z);
                }
                return;
            }
        }
        let f = n.as_f64().unwrap_or(0.0);
        if f.fract() == 0.0 && f >= i32::MIN as f64 && f <= i32::MAX as f64 {
            let z = zigzag_encode32(f as i32);
            if z <= T_ZERO_MAX as u32 {
                out.push(z as u8);
            } else {
                out.push(T_INTEGER);
                write_varint32(out, z);
            }
            return;
        }
        let f32v = f as f32;
        if (f32v as f64) == f {
            out.push(T_FLOAT);
            out.extend_from_slice(&f32v.to_le_bytes());
        } else {
            out.push(T_DOUBLE);
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.buf.len() {
            return Err(format!("PSON: unexpected end at byte {}", self.pos));
        }
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.buf.len() {
            return Err(format!(
                "PSON: unexpected end at byte {} (need {})",
                self.pos, n
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn varint32(&mut self) -> Result<u32, String> {
        let mut result: u32 = 0;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            if shift < 32 {
                result |= ((b & 0x7f) as u32) << shift;
            }
            if b & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift > 35 {
                return Err(format!("PSON: varint too long at byte {}", self.pos));
            }
        }
    }
    fn vstring(&mut self) -> Result<String, String> {
        let len = self.varint32()? as usize;
        let raw = self.take(len)?;
        Ok(String::from_utf8_lossy(raw).into_owned())
    }
    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn decode(&mut self) -> Result<Value, String> {
        let tag = self.u8()?;
        if tag <= T_ZERO_MAX {
            return Ok(Value::Number(Number::from(zigzag_decode32(tag as u32))));
        }
        match tag {
            T_NULL => Ok(Value::Null),
            T_TRUE => Ok(Value::Bool(true)),
            T_FALSE => Ok(Value::Bool(false)),
            T_EOBJECT => Ok(Value::Object(Map::new())),
            T_EARRAY => Ok(Value::Array(Vec::new())),
            T_ESTRING => Ok(Value::String(String::new())),
            T_OBJECT => {
                let count = self.varint32()?;
                let mut map = Map::new();
                for _ in 0..count {
                    let k = self.decode_key()?;
                    let val = self.decode()?;
                    map.insert(k, val);
                }
                Ok(Value::Object(map))
            }
            T_ARRAY => {
                let count = self.varint32()?;
                let mut arr = Vec::with_capacity(count.min(65536) as usize);
                for _ in 0..count {
                    arr.push(self.decode()?);
                }
                Ok(Value::Array(arr))
            }
            T_INTEGER => {
                let z = self.varint32()?;
                Ok(Value::Number(Number::from(zigzag_decode32(z))))
            }
            T_LONG => {
                // 64-bit zigzag varint (unused by bonk states, supported for safety).
                let mut result: u64 = 0;
                let mut shift = 0u32;
                loop {
                    let b = self.u8()?;
                    if shift < 64 {
                        result |= ((b & 0x7f) as u64) << shift;
                    }
                    if b & 0x80 == 0 {
                        break;
                    }
                    shift += 7;
                    if shift > 70 {
                        return Err("PSON: varint64 too long".into());
                    }
                }
                let signed = ((result >> 1) as i64) ^ -((result & 1) as i64);
                Ok(Value::Number(Number::from(signed)))
            }
            T_FLOAT => {
                let f = self.f32()? as f64;
                Ok(Value::Number(
                    Number::from_f64(f).unwrap_or_else(|| Number::from(0)),
                ))
            }
            T_DOUBLE => {
                let f = self.f64()?;
                Ok(Value::Number(
                    Number::from_f64(f).unwrap_or_else(|| Number::from(0)),
                ))
            }
            T_STRING => Ok(Value::String(self.vstring()?)),
            T_STRING_ADD => {
                let s = self.vstring()?;
                // The static pair never emits STRING_ADD; accept it gracefully.
                Ok(Value::String(s))
            }
            T_STRING_GET => {
                let idx = self.varint32()? as usize;
                Ok(dict_value(idx))
            }
            T_BINARY => {
                let len = self.varint32()? as usize;
                let raw = self.take(len)?;
                Ok(Value::String(String::from_utf8_lossy(raw).into_owned()))
            }
            other => Err(format!(
                "PSON: illegal type {} at byte {}",
                other,
                self.pos - 1
            )),
        }
    }

    fn decode_key(&mut self) -> Result<String, String> {
        match self.decode()? {
            Value::String(s) => Ok(s),
            Value::Number(n) => Ok(n.to_string()),
            Value::Null => Ok("undefined".into()),
            other => Ok(other.to_string()),
        }
    }
}

fn dict_value(idx: usize) -> Value {
    match PSON_DICT.get(idx) {
        Some(s) => Value::String((*s).to_string()),
        None => Value::Null,
    }
}

/// Encode a JSON value to PSON bytes.
pub fn encode(value: &Value) -> Vec<u8> {
    let enc = Encoder::new();
    let mut out = Vec::new();
    enc.encode(value, &mut out);
    out
}

/// Decode PSON bytes to a JSON value.
pub fn decode(bytes: &[u8]) -> Result<Value, String> {
    let mut dec = Decoder { buf: bytes, pos: 0 };
    dec.decode()
}

/// Encode a JSON value to PSON then standard base64 (matching
/// `dcodeIO.ByteBuffer.toBase64()`).
pub fn encode_base64(value: &Value) -> String {
    crate::game::codec::base64_encode(&encode(value))
}

/// Decode a base64 PSON payload.
pub fn decode_base64(b64: &str) -> Result<Value, String> {
    let raw = crate::game::codec::base64_decode(b64.as_bytes())?;
    decode(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_scalars_and_containers() {
        for v in [
            Value::Null,
            json!(true),
            json!(false),
            json!(0),
            json!(1),
            json!(-1),
            json!(239),
            json!(-240),
            json!(100000),
            json!(-100000),
            1.5f64.into(),
            std::f64::consts::PI.into(),
            json!(""),
            json!("hello"),
            json!("physics"), // static dictionary hit
            json!([]),
            json!([1, 2, 3]),
            json!({}),
            json!({"a": 1, "b": [true, null, "s"], "physics": {"ppm": 12}}),
        ] {
            let bytes = encode(&v);
            let back = decode(&bytes).unwrap();
            if let Value::Number(n) = &v {
                // 1.5 and PI are f32/f64; compare numerically.
                let diff = (back.as_f64().unwrap() - n.as_f64().unwrap()).abs();
                assert!(diff < 1e-6, "mismatch {:?} -> {:?}", v, back);
            } else {
                assert_eq!(v, back, "roundtrip mismatch");
            }
        }
    }

    #[test]
    fn matches_reference_vectors() {
        let text = match std::fs::read_to_string("work/pson_vectors.json") {
            Ok(t) => t,
            Err(_) => return,
        };
        let vectors: Vec<Value> = serde_json::from_str(&text).unwrap();
        for v in vectors {
            let input = &v["json"];
            let expected = v["pson_base64"].as_str().unwrap();
            let got = encode_base64(input);
            assert_eq!(
                got,
                expected,
                "PSON bytes differ for {:?}",
                &format!("{:?}", input)[..input.to_string().len().min(60)]
            );
            let back = decode_base64(expected).unwrap();
            assert_eq!(
                canonical(back),
                canonical(input.clone()),
                "decode mismatch for {}",
                expected
            );
        }
    }

    fn canonical(v: Value) -> String {
        // Compare numbers by f64 value so 1 vs 1.0 doesn't matter.
        match v {
            Value::Number(n) => format!("{}", n.as_f64().unwrap_or(0.0)),
            Value::Array(a) => format!(
                "[{}]",
                a.into_iter().map(canonical).collect::<Vec<_>>().join(",")
            ),
            Value::Object(m) => {
                let mut keys: Vec<_> = m.keys().cloned().collect();
                keys.sort();
                format!(
                    "{{{}}}",
                    keys.into_iter()
                        .map(|k| format!("{}:{}", k, canonical(m[&k].clone())))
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
