use crate::controls::selection;
use crate::{tokens, video_tile};
use nsh_core::{element::ImageSrc, prelude::*};

pub struct VideoCard;

impl VideoCard {
    pub fn content(
        summary: impl IntoReactive<SharedString>,
        cover: impl IntoElement,
        caption: impl IntoElement,
    ) -> View {
        video_tile()
            .min_w_0()
            .label(summary)
            .child(cover)
            .child(caption)
    }

    pub fn interactive(
        card: View,
        focused: impl Fn() -> bool + Copy + 'static,
        surface: impl Fn() -> Rgba + 'static,
        open: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
    ) -> View {
        card.rounded(px(8.))
            .border(move || px(if focused() { 2. } else { 1. }))
            .border_color(move || {
                if focused() {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if focused() {
                    tokens::FOCUS_SURFACE.rgba()
                } else {
                    surface()
                }
            })
            .hover(|v| v.bg(tokens::HOVER))
            .active(|v| v.opacity(0.8))
            .accessibility_state(move || selection(focused()))
            .on_press(open)
            .on_long_press(options)
            .on_context_menu(move |_: &ContextMenuEvent| options())
    }

    pub fn cover(art: impl IntoElement, radius: f32) -> View {
        view()
            .aspect_ratio(16. / 9.)
            .overflow_hidden()
            .rounded(px(radius))
            .child(art)
    }

    pub fn image(
        url: impl Fn() -> Option<String> + Copy + 'static,
        fallback: impl Fn() -> View + 'static,
    ) -> View {
        let url = computed(url);
        let failed = signal(None);
        view()
            .absolute()
            .inset_0()
            .child(when(
                move || url.with(Option::is_some),
                move || {
                    image(move || ImageSrc::from(url.get().unwrap_or_default()))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                        .on_load(move |_: &Size<DevicePixels>| failed.set(None))
                        .on_error(move |_: &str| failed.set(url.get_untracked()))
                },
            ))
            .child(when(
                move || url.with(Option::is_none) || failed.get() == url.get(),
                fallback,
            ))
    }

    pub fn progress(fraction: impl Fn() -> f32 + 'static, height: f32) -> View {
        view()
            .absolute()
            .bottom_0()
            .left_0()
            .h(px(height))
            .bg(tokens::ACCENT)
            .w(move || relative(fraction().clamp(0., 1.)))
            .pointer_events(PointerEvents::None)
    }

    pub fn duration(
        label: impl IntoReactive<SharedString>,
        scale: impl Fn() -> f32 + Copy + 'static,
        fill: Rgba,
        ink: Rgba,
    ) -> View {
        view()
            .absolute()
            .right(move || px(6. * scale()))
            .bottom(move || px(6. * scale()))
            .max_w_full()
            .px(move || px(4. * scale()))
            .rounded(px(4.))
            .bg(fill)
            .pointer_events(PointerEvents::None)
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_size(move || px(11. * scale()))
                    .line_height(move || px(14. * scale()))
                    .text_color(ink),
            )
    }
}
