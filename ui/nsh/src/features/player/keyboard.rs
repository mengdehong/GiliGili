//! Interpret host-normalized chords only after the active panel has had the
//! opportunity to retain focus. No changing clips behind an open menu.
use super::*;
use media_core::playback::{Direction, NORMAL_RATE, step_rate};
use ui_model::shortcuts::{self, Shortcut};

impl Player {
    pub(in crate::features) fn handle_shortcut(
        self,
        key: &str,
        blocked: impl FnOnce() -> bool,
        page: impl FnOnce(Shortcut) -> bool,
    ) {
        if !self.shell.supports_shortcuts() {
            return;
        }
        let action = nsh_client::preferences::keyboard::resolve(key);
        if self.surface.get_untracked() == PlayerSurface::Statistics
            && action == Some(Shortcut::Stats)
        {
            self.hide_statistics();
            return;
        }
        if untracked(|| {
            lifecycle() == Lifecycle::Background
                || self.shell.in_pip.get()
                || blocked()
                || self.downloading.get()
                || self.selecting()
                || self.story.restoring()
        }) {
            return;
        }
        if self.is_locked_untracked() && !action.is_some_and(Shortcut::allowed_while_locked) {
            self.lock.reveal();
            return;
        }
        if let Some(fraction) = shortcuts::seek_fraction(key) {
            let duration = self.with_native_untracked(|s| {
                s.and_then(|s| s.output_ready().then_some(s.duration_ms))
            });
            if let Some(duration) = duration.filter(|&value| value > 0) {
                let target = (duration as f64 * fraction).round() as u64;
                self.command("seek", json!(target));
                self.show_sample(target, true);
            }
            return;
        }
        if action == Some(Shortcut::Search) {
            if !page(Shortcut::Search) && !self.audio_only() {
                self.find_caption();
            }
            return;
        }
        if let Some(action) = action {
            self.shell.keys.set(true);
            if !page(action) {
                self.shortcut(action);
            }
        }
    }

    fn shortcut(self, action: Shortcut) {
        let video = !self.audio_only();
        self.cancel_hold();
        match action {
            Shortcut::Fullscreen => self.toggle_fullscreen(),
            Shortcut::Lock if self.is_fullscreen_untracked() && video => self.activate(Tool::Lock),
            Shortcut::Pip if self.shell.caps.pip && video => self.activate(Tool::Picture),
            Shortcut::Mute => self.activate(Tool::Sound),
            Shortcut::Stats => self.activate(Tool::Statistics),
            Shortcut::Rotate if video => self.rotate_picture(false),
            Shortcut::Repeat => self.toggle_repeat(),
            Shortcut::CopyTimeLink if self.shell.caps.clipboard => self.copy_position(),
            Shortcut::Quality if self.offline.is_none() => self.activate(Tool::Video),
            Shortcut::AudioOnly if self.shell.caps.online_audio && self.offline.is_none() => {
                self.toggle_audio()
            }
            Shortcut::Danmaku if video => self.activate(Tool::Danmaku),
            Shortcut::Captions if video => self.toggle_captions(),
            Shortcut::SkipSegment => {
                self.skip_credits();
            }
            Shortcut::NextEpisode if self.can_step(true) => self.step(Move::Next),
            Shortcut::PreviousEpisode if self.can_step(false) => self.step(Move::Previous),
            Shortcut::RateNormal => self.apply_rate(NORMAL_RATE),
            Shortcut::RateDown | Shortcut::RateUp => {
                let current = (100. * self.speed.get_untracked()).round() as u16;
                let direction = if action == Shortcut::RateDown {
                    Direction::Backward
                } else {
                    Direction::Forward
                };
                if let Some(rate) = self
                    .rates
                    .with(|rates| step_rate(rates, current, direction))
                {
                    self.apply_rate(rate);
                }
            }
            _ => {}
        }
    }

    pub(super) fn apply_rate(self, rate: u16) {
        let formatted = nsh_client::preferences::format_rate(rate);
        let rate = f64::from(rate) / 100.;
        self.speed.set(rate);
        self.command("rate", json!(rate));
        if self.active_menu_untracked() != Some(Menu::Speed)
            || self.shell.tv && self.popover_tool(Menu::Speed).is_none()
        {
            self.message(format!("播放速度 · {formatted}"));
        }
    }
}
