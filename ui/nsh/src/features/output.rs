//! Session controls. Retain the explicit mute independently of gain. A
//! vertical swipe must never change system media volume or clear user mute.
use super::*;
use media_core::playback::{ScrollAction, Volume, VolumeChange, VolumeSteps};
use std::time::Duration;

pub(super) fn wheel_action(event: &WheelEvent, size: [f32; 2]) -> Option<ScrollAction> {
    if event.modifiers != Default::default() {
        return None;
    }
    // NSH's positive vertical axis moves the viewport down.
    let (x, y) = event.delta.xy();
    if event.delta.precise() {
        ScrollAction::points(x, -y, size)
    } else {
        ScrollAction::lines(x, -y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Volume,
    Brightness,
}

#[derive(Clone, Copy)]
pub(super) struct Levels {
    pub muted: Signal<bool>,
    pub volume: Signal<Volume>,
    steps: Stored<VolumeSteps>,
    pub light: Signal<Option<u8>>,
    shown: Signal<Option<Channel>>,
    hide: Task,
}

impl Levels {
    pub fn new(muted: bool, volume: Option<Volume>, light: Option<u8>) -> Self {
        Self {
            muted: signal(muted),
            volume: signal(volume.unwrap_or_else(|| Volume {
                balance: false,
                ..Volume::default()
            })),
            steps: stored(VolumeSteps::default()),
            light: signal(light),
            shown: signal(None),
            hide: Task::new(),
        }
    }

    pub fn silent(self) -> bool {
        self.volume.get().effective(self.muted.get()).level == 0
    }

    /// Returns a native mute command only when the explicit mute changed.
    pub fn toggle(self) -> Option<bool> {
        let mute = !untracked(|| self.silent());
        if self.volume.get_untracked().level == 0 {
            // The speaker button must restore audible gain after dragging to zero.
            self.set_level(25);
        }
        if self.muted.get_untracked() == mute {
            return None;
        }
        self.muted.set(mute);
        Some(mute)
    }

    fn change(self, level: u16) -> bool {
        let mut volume = self.volume.get_untracked();
        let previous = volume.level;
        let change = VolumeChange::between(previous, volume.set_fraction(f32::from(level) / 100.));
        if change.level.is_some() {
            self.volume.set(volume);
        }
        change.mute_changed && !self.muted.get_untracked()
    }

    /// Whether the effective mute changed (may affect automatic captions).
    pub fn set_level(self, level: u16) -> bool {
        self.steps.replace(VolumeSteps::default());
        self.change(level)
    }

    pub fn adjust(self, delta: f32) -> bool {
        let mut steps = self.steps.get();
        let next = steps.step(self.volume.get_untracked(), delta);
        self.steps.replace(steps);
        let changed = self.change(next);
        self.flash_volume();
        changed
    }

    pub fn flash_volume(self) {
        self.shown.set(Some(Channel::Volume));
        self.finish();
    }

    pub fn choices(self) -> Vec<u16> {
        let current = self.volume.get_untracked().level;
        (0..=100)
            .rev()
            .filter(|v| *v == current || v % 10 == 0)
            .collect()
    }

    pub fn label(level: u16) -> String {
        match level {
            0 => "0%  ·  无声".into(),
            100 => "100%  ·  原始音量".into(),
            _ => format!("{level}%"),
        }
    }

    pub fn dragging(self, channel: Channel) -> bool {
        self.shown.get_untracked() == Some(channel)
    }

    pub fn preview(self, channel: Channel) {
        self.hide.cancel();
        self.shown.set(Some(channel));
    }

    pub fn clear(self) {
        self.hide.cancel();
        self.shown.set(None);
    }

    pub fn finish(self) {
        self.hide.start(async move {
            timer(Duration::from_millis(800)).await;
            self.shown.set(None);
        });
    }

    fn value(self, channel: Channel) -> u16 {
        match channel {
            Channel::Volume => self.volume.get().level,
            Channel::Brightness => self.light.get().map_or(0, u16::from),
        }
    }

    pub fn indicator(self) -> Option<View> {
        let channel = self.shown.get()?;
        let title = move || {
            let name = match channel {
                Channel::Volume if self.muted.get() => "播放器音量 · 静音",
                Channel::Volume => "播放器音量",
                Channel::Brightness => "窗口亮度",
            };
            format!("{name}   {}%", self.value(channel))
        };
        Some(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .child(
                    view()
                        .test_id("player-level")
                        .w(px(224.))
                        .max_w(relative(0.9))
                        .rounded(px(tokens::radius::LG))
                        .gap(px(tokens::space::SM + 2.))
                        .p(px(tokens::space::LG))
                        .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::TV_DRAWER_ALPHA))
                        .border_1()
                        .border_color(tokens::hairline())
                        .child(label(title, 16., tokens::player::INK))
                        .child(
                            view()
                                .h(px(4.))
                                .w_full()
                                .rounded_full()
                                .bg(rgb(tokens::player::TRACK))
                                .child(
                                    view()
                                        .h_full()
                                        .rounded_full()
                                        .bg(rgb(tokens::ACCENT))
                                        .w(move || relative(f32::from(self.value(channel)) / 100.)),
                                ),
                        ),
                ),
        )
    }
}
