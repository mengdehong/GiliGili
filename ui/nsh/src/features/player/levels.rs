//! Vertical gestures, volume controls and caption policy of a video.
use super::*;
use crate::features::output::{self, Channel, LevelDrag, Levels, level_zone};

#[derive(Clone, Copy)]
pub(super) struct Drag(LevelDrag);

impl Drag {
    fn new(channel: Channel, initial: u16, previous_light: Option<u8>, height: f32) -> Self {
        Self(LevelDrag::new(channel, initial, previous_light, height))
    }

    fn step(&mut self, dy: f32) -> (u16, bool) {
        self.0.step(dy)
    }

    pub(super) fn finish(self, player: Player) {
        if player.levels.finish_drag(self.0, player.video) {
            player.mute_changed();
        }
    }

    pub fn cancel(self, player: Player) {
        match self.0.channel() {
            Channel::Volume => player.preview_level(self.0.initial()),
            Channel::Brightness => player.levels.light.set(self.0.previous_light()),
        }
        player.levels.clear();
    }

    pub fn update(&mut self, player: Player, dy: f32) {
        let levels = player.levels;
        let (next, hit_edge) = self.step(dy);
        if !levels.dragging(self.0.channel()) {
            player.shell.keys.set(false);
            player.tool.set(None);
            player.clear_hint.cancel();
            player.hint.set(None);
        }
        if hit_edge {
            crate::kit::trigger_haptic(player.shell.policy_untracked(), Haptic::Selection);
        }
        match self.0.channel() {
            Channel::Volume => player.preview_level(next),
            Channel::Brightness => {
                levels.light.set(if next == self.0.initial() {
                    self.0.previous_light()
                } else {
                    Some(next as u8)
                });
            }
        }
        if self.0.channel() == Channel::Brightness && levels.light.get_untracked().is_none() {
            levels.clear();
        } else {
            levels.preview(self.0.channel());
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
        let (channel, initial) = match level_zone(fraction)? {
            Channel::Volume => (Channel::Volume, self.levels.volume.get_untracked().level),
            Channel::Brightness if !self.audio_only() => {
                let value = previous_light
                    .or_else(|| self.with_native_untracked(|s| s.and_then(|s| s.system_light)))?;
                (Channel::Brightness, u16::from(value.clamp(5, 100)))
            }
            Channel::Brightness => return None,
        };
        Some(Drag::new(channel, initial, previous_light, height))
    }

    pub(super) fn silent(self) -> bool {
        self.levels.silent()
    }

    pub(super) fn silent_untracked(self) -> bool {
        untracked(|| self.silent())
    }

    pub(super) fn wheel(self, event: &WheelEvent, height: f32) {
        use media_core::playback::ScrollAction;
        if !self.shell.supports_playback_wheel()
            || self.scrub.get_untracked().is_some()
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
                if self.levels.adjust(delta, self.video) {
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

    pub(super) fn preview_level(self, level: u16) {
        if self.levels.preview_level(level) {
            self.mute_changed();
        }
    }

    pub(super) fn set_level(self, level: u16) {
        if self.levels.set_level(level, self.video) {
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
                self.levels.flush_volume();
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
        let sample = |channel, dy| Drag::new(channel, 70, None, 300.).step(dy).0;
        assert_eq!(sample(Channel::Volume, -12.), 70);
        assert_eq!(sample(Channel::Volume, -34.4), 80);
        assert_eq!(sample(Channel::Volume, 34.4), 60);
        assert_eq!(sample(Channel::Volume, -300.), 100);
        assert_eq!(sample(Channel::Volume, 300.), 0);
        assert_eq!(sample(Channel::Volume, 0.), 70);
        assert_eq!(sample(Channel::Brightness, 300.), 5);
    }

    #[test]
    fn level_reversal_reanchors_immediately_and_fires_boundary_once() {
        let mut drag = Drag::new(Channel::Volume, 80, None, 250.);
        assert_eq!(drag.step(-31.), (90, false));
        assert_eq!(drag.step(-48.), (100, true));
        assert_eq!(drag.step(-150.), (100, false));
        assert_eq!(drag.step(-133.), (90, false));
        assert_eq!(drag.step(50.), (0, true));
        assert_eq!(drag.step(140.), (0, false));
        assert_eq!(drag.step(123.), (10, false));
    }

    #[test]
    fn level_zone_keeps_middle_third_as_deadzone() {
        assert_eq!(level_zone(0.25), Some(Channel::Brightness));
        assert_eq!(level_zone(0.35), None);
        assert_eq!(level_zone(0.5), None);
        assert_eq!(level_zone(0.65), None);
        assert_eq!(level_zone(0.75), Some(Channel::Volume));
    }
}
