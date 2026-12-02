use gpui_kit::{
    AppContext, Context, Div, Entity, Subscription, Window,
    component::slider::{Slider, SliderEvent, SliderState, SliderValue},
    div,
    prelude::*,
    px, rgb,
};

use media_core::playback::Volume;
use crate::ui::Palette;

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

pub fn render(volume: Volume, slider: &Entity<SliderState>, palette: Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(85.)).child(Slider::new(slider).horizontal()))
        .child(
            div()
                .w(px(80.))
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(format!("音量 {}%", volume.level,)),
        )
}
