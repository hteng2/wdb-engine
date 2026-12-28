//! BinaryPack codec matching `peerjs-js-binarypack` (the msgpack-like format
//! PeerJS uses for its default `binary` data-channel serialization).
//!
//! Only the value subset needed by bonk's P2P input messages
//! (`{i, f, c}`) plus general JSON values is implemented, using the same
//! integer/string/array/map tags as the reference JS implementation.

use serde_json::{Map, Number, Value};

const MAX_FIX_INT: i64 = 127;
const MIN_FIX_INT: i64 = -32;

struct Encoder {
    out: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Self { out: Vec::new() }
    }
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn pack_i64(&mut self, t: i64) {
        if (MIN_FIX_INT..=MAX_FIX_INT).contains(&t) {
            self.u8((t & 0xff) as u8);
        } else if (0..=255).contains(&t) {
            self.u8(204);
            self.u8(t as u8);
        } else if (-128..=127).contains(&t) {
            self.u8(208);
            self.u8((t as i8) as u8);
        } else if (0..=65535).contains(&t) {
            self.u8(205);
            self.u16(t as u16);
        } else if (-32768..=32767).contains(&t) {
            self.u8(209);
            self.u16((t as i16) as u16);
        } else if (0..=4294967295).contains(&t) {
            self.u8(206);
            self.u32(t as u32);
        } else if (i32::MIN as i64..=i32::MAX as i64).contains(&t) {
            self.u8(210);
            self.u32((t as i32) as u32);
        } else {
            self.u8(211);
            self.u64(t as u64);
        }
    }
    fn pack_u64(&mut self, t: u64) {
        if t <= i64::MAX as u64 {
            self.pack_i64(t as i64);
        } else {
            self.u8(207);
            self.u64(t);
        }
    }
    fn pack_f64(&mut self, f: f64) {
        self.u8(203);
        self.out.extend_from_slice(&f.to_be_bytes());
    }
    fn pack_string(&mut self, s: &str) {
        let b = s.as_bytes();
        let len = b.len();
        if len <= 15 {
            self.u8(176 + len as u8);
        } else if len <= 65535 {
            self.u8(216);
            self.u16(len as u16);
        } else {
            self.u8(217);
            self.u32(len as u32);
        }
        self.out.extend_from_slice(b);
    }
    fn pack_value(&mut self, v: &Value) {
        match v {
            Value::Null => self.u8(192),
            Value::Bool(true) => self.u8(195),
            Value::Bool(false) => self.u8(194),
            Value::String(s) => self.pack_string(s),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    self.pack_i64(i);
                } else if let Some(u) = n.as_u64() {
                    self.pack_u64(u);
                } else {
                    self.pack_f64(n.as_f64().unwrap_or(0.0));
                }
            }
            Value::Array(arr) => {
                let len = arr.len();
                if len <= 15 {
                    self.u8(144 + len as u8);
                } else if len <= 65535 {
                    self.u8(220);
                    self.u16(len as u16);
                } else {
                    self.u8(221);
                    self.u32(len as u32);
                }
                for item in arr {
                    self.pack_value(item);
                }
            }
            Value::Object(map) => {
                let len = map.len();
                if len <= 15 {
                    self.u8(128 + len as u8);
                } else if len <= 65535 {
                    self.u8(222);
                    self.u16(len as u16);
                } else {
                    self.u8(223);
                    self.u32(len as u32);
                }
                for (k, val) in map {
                    self.pack_string(k);
                    self.pack_value(val);
                }
            }
        }
    }
}

/// Encode a JSON object with BinaryPack (matches PeerJS `util.pack`).
pub fn encode(v: &Value) -> Vec<u8> {
    let mut enc = Encoder::new();
    enc.pack_value(v);
    enc.out
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.buf.len() {
            return Err("binarypack: truncated data".into());
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn number_from_f64(f: f64) -> Value {
        Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
    fn string(&mut self, len: usize) -> Result<Value, String> {
        let b = self.take(len)?;
        Ok(Value::String(String::from_utf8_lossy(b).into_owned()))
    }
    fn array(&mut self, len: usize) -> Result<Value, String> {
        let mut out = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            out.push(self.value()?);
        }
        Ok(Value::Array(out))
    }
    fn map(&mut self, len: usize) -> Result<Value, String> {
        let mut out = Map::new();
        for _ in 0..len {
            let k = self.value()?;
            let k = match k {
                Value::String(s) => s,
                other => other.to_string(),
            };
            let v = self.value()?;
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }
    fn value(&mut self) -> Result<Value, String> {
        let tag = self.u8()?;
        if tag < 128 {
            return Ok(Value::Number(Number::from(tag)));
        }
        if (224..=255).contains(&tag) {
            // Negative fixint (-32..-1)
            return Ok(Value::Number(Number::from(tag as i8 as i64)));
        }
        let fix = |mask: u8| -> Option<usize> {
            if tag & 0xf0 == mask {
                Some((tag & 0x0f) as usize)
            } else {
                None
            }
        };
        if let Some(n) = fix(0xa0) {
            return self.string(n); // fixraw
        }
        if let Some(n) = fix(0xb0) {
            return self.string(n); // fixstr
        }
        if let Some(n) = fix(0x90) {
            return self.array(n);
        }
        if let Some(n) = fix(0x80) {
            return self.map(n);
        }
        match tag {
            192 => Ok(Value::Null),
            193 => Ok(Value::Null), // undefined
            194 => Ok(Value::Bool(false)),
            195 => Ok(Value::Bool(true)),
            202 => {
                let b = self.take(4)?;
                let f = f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64;
                Ok(Self::number_from_f64(f))
            }
            203 => {
                let b = self.take(8)?;
                let f = f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                Ok(Self::number_from_f64(f))
            }
            204 => Ok(Value::Number(Number::from(self.u8()? as u64))),
            205 => Ok(Value::Number(Number::from(self.u16()? as u64))),
            206 => Ok(Value::Number(Number::from(self.u32()? as u64))),
            207 => Ok(Value::Number(Number::from(self.u64()?))),
            208 => Ok(Value::Number(Number::from(self.u8()? as i8 as i64))),
            209 => Ok(Value::Number(Number::from(self.u16()? as i16 as i64))),
            210 => Ok(Value::Number(Number::from(self.u32()? as i32 as i64))),
            211 => Ok(Value::Number(Number::from(self.u64()? as i64))),
            212..=215 => Ok(Value::Null), // fixext
            216 => {
                let n = self.u16()? as usize;
                self.string(n)
            }
            217 => {
                let n = self.u32()? as usize;
                self.string(n)
            }
            218 => {
                let n = self.u16()? as usize;
                self.string(n)
            }
            219 => {
                let n = self.u32()? as usize;
                self.string(n)
            }
            220 => {
                let n = self.u16()? as usize;
                self.array(n)
            }
            221 => {
                let n = self.u32()? as usize;
                self.array(n)
            }
            222 => {
                let n = self.u16()? as usize;
                self.map(n)
            }
            223 => {
                let n = self.u32()? as usize;
                self.map(n)
            }
            other => Err(format!("binarypack: unsupported tag {}", other)),
        }
    }
}

/// Decode BinaryPack bytes into a JSON value.
pub fn decode(data: &[u8]) -> Result<Value, String> {
    let mut dec = Decoder { buf: data, pos: 0 };
    dec.value()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_reference_input_message() {
        // PeerJS BinaryPack for `{i:38, f:324, c:45}`.
        let v = json!({"i": 38, "f": 324, "c": 45});
        assert_eq!(
            encode(&v),
            vec![0x83, 0xb1, b'i', 0x26, 0xb1, b'f', 0xcd, 0x01, 0x44, 0xb1, b'c', 0x2d]
        );
        assert_eq!(decode(&encode(&v)).unwrap(), v);
    }

    #[test]
    fn round_trips_values() {
        for v in [
            json!(null),
            json!(true),
            json!(false),
            json!(0),
            json!(127),
            json!(-32),
            json!(-1),
            json!(255),
            json!(256),
            json!(-129),
            json!(70000),
            json!(-70000),
            json!(5_000_000_000i64),
            json!(-5_000_000_000i64),
            json!(1.5),
            json!(std::f64::consts::PI),
            json!(""),
            json!("hello"),
            json!("a long-ish string exceeding 15 bytes for str16"),
            json!([]),
            json!([1, 2, 3]),
            json!({"i": 2, "f": 0, "c": 1}),
            json!({"nested": {"a": [true, null, -500], "s": "x"}}),
        ] {
            let bytes = encode(&v);
            let back = decode(&bytes).unwrap();
            assert_eq!(back, v, "roundtrip mismatch for {}", v);
        }
    }
}
