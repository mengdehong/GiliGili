//! Plain, uncompressed QR codes for sharing and for native login prompts.
//! Never log the text or retain an encoded image after the prompt closes.
use qrcode::{Color, QrCode};

pub enum Size {
    Compact,
    Large,
}

pub struct Image {
    pub side: u32,
    pub rgba: Vec<u8>,
}

pub fn render(text: &str, size: Size) -> Option<Image> {
    if text.len() > 4096 {
        return None;
    }
    let code = QrCode::new(text.as_bytes()).ok()?;
    let modules = code.width();
    let padded = modules + 8;
    let scale = match size {
        Size::Compact => 140_usize.div_ceil(padded),
        Size::Large => (384 / padded).clamp(1, 6),
    };
    let side = padded * scale;
    let mut rgba = vec![255; side * side * 4];
    for y in 0..modules {
        for x in 0..modules {
            if code[(x, y)] != Color::Dark {
                continue;
            }
            for dy in 0..scale {
                let offset = (((y + 4) * scale + dy) * side + (x + 4) * scale) * 4;
                for pixel in rgba[offset..offset + scale * 4].as_chunks_mut::<4>().0 {
                    pixel[..3].fill(0);
                }
            }
        }
    }
    Some(Image { side: side as u32, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sizes_keep_the_four_module_quiet_zone_and_opaque_pixels() {
        for size in [Size::Compact, Size::Large] {
            let text = "https://example.com/video/av123?p=2&t=61.23";
            let image = render(text, size).unwrap();
            let side = image.side as usize;
            let modules = QrCode::new(text).unwrap().width();
            let quiet = side / (modules + 8) * 4;
            assert!((140..=384).contains(&side));
            for (index, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
                let x = index % side;
                let y = index / side;
                assert_eq!(pixel[3], 255);
                if x < quiet || x >= side - quiet || y < quiet || y >= side - quiet {
                    assert_eq!(*pixel, [255; 4]);
                } else if (x == quiet || x == side - quiet - 1) && y == quiet {
                    assert_eq!(*pixel, [0, 0, 0, 255]);
                }
            }
        }
    }
}
