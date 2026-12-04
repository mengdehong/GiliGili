use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Div, Entity, FontWeight, IntoElement, MouseButton, MouseUpEvent, RenderOnce,
    ScrollDelta, ScrollEvent, ScrollSource, Stateful, Subscription, TouchPhase, WeakEntity, Window,
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        slider::{Slider, SliderEvent, SliderState, SliderValue},
    },
    div,
    prelude::*,
    px, relative, rgb,
};
use media_core::playback::NORMAL_RATE;

use crate::{
    CurrentSettings,
    settings_view::{OpenSettings, Section},
    ui::{Palette, player, tabular_numbers},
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
    pub(super) fn speed_menu(&self, width: f32, cx: &Context<Self>) -> Stateful<Div> {
        let selected = self.video_options().rate;
        let label = current_rate_label(selected);
        let scale = cx.global::<CurrentSettings>().0.scale().max(1.);
        let content = (self.control_panel == Some(ControlPanel::Speed)).then(|| {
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
                        .child(SpeedSlider {
                            owner: cx.weak_entity(),
                            configured: self.options.rates.clone(),
                            selected,
                            palette: self.palette,
                        }),
                )
                .child(self.speed_footer(selected, cx))
                .children(self.settings_error.as_deref().map(|error| {
                    div()
                        .text_xs()
                        .text_color(rgb(self.palette.muted))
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
                        .when(self.control_panel.is_none(), |button| {
                            button.tooltip("播放倍速")
                        }),
                    width.min(232. * scale),
                    content,
                    cx,
                ),
            )
    }

    fn speed_footer(&self, selected: u16, cx: &Context<Self>) -> Div {
        let muted = rgb(self.palette.muted);
        div()
            .flex()
            .justify_between()
            .items_center()
            .gap_1()
            .border_t_1()
            .border_color(rgb(self.palette.border))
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
                        window.dispatch_action(Box::new(OpenSettings(Section::Playback)), cx);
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

#[derive(IntoElement)]
struct SpeedSlider {
    owner: WeakEntity<DetailView>,
    configured: Vec<u16>,
    selected: u16,
    palette: Palette,
}

struct SpeedScale {
    configured: Vec<u16>,
    rates: Vec<u16>,
    slider: Entity<SliderState>,
    _subscription: Subscription,
}

impl SpeedSlider {
    fn scale(&self, cx: &mut Context<SpeedScale>) -> SpeedScale {
        let mut rates = self.configured.clone();
        let index = match rates.binary_search(&self.selected) {
            Ok(index) => index,
            Err(index) => {
                rates.insert(index, self.selected);
                index
            }
        };
        let slider = cx.new(|_| {
            SliderState::new()
                .max(rates.len().saturating_sub(1).max(1) as f32)
                .default_value(index as f32)
        });
        let owner = self.owner.clone();
        let subscription = cx.subscribe(&slider, move |scale, _, event, cx| {
            if let SliderEvent::Change(SliderValue::Single(index)) = event
                && let Some(&rate) = scale.rates.get(*index as usize)
            {
                let _ = owner.update(cx, |view, cx| view.set_shortcut_rate(rate, cx));
            }
        });
        SpeedScale {
            configured: self.configured.clone(),
            rates,
            slider,
            _subscription: subscription,
        }
    }
}

impl RenderOnce for SpeedSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = window.use_keyed_state("speed-scale", cx, |_, cx| self.scale(cx));
        let state = scale.read(cx);
        if state.configured != self.configured || !state.rates.contains(&self.selected) {
            scale.update(cx, |state, cx| *state = self.scale(cx));
        }
        let state = scale.read(cx);
        let selected = state
            .rates
            .binary_search(&self.selected)
            .unwrap_or_default() as f32;
        let slider = state.slider.clone();
        let last = state.rates.len().saturating_sub(1);
        let ticks = state
            .rates
            .iter()
            .copied()
            .enumerate()
            .map(|(index, rate)| {
                let normal = rate == NORMAL_RATE;
                let color = rgb(if normal {
                    self.palette.ink
                } else {
                    self.palette.muted
                });
                let label = index == 0 || index == last || normal || rate == 200;
                div()
                    .absolute()
                    .top_0()
                    .left(relative(index as f32 / last.max(1) as f32))
                    .w(px(40.))
                    .ml(px(-20.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_0p5()
                    .text_xs()
                    .text_color(color)
                    .child(
                        div().h(px(8.)).flex().items_end().child(
                            div()
                                .w(px(if normal { 2. } else { 1. }))
                                .h(px(if normal { 8. } else { 4. }))
                                .rounded_full()
                                .bg(color),
                        ),
                    )
                    .children(label.then(|| rate_label(rate)))
            });
        let ticks = div().relative().h(px(26.)).children(ticks);
        if slider.read(cx).value() != SliderValue::Single(selected) {
            slider.update(cx, |slider, cx| slider.set_value(selected, window, cx));
        }
        div()
            .px(px(12.))
            .child(
                Slider::new(&slider)
                    .horizontal()
                    .disabled(last == 0)
                    .accessibility_label(format!(
                        "播放倍速 · {}",
                        current_rate_label(self.selected)
                    )),
            )
            .child(ticks)
    }
}

fn current_rate_label(rate: u16) -> String {
    if rate == NORMAL_RATE {
        "1.0×".into()
    } else {
        rate_label(rate)
    }
}
