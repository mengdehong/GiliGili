pub(crate) mod export;

use std::{
    collections::HashSet,
    num::NonZeroU32,
    sync::{Arc, LazyLock},
};

use gpui_kit::{
    App, Asset, Div, ElementId, FontFeatures, FontWeight, Global, Hsla, ImageSource, ObjectFit,
    RenderImage, RenderOnce, ScrollHandle, Stateful, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        scroll::Scrollbar,
        spinner::Spinner,
    },
    div, img,
    prelude::*,
    px, rgb,
};
use smallvec::smallvec;

use app_core::RequestError;

pub(crate) mod icons;
pub(crate) mod page;
pub(crate) mod player;
pub(crate) mod secondary_sidebar;
pub(crate) mod split;
pub(crate) mod theme;
pub use theme::{ACCENT, ACCENT_INK, Palette};

pub(crate) fn abbreviated_count(count: u64) -> String {
    match count {
        100_000_000.. => format!("{:.1}亿", count as f64 / 100_000_000.),
        10_000.. => format!("{:.1}万", count as f64 / 10_000.),
        _ => count.to_string(),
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

pub(crate) fn scroll_area(scroll: &ScrollHandle, content: Stateful<Div>) -> Div {
    let scrollbar = Scrollbar::vertical(scroll)
        .when_some(gpui_kit::Element::id(&content), |bar, id| {
            bar.id((id, "scrollbar"))
        });
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(
            content
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(scroll),
        )
        .child(scrollbar)
}

pub(crate) fn nested_vertical_scroll(content: Stateful<Div>) -> Stateful<Div> {
    content.overflow_y_scroll().on_scroll(|event, window, cx| {
        let delta = event.delta.pixel_delta(window.line_height());
        if (delta.x != px(0.) || delta.y != px(0.))
            && (!event.source.is_trackpad() || delta.y.abs() >= delta.x.abs())
        {
            cx.stop_propagation();
        }
    })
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
enum CoverSource {
    Thumbnail(String),
    Original(String),
}

#[derive(Default)]
struct CoverAssets(HashSet<CoverSource>);

impl Global for CoverAssets {}

pub(crate) fn clear_cover_assets(cx: &mut App) {
    if cx.has_global::<CoverAssets>() {
        let assets = cx.remove_global::<CoverAssets>();
        for source in assets.0 {
            cx.remove_asset::<CoverImage>(&source);
        }
    }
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
            let bytes = match source {
                CoverSource::Thumbnail(url) => app.catalog().cover(&url),
                CoverSource::Original(url) => app.catalog().original_cover(&url),
            }
            .ok()?;
            let mut picture = image::load_from_memory(&bytes).ok()?.into_rgba8();
            for pixel in picture.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(smallvec![image::Frame::new(
                picture
            )])))
        }
    }
}

pub fn cover(url: Option<&String>, fit: ObjectFit) -> Div {
    cover_image(url.cloned().map(CoverSource::Thumbnail), fit, px(4.))
}

pub(crate) fn load_original_image(
    url: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let source = CoverSource::Original(url.to_owned());
    cx.default_global::<CoverAssets>().0.insert(source.clone());
    window.use_asset::<CoverImage>(&source, cx).flatten()
}

pub(crate) fn original_image(url: &str, fit: ObjectFit) -> Div {
    cover_image(Some(CoverSource::Original(url.to_owned())), fit, px(0.))
}

pub(crate) fn avatar(url: Option<&String>) -> Div {
    cover_image(
        url.cloned().map(CoverSource::Thumbnail),
        ObjectFit::Cover,
        px(64.),
    )
}

pub(crate) fn original_avatar(url: Option<&String>) -> Div {
    cover_image(
        url.cloned().map(CoverSource::Original),
        ObjectFit::Contain,
        px(64.),
    )
}

fn cover_image(source: Option<CoverSource>, fit: ObjectFit, radius: gpui_kit::Pixels) -> Div {
    div().size_full().overflow_hidden().child(Cover {
        source,
        fit,
        radius,
    })
}

#[derive(IntoElement)]
struct Cover {
    source: Option<CoverSource>,
    fit: ObjectFit,
    radius: gpui_kit::Pixels,
}

impl RenderOnce for Cover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().skeleton)
            .rounded(self.radius)
            .children(self.source.map(move |source| {
                img(ImageSource::Custom(Arc::new(move |window, cx| {
                    let assets = cx.default_global::<CoverAssets>();
                    if !assets.0.contains(&source) {
                        assets.0.insert(source.clone());
                    }
                    window
                        .use_asset::<CoverImage>(&source, cx)
                        .flatten()
                        .map(Ok)
                })))
                .size_full()
                .object_fit(self.fit)
                .rounded(self.radius)
            }))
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
        .when(!disabled, |button| {
            button.bg(rgb(0x22679e)).text_color(rgb(0xffffff))
        })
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
    Medium,
    Large,
}

pub(crate) fn dialog(
    dialog: gpui_kit::component::dialog::Dialog,
    window: &Window,
    size: DialogSize,
) -> gpui_kit::component::dialog::Dialog {
    use gpui_kit::component::dialog::DialogEntrance;
    let width = match size {
        DialogSize::Small => 420.,
        DialogSize::Medium => 560.,
        DialogSize::Large => 720.,
    };
    let viewport = window.viewport_size();
    dialog
        .centered()
        .entrance(DialogEntrance::Fade)
        .width(px(width).min((viewport.width - px(48.)).max(px(1.))))
        .max_h((viewport.height - px(48.)).max(px(1.)))
        .p(px(24.))
        .rounded(px(6.))
        .border_1()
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

    pub(crate) fn thumbnail(self, image: &String, progress: Option<f32>, palette: Palette) -> Div {
        div()
            .w(self.cover.width)
            .h(self.cover.height)
            .relative()
            .flex_none()
            .rounded(px(4.))
            .overflow_hidden()
            .child(cover(Some(image), ObjectFit::Cover))
            .children(progress.map(|fraction| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(3.))
                    .bg(rgb(theme::player::TRACK))
                    .child(
                        div()
                            .h_full()
                            .w(gpui_kit::relative(fraction.clamp(0., 1.)))
                            .bg(rgb(palette.accent)),
                    )
            }))
    }
}

pub(crate) fn input(
    state: &gpui_kit::Entity<gpui_kit::base::input::InputState>,
    palette: Palette,
) -> gpui_kit::component::input::Input {
    gpui_kit::component::input::Input::new(state).bg(rgb(palette.surface))
}
