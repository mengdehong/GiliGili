use media_core::playback::SubtitleOptions;
use gpui_kit::{
    Context, CursorStyle, Div, FontWeight, MouseButton, MouseMoveEvent, SharedString, Window, div,
    prelude::*, px, rgb, rgba,
};

use media_core::playback::Status;

use super::{DetailView, Drag};

impl DetailView {
    pub(in crate::detail) fn subtitle_overlay(
        &self,
        status: &Status,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let text = SharedString::from(
            self.subtitles
                .status(status)?
                .subtitle_text
                .as_ref()?
                .clone(),
        );
        if self.subtitles.active.is_none() || self.media.audio_only {
            return None;
        }
        let style = self.options.subtitles;
        let size = f32::from(if self.is_player_fullscreen(window) {
            style.fullscreen_size
        } else {
            style.window_size
        });
        let margin = self
            .subtitles
            .drag
            .as_ref()
            .map_or(style.bottom_margin, |drag| drag.margin);
        let radius = f32::from(style.outline);
        let label = || div().px_2().py(px(1.)).child(text.clone());
        let caption = div()
            .id("subtitle-caption")
            .relative()
            .min_w_0()
            .max_w_full()
            .text_size(px(size))
            .line_height(px(size * 1.22))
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
            .when(
                style.draggable && !self.controls_locked(window),
                |caption| {
                    caption.cursor(CursorStyle::ResizeUpDown).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, event: &gpui_kit::MouseDownEvent, window, cx| {
                            window.focus(&view.focus, cx);
                            view.subtitles.drag = Some(Drag {
                                origin: event.position.y,
                                start_margin: view.options.subtitles.bottom_margin,
                                margin: view.options.subtitles.bottom_margin,
                            });
                            cx.stop_propagation();
                        }),
                    )
                },
            );
        Some(
            div()
                .flex()
                .justify_center()
                .mx(px(f32::from(style.side_margin)))
                .mb(px(f32::from(margin)))
                .child(caption),
        )
    }

    pub(in crate::detail) fn move_subtitle(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_subtitle_drag(cx);
            return;
        }
        let Some(drag) = &mut self.subtitles.drag else {
            return;
        };
        let offset = f32::from(drag.origin - event.position.y);
        let margin = (f32::from(drag.start_margin) + offset)
            .clamp(0., f32::from(SubtitleOptions::MAX_MARGIN))
            .round() as u16;
        if drag.margin != margin {
            drag.margin = margin;
            cx.notify();
        }
        if self.is_player_fullscreen(window) {
            self.show_controls(window, cx);
        }
    }

    pub(in crate::detail) fn finish_subtitle_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.subtitles.drag.take()
            && drag.margin != drag.start_margin
        {
            self.edit_options(cx, |options| options.subtitles.bottom_margin = drag.margin);
        }
    }
}
