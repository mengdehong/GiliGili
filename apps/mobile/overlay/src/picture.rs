use media_core::playback::{FITS, PictureFit};

const MAX_DIMENSION: u32 = 32_768;

fn picture_size(index: u32, w: u32, h: u32, sw: u32, sh: u32) -> u64 {
    let valid = |n| (1..=MAX_DIMENSION).contains(&n);
    if !valid(w) || !valid(h) {
        return 0;
    }
    let pack = |width, height| (u64::from(width) << 32) | u64::from(height);
    if !valid(sw) || !valid(sh) {
        return pack(w, h);
    }
    let fit = FITS.get(index as usize).map_or(PictureFit::Auto, |p| p.0);
    let layout = |fit: PictureFit| {
        let (x, y) = fit.layout([w as f32, h as f32], Some([sw, sh]), 1.);
        ((x.round() as u32).max(1), (y.round() as u32).max(1))
    };
    let (mut x, mut y) = layout(fit);
    if !valid(x) || !valid(y) {
        (x, y) = layout(PictureFit::Auto);
    }
    pack(x, y)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_VideoSurface_pictureSize(
    _: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    index: u32,
    width: u32,
    height: u32,
    source_width: u32,
    source_height: u32,
) -> jni::sys::jlong {
    picture_size(index, width, height, source_width, source_height) as i64
}

#[cfg(any(target_os = "ios", target_os = "tvos"))]
#[unsafe(no_mangle)]
pub extern "C" fn giligili_picture_size(
    index: u32,
    width: u32,
    height: u32,
    source_width: u32,
    source_height: u32,
) -> u64 {
    picture_size(index, width, height, source_width, source_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(fit: PictureFit, w: u32, h: u32, sw: u32, sh: u32) -> (u32, u32) {
        let index = FITS.iter().position(|(f, _)| *f == fit).unwrap();
        let result = picture_size(index as u32, w, h, sw, sh);
        ((result >> 32) as u32, result as u32)
    }

    #[test]
    fn output_is_pixel_rounded_and_can_extend_past_the_stage() {
        assert_eq!(size(PictureFit::Auto, 1080, 2400, 1920, 1080), (1080, 608));
        assert_eq!(size(PictureFit::Crop, 1080, 2400, 1920, 1080), (4267, 2400));
        assert_eq!(
            size(PictureFit::Original, 1080, 2400, 1920, 1080),
            (1920, 1080)
        );
        assert_eq!(
            size(PictureFit::Stretch, 1080, 2400, 1920, 1080),
            (1080, 2400)
        );
    }

    #[test]
    fn temporary_missing_sizes_and_malformed_aspects_are_bounded() {
        assert_eq!(size(PictureFit::Crop, 1080, 600, 0, 0), (1080, 600));
        assert_eq!(size(PictureFit::Auto, 1080, 0, 640, 360), (0, 0));
        assert_eq!(size(PictureFit::Crop, 1080, 600, 1, 16384), (1, 600));
        assert_eq!(
            picture_size(u32::MAX, 800, 800, 640, 360),
            picture_size(0, 800, 800, 640, 360)
        );
    }
}
