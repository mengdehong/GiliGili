use std::time::{Duration, Instant};

use gpui_kit::{
    Context, Div, FontWeight, MouseButton, MouseUpEvent, ScrollDelta, ScrollEvent, ScrollSource,
    Stateful, TouchPhase, Window,
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};
use media_core::playback::NORMAL_RATE;

use crate::{
    CurrentSettings,
    settings_view::{OpenSettings, Section},
    ui::{
        player, tabular_numbers,
        tick_slider::{TickSlider, TickSliderEvent},
    },
};

use super::{
    super::{input::Direction, options::rate_label},
    ControlPanel, DetailView,
};

#[derive(Default)]
pub(in crate::detail) struct SpeedWheel {
    precise: Option<(Instant, f32)>,
}

impl SpeedWheel {
    fn step(&mut self, event: &ScrollEvent) -> Option<Direction> {
        const PRECISE_STEP: f32 = 32.;
        const WHEEL_IDLE: Duration = Duration::from_millis(250);

        let motion = match event.delta {
            ScrollDelta::Lines(delta) if delta.y.abs() > delta.x.abs() => delta.y,
            ScrollDelta::Pixels(delta) if delta.y.abs() > delta.x.abs() => {
                let now = Instant::now();
                let movement = f32::from(delta.y);
                let accumulated = self
                    .precise
                    .filter(|(previous, value)| {
                        event.touch_phase != TouchPhase::Started
                            && now.duration_since(*previous) < WHEEL_IDLE
                            && value.signum() == movement.signum()
                    })
                    .map_or(movement, |(_, value)| value + movement);
                self.precise = Some((now, accumulated % PRECISE_STEP));
                if accumulated.abs() < PRECISE_STEP {
                    return None;
                }
                accumulated
            }
            _ => return None,
        };
        Some(if motion > 0. {
            Direction::Forward
        } else {
            Direction::Backward
        })
    }
}

impl DetailView {
    pub(in crate::detail) fn open_keyboard_speed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.video_options().rate;
        let index = self
            .options
            .rates
            .iter()
            .position(|&rate| rate == selected)
            .unwrap_or(0);
        let origin = self.keyboard_control_origin(window, cx);
        self.open_keyboard_picker(ControlPanel::Speed, index, origin, window, cx);
    }

    pub(super) fn speed_menu(&self, width: f32, cx: &Context<Self>) -> Stateful<Div> {
        let selected = self.video_options().rate;
        let label = current_rate_label(selected);
        let scale = cx.global::<CurrentSettings>().0.scale().max(1.);
        let content = (self.control_menu.active() == Some(ControlPanel::Speed)).then(|| {
            if let Some(picker) = &self.keyboard_picker {
                return picker.rows(
                    self.options.rates.iter().enumerate().map(|(index, &rate)| {
                        picker.choice(
                            index,
                            rate == selected,
                            div().child(rate_label(rate)),
                            self,
                            cx,
                        )
                    }),
                    self.content_height,
                );
            }
            let owner = cx.weak_entity();
            let panel = div()
                .id("speed-panel")
                .flex()
                .flex_col()
                .gap_1()
                .font_features(tabular_numbers())
                .on_scroll(cx.listener(Self::scroll_speed))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child("播放倍速")
                        .child(label.clone()),
                )
                .child(
                    div()
                        .id("speed-track")
                        .capture_any_mouse_up(cx.listener(Self::reset_speed))
                        .child(TickSlider {
                            id: "speed-scale".into(),
                            stops: self.options.rates.clone(),
                            selected,
                            normal: NORMAL_RATE,
                            palette: self.palette.player(),
                            accessibility_label: format!("播放倍速 · {label}").into(),
                            tick_caption: Some(|rate, endpoint| {
                                (endpoint || rate == NORMAL_RATE || rate == 200)
                                    .then(|| rate_label(rate))
                            }),
                            on_event: Box::new(move |event, _, cx| {
                                if let TickSliderEvent::Change(rate) = event {
                                    let _ = owner
                                        .update(cx, |view, cx| view.set_shortcut_rate(rate, cx));
                                }
                            }),
                        }),
                )
                .child(self.speed_footer(selected, cx))
                .children(self.settings_error.as_deref().map(|error| {
                    div()
                        .text_xs()
                        .text_color(rgb(self.palette.player().muted))
                        .child(error.to_owned())
                }));
            div().child(panel)
        });
        div()
            .id("speed-control")
            .flex_none()
            .on_scroll(cx.listener(Self::scroll_speed))
            .capture_any_mouse_up(cx.listener(Self::reset_speed))
            .child(
                self.control_popover(
                    "player-speed-popover",
                    ControlPanel::Speed,
                    false,
                    player::text_button("speed-menu", label.clone(), cx)
                        .w(px(48.))
                        .accessibility_label(format!("倍速 · {label}"))
                        .px_0()
                        .when(self.control_menu.active().is_none(), |button| {
                            button.tooltip("播放倍速")
                        }),
                    width.min(232. * scale),
                    content,
                    cx,
                ),
            )
    }

    fn speed_footer(&self, selected: u16, cx: &Context<Self>) -> Div {
        let muted = rgb(self.palette.player().muted);
        div()
            .flex()
            .justify_between()
            .items_center()
            .gap_1()
            .border_t_1()
            .border_color(rgb(self.palette.player().border))
            .pt_1()
            .when_else(
                self.options.video.rate == selected,
                |row| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .child(Icon::new(IconName::Check).size(px(12.)))
                            .child("默认倍速"),
                    )
                },
                |row| {
                    row.child(
                        Button::new("make-default-rate")
                            .ghost()
                            .small()
                            .text_xs()
                            .px_1()
                            .label("设为默认")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_options(cx, |options| {
                                    if !options.rates.contains(&selected) {
                                        options.rates.push(selected);
                                    }
                                    options.video.rate = selected;
                                })
                            })),
                    )
                },
            )
            .child(
                Button::new("more-speed-settings")
                    .ghost()
                    .small()
                    .text_xs()
                    .text_color(muted)
                    .px_1()
                    .label("更多设置 ↗")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.close_control_panel();
                        cx.notify();
                        window.dispatch_action(
                            Box::new(OpenSettings::Section(Section::Playback)),
                            cx,
                        );
                    })),
            )
    }

    fn scroll_speed(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.source == ScrollSource::Touch || event.modifiers.modified() {
            return;
        }
        if event.source != ScrollSource::TrackpadMomentum
            && let Some(direction) = self.speed_wheel.step(event)
        {
            self.step_rate(direction, cx);
            self.show_controls(window, cx);
        }
        cx.stop_propagation();
    }

    fn reset_speed(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left && event.click_count == 2 {
            self.set_shortcut_rate(NORMAL_RATE, cx);
            self.show_controls(window, cx);
        }
    }
}

fn current_rate_label(rate: u16) -> String {
    if rate == NORMAL_RATE {
        "1.0×".into()
    } else {
        rate_label(rate)
    }
}
