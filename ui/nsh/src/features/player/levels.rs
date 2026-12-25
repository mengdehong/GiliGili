//! Vertical gestures, volume controls and caption policy of a video.
use super::*;
use crate::features::output::{self, Channel, Levels};

#[derive(Clone, Copy)]
pub(super) struct Drag {
    channel: Channel,
    initial: u16,
    previous_light: Option<u8>,
    height: f32,
}

impl Drag {
    fn percent(self, dy: f32) -> u16 {
        // Subtract gesture slop so locking a direction doesn't move the level.
        let travel = (dy.abs() - 14.).max(0.) * dy.signum();
        let span = (self.height * 0.8).max(160.);
        let floor = if self.channel == Channel::Brightness {
            5.
        } else {
            0.
        };
        (f32::from(self.initial) - 100. * travel / span)
            .round()
            .clamp(floor, 100.) as u16
    }

    pub fn cancel(self, player: Player) {
        match self.channel {
            Channel::Volume => player.set_level(self.initial),
            Channel::Brightness => player.levels.light.set(self.previous_light),
        }
        player.levels.clear();
    }

    pub fn update(self, player: Player, dy: f32) {
        let levels = player.levels;
        let next = self.percent(dy);
        if !levels.dragging(self.channel) {
            player.shell.keys.set(false);
            player.tool.set(None);
            player.clear_hint.cancel();
            player.hint.set(None);
        }
        match self.channel {
            Channel::Volume => player.set_level(next),
            Channel::Brightness => {
                levels.light.set(if next == self.initial {
                    self.previous_light
                } else {
                    Some(next as u8)
                });
            }
        }
        // When dragging back to the system level the override is removed.
        if self.channel == Channel::Brightness && levels.light.get_untracked().is_none() {
            levels.clear();
        } else {
            levels.preview(self.channel);
        }
    }
}

impl Player {
    pub(super) fn start_level(self, fraction: f32, height: f32) -> Option<Drag> {
        if !self.shell.policy_untracked().touch_gestures_enabled()
            || self.shell.in_pip.get_untracked()
            || self.has_error_untracked()
        {
            return None;
        }
        let previous_light = self.levels.light.get_untracked();
        let (channel, initial) = if fraction >= 0.55 {
            (Channel::Volume, self.levels.volume.get_untracked().level)
        } else if fraction <= 0.45 && !self.audio_only() {
            let value = previous_light
                .or_else(|| self.with_native_untracked(|s| s.and_then(|s| s.system_light)))?;
            (Channel::Brightness, u16::from(value.clamp(5, 100)))
        } else {
            return None;
        };
        Some(Drag {
            channel,
            initial,
            previous_light,
            height,
        })
    }

    pub(super) fn silent(self) -> bool {
        self.levels.silent()
    }

    pub(super) fn silent_untracked(self) -> bool {
        untracked(|| self.silent())
    }

    pub(super) fn wheel(self, event: &WheelEvent, height: f32) {
        use media_core::playback::ScrollAction;
        if self.scrub.get_untracked().is_some()
            || self.downloading.get_untracked()
            || self.selecting()
            || self.shell.in_pip.get_untracked()
            || !self.with_native_untracked(|s| {
                s.is_some_and(|s| s.foreground && s.output_ready() && !s.is_released())
            })
        {
            return;
        }
        match output::wheel_action(event, [self.width.get_untracked(), height]) {
            Some(ScrollAction::Volume(delta)) => {
                self.shell.keys.set(false);
                self.tool.set(None);
                self.clear_hint.cancel();
                self.hint.set(None);
                self.end_sample();
                if self.levels.adjust(delta) {
                    self.mute_changed();
                }
            }
            Some(ScrollAction::Seek(seconds)) => {
                self.levels.clear();
                let ms = (seconds * 1000.).round() as i64;
                if ms != 0 {
                    self.seek(ms);
                }
            }
            None => {}
        }
    }

    pub(super) fn set_level(self, level: u16) {
        if self.levels.set_level(level) {
            self.mute_changed();
        }
    }

    pub(super) fn toggle_mute(self) {
        if let Some(mute) = self.levels.toggle() {
            self.command("mute", Value::Bool(mute));
        } else {
            self.reveal();
        }
        self.mute_changed();
        self.message(if self.silent_untracked() {
            "已静音"
        } else {
            "声音已开启"
        });
    }

    fn sound_steps(self) -> Vec<SoundStep> {
        let reset =
            self.levels.light.get_untracked().is_some() && !self.audio_only() && !self.shell.tv;
        build_sound_steps(reset, self.levels.choices())
    }

    pub(super) fn sound_labels(self) -> Vec<String> {
        self.sound_steps()
            .into_iter()
            .map(sound_step_label)
            .collect()
    }

    pub(super) fn sound_index(self) -> usize {
        self.sound_steps()
            .iter()
            .position(|step| *step == SoundStep::Level(self.levels.volume.get_untracked().level))
            .unwrap_or(0)
    }

    pub(super) fn choose_level(self, index: usize) {
        match self.sound_steps().get(index).copied() {
            Some(SoundStep::ToggleMute) => self.toggle_mute(),
            Some(SoundStep::Level(level)) => {
                self.set_level(level);
                let suffix = if self.levels.muted.get_untracked() {
                    " · 已静音"
                } else {
                    ""
                };
                self.message(format!("播放器音量   {level}%{suffix}"));
            }
            Some(SoundStep::ResetBrightness) => {
                self.levels.light.set(None);
                self.message("亮度已恢复跟随系统");
            }
            None => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SoundStep {
    ToggleMute,
    ResetBrightness,
    Level(u16),
}

fn build_sound_steps(
    show_brightness_reset: bool,
    choices: impl IntoIterator<Item = u16>,
) -> Vec<SoundStep> {
    std::iter::once(SoundStep::ToggleMute)
        .chain(show_brightness_reset.then_some(SoundStep::ResetBrightness))
        .chain(choices.into_iter().map(SoundStep::Level))
        .collect()
}

fn sound_step_label(step: SoundStep) -> String {
    match step {
        SoundStep::ToggleMute => "静音".into(),
        SoundStep::ResetBrightness => "亮度恢复跟随系统".into(),
        SoundStep::Level(level) => Levels::label(level),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_menu_places_explicit_mute_toggle_first() {
        let steps = build_sound_steps(false, [100, 90, 0]);
        assert_eq!(steps[0], SoundStep::ToggleMute);
        assert_eq!(sound_step_label(steps[0]), "静音");
        assert_eq!(steps[1], SoundStep::Level(100));
        assert_eq!(sound_step_label(steps[1]), "100%  ·  原始音量");

        let with_reset = build_sound_steps(true, [100]);
        assert_eq!(
            with_reset,
            vec![
                SoundStep::ToggleMute,
                SoundStep::ResetBrightness,
                SoundStep::Level(100)
            ]
        );
        assert_eq!(sound_step_label(with_reset[1]), "亮度恢复跟随系统");
    }

    #[test]
    fn level_is_relative_to_initial_position_not_event_frequency() {
        let drag = Drag {
            channel: Channel::Volume,
            initial: 70,
            previous_light: None,
            height: 500.,
        };
        assert_eq!(drag.percent(-12.), 70);
        assert_eq!(drag.percent(-54.), 80);
        assert_eq!(drag.percent(54.), 60);
        assert_eq!(drag.percent(-550.), 100);
        assert_eq!(drag.percent(560.), 0);
        assert_eq!(drag.percent(0.), 70);
        let light = Drag {
            channel: Channel::Brightness,
            ..drag
        };
        assert_eq!(light.percent(560.), 5);
    }
}
