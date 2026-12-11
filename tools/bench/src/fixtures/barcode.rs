use serde::{Deserialize, Serialize};

const COLS: usize = 8;
const ROWS: usize = 5;
const FINDER: [u8; 2] = [0xaa, 0x55];
pub const BLOCK: usize = 48;
pub const WIDTH: usize = COLS * BLOCK;
pub const HEIGHT: usize = ROWS * BLOCK;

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

fn crc(bytes: [u8; 2]) -> u8 {
    bytes.into_iter().fold(0u8, |mut acc, byte| {
        acc ^= byte;
        for _ in 0..8 {
            acc = (acc << 1) ^ if acc & 0x80 != 0 { 0x07 } else { 0 };
        }
        acc
    })
}

pub fn write_frame(frame: u16, pixels: &mut [u8]) {
    let bytes = frame.to_be_bytes();
    for (row, value) in [FINDER[0], FINDER[1], bytes[0], bytes[1], crc(bytes)]
        .into_iter()
        .enumerate()
    {
        for y in row * BLOCK..(row + 1) * BLOCK {
            for col in 0..COLS {
                let start = y * WIDTH + col * BLOCK;
                pixels[start..start + BLOCK].fill(if value & (0x80 >> col) == 0 { 0 } else { 255 });
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Location {
    x: f64,
    y: f64,
    cell: f64,
}

pub struct Image<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a [u8],
}

impl Image<'_> {
    fn at(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x]
    }

    pub fn decode(&self, loc: Location) -> Option<u16> {
        if loc.x < 0.0
            || loc.y < 0.0
            || loc.x + 7.0 * loc.cell >= self.width as f64
            || loc.y + 4.0 * loc.cell >= self.height as f64
        {
            return None;
        }
        let get = |r: usize, c: usize| {
            self.at((loc.x + c as f64 * loc.cell) as usize, (loc.y + r as f64 * loc.cell) as usize)
        };
        let white = f64::from(get(0, 0)) + f64::from(get(1, 1));
        let black = f64::from(get(1, 0)) + f64::from(get(0, 1));
        if white - black < 120.0 {
            return None;
        }
        let threshold = ((white + black) / 4.0) as u8;
        let row = |r| (0..COLS).fold(0, |bits, col| (bits << 1) | u8::from(get(r, col) > threshold));
        if [row(0), row(1)] != FINDER {
            return None;
        }
        let data = [row(2), row(3)];
        (row(4) == crc(data)).then(|| u16::from_be_bytes(data))
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn fits_fullscreen(&self, loc: Location) -> bool {
        let stamp = Geometry::default();
        let w = self.width as f64;
        let h = self.height as f64;
        let (source_w, source_h) = (f64::from(super::WIDTH), f64::from(super::HEIGHT));
        let scale = (w / source_w).min(h / source_h);
        let expected_cell = scale * stamp.block as f64;
        let stamp_x = (w - source_w * scale) / 2.0 + (stamp.x as f64 + stamp.block as f64 / 2.0) * scale;
        let stamp_y = (h - source_h * scale) / 2.0 + (stamp.y as f64 + stamp.block as f64 / 2.0) * scale;
        (loc.cell - expected_cell).abs() <= (expected_cell * 0.035).max(0.5)
            && (loc.x - stamp_x).abs() <= expected_cell * 0.75
            && (loc.y - stamp_y).abs() <= expected_cell * 0.85
    }

    pub fn locate(&self, expected_cell: f64) -> Option<(Location, u16)> {
        let limit_x = self.width * 2 / 3;
        let limit_y = self.height * 2 / 3;
        let min = (expected_cell * 0.24).max(2.0);
        let max = (expected_cell * 1.25).max(min);
        for y in (0..limit_y).step_by(2) {
            let mut edges = [0; 7];
            let mut n = 0;
            let mut last = self.at(0, y) > 128;
            for x in 1..limit_x {
                let bright = self.at(x, y) > 128;
                if bright == last {
                    continue;
                }
                last = bright;
                edges[n % edges.len()] = x;
                n += 1;
                if n < edges.len() || !bright {
                    continue;
                }
                let start = n - edges.len();
                let first = edges[start % edges.len()];
                let cell = (x - first) as f64 / 6.0;
                if cell < min
                    || cell > max
                    || (1..6).any(|i| {
                        ((edges[(start + i) % edges.len()] - first) as f64 - i as f64 * cell).abs()
                            > (cell * 0.27).max(1.0)
                    })
                {
                    continue;
                }
                for offset in [0.0, 0.22, -0.22] {
                    let loc = Location {
                        x: first as f64 - cell / 2.0,
                        y: y as f64 + offset * cell,
                        cell,
                    };
                    if let Some(id) = self.decode(loc) {
                        return Some((loc, id));
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_fit_accepts_centered_letterboxing_and_rejects_sidebar_or_offset() {
        let image = Image { width: 960, height: 624, pixels: &[] };
        let centered = Location { x: 18.0, y: 60.0, cell: 12.0 };
        assert!(image.fits_fullscreen(centered));
        assert!(!image.fits_fullscreen(Location { cell: 9.0, ..centered }));
        assert!(!image.fits_fullscreen(Location { y: 85.0, ..centered }));
    }

    #[test]
    fn locates_scaled_barcode_and_rejects_bad_crc() -> anyhow::Result<()> {
        let mut stamp = vec![0; WIDTH * HEIGHT];
        for cell in [3, 6, 8, 12] {
            for id in [0, 257, 0xa5a5, u16::MAX] {
                write_frame(id, &mut stamp);
                let (w, h) = (160, 100);
                let (ox, oy) = (19, 27);
                let mut pixels = vec![115; w * h];
                for y in 0..ROWS * cell {
                    for x in 0..COLS * cell {
                        pixels[(oy + y) * w + ox + x] =
                            stamp[(y * BLOCK / cell) * WIDTH + x * BLOCK / cell];
                    }
                }
                let (pos, decoded) =
                    Image { width: w, height: h, pixels: &pixels }.locate(12.0).unwrap();
                assert_eq!(decoded, id);
                for y in 4 * cell..5 * cell {
                    for x in 0..cell {
                        pixels[(oy + y) * w + ox + x] ^= 255;
                    }
                }
                assert_eq!(Image { width: w, height: h, pixels: &pixels }.decode(pos), None);
            }
        }
        Ok(())
    }
}
