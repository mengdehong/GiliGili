use serde::{Deserialize, Serialize};

const COLS: usize = 8;
const ROWS: usize = 5;
const FINDER: [u8; 2] = [0xaa, 0x55];
pub const BLOCK: usize = 48;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Geometry {
    pub version: u8,
    pub x: usize,
    pub y: usize,
    pub block: usize,
    pub columns: usize,
    pub rows: usize,
    pub sync: [u8; 2],
    pub frame_bits: u8,
    pub crc_polynomial: u8,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            version: 1,
            x: 48,
            y: 48,
            block: BLOCK,
            columns: COLS,
            rows: ROWS,
            sync: FINDER,
            frame_bits: 16,
            crc_polynomial: 0x07,
        }
    }
}
