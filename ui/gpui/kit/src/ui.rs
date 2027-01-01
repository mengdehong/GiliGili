#[cfg(test)]
#[cfg(debug_assertions)]
mod placement_tests;

pub mod export;

use std::{
    fs::File,
    io::Read,
    num::NonZeroU16,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::{Duration, SystemTime},
};

use gpui_kit::{
    App, Asset, AvailableSpace, Bounds, Div, ElementId, FontFeatures, FontWeight, HighlightStyle, Hsla,
    ImageSource, List, ListState, ObjectFit, Pixels, Rems, RenderImage, RenderOnce, ScrollEvent,
    ScrollHandle, SharedString, Stateful, StyledText, Window,
    assets::IconName,
    canvas, combine_highlights,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::{Dialog, DialogEntrance, DialogFooter},
        scroll::{Scrollbar, ScrollbarHandle},
        spinner::Spinner,
        switch::Switch,
    },
    div, img,
    prelude::*,
    px, rems, rgb, size, svg,
};
pub(crate) mod raster;
pub use raster::{encode_png, encode_png_rgba, render_cover, thumbnail_dimensions, thumbnail_rgba};
use raster::Fit;

use app_core::{CoverSize, RequestError};

mod auth_gate;
pub mod browse;
pub mod cdn;
pub mod emote;
mod feed_cover;
pub mod feedback;
pub mod grid;
pub mod icons;
pub mod inline_text;
pub(crate) mod image_cache;
mod image_policy;
mod list_images;
pub use list_images::ListImages;
pub mod keycaps;
pub mod link_preview;
pub mod motion;
pub mod numeric;
pub mod page;
pub mod picture_input;
pub mod player;
pub mod quality;
pub mod reveal;
pub mod scroll_latch;
mod scroll_motion;
pub mod search_picker;
pub mod settings;
pub mod split;
pub mod sprite_preview;
pub mod theme;
pub mod wallpaper;
pub mod width;
pub mod tick_slider;
pub mod toolbar;
pub use auth_gate::AuthGateEmptyState;
pub use feed_cover::{FeedCoverFrame, begin_feed_cover_frame, release_home_covers};
pub(crate) use feed_cover::feed_cover;
#[cfg(feature = "memory-soak")]
pub use feed_cover::take_painted_covers;
use image_cache::{ImageCache, ImageKey, PageImage};
pub use image_cache::{begin_image_cache_frame, release_visit_images};
pub use theme::Palette;

const BASE_REM_PX: f32 = 14.;
pub const BASE_REM_SIZE: Pixels = px(BASE_REM_PX);
pub const CONTROL_HEIGHT: Rems = rem(28.);
pub const CONTROL_RADIUS_PX: f32 = 6.;

pub const fn rem(px_at_default: f32) -> Rems {
    rems(px_at_default / BASE_REM_PX)
}

pub fn scale(window: &Window) -> f32 {
    window.rem_size() / BASE_REM_SIZE
}

#[derive(PartialEq)]
pub struct ListTypography {
    pub rem_size: Pixels,
    font: gpui_kit::Font,
}

impl ListTypography {
    pub fn new(window: &Window) -> Self {
        Self {
            rem_size: window.rem_size(),
            font: window.text_style().font(),
        }
    }

    pub fn update(&mut self, window: &Window, list: &ListState) {
        let next = Self::new(window);
        if *self != next {
            *self = next;
            list.remeasure();
        }
    }
}

pub const INLINE_OBJECT: char = '\u{fffc}';

pub fn inline_text(
    text: impl Into<SharedString>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    widths: Vec<(usize, Pixels)>,
) -> StyledText {
    let styled = StyledText::new(text);
    if widths.is_empty() {
        return styled.with_highlights(highlights);
    }
    let hidden = widths.iter().map(|&(offset, _)| {
        (
            offset..offset + INLINE_OBJECT.len_utf8(),
            HighlightStyle { fade_out: Some(1.), ..Default::default() },
        )
    });
    styled
        .with_highlights(combine_highlights(highlights, hidden))
        .with_inline_widths(widths)
}

pub use ui_core::format::{abbreviated_count, format_bytes, grouped_count};

pub fn virtual_list<V: 'static>(
    id: &'static str,
    state: &ListState,
    cx: &gpui_kit::Context<V>,
    row: impl Fn(&V, usize, &gpui_kit::Context<V>) -> Option<gpui_kit::AnyElement> + 'static,
) -> Div {
    virtual_list_with_window(id, state, cx, move |view, index, _, cx| row(view, index, cx))
}

pub fn virtual_list_with_window<V: 'static>(
    id: &'static str,
    state: &ListState,
    cx: &gpui_kit::Context<V>,
    row: impl Fn(&V, usize, &mut Window, &mut gpui_kit::Context<V>) -> Option<gpui_kit::AnyElement> + 'static,
) -> Div {
    let owner = cx.weak_entity();
    let rows = gpui_kit::list(state.clone(), move |index, window, cx| {
        let item = owner.update(cx, |view, cx| row(view, index, window, cx)).ok().flatten();
        div().id((id, index)).w_full().children(item).into_any_element()
    });
    with_vertical_scrollbar(
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(scrolling_list(id, state, rows.size_full())),
        state,
        Some(id.into()),
    )
}

pub fn scrolling_list(id: &'static str, state: &ListState, rows: List) -> impl IntoElement + use<> {
    scroll_motion::routed_list(id.into(), state, rows, |_, hit, _, _| hit)
}

#[track_caller]
pub fn scroll_area(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    scroll_viewport(scroll, content, true, None)
}

#[track_caller]
pub fn scroll_area_without_scrollbar(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    scroll_viewport(scroll, content, false, None)
}

#[track_caller]
fn scroll_viewport(
    scroll: &ScrollHandle,
    content: Stateful<Div>,
    scrollbar: bool,
    consumed: Option<std::rc::Rc<std::cell::Cell<Pixels>>>,
) -> Div {
    let id = gpui_kit::Element::id(&content);
    let viewport = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .relative()
        .child(scroll_motion::observe(
            id.clone().unwrap_or("viewport".into()),
            scroll,
            consumed,
        ))
        .child(content.flex_1().min_h_0().overflow_y_scroll().track_scroll(scroll));
    if scrollbar {
        with_vertical_scrollbar(viewport, scroll, id)
    } else {
        viewport
    }
}

pub fn nested_vertical_scroll(content: Stateful<Div>) -> Stateful<Div> {
    content.overflow_y_scroll().on_scroll(stop_vertical_scroll_propagation)
}

#[track_caller]
pub fn nested_list(
    state: &ListState,
    list: List,
    scrollbar: &(impl ScrollbarHandle + Clone),
    routing: Option<scroll_latch::NestedListRouting<'_>>,
) -> Div {
    let viewport = div().w_full().min_h_0().flex().flex_col();
    let viewport = match routing {
        Some(routing) => routing.frame.chain_list(
            routing.id,
            state,
            viewport,
            list,
            routing.pending,
            routing.overscroll,
        ),
        None => {
            let scroll = state.clone();
            viewport.child(scroll_motion::routed_list(
                "nested-list".into(),
                state,
                list,
                move |event, hit, window, cx| {
                    let delta = event.delta.pixel_delta(window.line_height()).y;
                    let accepts = hit && scroll_latch::list_can_scroll(&scroll, delta);
                    if accepts {
                        stop_vertical_scroll_propagation(event, window, cx);
                    }
                    accepts
                },
            ))
        }
    };
    with_vertical_scrollbar(viewport, scrollbar, None)
}

#[track_caller]
fn with_vertical_scrollbar(
    viewport: Div,
    scroll: &(impl ScrollbarHandle + Clone),
    content_id: Option<ElementId>,
) -> Div {
    viewport
        .relative()
        .child(Scrollbar::vertical(scroll).when_some(content_id, |bar, id| bar.id((id, "scrollbar"))))
}

pub fn stop_vertical_scroll_propagation(event: &ScrollEvent, window: &mut Window, cx: &mut App) {
    let delta = event.delta.pixel_delta(window.line_height());
    if (delta.x != px(0.) || delta.y != px(0.))
        && (!event.source.is_trackpad() || delta.y.abs() >= delta.x.abs())
    {
        cx.stop_propagation();
    }
}

pub fn soft_pill(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<gpui_kit::SharedString>,
    palette: Palette,
) -> gpui_kit::base::Button {
    let accent: gpui_kit::Hsla = rgb(palette.accent).into();
    gpui_kit::base::Button::new(id)
        .h(rem(26.))
        .px_2()
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .bg(palette.subtle_fill())
        .text_color(rgb(palette.muted))
        .text_xs()
        .hover(move |pill| {
            pill.bg(accent.opacity(0.1))
                .border_color(accent.opacity(0.25))
                .text_color(accent)
        })
        .child(label.into())
}

pub fn append_loading(cx: &App) -> Div {
    loading_row(Spinner::new, cx)
}

pub fn append_loading_retained(cx: &App) -> Div {
    loading_row(|| RetainedSpinner, cx)
}

fn loading_row<E: IntoElement>(spinner: impl FnOnce() -> E, cx: &App) -> Div {
    div()
        .flex()
        .justify_center()
        .items_center()
        .gap_2()
        .py_2()
        .when(!cx.reduce_motion(), |row| row.child(spinner()))
        .child("加载中")
}

#[derive(IntoElement)]
struct RetainedSpinner;

impl RenderOnce for RetainedSpinner {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        use gpui::{Easing, TimedTransformation, Transformation};

        let icon = svg()
            .size_4()
            .flex_shrink_0()
            .data(include_bytes!("../../../../assets/icons/iconoir/refresh.svg"))
            .text_color(window.text_style().color);
        div().child(icon.when(window.is_window_active() && window.is_visible(), |icon| {
            icon.with_timed_transformation(
                TimedTransformation::rotation(Duration::from_millis(800), Transformation::default())
                    .with_rotation_easing(Easing::EaseInOut),
            )
        }))
    }
}

#[cfg(test)]
mod loading_spinner_tests {
    use super::*;
    use gpui::{Context, Render, SpriteAnimationId, TestAppContext, TestDispatcher};

    struct Loading;

    impl Render for Loading {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            RetainedSpinner
        }
    }

    #[test]
    fn loading_spinner_animates_in_the_scene_and_respects_reduced_motion() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (_, cx) = app.add_window_view(|_, _| Loading);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let check = |cx: &mut gpui::VisualTestContext, should_animate| {
            cx.update(|window, app| {
                window.draw(app).clear(app);
                let sprites = &window.rendered_scene().monochrome_sprites;
                assert_eq!(sprites.len(), 1);
                assert_eq!(sprites[0].animation != SpriteAnimationId::NONE, should_animate);
                assert_eq!(window.simulate_next_frame(app), 0);
            });
        };

        check(cx, true);
        cx.deactivate_window();
        check(cx, false);
        cx.update(|window, app| {
            window.activate_window();
            app.set_reduce_motion(true);
        });
        cx.run_until_parked();
        check(cx, false);
    }
}

const MAX_LOCAL_IMAGE_BYTES: u64 = 48 * 1024 * 1024;

struct LocalImage;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum LocalFit {
    Cover,
    Contain,
}

impl From<&ObjectFit> for LocalFit {
    fn from(fit: &ObjectFit) -> Self {
        if matches!(fit, ObjectFit::Cover) {
            Self::Cover
        } else {
            Self::Contain
        }
    }
}

impl From<LocalFit> for Fit {
    fn from(fit: LocalFit) -> Self {
        match fit {
            LocalFit::Cover => Fit::Center,
            LocalFit::Contain => Fit::Inside,
        }
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct LocalImageSource {
    path: Arc<Path>,
    size: CoverSize,
    fit: LocalFit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LocalStamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl LocalStamp {
    fn from_metadata(metadata: std::fs::Metadata) -> Option<Self> {
        (metadata.is_file() && metadata.len() <= MAX_LOCAL_IMAGE_BYTES).then(|| Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[derive(Clone, Default)]
struct LocalPicture {
    stamp: Option<LocalStamp>,
    image: Option<Arc<RenderImage>>,
}

impl PageImage for LocalImage {
    fn key(source: &LocalImageSource) -> ImageKey {
        ImageKey::Local(source.clone())
    }

    fn image(output: &LocalPicture) -> Option<&Arc<RenderImage>> {
        output.image.as_ref()
    }
}

impl Asset for LocalImage {
    type Source = LocalImageSource;
    type Output = LocalPicture;

    fn load(
        source: LocalImageSource,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.background_executor().spawn(async move {
            let Ok(file) = File::open(&source.path) else {
                return LocalPicture::default();
            };
            let Some(stamp) = file.metadata().ok().and_then(LocalStamp::from_metadata) else {
                return LocalPicture::default();
            };
            let mut bytes = Vec::with_capacity(stamp.len as usize);
            let image = match file.take(MAX_LOCAL_IMAGE_BYTES + 1).read_to_end(&mut bytes) {
                Ok(len) if len as u64 == stamp.len => {
                    raster::decode(&bytes, |_| (source.size, source.fit.into()))
                        .map(|decoded| decoded.image)
                }
                _ => None,
            };
            LocalPicture { stamp: Some(stamp), image }
        })
    }
}

struct CoverImage;

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct CoverSource {
    url: Arc<str>,
    variant: CoverVariant,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum CoverVariant {
    Contained(CoverSize),
    TopCropped(CoverSize),
    Emote,
}

impl CoverVariant {
    fn source(self, url: &str) -> CoverSource {
        CoverSource { url: url.into(), variant: self }
    }
}

impl PageImage for CoverImage {
    fn key(source: &CoverSource) -> ImageKey {
        ImageKey::Cover(source.clone())
    }

    fn image(output: &Option<Arc<RenderImage>>) -> Option<&Arc<RenderImage>> {
        output.as_ref()
    }
}

pub fn decoded_image_cache_bytes(cx: &App) -> u64 {
    ImageCache::decoded_bytes(cx) + feed_cover::decoded_bytes(cx)
}

pub fn clear_cover_assets(window: &mut Window, cx: &mut App) {
    feed_cover::clear(window, cx);
    ImageCache::clear(window, cx);
    cx.refresh_windows();
}

pub(crate) fn thumbnail_or_original<T>(
    result: Result<Arc<[u8]>, RequestError>,
    decode: impl FnOnce(Arc<[u8]>) -> Option<T>,
    original: impl FnOnce() -> Option<T>,
) -> Option<T> {
    match result {
        Ok(bytes) => decode(bytes).or_else(original),
        Err(RequestError::Unavailable(_) | RequestError::InvalidResponse(_)) => original(),
        Err(_) => None,
    }
}

pub(crate) fn is_gif_url(url: &str) -> bool {
    app_core::image_url(url).is_some_and(|url| {
        url.path().split('@').next().is_some_and(|path| {
            path.rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("gif"))
        })
    })
}

fn static_cover<T>(
    url: &str,
    thumbnail: impl FnOnce() -> Result<Arc<[u8]>, RequestError>,
    decode: impl FnOnce(Arc<[u8]>) -> Option<T>,
    original: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if !url.contains('@') && is_gif_url(url) {
        return original();
    }
    thumbnail_or_original(thumbnail(), decode, original)
}

fn emote_cover<T>(
    url: &str,
    thumbnail: impl FnOnce() -> Result<Arc<[u8]>, RequestError>,
    decode: impl FnOnce(Arc<[u8]>) -> Option<T>,
    original: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if is_gif_url(url) {
        return original();
    }
    thumbnail_or_original(thumbnail(), decode, original)
}

impl Asset for CoverImage {
    type Source = CoverSource;
    type Output = Option<Arc<RenderImage>>;

    fn load(source: CoverSource, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let app = ui_core::services::application(cx);
        let context = ImageCache::read_context(&Self::key(&source), cx);
        ui_core::network::load_image(context, move || {
            let catalog = app.catalog();
            match source.variant {
                CoverVariant::Contained(size) => {
                    let decode = |bytes: Arc<[u8]>| {
                        raster::decode(&bytes, |_| (size, Fit::Inside)).map(|decoded| decoded.image)
                    };
                    static_cover(
                        &source.url,
                        || catalog.width_cover(&source.url, size.width),
                        decode,
                        || decode(catalog.original_cover(&source.url).ok()?),
                    )
                }
                CoverVariant::TopCropped(size) => {
                    let decode = |bytes: Arc<[u8]>| {
                        raster::decode(&bytes, |_| (size, Fit::Top)).map(|decoded| decoded.image)
                    };
                    static_cover(
                        &source.url,
                        || catalog.width_cover(&source.url, size.width),
                        decode,
                        || decode(catalog.original_cover(&source.url).ok()?),
                    )
                }
                CoverVariant::Emote => {
                    let decode = |bytes: Arc<[u8]>| emote::decode(&bytes);
                    emote_cover(
                        &source.url,
                        || catalog.width_cover(&source.url, emote::MAX_EDGE),
                        decode,
                        || decode(catalog.original_cover(&source.url).ok()?),
                    )
                }
            }
        })
    }
}

pub const COVER_RADIUS: Pixels = px(ui_core::design::COVER_RADIUS);

#[derive(IntoElement)]
pub struct CoverOutline(pub Pixels);

impl RenderOnce for CoverOutline {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .rounded(self.0)
            .border_1()
            .border_color(if cx.theme().is_dark() {
                gpui_kit::white().opacity(0.06)
            } else {
                gpui_kit::black().opacity(0.06)
            })
    }
}

pub fn video_cover(url: Option<&String>) -> Div {
    outline_cover(cover(url, ObjectFit::Cover))
}

pub fn collection_cover(url: Option<&String>, palette: Palette) -> Div {
    let url = url.cloned();
    deferred_content(move |bounds, window, cx| {
        let image = url.as_deref().and_then(|url| {
            let size = cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
            load_sized_cover(url, size, window, cx)
        });
        let cover = match image {
            Some(image) => present_cover(Some(image), reveal::CoverVisual::SHOWN, COVER_RADIUS, cx),
            None => cover_surface(COVER_RADIUS, cx)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Tv)
                        .size(rems(2.5))
                        .text_color(rgb(palette.muted).opacity(0.6)),
                ),
        };
        outline_cover(cover)
    })
}

pub fn cover_overlay(url: &str) -> impl IntoElement {
    display_picture(url.into(), ObjectFit::Cover, COVER_RADIUS, None)
}

pub fn finished_recommendation_cover(
    url: Option<&String>,
    duration: Option<std::time::Duration>,
    palette: Palette,
) -> Div {
    page::thumbnail(player_cover(url), duration, None, palette)
}

pub fn warm_finished_recommendation_cover(url: &str, cx: &mut App) {
    feed_cover::warm_recommendation(url, cx);
}

pub fn sidebar_cover(url: Option<&String>, width: Pixels, height: Pixels, window: &Window) -> Div {
    let size = cover_size(width, height, window.scale_factor());
    div()
        .w(width)
        .h(height)
        .flex_none()
        .rounded_md()
        .overflow_hidden()
        .child(outline_cover(sized_cover_with_radius(url, size, COVER_RADIUS)))
}

pub fn cover_size(width: Pixels, height: Pixels, scale: f32) -> CoverSize {
    let physical = |value: Pixels| {
        NonZeroU16::new((f32::from(value) * scale).ceil() as u16).unwrap_or(NonZeroU16::MIN)
    };
    CoverSize { width: physical(width), height: physical(height) }
}

fn outline_cover(cover: Div) -> Div {
    cover.relative().child(CoverOutline(COVER_RADIUS))
}

pub fn cover(url: Option<&String>, fit: ObjectFit) -> Div {
    display_cover(url.map(String::as_str), fit, COVER_RADIUS)
}

pub fn top_cover(url: Option<&String>) -> Div {
    let image = url.map(|url| display_top_picture(url.as_str().into(), COVER_RADIUS));
    DisplayCover::container(image, COVER_RADIUS)
}

pub fn display_cover(url: Option<&str>, fit: ObjectFit, radius: Pixels) -> Div {
    let image = url.map(|url| display_picture(url.into(), fit, radius, None));
    DisplayCover::container(image, radius)
}

pub fn local_cover(path: Option<PathBuf>, fit: ObjectFit, radius: Pixels) -> Div {
    let image = path.map(|path| display_local_picture(Arc::from(path), fit, radius));
    DisplayCover::container(image, radius)
}

#[derive(IntoElement)]
struct DisplayCover {
    image: Option<gpui_kit::AnyElement>,
    radius: Pixels,
}

impl DisplayCover {
    fn container(image: Option<gpui_kit::AnyElement>, radius: Pixels) -> Div {
        div().size_full().overflow_hidden().child(Self { image, radius })
    }
}

impl RenderOnce for DisplayCover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        cover_surface(self.radius, cx).children(self.image)
    }
}

fn display_picture(
    url: Arc<str>,
    fit: ObjectFit,
    radius: Pixels,
    target: Option<CoverSize>,
) -> gpui_kit::AnyElement {
    enum Picture {
        Cover(feed_cover::LoadedCover),
        Image(Arc<RenderImage>, ObjectFit),
    }

    canvas(
        move |bounds, window, cx| {
            let actual = cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
            let size = target
                .filter(|limit| limit.width <= actual.width || limit.height <= actual.height)
                .unwrap_or(actual);
            if matches!(fit, ObjectFit::Cover) {
                let visibility = image_policy::Visibility::for_window(bounds, window, cx);
                return feed_cover::load(url, size, visibility, window, cx).map(Picture::Cover);
            }
            let source = CoverSource { url, variant: CoverVariant::Contained(size) };
            if !ImageCache::visible::<CoverImage>(&source, bounds, window, cx) {
                return None;
            }
            let image = ImageCache::cover(&source, window, cx)?;
            Some(Picture::Image(image, fit))
        },
        move |bounds, loaded, window, cx| match loaded {
            Some(Picture::Cover(cover)) => cover.paint(bounds, radius, window, cx),
            Some(Picture::Image(image, fit)) => {
                let image_bounds = fit.get_bounds(bounds, image.size(0));
                ImageCache::paint(bounds, image_bounds, radius, image, window, cx);
            }
            None => {}
        },
    )
    .size_full()
    .into_any_element()
}

fn display_local_picture(path: Arc<Path>, fit: ObjectFit, radius: Pixels) -> gpui_kit::AnyElement {
    canvas(
        move |bounds, window, cx| {
            let visibility = image_policy::Visibility::for_window(bounds, window, cx);
            if visibility == image_policy::Visibility::Distant {
                return None;
            }
            let size = cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
            let source = LocalImageSource {
                path: path.clone(),
                size,
                fit: LocalFit::from(&fit),
            };
            match visibility {
                image_policy::Visibility::Visible => {
                    let picture = ImageCache::use_image::<LocalImage>(&source, window, cx)?;
                    ImageCache::check_local(&source, picture.stamp, cx);
                    Some((picture.image?, fit))
                }
                image_policy::Visibility::Nearby(distance) => {
                    ImageCache::nearby(ImageKey::Local(source), distance, size.rgba_bytes(), window, cx);
                    None
                }
                image_policy::Visibility::Distant => None,
            }
        },
        move |bounds, loaded, window, cx| {
            if let Some((image, fit)) = loaded {
                let image_bounds = fit.get_bounds(bounds, image.size(0));
                ImageCache::paint(bounds, image_bounds, radius, image, window, cx);
            }
        },
    )
    .size_full()
    .into_any_element()
}

fn display_top_picture(url: Arc<str>, radius: Pixels) -> gpui_kit::AnyElement {
    canvas(
        move |bounds, window, cx| {
            let size = cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
            let source = CoverSource { url, variant: CoverVariant::TopCropped(size) };
            if !ImageCache::visible::<CoverImage>(&source, bounds, window, cx) {
                return None;
            }
            ImageCache::cover(&source, window, cx)
        },
        move |bounds, loaded, window, cx| {
            if let Some(image) = loaded {
                let mut image_bounds = ObjectFit::Cover.get_bounds(bounds, image.size(0));
                image_bounds.origin.y = bounds.origin.y;
                ImageCache::paint(bounds, image_bounds, radius, image, window, cx);
            }
        },
    )
    .size_full()
    .into_any_element()
}

fn load_sized_cover(
    url: &str,
    size: CoverSize,
    window: &mut Window,
    cx: &mut App,
) -> Option<feed_cover::LoadedCover> {
    feed_cover::load(url.into(), size, image_policy::Visibility::Visible, window, cx)
}

pub(in crate::ui) fn load_contained_image(
    url: &str,
    size: gpui_kit::Size<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let size = cover_size(size.width, size.height, window.scale_factor());
    ImageCache::cover(&CoverVariant::Contained(size).source(url), window, cx)
}

fn present_cover(
    image: Option<feed_cover::LoadedCover>,
    visual: reveal::CoverVisual,
    radius: Pixels,
    cx: &App,
) -> Div {
    let surface = cover_surface(radius, cx);
    let Some(image) = image.filter(|_| visual.opacity > 0.) else {
        return surface;
    };
    let picture = canvas(
        move |_, _, _| image,
        move |bounds, image, window, cx| {
            let scaled = if visual.scale == 1. {
                bounds
            } else {
                let inset = (1. - visual.scale) * 0.5;
                let origin = bounds.origin
                    + gpui_kit::point(bounds.size.width * inset, bounds.size.height * inset);
                Bounds::new(
                    origin,
                    size(bounds.size.width * visual.scale, bounds.size.height * visual.scale),
                )
            };
            image.paint(scaled, radius, window, cx);
        },
    )
    .size_full();
    if visual.opacity == 1. {
        surface.child(picture)
    } else {
        surface.child(div().size_full().opacity(visual.opacity).child(picture))
    }
}

pub fn deferred_content(
    build: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> Div + 'static,
) -> Div {
    div().size_full().child(
        canvas(
            move |bounds, window, cx| {
                if bounds.is_empty() || !bounds.intersects(&window.content_mask().bounds) {
                    return None;
                }
                let mut element = build(bounds, window, cx).into_any_element();
                let available = size(
                    AvailableSpace::Definite(bounds.size.width),
                    AvailableSpace::Definite(bounds.size.height),
                );
                element.prepaint_as_root(bounds.origin, available, window, cx);
                Some(element)
            },
            |_, element, window, cx| {
                if let Some(mut element) = element {
                    element.paint(window, cx);
                }
            },
        )
        .size_full(),
    )
}

pub fn sized_cover_with_radius(url: Option<&String>, size: CoverSize, radius: Pixels) -> Div {
    let image =
        url.map(|url| display_picture(url.as_str().into(), ObjectFit::Cover, radius, Some(size)));
    DisplayCover::container(image, radius)
}

pub fn decoded_poster(url: &str, cx: &App) -> Option<Arc<RenderImage>> {
    feed_cover::decoded(url, cx)
}

pub fn player_cover(url: Option<&String>) -> Div {
    sized_cover_with_radius(url, CoverSize::VIDEO, COVER_RADIUS)
}

pub fn fitted_image(url: &str, fit: ObjectFit) -> Div {
    display_cover(Some(url), fit, px(0.))
}

pub fn avatar(url: Option<&String>) -> Div {
    display_cover(url.map(String::as_str), ObjectFit::Cover, px(64.))
}

pub fn comment_avatar(url: Option<&String>, diameter: Pixels, window: &Window) -> Div {
    let size = cover_size(diameter, diameter, window.scale_factor());
    sized_cover_with_radius(url, size, px(64.))
}

fn cover_image(source: Option<CoverSource>, fit: ObjectFit, radius: gpui_kit::Pixels) -> Div {
    let image = source.map(move |source| {
        cover_picture(
            ImageSource::Custom(Arc::new(move |window, cx| {
                ImageCache::cover(&source, window, cx).map(Ok)
            })),
            fit,
            radius,
        )
        .into_any_element()
    });
    DisplayCover::container(image, radius)
}

fn cover_picture(source: ImageSource, fit: ObjectFit, radius: Pixels) -> gpui_kit::Img {
    img(source).size_full().object_fit(fit).rounded(radius)
}

fn cover_surface(radius: Pixels, cx: &App) -> Div {
    div().size_full().bg(cx.theme().skeleton).rounded(radius)
}

pub fn caption(palette: Palette) -> Div {
    div()
        .text_color(rgb(palette.muted))
        .when(palette.has_wallpaper(), |text| text.font_weight(FontWeight::MEDIUM))
}

pub fn tabular_numbers() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    TABULAR.clone()
}

pub fn action_style(button: Button) -> Button {
    button.small().h(CONTROL_HEIGHT).px_2p5().rounded(px(CONTROL_RADIUS_PX))
}

pub fn action_button(id: impl Into<ElementId>) -> Button {
    action_style(Button::new(id))
}

pub fn secondary_button(id: impl Into<ElementId>) -> Button {
    action_button(id).secondary().outline()
}

pub fn button(id: impl Into<ElementId>, label: &str, primary: bool) -> Button {
    Button::new(id)
        .label(label.to_owned())
        .when(primary, |button| button.primary())
        .min_h(rem(32.))
        .max_w_full()
        .flex_none()
        .text_size(rem(13.))
        .line_height(rem(18.))
}

pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Switch {
    Switch::new(id)
        .small()
        .track_height(rem(16.))
        .accessibility_label(label)
        .checked(checked)
}

pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<gpui_kit::SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    let label = label.into();
    Button::new(id)
        .small()
        .ghost()
        .when(!label.is_empty(), |button| button.label(label))
        .selected(selected)
        .when(selected, |chip| {
            chip.bg(palette.soft_fill(0.15))
                .text_color(rgb(palette.selection_ink()))
                .when(palette.has_wallpaper(), |chip| chip.font_weight(FontWeight::SEMIBOLD))
        })
}

pub fn composer_tool(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    active: bool,
    palette: Palette,
) -> Button {
    chip(id, "", active, palette)
        .size(CONTROL_HEIGHT)
        .px_0()
        .when(!active, |button| button.text_color(rgb(palette.muted)))
        .child(Icon::empty().path(format!("iconoir/{icon}.svg")).size(rem(15.)))
        .tooltip(label)
        .accessibility_label(label)
}

pub fn submit_button(id: &'static str, label: &str, disabled: bool) -> Button {
    action_button(id).label(label.to_owned()).primary().disabled(disabled)
}

pub fn publisher_badge(palette: Palette) -> Div {
    badge(palette, "UP", Some(palette.author_badge), false)
}

pub fn level_badge(palette: Palette, level: app_core::space::UserLevel) -> Option<Stateful<Div>> {
    let level = ui_core::space::level_badge(level)?;
    Some(
        badge_frame(palette, Some(palette.author_badge), false)
            .id("user-level")
            .role(gpui_kit::Role::Image)
            .aria_label(level.label)
            .child(
                svg()
                    .path(level.path)
                    .w(rem(f32::from(level.width)))
                    .h(rem(11.))
                    .text_color(rgb(palette.author_badge.ink)),
            ),
    )
}

pub fn pinned_badge(palette: Palette) -> Div {
    badge_frame(palette, Some(palette.author_badge), false)
        .gap_0p5()
        .child(
            Icon::new(IconName::Pin)
                .size(rem(10.))
                .rotate(gpui_kit::radians(-std::f32::consts::FRAC_PI_4)),
        )
        .child("置顶")
}

pub fn badge(
    palette: Palette,
    label: impl Into<gpui_kit::SharedString>,
    tone: Option<theme::StatusColor>,
    account: bool,
) -> Div {
    badge_frame(palette, tone, account).child(label.into())
}

fn badge_frame(palette: Palette, tone: Option<theme::StatusColor>, account: bool) -> Div {
    let (background, foreground) =
        tone.map_or((palette.surface, palette.muted), |tone| (tone.tint, tone.ink));
    div()
        .flex()
        .items_center()
        .flex_none()
        .min_h(rem(if account { 20. } else { 18. }))
        .px(rem(4.))
        .rounded(rem(4.))
        .bg(rgb(background).opacity(palette.interface_alpha()))
        .text_color(rgb(foreground))
        .text_size(rem(if account { 12. } else { 11. }))
        .line_height(rem(16.))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Empty,
    Error,
    SignIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestNoticeAction {
    Retry,
    SignIn,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestNoticeSpec {
    pub state: Notice,
    pub title: String,
    pub message: Option<String>,
    pub action: RequestNoticeAction,
}

pub fn can_retry_request(error: &RequestError) -> bool {
    error.can_retry() || matches!(error, RequestError::RiskControl)
}

pub fn request_notice_spec(title: &str, error: &RequestError) -> RequestNoticeSpec {
    let message = error.to_string();
    if error.needs_sign_in() {
        let heading = message.trim_end_matches('。');
        let heading = if heading.is_empty() { title } else { heading };
        RequestNoticeSpec {
            state: Notice::SignIn,
            title: heading.to_owned(),
            message: None,
            action: RequestNoticeAction::SignIn,
        }
    } else if can_retry_request(error) {
        RequestNoticeSpec {
            state: Notice::Error,
            title: title.to_owned(),
            message: Some(message),
            action: RequestNoticeAction::Retry,
        }
    } else {
        let heading = message.trim_end_matches('。');
        let heading = if heading.is_empty() { title } else { heading };
        RequestNoticeSpec {
            state: Notice::Empty,
            title: heading.to_owned(),
            message: None,
            action: RequestNoticeAction::None,
        }
    }
}

pub fn open_accounts_button(id: impl Into<ElementId>, primary: bool) -> Button {
    button(id, "账号与登录", primary).on_click(|_, window, cx| {
        window.dispatch_action(
            Box::new(ui_core::actions::OpenSettings::Section(
                ui_core::navigation::SettingsSection::Accounts,
            )),
            cx,
        );
    })
}

pub fn notice(palette: Palette, title: &str, message: Option<&str>) -> Div {
    status(palette, Notice::Empty, title, message)
}

pub fn request_notice(
    palette: Palette,
    title: &str,
    error: &RequestError,
    retry: impl IntoElement,
) -> Div {
    let sign_in =
        open_accounts_button(SharedString::from(format!("request-notice-accounts:{title}")), true);
    request_notice_with_sign_in(palette, title, error, retry, sign_in)
}

pub fn request_notice_with_sign_in(
    palette: Palette,
    title: &str,
    error: &RequestError,
    retry: impl IntoElement,
    sign_in: impl IntoElement,
) -> Div {
    let spec = request_notice_spec(title, error);
    let panel = status(palette, spec.state, &spec.title, spec.message.as_deref());
    match spec.action {
        RequestNoticeAction::Retry => panel.child(retry),
        RequestNoticeAction::SignIn => panel.child(sign_in),
        RequestNoticeAction::None => panel,
    }
}

pub fn status(palette: Palette, state: Notice, title: &str, message: Option<&str>) -> Div {
    let (icon, tint) = match state {
        Notice::Empty => (IconName::Inbox, palette.muted),
        Notice::Error => (IconName::CircleAlert, palette.danger.ink),
        Notice::SignIn => (IconName::CircleUser, palette.accent),
    };
    status_panel(palette, icon, rgb(tint).into(), title, message)
}

pub fn status_panel(
    palette: Palette,
    icon: IconName,
    tint: Hsla,
    title: &str,
    message: Option<&str>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .p(px(24.))
        .min_h(px(192.))
        .min_w_0()
        .text_center()
        .child(Icon::new(icon).size(px(24.)).text_color(tint))
        .child(
            div()
                .text_size(rem(16.))
                .line_height(rem(24.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.ink))
                .child(title.to_owned()),
        )
        .children(message.map(|message| {
            div()
                .max_w(rem(400.))
                .text_size(rem(14.))
                .line_height(rem(22.))
                .text_color(rgb(palette.muted))
                .child(message.to_owned())
        }))
}

#[derive(Clone, Copy)]
pub enum DialogSize {
    Small,
}

impl DialogSize {
    const PADDING: f32 = 24.;

    fn width(self, window: &Window) -> Pixels {
        let width = match self {
            Self::Small => 420.,
        };
        rem(width)
            .to_pixels(window.rem_size())
            .min((window.viewport_size().width - px(48.)).max(px(1.)))
    }
}

fn dialog_surface<E: Styled>(surface: E) -> E {
    surface.p(px(DialogSize::PADDING)).rounded(px(6.)).border_1()
}

pub fn dialog(dialog: Dialog, window: &Window, size: DialogSize) -> Dialog {
    dialog_surface(
        dialog
            .centered()
            .entrance(DialogEntrance::Fade)
            .width(size.width(window))
            .max_h((window.viewport_size().height - px(48.)).max(px(1.))),
    )
}

pub enum ConfirmAction {
    Danger(&'static str),
    Primary(&'static str),
}

pub fn confirm_collection_unsubscribe(
    window: &mut Window,
    cx: &mut App,
) -> async_channel::Receiver<bool> {
    confirm(
        window,
        cx,
        "取消订阅这个合集？",
        Some("取消后，该合集将从订阅列表中移除。".into()),
        ConfirmAction::Danger("取消订阅"),
    )
}

pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    action: ConfirmAction,
) -> async_channel::Receiver<bool> {
    let title = title.into();
    let (answer, response) = async_channel::bounded(1);
    let cancel_focus = cx.focus_handle();
    let submit_focus = cx.focus_handle();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let cancel = answer.clone();
        let submit = answer.clone();
        let dismiss = answer.clone();
        let keyboard = answer.clone();
        let cancel_key = cancel_focus.clone();
        let submit_key = submit_focus.clone();
        let submit_button = match action {
            ConfirmAction::Danger(label) => button("confirm-submit", label, false).danger(),
            ConfirmAction::Primary(label) => button("confirm-submit", label, true),
        }
        .track_focus(&submit_focus);
        dialog_surface(
            dialog
                .centered()
                .entrance(DialogEntrance::Fade)
                .width(DialogSize::Small.width(window))
                .bg(cx.theme().tokens.popover)
                .title(title.clone())
                .when_some(detail.clone(), |dialog, detail| dialog.description(detail))
                .on_ok(move |_, window, _| {
                    let confirmed = if cancel_key.is_focused(window) {
                        false
                    } else if submit_key.is_focused(window) {
                        true
                    } else {
                        return false;
                    };
                    let _ = keyboard.try_send(confirmed);
                    true
                })
                .on_close(move |_, _, _| {
                    let _ = dismiss.try_send(false);
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            button("confirm-cancel", "取消", false)
                                .ghost()
                                .track_focus(&cancel_focus)
                                .on_click(move |_, window, cx| {
                                    let _ = cancel.try_send(false);
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(submit_button.on_click(move |_, window, cx| {
                            let _ = submit.try_send(true);
                            window.close_dialog(cx);
                        })),
                ),
        )
    });
    response
}

#[derive(Clone, Copy)]
pub struct MediaRow {
    pub cover: gpui_kit::Size<gpui_kit::Pixels>,
    pub height: gpui_kit::Pixels,
}

impl MediaRow {
    pub fn new(width: f32, scale: f32) -> Self {
        let (cover, height) = if width < 520. { (96., 80.) } else { (128., 96.) };
        Self {
            cover: gpui_kit::size(px(cover * scale), px(cover * scale * 9. / 16.)),
            height: px(height * scale),
        }
    }

    pub fn thumbnail(self, image: impl gpui_kit::IntoElement) -> Div {
        div().w(self.cover.width).h(self.cover.height).flex_none().child(image)
    }
}
pub fn after_next_draw(window: &Window, callback: impl FnOnce(&mut Window, &mut App) + 'static) {
    window.on_next_frame(move |window, _| window.on_next_frame(callback));
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    #[test]
    fn static_gif_previews_read_the_original_only_once() {
        for url in ["//i0.hdslb.com/test.gif", "https://i0.hdslb.com/test.GIF?token=fixture"] {
            let preview =
                static_cover(url, || panic!("unexpected thumbnail request"), |_| Some(1), || Some(2));
            assert_eq!(preview, Some(2));
        }
        for url in ["//i0.hdslb.com/test.gif@200w.webp", "//i0.hdslb.com/test.jpg"] {
            let preview = static_cover(url, || Ok(Arc::from([1])), |bytes| Some(bytes[0]), || None);
            assert_eq!(preview, Some(1));
        }
    }

    #[test]
    fn emote_cover_uses_width_thumbnail_for_static_and_original_for_gif() {
        for url in [
            "//i0.hdslb.com/bfs/emote/anim.gif",
            "https://i0.hdslb.com/bfs/emote/anim.GIF@128w.webp",
        ] {
            let loaded =
                emote_cover(url, || panic!("gif emote must skip width_cover"), |_| Some(1), || Some(2));
            assert_eq!(loaded, Some(2));
        }
        let static_hit = emote_cover(
            "https://i0.hdslb.com/bfs/emote/smile.png",
            || Ok(Arc::from([7])),
            |bytes| Some(bytes[0]),
            || panic!("unexpected fallback on thumbnail hit"),
        );
        assert_eq!(static_hit, Some(7));
        let static_fallback = emote_cover(
            "https://i0.hdslb.com/bfs/emote/smile.png",
            || Err(RequestError::Unavailable("missing".into())),
            |_| Some(1),
            || Some(9),
        );
        assert_eq!(static_fallback, Some(9));
    }

    #[test]
    fn local_cover_bounds_cache_reloads_on_change_and_reclaims_on_leave() {
        use gpui_kit::{Context, Render, TestAppContext, TestDispatcher};
        use std::io::Cursor;

        struct LocalHost {
            path: Option<PathBuf>,
            visit: u64,
        }

        impl Render for LocalHost {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_image_cache_frame(window, self.visit, cx);
                div().size_full().children(self.path.clone().map(|path| {
                    div().w(px(64.)).h(px(64.)).child(local_cover(
                        Some(path),
                        ObjectFit::Cover,
                        COVER_RADIUS,
                    ))
                }))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cover.png");
        let write_png = |edge: u32, color: [u8; 4]| {
            let mut buf = Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(edge, edge, image::Rgba(color))
                .write_to(&mut buf, image::ImageFormat::Png)
                .unwrap();
            std::fs::write(&file, buf.into_inner()).unwrap();
        };
        write_png(256, [255, 0, 0, 255]);

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let clock = app.executor();
        let (view, cx) = app.add_window_view(|_, _| LocalHost { path: Some(file.clone()), visit: 1 });
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        let first_bytes = cx.update(|_, cx| decoded_image_cache_bytes(cx));
        assert!(first_bytes > 0 && first_bytes < 256 * 256 * 4);

        cx.update(|_, cx| cx.set_global(ui_core::services::ReclaimCaches));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| decoded_image_cache_bytes(cx)), first_bytes);

        let pixel = |window: &mut Window, cx: &mut App| {
            let source = LocalImageSource {
                path: Arc::from(file.clone()),
                size: cover_size(px(64.), px(64.), window.scale_factor()),
                fit: LocalFit::Cover,
            };
            cx.peek_asset::<LocalImage>(&source)
                .and_then(|picture| picture.image)
                .and_then(|image| image.as_bytes(0).map(|bytes| bytes[..4].to_vec()))
        };
        write_png(320, [0, 0, 255, 255]);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| decoded_image_cache_bytes(cx)), first_bytes);
        assert_eq!(cx.update(pixel).as_deref(), Some(&[0, 0, 255, 255][..]));
        clock.advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        cx.update(|_, cx| cx.set_global(ui_core::services::ReclaimCaches));
        cx.run_until_parked();
        assert_eq!(cx.update(pixel).as_deref(), Some(&[255, 0, 0, 255][..]));
        assert_eq!(cx.update(|_, cx| decoded_image_cache_bytes(cx)), first_bytes);

        view.update(cx, |host, cx| {
            host.path = None;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.update(|_, cx| cx.set_global(ui_core::services::ReclaimCaches));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| decoded_image_cache_bytes(cx)), 0);
    }

    #[test]
    fn thumbnail_fallback_skips_network_and_permission_failures() {
        use app_core::network::NetworkFailure;
        for error in [
            RequestError::Network(NetworkFailure::Offline),
            RequestError::Network(NetworkFailure::Timeout),
            RequestError::Retryable("rate limited".into()),
            RequestError::PermissionDenied,
        ] {
            assert_eq!(thumbnail_or_original(Err(error), |_| Some(1), || Some(2)), None);
        }
        assert_eq!(
            thumbnail_or_original(
                Err(RequestError::Unavailable("missing".into())),
                |_| Some(1),
                || Some(2)
            ),
            Some(2)
        );
    }

    #[test]
    fn display_images_keep_their_aspect_and_never_enlarge_small_sources() {
        let bounds = cover_size(px(48.), px(48.), 1.5);
        let portrait = raster::resize(DynamicImage::new_rgba8(120, 240), bounds, Fit::Inside);
        assert_eq!((portrait.width(), portrait.height()), (36, 72));
        let landscape = raster::resize(DynamicImage::new_rgb8(240, 120), bounds, Fit::Inside);
        assert_eq!((landscape.width(), landscape.height()), (72, 36));
        let icon = raster::resize(DynamicImage::new_rgba8(24, 16), bounds, Fit::Inside);
        assert_eq!((icon.width(), icon.height()), (24, 16));
    }

    #[test]
    fn poster_crop_keeps_the_center_and_limits_the_uploaded_pixels() {
        let image = image::RgbaImage::from_fn(320, 160, |x, _| {
            if (100..220).contains(&x) {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            }
        });
        let size = cover_size(px(30.), px(40.), 2.);
        let image = render_cover(raster::resize(DynamicImage::ImageRgba8(image), size, Fit::Center));
        let pixels = image.as_bytes(0).unwrap();
        assert_eq!(pixels.len(), 60 * 80 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().all(|&bgra| bgra == [0, 0, 255, 255]));
    }

    #[test]
    fn comment_avatar_decode_bounds_follow_display_scale() {
        let root = cover_size(px(32.), px(32.), 2.);
        assert_eq!((root.width.get(), root.height.get()), (64, 64));
        let reply = cover_size(px(24.), px(24.), 2.);
        assert_eq!((reply.width.get(), reply.height.get()), (48, 48));
        let fractional = cover_size(px(24.), px(24.), 1.3);
        assert_eq!((fractional.width.get(), fractional.height.get()), (32, 32));

        let image = raster::resize(DynamicImage::new_rgba8(512, 512), root, Fit::Center);
        assert_eq!((image.width(), image.height()), (64, 64));
        assert_eq!(19 * image.as_bytes().len(), 311_296);
    }

    #[test]
    fn request_notice_spec_distinguishes_retry_risk_control_sign_in_and_unavailable() {
        use app_core::network::NetworkFailure;

        let sign_in = request_notice_spec(
            "加载失败",
            &RequestError::SignIn("当前登录已失效，请重新登录。".into()),
        );
        assert_eq!(sign_in.state, Notice::SignIn);
        assert_eq!(sign_in.title, "当前登录已失效，请重新登录");
        assert_eq!(sign_in.message, None);
        assert_eq!(sign_in.action, RequestNoticeAction::SignIn);

        let empty_sign_in = request_notice_spec("需要登录", &RequestError::SignIn(String::new()));
        assert_eq!(empty_sign_in.state, Notice::SignIn);
        assert_eq!(empty_sign_in.title, "需要登录");
        assert_eq!(empty_sign_in.action, RequestNoticeAction::SignIn);

        let risk = request_notice_spec("无法加载列表", &RequestError::RiskControl);
        assert_eq!(risk.state, Notice::Error);
        assert_eq!(risk.title, "无法加载列表");
        assert_eq!(risk.message.as_deref(), Some("B 站拦截了本次请求，可能需要安全验证。"));
        assert_eq!(risk.action, RequestNoticeAction::Retry);
        assert!(can_retry_request(&RequestError::RiskControl));
        assert!(!RequestError::RiskControl.can_retry());

        for error in [
            RequestError::Network(NetworkFailure::Offline),
            RequestError::Cooldown {
                reason: "请求过于频繁",
                retry_after: Some(Duration::from_secs(5)),
            },
            RequestError::Retryable("服务暂时不可用".into()),
            RequestError::InvalidResponse("数据解析失败".into()),
        ] {
            let spec = request_notice_spec("加载失败", &error);
            assert_eq!(spec.state, Notice::Error);
            assert_eq!(spec.title, "加载失败");
            assert_eq!(spec.message, Some(error.to_string()));
            assert_eq!(spec.action, RequestNoticeAction::Retry);
            assert!(can_retry_request(&error));
        }

        for error in [
            RequestError::PermissionDenied,
            RequestError::Unavailable("内容不存在。".into()),
        ] {
            let spec = request_notice_spec("加载失败", &error);
            assert_eq!(spec.state, Notice::Empty);
            assert_eq!(spec.message, None);
            assert_eq!(spec.action, RequestNoticeAction::None);
            assert!(!can_retry_request(&error));
        }
    }
}
