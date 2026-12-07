use std::{io::Cursor, sync::Arc};

use app_core::comments::Picture;
use gpui_kit::{
    App, Asset, CursorStyle, ObjectFit, RenderImage, RenderOnce, Window, canvas, div, prelude::*,
    px, rgb, rgba,
};

use image::ImageDecoder as _;

use crate::{
    gallery::{OpenLightbox, PicturePresentation},
    ui::{
        Palette,
        image_cache::{ImageAsset, ImageCache},
    },
};

#[derive(IntoElement)]
pub(super) struct Thumbnail {
    pub pictures: Arc<[Picture]>,
    pub index: usize,
}

pub(super) fn open(pictures: Arc<[Picture]>, index: usize, window: &mut Window, cx: &mut App) {
    window.dispatch_action(
        Box::new(OpenLightbox {
            pictures,
            index,
            presentation: PicturePresentation::Overlay,
        }),
        cx,
    );
}

struct ThumbnailAsset;

struct Preview {
    image: Arc<RenderImage>,
    width: u32,
    height: u32,
    gif: bool,
}

pub(crate) fn clear_picture_cache(window: &mut Window, cx: &mut App) {
    ImageCache::<ThumbnailAsset>::clear(window, cx);
}

pub(crate) fn trim_picture_cache(cx: &mut App) {
    ImageCache::<ThumbnailAsset>::schedule_trim(cx);
}

impl ImageAsset for ThumbnailAsset {
    fn image(output: &Self::Output) -> Option<&Arc<RenderImage>> {
        output.as_ref().map(|preview| &preview.image)
    }
}

impl Asset for ThumbnailAsset {
    type Source = String;
    type Output = Option<Arc<Preview>>;

    fn load(url: String, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let app = crate::application(cx);
        async move {
            let bytes = app.catalog().original_cover(&url).ok()?;
            let format = image::guess_format(&bytes).ok()?;
            let mut decoder = image::ImageReader::with_format(Cursor::new(bytes), format)
                .into_decoder()
                .ok()?;
            let orientation = decoder.orientation().ok()?;
            let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
            image.apply_orientation(orientation);
            let (width, height) = (image.width(), image.height());
            let mut pixels = image.thumbnail(480, 1600).into_rgba8();
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Some(Arc::new(Preview {
                image: Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                    pixels
                )])),
                width,
                height,
                gif: format == image::ImageFormat::Gif,
            }))
        }
    }
}

impl RenderOnce for Thumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let picture = &self.pictures[self.index];
        let preview = ImageCache::<ThumbnailAsset>::load(&picture.url, window, cx).flatten();
        let (source_w, source_h) = preview
            .as_ref()
            .map_or((picture.width.max(1), picture.height.max(1)), |preview| {
                (preview.width, preview.height)
            });
        let ratio = source_h as f32 / source_w as f32;
        let single = self.pictures.len() == 1;
        let tall = single && ratio > 2.2;
        let (width, height) = if !single {
            (96., 96.)
        } else if tall {
            (140., 220.)
        } else if ratio < 64. / 240. {
            (240., 64.)
        } else {
            let largest_width = 240_f32.min(220. / ratio);
            let smallest_width = 64_f32.max(64. / ratio).min(largest_width);
            let width = (source_w as f32).clamp(smallest_width, largest_width);
            (width, width * ratio)
        };
        let gif = preview.as_ref().is_some_and(|preview| preview.gif)
            || app_core::image_url(&picture.url).is_some_and(|url| {
                url.path()
                    .split('@')
                    .next()
                    .is_some_and(|path| path.to_ascii_lowercase().ends_with(".gif"))
            });
        let badge = if gif {
            Some("GIF")
        } else if tall {
            Some("长图")
        } else {
            None
        };
        div()
            .id(("picture", self.index))
            .relative()
            .w(px(width))
            .h(px(height))
            .max_w_full()
            .flex_none()
            .rounded(px(8.))
            .overflow_hidden()
            .cursor(CursorStyle::ZoomIn)
            .group("comment-picture")
            .role(gpui_kit::accesskit::Role::Button)
            .aria_label(format!("查看第 {} 张图片", self.index + 1))
            .children(preview.map(|preview| {
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let mut image_bounds =
                            ObjectFit::Cover.get_bounds(bounds, preview.image.size(0));
                        if tall {
                            image_bounds.origin.y = bounds.origin.y;
                        }
                        let _ = window.paint_image(
                            bounds,
                            image_bounds,
                            px(8.).into(),
                            preview.image.clone(),
                            0,
                            false,
                        );
                    },
                )
                .size_full()
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgba(0xffffff1a))
                    .group_hover("comment-picture", |style| style.bg(rgba(0xffffff16))),
            )
            .children(badge.map(|badge| {
                div()
                    .absolute()
                    .right_1()
                    .bottom_1()
                    .rounded(px(4.))
                    .bg(rgba(0x0a0c10a6))
                    .px_1()
                    .text_xs()
                    .text_color(rgb(Palette::DARK.ink))
                    .child(badge)
            }))
            .on_click(move |_, window, cx| {
                open(self.pictures.clone(), self.index, window, cx);
            })
    }
}
