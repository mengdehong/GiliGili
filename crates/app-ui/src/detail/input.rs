use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, KeyDownEvent, KeyUpEvent, ScrollDelta, ScrollEvent, ScrollSource,
    Task, Window,
};

use crate::{shortcuts::{Shortcut, ShortcutBindings, release_key}, volume_control};

use super::{DetailView, Playback, Screenshot, fullscreen::HoldTrigger};

const X11_RELEASE_DELAY: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FullscreenMode {
    Native,
    InApp,
}

impl FullscreenMode {
    pub(crate) fn active(mode: Option<Self>, window: &Window) -> bool {
        mode == Some(Self::InApp) || window.is_fullscreen()
    }

    pub(crate) fn toggle(mode: &mut Option<Self>, target: Self, window: &Window) {
        if Self::active(*mode, window) {
            *mode = None;
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        } else {
            *mode = Some(target);
            if target == Self::Native {
                window.toggle_fullscreen();
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Backward,
    Forward,
}

#[derive(Default)]
pub(crate) struct PressedKeys {
    x11: HashMap<String, KeyPress>,
}

enum KeyPress {
    Down,
    Released(Instant),
}

impl PressedKeys {
    pub(crate) fn accept(
        &mut self,
        event: &KeyDownEvent,
        shortcut: Shortcut,
        cx: &App,
    ) -> bool {
        if matches!(
            shortcut,
            Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::SeekBackward | Shortcut::SeekForward
        ) {
            return true;
        }
        if cx.compositor_name() != "X11" {
            return !event.is_held;
        }
        let now = Instant::now();
        self.x11.retain(|_, press| match press {
            KeyPress::Down => true,
            KeyPress::Released(at) => now.duration_since(*at) < X11_RELEASE_DELAY,
        });
        self.x11
            .insert(release_key(&event.keystroke).to_owned(), KeyPress::Down)
            .is_none()
    }

    pub(crate) fn release(&mut self, event: &KeyUpEvent) -> bool {
        let Some(press) = self.x11.get_mut(release_key(&event.keystroke)) else {
            return false;
        };
        *press = KeyPress::Released(Instant::now());
        true
    }

    pub(crate) fn clear(&mut self) {
        self.x11.clear();
    }
}

pub(crate) enum ScrollAction {
    Volume(f32),
    Seek(f64),
}

impl ScrollAction {
    pub(crate) fn from_event(
        event: &ScrollEvent,
        wheel_volume: bool,
        size: [f32; 2],
    ) -> Option<Self> {
        if event.source != ScrollSource::Pointer || event.modifiers.modified() {
            return None;
        }
        match event.delta {
            ScrollDelta::Lines(delta) if delta.x.abs() > delta.y.abs() => {
                Some(Self::Seek(f64::from(-delta.x) * 0.75))
            }
            ScrollDelta::Lines(delta) if wheel_volume && delta.y != 0. => {
                Some(Self::Volume(delta.y.signum() * volume_control::STEP))
            }
            ScrollDelta::Pixels(delta) => {
                let [x, y] = [f32::from(delta.x), f32::from(delta.y)];
                if x.abs() > y.abs() && size[0] > 0. {
                    Some(Self::Seek(f64::from(-x / size[0]) * 90.))
                } else if y != 0. && size[1] > 0. {
                    Some(Self::Volume(y / size[1] * 200.))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) enum HeldKey {
    #[default]
    Released,
    Forward {
        key: String,
        release: Option<Task<()>>,
    },
}

impl DetailView {
    pub(super) fn on_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "tab"
            && self.is_player_fullscreen(window)
            && !self.fullscreen.visible
            && !self.controls_locked(window)
        {
            self.show_controls(window, cx);
            let shift = event.keystroke.modifiers.shift;
            window.on_next_frame(move |window, cx| {
                if shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            });
            cx.stop_propagation();
            return;
        }
        if !self.focus.is_focused(window) || self.player_window.in_pip() {
            return;
        }
        let Some(shortcut) = ShortcutBindings::resolve(&event.keystroke, cx) else {
            return;
        };
        if !self.pressed_keys.accept(event, shortcut, cx)
            || self.screenshot_key(shortcut, event, cx)
            || self.playback_key(shortcut, event, window, cx)
        {
            cx.stop_propagation();
        }
    }

    pub(super) fn playback_key(
        &mut self,
        shortcut: Shortcut,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let fullscreen = self.is_player_fullscreen(window);
        if self.controls_locked(window)
            && !matches!(
                shortcut,
                Shortcut::Lock | Shortcut::Fullscreen | Shortcut::InAppFullscreen | Shortcut::Screenshot
            )
        {
            return true;
        }
        if event.is_held && shortcut == Shortcut::SeekForward {
            return true;
        }
        match shortcut {
            Shortcut::PlayPause => self.toggle(window, cx),
            Shortcut::Fullscreen if !self.media.audio_only => {
                self.change_fullscreen(FullscreenMode::Native, window, cx)
            }
            Shortcut::InAppFullscreen if !self.media.audio_only => {
                self.change_fullscreen(FullscreenMode::InApp, window, cx)
            }
            Shortcut::Theater if self.theater_available(window) => self.toggle_theater(window, cx),
            Shortcut::VolumeUp => self.step_player_volume(volume_control::STEP, window, cx),
            Shortcut::VolumeDown => self.step_player_volume(-volume_control::STEP, window, cx),
            Shortcut::SeekBackward => self.seek(-self.settings.seek_seconds, cx),
            Shortcut::SeekForward
                if matches!(self.playback, Playback::Active { .. }) =>
            {
                match &mut self.held_key {
                    HeldKey::Released => {
                        self.held_key = HeldKey::Forward {
                            key: release_key(&event.keystroke).to_owned(),
                            release: None,
                        };
                        self.begin_speed_hold(HoldTrigger::Keyboard, window, cx);
                    }
                    HeldKey::Forward { release, .. } => {
                        release.take();
                    }
                }
            }
            Shortcut::RateDown => self.step_rate(Direction::Backward, cx),
            Shortcut::RateUp => self.step_rate(Direction::Forward, cx),
            Shortcut::RateNormal => self.set_shortcut_rate(100, cx),
            Shortcut::RateDouble => self.set_shortcut_rate(200, cx),
            Shortcut::Danmaku => self.toggle_danmaku(cx),
            Shortcut::Mute => self.toggle_player_mute(window, cx),
            Shortcut::Pip if !fullscreen => self.enter_pip(window, cx),
            Shortcut::Screenshot if fullscreen => self.take_screenshot(window, cx),
            Shortcut::Lock if fullscreen => self.toggle_control_lock(window, cx),
            Shortcut::SkipOrCompose if !self.media.audio_only => {
                if !self.skip_manual_segment() && self.cached.is_none() {
                    self.open_danmaku_composer(window, cx);
                    self.show_controls(window, cx);
                }
                cx.notify();
            }
            Shortcut::Coin => {
                let origin = self.shortcut_panel_origin(window);
                self.open_coins(origin, window, cx);
            }
            Shortcut::Favorite => {
                let origin = self.shortcut_panel_origin(window);
                self.favorite_video(origin, window, cx);
            }
            Shortcut::WatchLater => self.add_to_watch_later(window, cx),
            Shortcut::Follow => self.toggle_owner_follow(cx),
            Shortcut::PreviousEpisode => self.step_episode(Direction::Backward, window, cx),
            Shortcut::NextEpisode => self.step_episode(Direction::Forward, window, cx),
            Shortcut::TripleOrRefresh => self.triple_video(window, cx),
            _ => return false,
        }
        if fullscreen && self.is_player_fullscreen(window) {
            let hint = match shortcut {
                Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::Mute => {
                    Some(format!("音量 {}%", self.player_volume().level))
                }
                Shortcut::RateDown
                | Shortcut::RateUp
                | Shortcut::RateNormal
                | Shortcut::RateDouble => Some(format!(
                    "倍速 {}",
                    super::options::rate_label(self.video_options().rate)
                )),
                Shortcut::Danmaku => Some(if self.danmaku_toggle_label() == "关闭弹幕" {
                    "弹幕已开启".into()
                } else {
                    "弹幕已关闭".into()
                }),
                Shortcut::SeekBackward => Some(format!("后退 {} 秒", self.settings.seek_seconds)),
                Shortcut::SeekForward => Some(format!("快进 {} 秒", self.settings.seek_seconds)),
                _ => None,
            };
            if let Some(hint) = hint {
                self.player_hint(hint, window, cx);
            }
        }
        if fullscreen
            && matches!(
                shortcut,
                Shortcut::Coin
                    | Shortcut::Favorite
                    | Shortcut::WatchLater
                    | Shortcut::Follow
                    | Shortcut::TripleOrRefresh
            )
        {
            self.show_controls(window, cx);
        }
        true
    }

    pub(super) fn on_key_up(
        &mut self,
        event: &gpui_kit::KeyUpEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let released = self.pressed_keys.release(event);
        let HeldKey::Forward { key, release } = &mut self.held_key else {
            return released;
        };
        if key != release_key(&event.keystroke) {
            return released;
        }
        if cx.compositor_name() == "X11" {
            *release = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(X11_RELEASE_DELAY).await;
                let _ = view.update(cx, |view, cx| view.finish_forward_press(cx));
            }));
        } else {
            self.finish_forward_press(cx);
        }
        true
    }

    fn finish_forward_press(&mut self, cx: &mut Context<Self>) {
        self.held_key = HeldKey::Released;
        if !self.release_speed_hold_from(HoldTrigger::Keyboard, cx) {
            self.seek(self.settings.seek_seconds, cx);
        }
    }

    pub(super) fn player_focus_lost(&mut self, cx: &mut Context<Self>) {
        if !self.player_window.in_pip() {
            self.pressed_keys.clear();
        }
        self.cancel_player_input(cx);
    }

    pub(super) fn cancel_player_input(&mut self, cx: &mut Context<Self>) {
        self.held_key = HeldKey::Released;
        self.release_speed_hold(cx);
    }

    pub(super) fn player_scroll(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.controls_locked(window) || !matches!(self.playback, Playback::Active { .. }) {
            return false;
        }
        match ScrollAction::from_event(event, self.media_prefs.wheel_volume, size) {
            Some(ScrollAction::Volume(delta)) if !self.is_theater(window) => {
                self.step_player_volume(delta, window, cx);
            }
            Some(ScrollAction::Seek(seconds)) if !self.interaction_waiting() => {
                self.seek_relative(seconds, cx);
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn dismiss_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(self.screenshot, Screenshot::Preview(_)) {
            self.clear_screenshot(cx);
        } else if self.danmaku_panel_open() {
            self.close_danmaku_panel();
        } else if self.segment_panel_open() {
            self.close_segment_panel();
        } else if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
            self.show_controls(window, cx);
            return true;
        } else if self.download_panel.is_some() {
            self.download_panel.take();
        } else if self.settings_open {
            self.settings_open = false;
        } else if self.info_open {
            self.info_open = false;
        } else if self.seek_input.open {
            self.seek_input.open = false;
        } else if !self.close_cast_panel() {
            if !self.is_player_fullscreen(window) {
                return self.comments.as_ref().is_some_and(|comments| {
                    comments.update(cx, |comments, cx| comments.dismiss_panel(window, cx))
                });
            }
            self.toggle_fullscreen(window, cx);
            return true;
        }
        window.focus(&self.focus, cx);
        self.show_controls(window, cx);
        cx.notify();
        true
    }
}
