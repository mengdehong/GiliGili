use std::{io::Cursor, sync::Arc};

use app_core::CoverSize;
use fast_image_resize::{
    FilterType, ResizeAlg, ResizeOptions, Resizer,
    images::{TypedCroppedImage, TypedImage, TypedImageRef},
    pixels,
};
use gpui_kit::RenderImage;
use image::{
    AnimationDecoder, DynamicImage, ExtendedColorType, Frame, GenericImageView, ImageDecoder,
    ImageEncoder, ImageError, ImageFormat, ImageReader, RgbaImage, codecs::png::PngEncoder,
    metadata::Orientation,
};
use smallvec::{SmallVec, smallvec};

const MAX_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_DECODE_BYTES: u64 = MAX_PIXELS * 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    Center,
    Top,
    Inside,
}

pub(crate) struct Decoded {
    pub image: Arc<RenderImage>,
    pub dimensions: (u32, u32),
    pub gif: bool,
    pub has_alpha: bool,
}

pub(crate) struct AnimationLimits {
    pub frames: usize,
    pub bytes: usize,
}

impl AnimationLimits {
    pub(crate) fn decode<'a>(
        &self,
        decoder: impl AnimationDecoder<'a>,
        size: CoverSize,
        fit: Fit,
    ) -> Option<Arc<RenderImage>> {
        let mut frames = SmallVec::<[Frame; 1]>::new();
        let mut bytes = 0;
        let mut resizer = Resizer::new();
        for frame in decoder.into_frames() {
            let Ok(frame) = frame else {
                frames.truncate(1);
                break;
            };
            let delay = frame.delay();
            let mut rgba =
                resize_with(&mut resizer, DynamicImage::ImageRgba8(frame.into_buffer()), size, fit)
                    .into_rgba8();
            bytes += rgba.as_raw().len();
            if bytes > self.bytes || frames.len() == self.frames {
                frames.truncate(1);
                break;
            }
            for pixel in rgba.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            frames.push(Frame::from_parts(rgba, 0, 0, delay));
        }
        (!frames.is_empty()).then(|| Arc::new(RenderImage::new(frames)))
    }
}

#[derive(Clone, Copy)]
struct Region {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    output: (u32, u32),
}

impl Region {
    fn new((width, height): (u32, u32), size: CoverSize, fit: Fit) -> Self {
        let w = u32::from(size.width.get());
        let h = u32::from(size.height.get());
        let sx = f64::from(w) / f64::from(width);
        let sy = f64::from(h) / f64::from(height);
        if fit == Fit::Inside {
            let scale = sx.min(sy).min(1.);
            let edge = |n| (f64::from(n) * scale).round().max(1.) as u32;
            return Self {
                left: 0,
                top: 0,
                width,
                height,
                output: (edge(width), edge(height)),
            };
        }
        let scale = sx.max(sy);
        let cw = ((f64::from(w) / scale).round() as u32).clamp(1, width);
        let ch = ((f64::from(h) / scale).round() as u32).clamp(1, height);
        Self {
            left: (width - cw) / 2,
            top: if fit == Fit::Top { 0 } else { (height - ch) / 2 },
            width: cw,
            height: ch,
            output: (w.min(cw), h.min(ch)),
        }
    }
}

pub(crate) fn decode(
    bytes: &[u8],
    layout: impl FnOnce((u32, u32)) -> (CoverSize, Fit),
) -> Option<Decoded> {
    decode_checked(bytes, |dimensions| Some(layout(dimensions)))
}

pub(crate) fn decode_checked(
    bytes: &[u8],
    layout: impl FnOnce((u32, u32)) -> Option<(CoverSize, Fit)>,
) -> Option<Decoded> {
    let format = image::guess_format(bytes).ok()?;
    if !ui_core::export::is_local_image_format(format) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w.min(h) == 0
        || u64::from(w) * u64::from(h) > MAX_PIXELS
        || decoder.total_bytes() > MAX_DECODE_BYTES
    {
        return None;
    }
    if format == ImageFormat::Gif {
        let mut gif_limits = image::Limits::default();
        gif_limits.max_image_width = Some(w);
        gif_limits.max_image_height = Some(h);
        gif_limits.max_alloc = Some((u64::from(w) * u64::from(h) * 4).min(MAX_DECODE_BYTES));
        decoder.set_limits(gif_limits).ok()?;
    }
    let orientation = decoder.orientation().ok()?;
    let dimensions = match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    };
    let (size, fit) = layout(dimensions)?;
    let region = Region::new(dimensions, size, fit);
    if format == ImageFormat::WebP
        && orientation == Orientation::NoTransforms
        && let Some(pixels) = webp_bgra(bytes, region)
    {
        return Some(Decoded {
            image: render_bgra(pixels),
            dimensions,
            gif: false,
            has_alpha: true,
        });
    }
    let reduced = if format == ImageFormat::Jpeg {
        scaled_jpeg(bytes, (w, h), region)
    } else {
        None
    };
    let mut picture = match reduced {
        Some(picture) => picture,
        None => DynamicImage::from_decoder(decoder).ok()?,
    };
    picture.apply_orientation(orientation);
    let has_alpha = picture.color().has_alpha();
    let image = render_cover(resize(picture, size, fit));
    Some(Decoded {
        image,
        dimensions,
        gif: format == ImageFormat::Gif,
        has_alpha,
    })
}

fn scaled_jpeg(bytes: &[u8], (w, h): (u32, u32), region: Region) -> Option<DynamicImage> {
    let scale = (f64::from(region.output.0) / f64::from(region.width))
        .max(f64::from(region.output.1) / f64::from(region.height));
    if scale > 0.5 {
        return None;
    }
    let edge = (f64::from(w.max(h)) * scale).ceil() as u16;
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(MAX_DECODE_BYTES as usize);
    let (width, height) = decoder.scale(edge, edge).ok()?;
    let (width, height) = (u32::from(width), u32::from(height));
    match decoder.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => Some(DynamicImage::ImageRgb8(image::RgbImage::from_raw(
            width,
            height,
            decoder.decode().ok()?,
        )?)),
        jpeg_decoder::PixelFormat::L8 => Some(DynamicImage::ImageLuma8(image::GrayImage::from_raw(
            width,
            height,
            decoder.decode().ok()?,
        )?)),
        _ => None,
    }
}

pub(super) fn webp_bgra_fit(
    bytes: &[u8],
    dimensions: (u32, u32),
    size: CoverSize,
    fit: Fit,
) -> Option<RgbaImage> {
    webp_bgra(bytes, Region::new(dimensions, size, fit))
}

#[cfg(not(target_arch = "wasm32"))]
fn webp_bgra(bytes: &[u8], region: Region) -> Option<RgbaImage> {
    use libwebp_sys::{
        VP8StatusCode::VP8_STATUS_OK, WEBP_CSP_MODE::MODE_BGRA, WebPDecode, WebPDecoderConfig,
        WebPFreeDecBuffer, WebPGetFeatures, WebPRGBABuffer,
    };
    let mut config = WebPDecoderConfig::new().ok()?;
    if unsafe { WebPGetFeatures(bytes.as_ptr(), bytes.len(), &mut config.input) } != VP8_STATUS_OK
        || config.input.has_animation != 0
    {
        return None;
    }
    let input_width = u32::try_from(config.input.width).ok()?;
    let input_height = u32::try_from(config.input.height).ok()?;
    if region.left.saturating_add(region.width) > input_width
        || region.top.saturating_add(region.height) > input_height
    {
        return None;
    }
    let (width, height) = region.output;
    let options = &mut config.options;
    let cropping = region.left != 0
        || region.top != 0
        || region.width != input_width
        || region.height != input_height;
    options.use_cropping = i32::from(cropping);
    options.crop_left = region.left as i32;
    options.crop_top = region.top as i32;
    options.crop_width = region.width as i32;
    options.crop_height = region.height as i32;
    options.use_scaling = i32::from((width, height) != (region.width, region.height));
    options.scaled_width = width as i32;
    options.scaled_height = height as i32;
    let mut pixels = RgbaImage::new(width, height);
    config.output.colorspace = MODE_BGRA;
    config.output.is_external_memory = 1;
    config.output.u.RGBA = WebPRGBABuffer {
        rgba: pixels.as_mut_ptr(),
        stride: (width * 4) as i32,
        size: pixels.len(),
    };
    let status = unsafe { WebPDecode(bytes.as_ptr(), bytes.len(), &mut config) };
    unsafe { WebPFreeDecBuffer(&mut config.output) };
    (status == VP8_STATUS_OK).then_some(pixels)
}

#[cfg(target_arch = "wasm32")]
fn webp_bgra(bytes: &[u8], region: Region) -> Option<RgbaImage> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::WebP);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let (input_width, input_height) = image.dimensions();
    if region.left.saturating_add(region.width) > input_width
        || region.top.saturating_add(region.height) > input_height
    {
        return None;
    }
    let (width, height) = region.output;
    let cropped = image.crop_imm(region.left, region.top, region.width, region.height);
    let mut pixels = if (width, height) == (region.width, region.height) {
        cropped.into_rgba8()
    } else {
        cropped
            .resize_exact(width, height, image::imageops::FilterType::Triangle)
            .into_rgba8()
    };
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(pixels)
}

pub(crate) fn resize(image: DynamicImage, size: CoverSize, fit: Fit) -> DynamicImage {
    resize_with(&mut Resizer::new(), image, size, fit)
}

fn resize_with(resizer: &mut Resizer, image: DynamicImage, size: CoverSize, fit: Fit) -> DynamicImage {
    let region = Region::new(image.dimensions(), size, fit);
    let (width, height) = region.output;
    let (src_width, src_height) = image.dimensions();
    if (src_width, src_height) == region.output {
        return image;
    }
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Hamming));
    match image {
        DynamicImage::ImageRgb8(rgb) => {
            if let Ok(src) =
                TypedImageRef::<pixels::U8x3>::from_buffer(src_width, src_height, rgb.as_raw())
                && let Ok(view) =
                    TypedCroppedImage::new(src, region.left, region.top, region.width, region.height)
            {
                let mut output = image::RgbImage::new(width, height);
                if let Ok(mut dst) =
                    TypedImage::<pixels::U8x3>::from_buffer(width, height, output.as_mut())
                    && resizer.resize_typed(&view, &mut dst, &options).is_ok()
                {
                    return DynamicImage::ImageRgb8(output);
                }
            }
            let cropped =
                image::imageops::crop_imm(&rgb, region.left, region.top, region.width, region.height);
            DynamicImage::ImageRgb8(image::imageops::resize(
                &*cropped,
                width,
                height,
                image::imageops::FilterType::Triangle,
            ))
        }
        other => {
            let rgba = other.into_rgba8();
            if let Ok(src) =
                TypedImageRef::<pixels::U8x4>::from_buffer(src_width, src_height, rgba.as_raw())
                && let Ok(view) =
                    TypedCroppedImage::new(src, region.left, region.top, region.width, region.height)
            {
                let mut output = RgbaImage::new(width, height);
                if let Ok(mut dst) =
                    TypedImage::<pixels::U8x4>::from_buffer(width, height, output.as_mut())
                    && resizer.resize_typed(&view, &mut dst, &options).is_ok()
                {
                    return DynamicImage::ImageRgba8(output);
                }
            }
            let cropped =
                image::imageops::crop_imm(&rgba, region.left, region.top, region.width, region.height);
            DynamicImage::ImageRgba8(image::imageops::resize(
                &*cropped,
                width,
                height,
                image::imageops::FilterType::Triangle,
            ))
        }
    }
}

pub(super) fn reduce_bgra(bytes: &[u8], width: u32, height: u32, w: u32, h: u32) -> Option<RgbaImage> {
    resize_bgra(bytes, (width, height), (w, h), FilterType::Box, true)
}

pub(super) fn resize_bgra(
    bytes: &[u8],
    (width, height): (u32, u32),
    (w, h): (u32, u32),
    filter: FilterType,
    has_alpha: bool,
) -> Option<RgbaImage> {
    let source = TypedImageRef::<pixels::U8x4>::from_buffer(width, height, bytes).ok()?;
    let mut output = RgbaImage::new(w, h);
    let mut dst = TypedImage::<pixels::U8x4>::from_buffer(w, h, output.as_mut()).ok()?;
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(filter))
        .use_alpha(has_alpha);
    Resizer::new().resize_typed(&source, &mut dst, &options).ok()?;
    Some(output)
}

pub fn render_cover(picture: DynamicImage) -> Arc<RenderImage> {
    let pixels = match picture {
        DynamicImage::ImageRgb8(rgb) => {
            let mut pixels = RgbaImage::new(rgb.width(), rgb.height());
            for (dst, &[r, g, b]) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(rgb.as_chunks::<3>().0)
            {
                *dst = [b, g, r, 255];
            }
            pixels
        }
        other => {
            let mut pixels = other.into_rgba8();
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            pixels
        }
    };
    render_bgra(pixels)
}

pub fn thumbnail_dimensions(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let wratio = f64::from(max_width) / f64::from(width);
    let hratio = f64::from(max_height) / f64::from(height);
    let ratio = wratio.min(hratio);
    let nw = ((f64::from(width) * ratio).round() as u64).max(1);
    let nh = ((f64::from(height) * ratio).round() as u64).max(1);
    if nw > u64::from(u32::MAX) {
        let ratio = f64::from(u32::MAX) / f64::from(width);
        (u32::MAX, ((f64::from(height) * ratio).round() as u32).max(1))
    } else if nh > u64::from(u32::MAX) {
        let ratio = f64::from(u32::MAX) / f64::from(height);
        (((f64::from(width) * ratio).round() as u32).max(1), u32::MAX)
    } else {
        (nw as u32, nh as u32)
    }
}

pub fn thumbnail_rgba(image: DynamicImage, max_width: u32, max_height: u32) -> RgbaImage {
    let (w, h) = thumbnail_dimensions(image.width(), image.height(), max_width, max_height);
    let rgba = image.into_rgba8();
    image::imageops::thumbnail(&rgba, w, h)
}

pub fn encode_png_rgba(image: &RgbaImage) -> Result<Vec<u8>, ImageError> {
    let mut output = Vec::new();
    PngEncoder::new(&mut output).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(output)
}

pub fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, ImageError> {
    let mut output = Vec::new();
    let encoder = PngEncoder::new(&mut output);
    match image {
        DynamicImage::ImageLuma8(buf) => {
            encoder.write_image(buf.as_raw(), buf.width(), buf.height(), ExtendedColorType::L8)?
        }
        DynamicImage::ImageLumaA8(buf) => {
            encoder.write_image(buf.as_raw(), buf.width(), buf.height(), ExtendedColorType::La8)?
        }
        DynamicImage::ImageRgb8(buf) => {
            encoder.write_image(buf.as_raw(), buf.width(), buf.height(), ExtendedColorType::Rgb8)?
        }
        DynamicImage::ImageRgba8(buf) => {
            encoder.write_image(buf.as_raw(), buf.width(), buf.height(), ExtendedColorType::Rgba8)?
        }
        other => {
            let rgba = other.to_rgba8();
            encoder.write_image(rgba.as_raw(), rgba.width(), rgba.height(), ExtendedColorType::Rgba8)?
        }
    }
    Ok(output)
}

pub(super) fn render_bgra(pixels: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(smallvec![image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::cover_size;
    use gpui_kit::px;
    use image::Rgba;

    fn encoded(pixels: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        pixels.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn webp_decodes_only_the_target_region_in_bgra_order() {
        let pixels = RgbaImage::from_fn(64, 128, |_, y| {
            if y < 64 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let bytes = encoded(&pixels.into(), ImageFormat::WebP);
        let size = cover_size(px(16.), px(16.), 1.);
        let region = Region::new((64, 128), size, Fit::Top);
        let pixels = webp_bgra(&bytes, region).unwrap();
        assert_eq!(pixels.dimensions(), (16, 16));
        assert!(pixels.pixels().all(|pixel| pixel.0 == [0, 0, 255, 255]));
        assert!(webp_bgra(&bytes[..16], region).is_none());
        let decoded = decode(&bytes, |_| (size, Fit::Inside)).unwrap();
        assert_eq!(decoded.dimensions, (64, 128));
        assert_eq!(decoded.image.as_bytes(0).unwrap().len(), 8 * 16 * 4);
    }

    #[test]
    fn large_jpeg_uses_reduced_idct_before_square_crop() {
        let bytes = encoded(&DynamicImage::new_rgb8(1024, 512), ImageFormat::Jpeg);
        let size = cover_size(px(96.), px(96.), 1.);
        let region = Region::new((1024, 512), size, Fit::Center);
        let reduced = scaled_jpeg(&bytes, (1024, 512), region).unwrap();
        assert_eq!(reduced.dimensions(), (256, 128));
        assert_eq!(
            decode(&bytes, |_| (size, Fit::Center))
                .unwrap()
                .image
                .as_bytes(0)
                .unwrap()
                .len(),
            size.rgba_bytes()
        );
    }

    #[test]
    fn rgb_conversion_and_opaque_resizing_preserve_bgra_pixels() {
        let pixels = image::RgbImage::from_fn(31, 17, |x, y| image::Rgb([x as u8, y as u8, 231]));
        let bytes = encoded(&pixels.into(), ImageFormat::Png);
        let decoded = decode(&bytes, |_| (cover_size(px(31.), px(17.), 1.), Fit::Inside)).unwrap();
        assert!(!decoded.has_alpha);
        let bytes = decoded.image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 31 * 17 * 4);
        assert_eq!(&bytes[bytes.len() - 4..], &[231, 16, 30, 255]);
        let resize = |alpha| resize_bgra(bytes, (31, 17), (11, 6), FilterType::Box, alpha).unwrap();
        assert_eq!(resize(true), resize(false));
    }

    #[test]
    fn transparent_rgb_does_not_bleed_into_visible_edges() {
        let pixels = RgbaImage::from_fn(64, 64, |x, _| {
            if x % 2 == 0 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 255, 0, 0])
            }
        });
        let size = cover_size(px(16.), px(16.), 1.);
        let bytes = encoded(&pixels.clone().into(), ImageFormat::Png);
        assert!(decode(&bytes, |_| (size, Fit::Inside)).unwrap().has_alpha);
        let resized = resize(pixels.into(), size, Fit::Inside);
        let pixel = resized.get_pixel(8, 8).0;
        assert!(pixel[0] >= 250 && pixel[1] <= 1 && (120..=135).contains(&pixel[3]));
    }

    #[test]
    fn return_previews_average_fine_stripes() {
        let pixels = RgbaImage::from_fn(384, 216, |x, _| {
            Rgba(if x % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] })
        });
        let reduced = reduce_bgra(&pixels, 384, 216, 192, 108).unwrap();
        assert!(reduced.pixels().all(|p| (127..=128).contains(&p[0]) && p[3] == 255));
    }

    #[test]
    fn decode_rejects_disallowed_formats_oversized_buffers_and_gif_subframes_while_keeping_long_images()
    {
        let size = cover_size(px(64.), px(64.), 1.);
        let ico_header = [0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x10, 0x10];
        let exr_header = [0x76, 0x2f, 0x31, 0x01, 0x02, 0x00, 0x00, 0x00];
        assert!(decode(&ico_header, |_| (size, Fit::Inside)).is_none());
        assert!(decode(&exr_header, |_| (size, Fit::Inside)).is_none());

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&8192u32.to_be_bytes());
        ihdr.extend_from_slice(&8192u32.to_be_bytes());
        ihdr.extend_from_slice(&[16, 6, 0, 0, 0]);
        let chunk = |kind: &[u8; 4], payload: &[u8]| {
            let mut out = Vec::with_capacity(12 + payload.len());
            out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(payload);
            let mut crc = 0xffff_ffff_u32;
            for &byte in kind.iter().chain(payload.iter()) {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xedb8_8320 & mask);
                }
            }
            out.extend_from_slice(&(!crc).to_be_bytes());
            out
        };
        let mut rgba16_64m = vec![137, 80, 78, 71, 13, 10, 26, 10];
        rgba16_64m.extend_from_slice(&chunk(b"IHDR", &ihdr));
        rgba16_64m.extend_from_slice(&chunk(b"IDAT", &[0]));
        rgba16_64m.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(decode(&rgba16_64m, |_| (size, Fit::Inside)).is_none());

        let mut gif_subframe = b"GIF89a".to_vec();
        gif_subframe.extend_from_slice(&16u16.to_le_bytes());
        gif_subframe.extend_from_slice(&16u16.to_le_bytes());
        gif_subframe.extend_from_slice(&[0x80, 0x00, 0x00, 0, 0, 0, 255, 255, 255]);
        gif_subframe.push(0x2c);
        gif_subframe.extend_from_slice(&0u16.to_le_bytes());
        gif_subframe.extend_from_slice(&0u16.to_le_bytes());
        gif_subframe.extend_from_slice(&u16::MAX.to_le_bytes());
        gif_subframe.extend_from_slice(&u16::MAX.to_le_bytes());
        gif_subframe.extend_from_slice(&[0x00, 0x02, 0x02, 0x4c, 0x01, 0x00, 0x3b]);
        assert!(decode(&gif_subframe, |_| (size, Fit::Inside)).is_none());

        let long_png = encoded(&DynamicImage::new_rgb8(16, 9000), ImageFormat::Png);
        let decoded = decode(&long_png, |_| (size, Fit::Top)).unwrap();
        assert_eq!(decoded.dimensions, (16, 9000));
    }

    #[test]
    fn resize_crops_rgb_and_rgba_to_target_region() {
        let size = cover_size(px(16.), px(16.), 1.);
        let rgb = image::RgbImage::from_fn(64, 128, |_, y| {
            if y < 64 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        let resized_rgb = resize(rgb.into(), size, Fit::Top).into_rgb8();
        assert_eq!(resized_rgb.dimensions(), (16, 16));
        assert!(resized_rgb.pixels().all(|p| p.0 == [255, 0, 0]));

        let rgba = RgbaImage::from_fn(64, 128, |_, y| {
            if y < 64 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let resized_rgba = resize(rgba.into(), size, Fit::Top).into_rgba8();
        assert_eq!(resized_rgba.dimensions(), (16, 16));
        assert!(resized_rgba.pixels().all(|p| p.0 == [255, 0, 0, 255]));

        let wide = image::RgbImage::from_fn(128, 64, |x, _| {
            if (32..96).contains(&x) {
                image::Rgb([0, 255, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        let centered = resize(wide.into(), size, Fit::Center).into_rgb8();
        assert_eq!(centered.dimensions(), (16, 16));
        assert!(centered.pixels().all(|p| p.0 == [0, 255, 0]));
    }
}
