use gpui_kit::{
    App, AppContext, Context, Div, Entity, ScrollDelta, ScrollEvent, ScrollSource, Subscription,
    TouchPhase, Window,
    component::slider::{Slider, SliderEvent, SliderState, SliderValue},
    div,
    prelude::*,
};
use media_core::playback::Volume;

use crate::ui::{self, Palette};

pub const STEP: f32 = 10.;

pub fn attach<T: 'static>(
    volume: Volume,
    window: &Window,
    cx: &mut Context<T>,
    adjust: fn(&mut T, f32, bool, &mut Context<T>),
) -> (Entity<SliderState>, Subscription) {
    let slider = cx.new(|_| {
        SliderState::new()
            .max(1.)
            .step(0.)
            .default_value(fraction(volume))
    });
    let events = cx.subscribe_in(&slider, window, move |view, _, event, _, cx| match event {
        SliderEvent::Change(SliderValue::Single(value)) => adjust(view, *value, false, cx),
        SliderEvent::Release(SliderValue::Single(value)) => adjust(view, *value, true, cx),
        _ => {}
    });
    (slider, events)
}

pub fn fraction(volume: Volume) -> f32 {
    f32::from(volume.level) / f32::from(volume.limit)
}

pub(crate) fn scroll_listener<T: 'static>(
    wheel_volume: bool,
    adjust: fn(&mut T, f32, &mut Window, &mut Context<T>),
    cx: &Context<T>,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    const PIXELS_PER_STEP: f32 = 32.;

    cx.listener(move |view, event: &ScrollEvent, window, cx| {
        if event.source == ScrollSource::Touch || event.modifiers.modified() {
            return;
        }
        if event.source.is_trackpad() {
            window.prevent_default();
        }
        cx.stop_propagation();
        if event.source == ScrollSource::TrackpadMomentum
            || event.touch_phase == TouchPhase::Cancelled
        {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Lines(delta) if wheel_volume && delta.y.abs() > delta.x.abs() => {
                delta.y.signum() * STEP
            }
            ScrollDelta::Pixels(delta) if delta.y.abs() > delta.x.abs() => {
                f32::from(delta.y) / PIXELS_PER_STEP * STEP
            }
            _ => return,
        };
        adjust(view, delta, window, cx);
    })
}

#[derive(Default)]
pub(crate) struct VolumeInput {
    pub(crate) muted: bool,
    remainder: f32,
}

impl VolumeInput {
    pub(crate) fn stepped(&mut self, volume: Volume, delta: f32) -> Option<f32> {
        let limit = f32::from(volume.limit);
        let previous = f32::from(volume.level);
        let precise = (previous + delta + self.remainder).clamp(0., limit);
        let level = precise.round();
        self.remainder = precise - level;
        (level != previous || self.muted && delta.abs() >= 1.).then_some(level / limit)
    }

    pub(crate) fn effective(&self, mut volume: Volume) -> Volume {
        if self.muted {
            volume.level = 0;
        }
        volume
    }
}

pub(crate) fn label(volume: Volume) -> String {
    format!("音量 {}%", volume.level)
}

pub(crate) fn menu<T: 'static>(
    volume: Volume,
    slider: &Entity<SliderState>,
    palette: Palette,
    toggle: fn(&mut T, &mut Window, &mut Context<T>),
    cx: &Context<T>,
) -> Div {
    let muted = volume.level == 0;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .font_features(ui::tabular_numbers())
        .child(label(volume))
        .child(Slider::new(slider).horizontal().accessibility_label("音量"))
        .child(
            ui::chip(
                "player-mute",
                if muted { "取消静音" } else { "静音" },
                muted,
                palette,
            )
            .on_click(cx.listener(move |view, _, window, cx| toggle(view, window, cx))),
        )
}
