use gpui_kit::{Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb, rgba};
use media_core::playback::SubtitleOptions;

pub fn caption(
    text: SharedString,
    style: SubtitleOptions,
    fullscreen: bool,
    scale: f32,
) -> Stateful<Div> {
    let size = f32::from(if fullscreen {
        style.fullscreen_size
    } else {
        style.window_size
    });
    let radius = f32::from(style.outline) * scale;
    let label = || div().px_2().py(px(1.)).child(text.clone());
    div()
        .id("subtitle-caption")
        .relative()
        .min_w_0()
        .max_w_full()
        .text_size(px(size * scale))
        .line_height(px(size * scale * 1.22))
        .font_weight(FontWeight(f32::from(style.weight)))
        .text_center()
        .bg(rgba(u32::from(style.opacity) * 255 / 100))
        .when(radius > 0., |caption| {
            caption.children(
                [
                    [-1., -1.],
                    [0., -1.],
                    [1., -1.],
                    [-1., 0.],
                    [1., 0.],
                    [-1., 1.],
                    [0., 1.],
                    [1., 1.],
                ]
                .map(|[x, y]| {
                    label()
                        .absolute()
                        .left(px(x * radius))
                        .top(px(y * radius))
                        .w_full()
                        .text_color(rgb(0x000000))
                }),
            )
        })
        .child(label().text_color(rgb(0xffffff)))
}
