pub(crate) mod export;

use std::{
    num::{NonZeroU16, NonZeroU32},
    ops::Range,
    sync::{Arc, LazyLock},
};

use gpui_kit::{
    AnyElement, App, Asset, AvailableSpace, Bounds, Div, ElementId, FontFeatures, FontWeight,
    HighlightStyle, Hsla, ImageSource, ListState, ObjectFit, Pixels, Rems, RenderImage, RenderOnce,
    ScrollEvent, ScrollHandle, SharedString, Stateful, StyledText, Task, Window,
    assets::IconName,
    canvas, combine_highlights,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::{Dialog, DialogEntrance, DialogFooter},
        scroll::{Scrollbar, ScrollbarHandle},
        spinner::Spinner,
    },
    div, img, list,
    prelude::*,
    px, rems, rgb, size,
};
use image::{DynamicImage, imageops::FilterType};
use smallvec::smallvec;

use app_core::{CoverSize, RequestError};

mod auth_gate;
pub(crate) mod browse;
pub(crate) mod cdn;
mod feed_cover;
pub(crate) mod feedback;
pub(crate) mod icons;
pub(crate) mod image_cache;
pub(crate) mod page;
pub(crate) mod player;
pub(crate) mod quality;
pub(crate) mod reveal;
pub(crate) mod scroll_latch;
pub(crate) mod search_picker;
pub(crate) mod secondary_sidebar;
pub(crate) mod settings;
pub(crate) mod snapshot;
pub(crate) mod split;
pub(crate) mod theme;
pub(crate) mod tick_slider;
pub(crate) use auth_gate::AuthGateEmptyState;
pub(crate) use feed_cover::{
    FeedCoverFrame, begin_feed_cover_frame, feed_cover, load_feed_cover, present_feed_cover,
    release_home_covers,
};
use image_cache::{ImageCache, ImageKey, PageImage};
pub(crate) use image_cache::{ImageClaimScope, begin_image_cache_frame, release_visit_images};
pub use theme::Palette;

const BASE_REM_PX: f32 = 14.;
pub(crate) const BASE_REM_SIZE: Pixels = px(BASE_REM_PX);

pub(crate) const fn rem(px_at_default: f32) -> Rems {
    rems(px_at_default / BASE_REM_PX)
}

pub(crate) const INLINE_OBJECT: char = '\u{fffc}';

pub(crate) fn inline_text(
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
            HighlightStyle {
                fade_out: Some(1.),
                ..Default::default()
            },
        )
    });
    styled
        .with_highlights(combine_highlights(highlights, hidden))
        .with_inline_widths(widths)
}

pub(crate) fn abbreviated_count(count: u64) -> String {
    match count {
        100_000_000.. => format!("{:.1}亿", count as f64 / 100_000_000.),
        10_000.. => format!("{:.1}万", count as f64 / 10_000.),
        _ => count.to_string(),
    }
}

pub(crate) fn format_bytes(value: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if value >= GIB {
        format!("{:.2} GiB", value as f64 / GIB as f64)
    } else if value >= MIB {
        format!("{:.1} MiB", value as f64 / MIB as f64)
    } else if value >= KIB {
        format!("{:.1} KiB", value as f64 / KIB as f64)
    } else {
        format!("{value} B")
    }
}

pub(crate) fn grouped_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + (digits.len() - 1) / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

pub(crate) fn reaction_count(count: u64) -> String {
    const WAN: u64 = 10_000;
    const YI: u64 = WAN * WAN;
    const TENTHS: u64 = 10;

    if count < WAN {
        return grouped_count(count);
    }

    let wan_tenths = count.div_ceil(WAN / TENTHS);
    let (tenths, unit) = if wan_tenths < YI / WAN * TENTHS {
        (wan_tenths, "万")
    } else {
        (count.div_ceil(YI / TENTHS), "亿")
    };
    format!("{}.{}{unit}", tenths / TENTHS, tenths % TENTHS)
}

#[track_caller]
pub(crate) fn scroll_area(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    let content_id = gpui_kit::Element::id(&content);
    with_vertical_scrollbar(scroll_viewport(scroll, content), scroll, content_id)
}

#[track_caller]
pub(crate) fn scroll_area_without_scrollbar(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    scroll_viewport(scroll, content).relative()
}

#[track_caller]
fn scroll_viewport(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    div().flex().flex_col().flex_1().min_h_0().min_w_0().child(
        content
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll),
    )
}

pub(crate) fn nested_vertical_scroll(content: Stateful<Div>) -> Stateful<Div> {
    content
        .overflow_y_scroll()
        .on_scroll(stop_vertical_scroll_propagation)
}

#[track_caller]
pub(crate) fn nested_list(
    state: &ListState,
    height: Pixels,
    render_row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> Div {
    with_vertical_scrollbar(
        div()
            .w_full()
            .h(height)
            .on_scroll(stop_vertical_scroll_propagation)
            .child(list(state.clone(), render_row).size_full()),
        state,
        None,
    )
}

#[track_caller]
fn with_vertical_scrollbar(
    viewport: Div,
    scroll: &(impl ScrollbarHandle + Clone),
    content_id: Option<ElementId>,
) -> Div {
    viewport.relative().child(
        Scrollbar::vertical(scroll).when_some(content_id, |bar, id| bar.id((id, "scrollbar"))),
    )
}

pub(crate) fn stop_vertical_scroll_propagation(
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let delta = event.delta.pixel_delta(window.line_height());
    if (delta.x != px(0.) || delta.y != px(0.))
        && (!event.source.is_trackpad() || delta.y.abs() >= delta.x.abs())
    {
        cx.stop_propagation();
    }
}

pub(crate) fn soft_pill(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<gpui_kit::SharedString>,
    palette: Palette,
) -> gpui_kit::base::Button {
    let accent: gpui_kit::Hsla = rgb(palette.accent).into();
    gpui_kit::base::Button::new(id)
        .h(px(26.))
        .px_2()
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .bg(rgb(palette.hover))
        .text_color(rgb(palette.muted))
        .text_xs()
        .hover(move |pill| {
            pill.bg(accent.opacity(0.1))
                .border_color(accent.opacity(0.25))
                .text_color(accent)
        })
        .child(label.into())
}

pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(RequestError),
}

impl<T> From<Result<T, RequestError>> for Load<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

pub(crate) enum Read<T> {
    Idle,
    Loading { _task: Task<()> },
    Ready(T),
    Failed(RequestError),
}

impl<T> Default for Read<T> {
    fn default() -> Self {
        Self::Idle
    }
}

impl<T> From<Result<T, RequestError>> for Read<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

pub(crate) enum AppendPage {
    Available(NonZeroU32),
    Loading {
        _task: Task<()>,
    },
    Failed {
        page: NonZeroU32,
        error: RequestError,
    },
    LoginRequired,
    Finished,
}

impl Default for AppendPage {
    fn default() -> Self {
        Self::Available(NonZeroU32::MIN)
    }
}

impl AppendPage {
    pub(crate) fn available(&self) -> Option<NonZeroU32> {
        match self {
            Self::Available(page) => Some(*page),
            _ => None,
        }
    }

    pub(crate) fn page_to_load(&self) -> Option<NonZeroU32> {
        match self {
            Self::Failed { page, .. } => Some(*page),
            _ => self.available(),
        }
    }

    pub(crate) fn after(page: NonZeroU32, has_next: bool) -> Self {
        page.checked_add(1)
            .filter(|_| has_next)
            .map_or(Self::Finished, Self::Available)
    }
}

pub(crate) fn append_loading(cx: &App) -> Div {
    div()
        .flex()
        .justify_center()
        .items_center()
        .gap_2()
        .py_2()
        .when(!cx.reduce_motion(), |row| row.child(Spinner::new()))
        .child("加载中")
}

struct CoverImage;

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct CoverSource {
    url: Arc<str>,
    variant: CoverVariant,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum CoverVariant {
    Thumbnail,
    RelatedTile(CoverSize),
    Sized(CoverSize),
    CommentAvatar(CoverSize),
    Original,
}

impl CoverVariant {
    fn source(self, url: &str) -> CoverSource {
        CoverSource {
            url: url.into(),
            variant: self,
        }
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

pub(crate) fn decoded_image_cache_bytes(cx: &App) -> u64 {
    ImageCache::decoded_bytes(cx) + feed_cover::decoded_bytes(cx)
}

pub(crate) fn clear_cover_assets(window: &mut Window, cx: &mut App) {
    feed_cover::clear(window, cx);
    ImageCache::clear(window, cx);
    cx.refresh_windows();
}

impl Asset for CoverImage {
    type Source = CoverSource;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        source: CoverSource,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let app = crate::application(cx);
        async move {
            let catalog = app.catalog();
            let decode =
                |result: Result<Vec<u8>, RequestError>| image::load_from_memory(&result.ok()?).ok();
            let picture = match source.variant {
                CoverVariant::Thumbnail => decode(catalog.cover(&source.url)),
                CoverVariant::RelatedTile(size) | CoverVariant::Sized(size) => {
                    decode(catalog.sized_cover(&source.url, size))
                        .map(|picture| fit_cover(picture, size))
                }
                CoverVariant::CommentAvatar(size) => decode(catalog.sized_cover(&source.url, size))
                    .or_else(|| decode(catalog.original_cover(&source.url)))
                    .map(|picture| fit_cover(picture, size)),
                CoverVariant::Original => decode(catalog.original_cover(&source.url)),
            }?;
            Some(render_cover(picture))
        }
    }
}

fn fit_cover(picture: DynamicImage, size: CoverSize) -> DynamicImage {
    let (width, height) = (picture.width(), picture.height());
    let target_width = u32::from(size.width.get());
    let target_height = u32::from(size.height.get());
    if width <= target_width && height <= target_height {
        return picture;
    }
    let scale = (f64::from(target_width) / f64::from(width))
        .max(f64::from(target_height) / f64::from(height))
        .min(1.);
    let crop_width = ((f64::from(target_width) / scale).round() as u32).min(width);
    let crop_height = ((f64::from(target_height) / scale).round() as u32).min(height);
    let crop = picture.crop_imm(
        (width - crop_width) / 2,
        (height - crop_height) / 2,
        crop_width,
        crop_height,
    );
    if scale < 1. {
        crop.resize_exact(target_width, target_height, FilterType::Triangle)
    } else {
        crop
    }
}

pub(crate) fn render_cover(picture: DynamicImage) -> Arc<RenderImage> {
    let mut picture = picture.into_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(smallvec![image::Frame::new(picture)]))
}

pub(crate) const COVER_RADIUS: Pixels = px(4.);

#[derive(IntoElement)]
pub(crate) struct CoverOutline(pub(crate) Pixels);

impl RenderOnce for CoverOutline {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .rounded(self.0)
            .when(!cx.theme().is_dark(), |outline| {
                outline
                    .border_1()
                    .border_color(gpui_kit::black().opacity(0.06))
            })
    }
}

pub(crate) fn video_cover(url: Option<&String>) -> Div {
    outline_cover(cover(url, ObjectFit::Cover))
}

pub(crate) fn cover_overlay(url: &str) -> impl IntoElement {
    Cover::picture(
        CoverVariant::Thumbnail.source(url),
        ObjectFit::Cover,
        COVER_RADIUS,
        false,
    )
}

pub(crate) fn finished_recommendation_cover(
    url: Option<&String>,
    duration: Option<std::time::Duration>,
    palette: Palette,
) -> Div {
    page::thumbnail(
        cover_with_related_preview(url, CoverVariant::Thumbnail),
        duration,
        None,
        palette,
    )
}

pub(crate) fn warm_finished_recommendation_cover(url: &str, cx: &mut App) {
    let source = CoverVariant::Thumbnail.source(url);
    ImageCache::warm::<CoverImage>(&source, cx);
}

pub(crate) fn related_cover(url: Option<&String>, window: &Window) -> Div {
    let width = px(96.);
    let height = px(54.);
    let size = cover_size(width, height, window.scale_factor());
    div()
        .w(width)
        .h(height)
        .flex_none()
        .rounded_md()
        .overflow_hidden()
        .child(outline_cover(cover_image(
            url.map(|url| CoverVariant::RelatedTile(size).source(url)),
            ObjectFit::Cover,
            COVER_RADIUS,
        )))
}

pub(crate) fn cover_size(width: Pixels, height: Pixels, scale: f32) -> CoverSize {
    let physical = |value: Pixels| {
        NonZeroU16::new((f32::from(value) * scale).ceil() as u16).unwrap_or(NonZeroU16::MIN)
    };
    CoverSize {
        width: physical(width),
        height: physical(height),
    }
}

fn outline_cover(cover: Div) -> Div {
    cover.relative().child(CoverOutline(COVER_RADIUS))
}

pub fn cover(url: Option<&String>, fit: ObjectFit) -> Div {
    cover_with_radius(url, fit, COVER_RADIUS)
}

pub(crate) fn cover_with_radius(url: Option<&String>, fit: ObjectFit, radius: Pixels) -> Div {
    cover_image(
        url.map(|url| CoverVariant::Thumbnail.source(url)),
        fit,
        radius,
    )
}

pub(crate) fn load_cover(url: &str, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    ImageCache::use_image::<CoverImage>(&CoverVariant::Thumbnail.source(url), window, cx).flatten()
}

pub(crate) fn present_cover(
    image: Option<Arc<RenderImage>>,
    opacity: f32,
    fit: ObjectFit,
    radius: Pixels,
    cx: &App,
) -> Div {
    cover_surface(radius, cx).overflow_hidden().children(
        image
            .filter(|_| opacity > 0.)
            .map(|image| cover_picture(ImageSource::Render(image), fit, radius).opacity(opacity)),
    )
}

pub(crate) fn deferred_cover(
    cover: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> Div + 'static,
) -> Div {
    div().size_full().child(
        canvas(
            move |bounds, window, cx| {
                if bounds.is_empty() || !bounds.intersects(&window.content_mask().bounds) {
                    return None;
                }
                let mut element = cover(bounds, window, cx).into_any_element();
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

pub(crate) fn sized_cover_with_radius(
    url: Option<&String>,
    size: CoverSize,
    radius: Pixels,
) -> Div {
    cover_image(
        url.map(|url| CoverVariant::Sized(size).source(url)),
        ObjectFit::Cover,
        radius,
    )
}

pub(crate) fn player_cover(url: Option<&String>) -> Div {
    cover_with_related_preview(url, CoverVariant::Thumbnail)
}

fn cover_with_related_preview(url: Option<&String>, variant: CoverVariant) -> Div {
    Cover {
        source: url.map(|url| variant.source(url)),
        fit: ObjectFit::Cover,
        radius: COVER_RADIUS,
        reuse_related: true,
    }
    .container()
}

pub(crate) fn load_original_image(
    url: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    ImageCache::use_image::<CoverImage>(&CoverVariant::Original.source(url), window, cx).flatten()
}

pub(crate) fn original_image(url: &str, fit: ObjectFit) -> Div {
    cover_image(Some(CoverVariant::Original.source(url)), fit, px(0.))
}

pub(crate) fn avatar(url: Option<&String>) -> Div {
    cover_image(
        url.map(|url| CoverVariant::Thumbnail.source(url)),
        ObjectFit::Cover,
        px(64.),
    )
}

pub(crate) fn comment_avatar(url: Option<&String>, diameter: Pixels, window: &Window) -> Div {
    let size = cover_size(diameter, diameter, window.scale_factor());
    cover_image(
        url.map(|url| CoverVariant::CommentAvatar(size).source(url)),
        ObjectFit::Cover,
        px(64.),
    )
}

pub(crate) fn original_avatar(url: Option<&String>) -> Div {
    cover_image(
        url.map(|url| CoverVariant::Original.source(url)),
        ObjectFit::Contain,
        px(64.),
    )
}

fn cover_image(source: Option<CoverSource>, fit: ObjectFit, radius: gpui_kit::Pixels) -> Div {
    Cover {
        source,
        fit,
        radius,
        reuse_related: false,
    }
    .container()
}

#[derive(IntoElement)]
struct Cover {
    source: Option<CoverSource>,
    fit: ObjectFit,
    radius: gpui_kit::Pixels,
    reuse_related: bool,
}

impl Cover {
    fn container(self) -> Div {
        div().size_full().overflow_hidden().child(self)
    }

    fn picture(
        source: CoverSource,
        fit: ObjectFit,
        radius: Pixels,
        reuse_related: bool,
    ) -> impl IntoElement {
        cover_picture(
            ImageSource::Custom(Arc::new(move |window, cx| {
                ImageCache::use_image::<CoverImage>(&source, window, cx)
                    .flatten()
                    .or_else(|| {
                        if reuse_related {
                            ImageCache::related_preview(&source, window, cx)
                        } else {
                            None
                        }
                    })
                    .map(Ok)
            })),
            fit,
            radius,
        )
    }
}

fn cover_picture(source: ImageSource, fit: ObjectFit, radius: Pixels) -> gpui_kit::Img {
    img(source).size_full().object_fit(fit).rounded(radius)
}

fn cover_surface(radius: Pixels, cx: &App) -> Div {
    div().size_full().bg(cx.theme().skeleton).rounded(radius)
}

impl RenderOnce for Cover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        cover_surface(self.radius, cx).children(
            self.source.map(move |source| {
                Self::picture(source, self.fit, self.radius, self.reuse_related)
            }),
        )
    }
}

pub(crate) fn tabular_numbers() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    TABULAR.clone()
}

pub fn button(id: impl Into<ElementId>, label: &str, primary: bool) -> Button {
    Button::new(id)
        .label(label.to_owned())
        .when(primary, |button| button.primary())
        .min_h(px(32.))
        .max_w_full()
        .flex_none()
        .text_size(px(13.))
        .line_height(px(18.))
}

pub(crate) fn chip(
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
            chip.bg(rgb(palette.accent).opacity(0.15))
                .text_color(rgb(palette.accent))
        })
}

pub(crate) fn submit_button(id: &'static str, label: &str, disabled: bool) -> Button {
    Button::new(id)
        .label(label.to_owned())
        .primary()
        .disabled(disabled)
}

pub fn badge(
    palette: Palette,
    label: impl Into<gpui_kit::SharedString>,
    tone: Option<theme::StatusColor>,
    account: bool,
) -> Div {
    let (background, foreground) = tone.map_or((palette.surface, palette.muted), |tone| {
        (tone.tint, tone.ink)
    });
    div()
        .flex()
        .items_center()
        .flex_none()
        .min_h(px(if account { 20. } else { 18. }))
        .px(px(4.))
        .rounded(px(4.))
        .bg(rgb(background))
        .text_color(rgb(foreground))
        .text_size(px(if account { 12. } else { 11. }))
        .line_height(px(16.))
        .child(label.into())
}

#[derive(Clone, Copy)]
pub enum Notice {
    Empty,
    Error,
    SignIn,
}

pub fn notice(palette: Palette, title: &str, message: Option<&str>) -> Div {
    status(palette, Notice::Empty, title, message)
}

pub fn status(palette: Palette, state: Notice, title: &str, message: Option<&str>) -> Div {
    let (icon, tint) = match state {
        Notice::Empty => (IconName::Inbox, palette.muted),
        Notice::Error => (IconName::CircleAlert, palette.danger.ink),
        Notice::SignIn => (IconName::CircleUser, palette.accent),
    };
    status_panel(palette, icon, rgb(tint).into(), title, message)
}

fn status_panel(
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
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.ink))
                .child(title.to_owned()),
        )
        .children(message.map(|message| {
            div()
                .max_w(px(400.))
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(rgb(palette.muted))
                .child(message.to_owned())
        }))
}

#[derive(Clone, Copy)]
pub(crate) enum DialogSize {
    Small,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    Uninstall,
    Large,
}

impl DialogSize {
    fn width(self, window: &Window) -> Pixels {
        let width = match self {
            Self::Small => 420.,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            Self::Uninstall => 440.,
            Self::Large => 720.,
        };
        px(width).min((window.viewport_size().width - px(48.)).max(px(1.)))
    }
}

fn dialog_surface<E: Styled>(surface: E) -> E {
    surface.p(px(24.)).rounded(px(6.)).border_1()
}

pub(crate) fn dialog(dialog: Dialog, window: &Window, size: DialogSize) -> Dialog {
    dialog_surface(
        dialog
            .centered()
            .entrance(DialogEntrance::Fade)
            .width(size.width(window))
            .max_h((window.viewport_size().height - px(48.)).max(px(1.))),
    )
}

pub(crate) enum ConfirmAction {
    Danger(&'static str),
    Primary(&'static str),
}

pub(crate) fn confirm(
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
pub(crate) struct MediaRow {
    pub(crate) cover: gpui_kit::Size<gpui_kit::Pixels>,
    pub(crate) height: gpui_kit::Pixels,
}

impl MediaRow {
    pub(crate) fn new(width: f32, scale: f32) -> Self {
        let (cover, height) = if width < 520. {
            (96., 80.)
        } else {
            (128., 96.)
        };
        Self {
            cover: gpui_kit::size(px(cover * scale), px(cover * scale * 9. / 16.)),
            height: px(height * scale),
        }
    }

    pub(crate) fn thumbnail(self, image: impl gpui_kit::IntoElement) -> Div {
        div()
            .w(self.cover.width)
            .h(self.cover.height)
            .flex_none()
            .child(image)
    }
}
pub(crate) fn after_next_draw(
    window: &Window,
    callback: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.on_next_frame(move |window, _| window.on_next_frame(callback));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_avatar_decode_bounds_follow_display_scale() {
        let root = cover_size(px(32.), px(32.), 2.);
        assert_eq!((root.width.get(), root.height.get()), (64, 64));
        let reply = cover_size(px(24.), px(24.), 2.);
        assert_eq!((reply.width.get(), reply.height.get()), (48, 48));
        let fractional = cover_size(px(24.), px(24.), 1.3);
        assert_eq!((fractional.width.get(), fractional.height.get()), (32, 32));

        let image = fit_cover(DynamicImage::new_rgba8(512, 512), root);
        assert_eq!((image.width(), image.height()), (64, 64));
        assert_eq!(19 * image.as_bytes().len(), 311_296);
    }
}
