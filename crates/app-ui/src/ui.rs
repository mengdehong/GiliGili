pub(crate) mod export;

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    App, Asset, Div, ElementId, Global, ImageSource, ObjectFit, RenderImage, Stateful, div, img,
    prelude::*, rgb,
};
use smallvec::smallvec;

use app_core::RequestError;

pub const BACKGROUND: u32 = 0xf4f6fa;
pub const INK: u32 = 0x192334;
pub const MUTED: u32 = 0x526075;
pub const BORDER: u32 = 0xdde3ed;
pub const ACCENT: u32 = 0xbf2960;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub surface: u32,
    pub ink: u32,
    pub muted: u32,
    pub border: u32,
    pub accent: u32,
    pub hover: u32,
}

impl Palette {
    pub const LIGHT: Self = Self {
        background: BACKGROUND,
        surface: 0xffffff,
        ink: INK,
        muted: MUTED,
        border: BORDER,
        accent: ACCENT,
        hover: 0xf0f3f8,
    };

    pub const DARK: Self = Self {
        background: 0x16191f,
        surface: 0x20242d,
        ink: 0xecf0f7,
        muted: 0xa7b1c3,
        border: 0x353c47,
        accent: 0xf47ca6,
        hover: 0x2c313c,
    };

    pub const BLACK: Self = Self {
        background: 0x000000,
        surface: 0x101113,
        ..Self::DARK
    };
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
    cover_image(url.cloned().map(CoverSource::Thumbnail), fit)
}

pub(crate) fn original_image(url: &str, fit: ObjectFit) -> Div {
    cover_image(Some(CoverSource::Original(url.to_owned())), fit)
}

fn cover_image(source: Option<CoverSource>, fit: ObjectFit) -> Div {
    div()
        .size_full()
        .bg(rgb(0xe4e9f2))
        .overflow_hidden()
        .children(source.map(move |source| {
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
            .object_fit(fit)
        }))
}

pub fn button(
    palette: Palette,
    id: impl Into<ElementId>,
    label: &str,
    primary: bool,
) -> Stateful<Div> {
    let (background, foreground, outline, hover) = if primary {
        (ACCENT, 0xffffff, ACCENT, 0xa52051)
    } else {
        (palette.surface, palette.ink, palette.border, palette.hover)
    };
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .max_w_full()
        .px_3()
        .min_h_9()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(rgb(outline))
        .bg(rgb(background))
        .text_sm()
        .text_color(rgb(foreground))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .hover(move |style| style.bg(rgb(hover)))
        .focus(move |style| style.border_color(rgb(palette.accent)))
        .child(div().min_w_0().text_center().child(label.to_string()))
}

pub fn notice(palette: Palette, title: &str, message: Option<&str>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .items_center()
        .justify_center()
        .p_4()
        .text_center()
        .rounded_lg()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .children(message.map(|message| {
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(message.to_string())
        }))
}
