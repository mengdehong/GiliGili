use std::{
    io::Cursor,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, ImageSource, InspectorElementId, LayoutId,
    ObjectFit, Pixels, RenderImage, Style, Window, img, prelude::*, relative,
};
use image::{
    DynamicImage, ImageFormat, ImageReader,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};

use super::{CoverImage, CoverSource, CoverVariant, image_cache::ImageCache, raster::AnimationLimits};

const MAX_SOURCE_EDGE: u32 = 2048;
const MAX_EDGE: std::num::NonZeroU16 = std::num::NonZeroU16::new(128).unwrap();
const LIMITS: AnimationLimits = AnimationLimits { frames: 100, bytes: 4 * 1024 * 1024 };
const MIN_DELAY: Duration = Duration::from_millis(20);

fn source(url: &Arc<str>) -> CoverSource {
    CoverSource { url: url.clone(), variant: CoverVariant::Emote }
}

pub fn warm_static(url: &str, cx: &mut App) {
    if url.ends_with(".png") {
        warm(&Arc::from(url), cx);
    }
}

pub(super) fn warm(url: &Arc<str>, cx: &mut App) {
    ImageCache::warm::<CoverImage>(&source(url), cx);
}

pub(super) fn load(url: &Arc<str>, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    ImageCache::use_image::<CoverImage>(&source(url), window, cx).flatten()
}

pub fn image(url: &str) -> gpui_kit::Div {
    super::cover_image(Some(CoverVariant::Emote.source(url)), ObjectFit::Contain, gpui_kit::px(0.))
}

pub fn inline_source(url: &str) -> ImageSource {
    let url: Arc<str> = url.into();
    ImageSource::Custom(Arc::new(move |window, cx| load(&url, window, cx).map(Ok)))
}

pub fn inline_image(id: impl Into<ElementId>, source: ImageSource) -> impl IntoElement {
    img(source).id(id).size_full().object_fit(ObjectFit::Contain)
}

pub(super) fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let format = image::guess_format(bytes).ok()?;
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (width, height) = reader().into_dimensions().ok()?;
    if width.max(height) > MAX_SOURCE_EDGE || width.min(height) == 0 {
        return None;
    }
    match format {
        ImageFormat::Gif => LIMITS.decode(GifDecoder::new(Cursor::new(bytes)).ok()?, fit),
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            if decoder.has_animation() {
                LIMITS.decode(decoder, fit)
            } else {
                Some(super::render_cover(fit(DynamicImage::from_decoder(decoder).ok()?)))
            }
        }
        _ => Some(super::render_cover(fit(reader().decode().ok()?))),
    }
}

fn fit(image: DynamicImage) -> DynamicImage {
    let size = app_core::CoverSize { width: MAX_EDGE, height: MAX_EDGE };
    super::raster::resize(image, size, super::raster::Fit::Inside)
}

pub(crate) fn frame_at(image: &RenderImage, elapsed: Duration) -> usize {
    if image.frame_count() <= 1 {
        return 0;
    }
    let delay = |index| Duration::from(image.delay(index)).max(MIN_DELAY).as_micros();
    let cycle: u128 = (0..image.frame_count()).map(delay).sum();
    let mut time = elapsed.as_micros() % cycle;
    for index in 0..image.frame_count() {
        let duration = delay(index);
        if time < duration {
            return index;
        }
        time -= duration;
    }
    0
}

#[derive(Default)]
struct Playback {
    elapsed: Duration,
    resumed_at: Option<Instant>,
}

impl Playback {
    fn advance(&mut self, image: &RenderImage, active: bool, now: Instant) -> usize {
        if let Some(resumed) = self.resumed_at {
            self.elapsed = self.elapsed.saturating_add(now.saturating_duration_since(resumed));
        }
        self.resumed_at = active.then_some(now);
        frame_at(image, self.elapsed)
    }
}

pub(crate) struct AnimatedImage {
    id: ElementId,
    image: Arc<RenderImage>,
    fit: ObjectFit,
    radius: Pixels,
    playing: bool,
}

pub(crate) fn animated_image(
    id: impl Into<ElementId>,
    image: Arc<RenderImage>,
    fit: ObjectFit,
    radius: Pixels,
    playing: bool,
) -> AnimatedImage {
    AnimatedImage { id: id.into(), image, fit, radius, playing }
}

impl Element for AnimatedImage {
    type RequestLayoutState = ();
    type PrepaintState = usize;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let active = self.playing
            && self.image.frame_count() > 1
            && window.is_window_active()
            && window.is_visible();
        let now = cx.background_executor().now();
        let frame =
            window.with_optional_element_state(global_id, |state: Option<Option<Playback>>, _| {
                let has_id = state.is_some();
                let mut playback = state.flatten().unwrap_or_default();
                let frame = playback.advance(&self.image, active, now);
                (frame, has_id.then_some(playback))
            });
        if active {
            window.request_animation_frame();
        }
        frame
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        if self.image.frame_count() == 0 {
            return;
        }
        let image_bounds = self.fit.get_bounds(bounds, self.image.size(*frame));
        let _ = window.paint_image(
            bounds,
            image_bounds,
            self.radius.into(),
            self.image.clone(),
            *frame,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

    fn gif(frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        GifEncoder::new(&mut bytes)
            .encode_frames((0..frames).map(|index| {
                Frame::from_parts(
                    RgbaImage::from_pixel(1, 1, Rgba([255, 0, index as u8, 255])),
                    0,
                    0,
                    Delay::from_numer_denom_ms(if index == 0 { 40 } else { 80 }, 1),
                )
            }))
            .unwrap();
        bytes
    }

    #[test]
    fn animated_emotes_preserve_delays_and_use_bgra_pixels() {
        let image = decode(&gif(2)).unwrap();
        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.as_bytes(0).unwrap(), [0, 0, 255, 255]);
        for (ms, frame) in [(0, 0), (39, 0), (40, 1), (119, 1), (120, 0), (280, 1)] {
            assert_eq!(frame_at(&image, Duration::from_millis(ms)), frame);
        }
    }

    #[test]
    fn invalid_images_fall_back_and_oversized_animations_keep_only_the_first_frame() {
        assert!(decode(b"broken").is_none());
        assert_eq!(decode(&gif(LIMITS.frames + 1)).unwrap().frame_count(), 1);
    }

    #[test]
    fn playback_clock_pauses_in_place_and_resumes_without_jumping() {
        let image = decode(&gif(2)).unwrap();
        let start = Instant::now();
        let mut playback = Playback::default();
        assert_eq!(playback.advance(&image, false, start), 0);
        assert_eq!(playback.advance(&image, false, start + Duration::from_secs(5)), 0);
        assert_eq!(playback.advance(&image, true, start + Duration::from_secs(5)), 0);
        assert_eq!(playback.advance(&image, false, start + Duration::from_millis(5050)), 1);
        assert_eq!(playback.advance(&image, false, start + Duration::from_secs(10)), 1);
        assert_eq!(playback.advance(&image, true, start + Duration::from_secs(10)), 1);
        assert_eq!(playback.advance(&image, true, start + Duration::from_millis(10080)), 0);
    }
}
