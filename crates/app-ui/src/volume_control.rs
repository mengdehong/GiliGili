use gpui_kit::{
    Anchor, AppContext, Context, Entity, Subscription, Window,
    component::{
        popover::Popover,
        slider::{Slider, SliderEvent, SliderState, SliderValue},
    },
    div,
    prelude::*,
    px,
};

use crate::ui::player;
use media_core::playback::Volume;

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

pub(crate) fn popover<T: 'static>(
    volume: Volume,
    slider: &Entity<SliderState>,
    toggle: fn(&mut T, &mut Window, &mut Context<T>),
    cx: &Context<T>,
) -> Popover {
    let label = format!("音量 {}%", volume.level);
    let icon = if volume.level == 0 {
        "sound-off"
    } else {
        "sound-high"
    };
    let slider = slider.clone();
    let weak = cx.weak_entity();
    Popover::new("player-volume")
        .anchor(Anchor::BottomRight)
        .trigger(player::icon_button(
            "player-volume-button",
            icon,
            label.clone(),
            cx,
        ))
        .content(move |_, _, _| {
            let weak = weak.clone();
            div()
                .w(px(176.))
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_size(px(13.)).child(label.clone()))
                .child(
                    Slider::new(&slider)
                        .horizontal()
                        .accessibility_label("音量"),
                )
                .child(ui_mute(volume.level == 0).on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |view, cx| toggle(view, window, cx));
                }))
        })
}

fn ui_mute(muted: bool) -> gpui_kit::component::button::Button {
    crate::ui::button(
        "player-mute",
        if muted { "取消静音" } else { "静音" },
        false,
    )
}
