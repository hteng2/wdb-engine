//! Shared sim input bitfield for the reference and V2 engines.

#[derive(Clone, Copy, Debug, Default)]
pub struct SimInput {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub action: bool,
    pub action2: bool,
}

impl SimInput {
    pub fn from_bits(bits: u8) -> Self {
        Self {
            left: bits & 1 != 0,
            right: bits & 2 != 0,
            up: bits & 4 != 0,
            down: bits & 8 != 0,
            action: bits & 16 != 0,
            action2: bits & 32 != 0,
        }
    }
}
