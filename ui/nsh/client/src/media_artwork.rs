use app_core::{Application, CoverSize, RequestError, bili_image_host, image_url};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::io::Cursor;

pub fn load(app: &Application, url: &str) -> Result<Option<String>, RequestError> {
    if !image_url(url).is_some_and(|u| bili_image_host(&u)) {
        return Ok(None);
    }
    let bytes = app.catalog().sized_cover(url, CoverSize::VIDEO)?;
    Ok(thumbnail(&bytes))
}

fn thumbnail(data: &[u8]) -> Option<String> {
    if data.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(20 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .ok()?
        .resize_to_fill(320, 320, FilterType::Triangle)
        .to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 83)
        .encode_image(&image)
        .ok()?;
    (out.len() <= 96 * 1024).then(|| STANDARD.encode(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_only_bounded_decodable_square_artwork() {
        let mut data = Vec::new();
        JpegEncoder::new(&mut data)
            .encode_image(&image::RgbImage::new(640, 360))
            .unwrap();
        let bytes = STANDARD.decode(thumbnail(&data).unwrap()).unwrap();
        assert_eq!(
            ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .unwrap()
                .into_dimensions()
                .unwrap(),
            (320, 320)
        );
        assert_eq!(thumbnail(b"invalid"), None);
    }
}
