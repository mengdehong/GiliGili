use gpui_kit::{
    App, AppContext, Context, Div, Entity, ScrollDelta, ScrollEvent, ScrollSource, Subscription,
    TouchPhase, Window,
    component::{
        button::Button,
        slider::{SliderEvent, SliderState, SliderValue},
    },
    div,
    prelude::*,
};
use media_core::playback::{Volume, VolumeSteps};
pub use media_core::playback::VolumeChange;

use crate::ui::{self, Palette, numeric};

pub use media_core::playback::VOLUME_STEP as STEP;
pub const MENU_WIDTH: f32 = 180.;

#[derive(Clone, Copy)]
pub enum VolumeAction {
    Preview(f32),
    Commit(f32),
    SetLevel(u16),
    Step(f32),
    ToggleMute,
}

impl VolumeAction {
    pub fn shows_hud(self) -> bool {
        matches!(self, Self::Step(_) | Self::ToggleMute)
    }
}

type VolumeHandler<T> = fn(&mut T, VolumeAction, &mut Window, &mut Context<T>);

pub struct VolumeMenu {
    pub open: bool,
    pub palette: Palette,
}

pub struct VolumeControl {
    slider: Entity<SliderState>,
    muted: bool,
    steps: VolumeSteps,
    _events: Subscription,
}

impl VolumeControl {
    pub fn new<T: 'static>(
        volume: Volume,
        window: &Window,
        cx: &mut Context<T>,
        handle: VolumeHandler<T>,
    ) -> Self {
        let slider = cx.new(|_| SliderState::new().max(1.).step(0.).default_value(volume.fraction()));
        let events = cx.subscribe_in(&slider, window, move |view, _, event, window, cx| match event {
            SliderEvent::Change(SliderValue::Single(value)) => {
                handle(view, VolumeAction::Preview(*value), window, cx);
            }
            SliderEvent::Release(SliderValue::Single(value)) => {
                handle(view, VolumeAction::Commit(*value), window, cx);
            }
            _ => {}
        });
        Self {
            slider,
            muted: false,
            steps: VolumeSteps::default(),
            _events: events,
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn restore_mute(&mut self, muted: bool, volume: Volume, window: &mut Window, cx: &mut App) {
        self.muted = muted;
        self.sync_slider(volume, window, cx);
    }

    pub fn reset_input(&mut self) {
        self.muted = false;
        self.steps = VolumeSteps::default();
    }

    pub fn effective(&self, volume: Volume) -> Volume {
        volume.effective(self.muted)
    }

    pub fn hint(&self, volume: Volume) -> super::VolumeHint {
        super::VolumeHint::new(self.effective(volume), self.muted)
    }

    pub fn sync_slider(&self, volume: Volume, window: &mut Window, cx: &mut App) {
        self.set_slider(self.effective(volume).fraction(), window, cx);
    }

    pub fn apply(
        &mut self,
        action: VolumeAction,
        volume: &mut Volume,
        window: &mut Window,
        cx: &mut App,
    ) -> VolumeChange {
        let previous = self.effective(*volume).level;
        let committed = match action {
            VolumeAction::Preview(fraction) => {
                self.adjust(volume, fraction);
                None
            }
            VolumeAction::Commit(fraction) => Some(self.adjust(volume, fraction)),
            VolumeAction::SetLevel(level) => {
                self.muted = false;
                volume.level = level.min(volume.limit);
                self.sync_slider(*volume, window, cx);
                Some(volume.level)
            }
            VolumeAction::Step(delta) => {
                let Some(fraction) = self.stepped(*volume, delta) else {
                    return VolumeChange::between(previous, previous);
                };
                self.set_slider(fraction, window, cx);
                Some(self.adjust(volume, fraction))
            }
            VolumeAction::ToggleMute => {
                self.muted = !self.muted;
                self.sync_slider(*volume, window, cx);
                None
            }
        };
        VolumeChange {
            committed,
            ..VolumeChange::between(previous, self.effective(*volume).level)
        }
    }

    fn set_slider(&self, fraction: f32, window: &mut Window, cx: &mut App) {
        self.slider
            .update(cx, |slider, cx| slider.set_value(fraction, window, cx));
    }

    fn adjust(&mut self, volume: &mut Volume, fraction: f32) -> u16 {
        self.muted = false;
        volume.set_fraction(fraction)
    }

    fn stepped(&mut self, volume: Volume, delta: f32) -> Option<f32> {
        let level = self.steps.step(volume, delta);
        (level != volume.level || self.muted && delta.abs() >= 1.)
            .then_some(f32::from(level) / f32::from(volume.limit.max(1)))
    }

    fn readout<T: 'static>(
        &self,
        volume: Volume,
        palette: Palette,
        handle: VolumeHandler<T>,
        cx: &Context<T>,
    ) -> Div {
        numeric::readout(
            "volume-value",
            "音量",
            format!("{}%", self.effective(volume).level),
            palette,
            cx.processor(move |view, value: f64, window, cx| {
                handle(view, VolumeAction::SetLevel(value.round() as u16), window, cx);
            }),
        )
        .w(ui::rem(48.))
        .debug_selector(|| "volume-value".into())
    }

    pub(crate) fn inline<T: 'static>(
        &self,
        volume: Volume,
        handle: VolumeHandler<T>,
        cx: &Context<T>,
    ) -> Div {
        let level = self.effective(volume).level;
        let palette = Palette::DARK.player();
        let (icon, label) = if level == 0 {
            ("sound-off", "取消静音 (M)")
        } else {
            ("sound-high", "静音 (M)")
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .font_features(ui::tabular_numbers())
            .on_scroll(scroll_listener(handle, cx))
            .child(super::icon_button("preview-mute", icon, label, cx).on_click(cx.listener(
                move |view, _, window, cx| {
                    handle(view, VolumeAction::ToggleMute, window, cx);
                },
            )))
            .child(div().w(ui::rem(72.)).px(ui::rem(6.)).child(numeric::slider(
                &self.slider,
                "音量",
                palette,
            )))
            .child(self.readout(volume, palette, handle, cx))
    }

    pub fn menu<T: 'static>(
        &self,
        volume: Volume,
        menu: VolumeMenu,
        background_muted: bool,
        trigger: impl FnOnce(&'static str, &'static str, String) -> Button,
        handle: VolumeHandler<T>,
        cx: &Context<T>,
    ) -> (Button, Option<Div>) {
        self.slider.read(cx);
        let level = self.effective(volume).level;
        let icon = if level == 0 || background_muted {
            "sound-off"
        } else {
            "sound-high"
        };
        let other_window = background_muted && level > 0;
        let label = if other_window {
            format!("音量 {level}% · 其他窗口正在发声")
        } else {
            format!("音量 {level}%")
        };
        let trigger =
            trigger("player-volume-button", icon, label).on_scroll(scroll_listener(handle, cx));
        if !menu.open {
            return (trigger, None);
        }
        let muted = level == 0;
        let content = div()
            .flex()
            .flex_col()
            .gap_2()
            .font_features(ui::tabular_numbers())
            .child(
                div()
                    .flex()
                    .items_center()
                    .child("音量")
                    .child(div().flex_1())
                    .child(self.readout(volume, menu.palette, handle, cx)),
            )
            .when(other_window, |panel| {
                panel.child(ui::caption(menu.palette).text_xs().child("其他窗口正在发声"))
            })
            .child(
                div()
                    .px(ui::rem(6.))
                    .child(numeric::slider(&self.slider, "音量", menu.palette)),
            )
            .child(
                ui::chip("player-mute", if muted { "取消静音" } else { "静音" }, muted, menu.palette)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        handle(view, VolumeAction::ToggleMute, window, cx);
                    })),
            )
            .on_scroll(scroll_listener(handle, cx));
        (trigger, Some(content))
    }
}

fn scroll_listener<T: 'static>(
    handle: VolumeHandler<T>,
    cx: &Context<T>,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    const PIXELS_PER_STEP: f32 = 32.;

    cx.listener(move |view, event: &ScrollEvent, window, cx| {
        if event.source.is_trackpad() {
            window.prevent_default();
        }
        cx.stop_propagation();
        if matches!(event.source, ScrollSource::Touch | ScrollSource::TrackpadMomentum)
            || event.modifiers.modified()
            || event.touch_phase == TouchPhase::Cancelled
        {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Lines(delta) if delta.y.abs() > delta.x.abs() => delta.y.signum() * STEP,
            ScrollDelta::Pixels(delta) if delta.y.abs() > delta.x.abs() => {
                f32::from(delta.y) / PIXELS_PER_STEP * STEP
            }
            _ => return,
        };
        handle(view, VolumeAction::Step(delta), window, cx);
    })
}

#[cfg(all(test, debug_assertions))]
#[test]
fn typing_a_volume_unmutes_and_syncs_the_boosted_slider() {
    use gpui_kit::{Modifiers, TestAppContext, TestDispatcher, component::Root};

    struct Mixer {
        control: VolumeControl,
        volume: Volume,
        saved: Vec<u16>,
    }
    impl Mixer {
        fn handle(&mut self, action: VolumeAction, window: &mut Window, cx: &mut Context<Self>) {
            let change = self.control.apply(action, &mut self.volume, window, cx);
            self.saved.extend(change.committed);
            cx.notify();
        }
    }
    impl Render for Mixer {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.control.inline(self.volume, Self::handle, cx)
        }
    }

    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (root, cx) = app.add_window_view(|window, cx| {
        let mixer = cx.new(|cx| {
            let volume = Volume { limit: 200, ..Volume::default() };
            let mut control = VolumeControl::new(volume, window, cx, Mixer::handle);
            control.restore_mute(true, volume, window, cx);
            Mixer { control, volume, saved: Vec::new() }
        });
        Root::new(mixer, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let mixer = cx.read(|cx| root.read(cx).view().clone().downcast::<Mixer>().unwrap());
    for (input, level) in [("150", 150), ("999", 200), ("-20", 0)] {
        let at = cx.debug_bounds("volume-value").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.simulate_input(input);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.read(|cx| {
            let mixer = mixer.read(cx);
            assert!(!mixer.control.muted());
            assert_eq!(mixer.volume.level, level);
            assert_eq!(mixer.control.slider.read(cx).value().end(), mixer.volume.fraction());
        });
    }
    assert_eq!(cx.read(|cx| mixer.read(cx).saved.clone()), [150, 200, 0]);
}
