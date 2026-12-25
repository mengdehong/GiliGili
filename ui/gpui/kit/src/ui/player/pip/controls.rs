use gpui_kit::{
    App, Context, Div, MouseButton, Pixels, SharedString, Window,
    assets::IconName,
    base::slider::{Slider, SliderIndicator, SliderThumb, SliderTrack, SliderValue},
    component::button::Button,
    div,
    prelude::*,
    px, relative, rgb,
};
use media_core::playback::SEEK_SECONDS;

use crate::ui::{self, player::overlay::Buttons};
use ui_nsh_widgets::{
    icons,
    player::{self as widgets, Control, Face},
};

use super::{
    MiniPlayer, PipAction, PipContent, PipExit, PipPlayback, PipSource, PipTimeline,
    geometry::{RESIZE_BORDER, RESIZE_CORNER},
};

const CONTROL_INSET: Pixels = px(10.);

impl<T: PipSource> MiniPlayer<T> {
    fn target(cx: &App, id: &'static str, label: impl Into<SharedString>) -> Button {
        let label = label.into();
        ui::player::text_button(id, "", cx)
            .size_full()
            .px_0()
            .rounded_full()
            .accessibility_label(label.clone())
            .tooltip(label)
    }

    pub(super) fn timeline(
        &mut self,
        timeline: PipTimeline,
        accent: u32,
        visible: bool,
        opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Slider {
        let focused = self.timeline_focus.is_focused(window);
        let expanded = visible && (self.timeline_hovered || self.scrubbing || focused);
        if !self.scrubbing && self.timeline.read(cx).value() != SliderValue::Single(timeline.fraction) {
            self.timeline
                .update(cx, |slider, cx| slider.set_value(timeline.fraction, window, cx));
        }
        let fraction = self.timeline.read(cx).percentage().end;
        let rail = if expanded { px(4.) } else { px(2.) };

        Slider::new(&self.timeline)
            .absolute()
            .bottom(RESIZE_BORDER)
            .left(RESIZE_CORNER)
            .right(RESIZE_CORNER)
            .h(px(14.))
            .track_focus(&self.timeline_focus.clone().tab_stop(visible))
            .accessibility_label("播放进度")
            .disabled(!visible)
            .child(
                div()
                    .id("pip-progress")
                    .size_full()
                    .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                        view.timeline_hovered = *hovered;
                        cx.notify();
                    }))
                    .when(visible, |track| {
                        track.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .child(
                        SliderTrack::new(&self.timeline)
                            .disabled(!visible)
                            .size_full()
                            .relative()
                            .opacity(opacity)
                            .child(
                                SliderIndicator::new(&self.timeline)
                                    .absolute()
                                    .bottom(if expanded { px(4.) } else { -RESIZE_BORDER })
                                    .w_full()
                                    .h(rail)
                                    .child(ui::player::overlay::rail(
                                        ui_nsh_widgets::player::timeline::Track::Pip {
                                            expanded,
                                            accent,
                                        },
                                        fraction,
                                        0.,
                                        ui::Palette::DARK,
                                    ))
                                    .when(expanded, |track| {
                                        track.child(
                                            SliderThumb::new(&self.timeline)
                                                .absolute()
                                                .top(px(-3.))
                                                .left(relative(fraction))
                                                .ml(px(-5.))
                                                .size(px(10.)),
                                        )
                                    }),
                            ),
                    ),
            )
    }

    pub(super) fn controls(
        &self,
        content: &PipContent,
        opacity: f32,
        interactive: bool,
        cx: &Context<Self>,
    ) -> Div {
        let capsule = || {
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_full()
                .bg(rgb(ui::theme::player::CANVAS).opacity(0.62))
                .border_1()
                .border_color(rgb(ui::theme::player::INK).opacity(0.18))
                .shadow_sm()
                .when(interactive, |group| {
                    group.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                })
        };
        let target = |id, label| Self::target(cx, id, label);
        let action = |id, label: &'static str, action| {
            target(id, label).on_click(cx.listener(move |view, _, _, cx| view.action(action, cx)))
        };
        let mut right = Buttons::new("pip-tools", 4.);
        let small = |glyph, dimmed| Control { dimmed, ..Control::new(Face::Glyph(glyph), 24.) };
        if !self.locked {
            if let Some(enabled) = content.danmaku {
                right.push(
                    small(if enabled { icons::CHAT } else { icons::CHAT_OFF }, !enabled),
                    action(
                        "pip-danmaku",
                        if enabled { "关闭弹幕" } else { "开启弹幕" },
                        PipAction::ToggleDanmaku,
                    ),
                );
            }
            if let Some(level) = content.volume {
                right.push(
                    small(if level == 0 { icons::MUTE } else { icons::SOUND }, level == 0),
                    action(
                        "pip-mute",
                        if level == 0 { "取消静音" } else { "静音" },
                        PipAction::ToggleMute,
                    ),
                );
            }
        }
        if self.locked {
            right.push(
                small(icons::LOCK, false),
                target("pip-unlock", "解锁")
                    .on_click(cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx))),
            );
        } else if Self::can_pin(cx) {
            right.push(
                Control::new(Face::Slot, 24.),
                target("pin-pip", if self.pinned { "取消置顶" } else { "置顶" })
                    .icon(IconName::Pin)
                    .when(!self.pinned, |button| {
                        button.text_color(rgb(ui::theme::player::INK).opacity(0.52))
                    })
                    .on_click(cx.listener(|view, _, window, cx| view.toggle_pin(window, cx))),
            );
        }
        right.push(
            small(widgets::RETURN, false),
            target("return-from-pip", "返回主窗口")
                .on_click(cx.listener(|view, _, window, cx| view.exit(PipExit::Return, window, cx))),
        );
        let right = capsule()
            .absolute()
            .top(CONTROL_INSET)
            .right(CONTROL_INSET)
            .child(right.render());
        let mut close = Buttons::new("pip-dismiss", 0.);
        close.push(
            small(icons::CLOSE, false),
            target("close-pip", "关闭画中画")
                .on_click(cx.listener(|view, _, window, cx| view.exit(PipExit::Close, window, cx))),
        );
        let close = capsule()
            .absolute()
            .top(CONTROL_INSET)
            .left(CONTROL_INSET)
            .child(close.render());
        let bottom = (!self.locked && (content.playback.is_some() || content.can_refresh)).then(|| {
            let skip = |controls: &mut Buttons, id, glyph, direction: &str, delta: i32| {
                let seconds = delta.unsigned_abs();
                controls.push(
                    Control {
                        width: 42.,
                        ..Control::new(Face::Skip(glyph, seconds), 28.)
                    },
                    Self::target(cx, id, format!("{direction} {seconds} 秒")).on_click(cx.listener(
                        move |view, _, _, cx| view.action(PipAction::Skip(f64::from(delta)), cx),
                    )),
                );
            };
            let mut controls = Buttons::new("pip-transport", 2.);
            if content.timeline.is_some() {
                skip(&mut controls, "pip-back", widgets::UNDO, "后退", -SEEK_SECONDS);
            }
            if let Some(playback) = content.playback {
                let (id, src, label, event) = match playback {
                    PipPlayback::Playing => ("pip-play", icons::PAUSE, "暂停", PipAction::PlayPause),
                    PipPlayback::Paused => ("pip-play", icons::PLAY, "播放", PipAction::PlayPause),
                    PipPlayback::Retry => ("pip-retry", icons::REFRESH, "重试", PipAction::Refresh),
                    PipPlayback::Notice => {
                        ("pip-dismiss-notice", icons::CLOSE, "关闭提示", PipAction::Dismiss)
                    }
                };
                controls.push(Control::new(Face::Glyph(src), 34.), action(id, label, event));
            }
            if content.timeline.is_some() {
                skip(&mut controls, "pip-forward", widgets::REDO, "快进", SEEK_SECONDS);
            }
            if content.can_refresh {
                controls.push(
                    small(icons::REFRESH, false),
                    action("pip-refresh", "刷新直播", PipAction::Refresh),
                );
            }
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(19.) + RESIZE_BORDER)
                .flex()
                .justify_center()
                .child(capsule().child(controls.render()))
        });
        div()
            .absolute()
            .inset_0()
            .opacity(opacity)
            .child(close)
            .child(right)
            .children(bottom)
    }
}
