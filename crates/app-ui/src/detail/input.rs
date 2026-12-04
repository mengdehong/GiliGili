use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    Along, App, Axis, Context, KeyDownEvent, KeyUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, Task, TouchPhase, Window, px,
};
use media_core::playback::NORMAL_RATE;

use crate::{
    shortcuts::{Shortcut, ShortcutBindings, release_key},
    ui::player::volume::{STEP, VolumeAction},
};

use super::{DetailView, Playback, Screenshot, fullscreen::HoldTrigger, timestamp};

const X11_RELEASE_DELAY: Duration = Duration::from_millis(20);
const POINTER_SCROLL_IDLE: Duration = Duration::from_millis(250);
const SCROLL_AXIS_THRESHOLD: Pixels = px(8.);
const SCROLL_AXIS_DOMINANCE: f32 = 1.5;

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

#[derive(Clone, Copy, PartialEq, Eq)]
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
    pub(crate) fn accept(&mut self, event: &KeyDownEvent, shortcut: Shortcut, cx: &App) -> bool {
        if matches!(
            shortcut,
            Shortcut::VolumeUp
                | Shortcut::VolumeDown
                | Shortcut::SeekBackward
                | Shortcut::SeekForward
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
        if event.source == ScrollSource::Touch || event.modifiers.modified() {
            return None;
        }
        match event.delta {
            ScrollDelta::Lines(delta) if delta.x.abs() > delta.y.abs() => {
                Some(Self::Seek(f64::from(delta.x) * 0.75))
            }
            ScrollDelta::Lines(delta) if wheel_volume && delta.y != 0. => {
                Some(Self::Volume(delta.y.signum() * STEP))
            }
            ScrollDelta::Pixels(delta) => {
                let [x, y] = [f32::from(delta.x), f32::from(delta.y)];
                if x.abs() > y.abs() && size[0] > 0. {
                    Some(Self::Seek(f64::from(x / size[0]) * 90.))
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

pub(super) struct SeekJump {
    pub(super) from: f64,
    pub(super) to: f64,
}

#[derive(Clone, Copy)]
enum ScrollInput {
    Wheel(ScrollSource, Instant),
    PrecisePointer(Instant),
    Trackpad,
    Momentum,
}

impl ScrollInput {
    fn continues(self, next: Self, phase: TouchPhase) -> bool {
        match (self, next) {
            (Self::Trackpad | Self::Momentum, Self::Momentum) => true,
            (Self::Trackpad, Self::Trackpad) => phase != TouchPhase::Started,
            (Self::PrecisePointer(last), Self::PrecisePointer(now)) => {
                now.duration_since(last) < POINTER_SCROLL_IDLE
            }
            (Self::Wheel(source, last), Self::Wheel(next, now)) => {
                source == next
                    && phase != TouchPhase::Started
                    && now.duration_since(last) < POINTER_SCROLL_IDLE
            }
            _ => false,
        }
    }
}

enum ScrollMotion {
    Undecided(Point<Pixels>),
    Locked(Axis),
}

impl Default for ScrollMotion {
    fn default() -> Self {
        Self::Undecided(Point::default())
    }
}

impl ScrollMotion {
    fn project(&mut self, delta: Point<Pixels>, momentum: bool) -> Option<Point<Pixels>> {
        let (axis, movement) = match self {
            Self::Locked(axis) => (*axis, delta),
            Self::Undecided(_) if momentum => return None,
            Self::Undecided(accumulated) => {
                *accumulated += delta;
                let x = accumulated.x.abs();
                let y = accumulated.y.abs();
                let axis = if x >= SCROLL_AXIS_THRESHOLD && x >= y * SCROLL_AXIS_DOMINANCE {
                    Axis::Horizontal
                } else if y >= SCROLL_AXIS_THRESHOLD && y >= x * SCROLL_AXIS_DOMINANCE {
                    Axis::Vertical
                } else {
                    return None;
                };
                let movement = *accumulated;
                *self = Self::Locked(axis);
                (axis, movement)
            }
        };
        Some(movement.apply_along(axis.invert(), |_| Pixels::ZERO))
    }
}

enum ScrollDispatch {
    Pass,
    Consume,
    Action(ScrollAction),
}

#[derive(Default)]
pub(super) struct PlaybackScroll {
    input: Option<ScrollInput>,
    motion: ScrollMotion,
    pub(super) seek_origin: Option<f64>,
}

impl PlaybackScroll {
    fn update(
        &mut self,
        event: &ScrollEvent,
        now: Instant,
        wheel_volume: bool,
        size: [f32; 2],
    ) -> ScrollDispatch {
        let input = match (event.source, event.touch_phase, event.delta) {
            (ScrollSource::Touch, _, _) | (_, TouchPhase::Cancelled, _) => {
                *self = Self::default();
                return ScrollDispatch::Pass;
            }
            (source, _, ScrollDelta::Lines(_)) => ScrollInput::Wheel(source, now),
            (ScrollSource::Pointer, _, _) => ScrollInput::PrecisePointer(now),
            (ScrollSource::Trackpad, _, _) => ScrollInput::Trackpad,
            (ScrollSource::TrackpadMomentum, _, _) => ScrollInput::Momentum,
        };
        if !self
            .input
            .is_some_and(|previous| previous.continues(input, event.touch_phase))
        {
            self.motion = ScrollMotion::default();
            self.seek_origin = None;
        }
        self.input = Some(input);
        if event.modifiers.modified() {
            return ScrollDispatch::Pass;
        }
        let ScrollDelta::Pixels(delta) = event.delta else {
            return ScrollAction::from_event(event, wheel_volume, size)
                .map_or(ScrollDispatch::Pass, ScrollDispatch::Action);
        };
        let Some(delta) = self
            .motion
            .project(delta, matches!(input, ScrollInput::Momentum))
        else {
            return ScrollDispatch::Consume;
        };
        let projected = ScrollEvent {
            delta: ScrollDelta::Pixels(delta),
            ..event.clone()
        };
        ScrollAction::from_event(&projected, wheel_volume, size)
            .map_or(ScrollDispatch::Consume, ScrollDispatch::Action)
    }

    fn seek_hint(&mut self, origin: f64, position: f64) -> String {
        self.seek_origin = Some(origin);
        let target = timestamp(position);
        let delta = position - origin;
        if delta == 0. {
            return format!("定位至 {target}");
        }
        let direction = if delta > 0. { "快进" } else { "快退" };
        let magnitude = delta.abs();
        if magnitude < 1. {
            format!("{direction} <1 秒至 {target}")
        } else {
            format!("{direction} {} 秒至 {target}", magnitude.round() as u64)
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
            || self.screenshot_key(shortcut, event, window, cx)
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
                Shortcut::Lock
                    | Shortcut::Fullscreen
                    | Shortcut::InAppFullscreen
                    | Shortcut::Screenshot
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
            Shortcut::VolumeUp => self.on_volume_action(VolumeAction::Step(STEP), window, cx),
            Shortcut::VolumeDown => self.on_volume_action(VolumeAction::Step(-STEP), window, cx),
            Shortcut::SeekBackward => self.seek(-self.settings.seek_seconds, cx),
            Shortcut::SeekForward if matches!(self.playback, Playback::Active { .. }) => {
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
            Shortcut::RateNormal => self.set_shortcut_rate(NORMAL_RATE, cx),
            Shortcut::RateDouble => self.set_shortcut_rate(200, cx),
            Shortcut::Danmaku => self.toggle_danmaku(cx),
            Shortcut::Mute => self.on_volume_action(VolumeAction::ToggleMute, window, cx),
            Shortcut::Pip if !fullscreen => self.enter_pip(window, cx),
            Shortcut::Screenshot if !self.media.audio_only => self.take_screenshot(window, cx),
            Shortcut::Rotate if !self.media.audio_only => self.rotate_clockwise(cx),
            Shortcut::Repeat => self.toggle_repeat(cx),
            Shortcut::Stats if matches!(self.playback, Playback::Active { .. }) => {
                if self.control_panel == Some(super::chrome::ControlPanel::Info) {
                    self.close_control_panel();
                    cx.notify();
                } else {
                    self.open_control_panel(super::chrome::ControlPanel::Info, window, cx);
                }
            }
            Shortcut::CopyTimeLink => {
                if !self.copy_time_link(window, cx) {
                    return false;
                }
            }
            Shortcut::Lock if fullscreen => self.toggle_control_lock(window, cx),
            Shortcut::SkipOrCompose if !self.media.audio_only => {
                if !self.skip_manual_segment() && self.cached.is_none() {
                    self.focus_danmaku_input(window, cx);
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
            Shortcut::Follow => self.toggle_owner_follow(window, cx),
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
        self.pending_stage_click.take();
        self.playback_scroll = PlaybackScroll::default();
        self.release_speed_hold(cx);
        self.cancel_triple_hold(cx);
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
        match self.playback_scroll.update(
            event,
            Instant::now(),
            self.media_prefs.wheel_volume,
            size,
        ) {
            ScrollDispatch::Action(ScrollAction::Volume(delta)) if !self.is_theater(window) => {
                self.playback_scroll.seek_origin = None;
                self.on_volume_action(VolumeAction::Step(delta), window, cx);
                if !self.player_window.in_pip() {
                    self.player_hint(format!("音量 {}%", self.player_volume().level), window, cx);
                }
            }
            ScrollDispatch::Action(ScrollAction::Seek(seconds)) if !self.interaction_waiting() => {
                let previous = self.playback_scroll.seek_origin.take();
                if let Some(jump) = self.seek_relative(seconds, cx) {
                    self.sync_progress_slider(window, cx);
                    if !self.player_window.in_pip() {
                        let hint = self
                            .playback_scroll
                            .seek_hint(previous.unwrap_or(jump.from), jump.to);
                        self.player_hint(hint, window, cx);
                    }
                }
            }
            ScrollDispatch::Consume => return true,
            _ => return false,
        }
        true
    }

    pub(crate) fn dismiss_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(self.screenshot, Screenshot::Preview(_)) {
            self.clear_screenshot(cx);
        } else if self.control_panel.is_some() {
            self.close_control_panel();
        } else if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
            self.show_controls(window, cx);
            return true;
        } else if self.download_panel.is_some() {
            self.download_panel.take();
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

#[cfg(test)]
mod tests {
    use gpui_kit::point;

    use super::*;

    fn precise_scroll(
        source: ScrollSource,
        touch_phase: TouchPhase,
        x: f32,
        y: f32,
    ) -> ScrollEvent {
        ScrollEvent {
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            source,
            touch_phase,
            ..Default::default()
        }
    }

    #[test]
    fn trackpad_swipe_keeps_seeking_when_vertical_noise_overtakes_horizontal_motion() {
        let mut scroll = PlaybackScroll::default();
        let now = Instant::now();
        let actions: Vec<_> = [(1., 2.), (12., 1.), (3., 14.), (0., -15.)]
            .into_iter()
            .filter_map(|(x, y)| {
                let event = precise_scroll(ScrollSource::Trackpad, TouchPhase::Moved, x, y);
                match scroll.update(&event, now, true, [400., 200.]) {
                    ScrollDispatch::Action(ScrollAction::Seek(seconds)) => Some(seconds),
                    ScrollDispatch::Action(ScrollAction::Volume(_)) => panic!("volume changed"),
                    ScrollDispatch::Consume => None,
                    ScrollDispatch::Pass => panic!("the player passed the scroll to the page"),
                }
            })
            .collect();
        assert_eq!(
            actions,
            [
                f64::from(13_f32 / 400.) * 90.,
                f64::from(3_f32 / 400.) * 90.
            ]
        );
    }

    #[test]
    fn vertical_trackpad_swipe_ignores_initial_horizontal_noise_and_allows_reversal() {
        let now = Instant::now();
        let mut scroll = PlaybackScroll::default();
        let mut dispatch = |x, y| {
            let event = precise_scroll(ScrollSource::Trackpad, TouchPhase::Moved, x, y);
            scroll.update(&event, now, false, [400., 200.])
        };
        assert!(matches!(dispatch(7., 0.), ScrollDispatch::Consume));
        assert!(matches!(dispatch(3., -9.), ScrollDispatch::Consume));
        assert!(matches!(
            dispatch(-4., -1.),
            ScrollDispatch::Action(ScrollAction::Volume(-10.))
        ));
        assert!(matches!(
            dispatch(20., 5.),
            ScrollDispatch::Action(ScrollAction::Volume(5.))
        ));
    }

    #[test]
    fn horizontal_trackpad_scroll_seeks_in_the_direction_of_the_delta() {
        for x in [-40., 40.] {
            let event = ScrollEvent {
                delta: ScrollDelta::Pixels(point(px(x), px(5.))),
                source: ScrollSource::Trackpad,
                ..Default::default()
            };
            assert!(matches!(
                ScrollAction::from_event(&event, true, [400., 200.]),
                Some(ScrollAction::Seek(seconds)) if seconds.signum() == f64::from(x).signum()
            ));
        }
    }

    #[test]
    fn vertical_trackpad_scroll_changes_volume_even_when_wheel_volume_is_disabled() {
        let event = ScrollEvent {
            delta: ScrollDelta::Pixels(point(px(3.), px(-10.))),
            source: ScrollSource::Trackpad,
            ..Default::default()
        };
        assert!(matches!(
            ScrollAction::from_event(&event, false, [400., 200.]),
            Some(ScrollAction::Volume(-10.))
        ));
    }

    #[test]
    fn trackpad_seek_hint_measures_the_whole_gesture_including_momentum() {
        let now = Instant::now();
        let mut scroll = PlaybackScroll::default();
        let started = precise_scroll(ScrollSource::Trackpad, TouchPhase::Started, 20., 0.);
        let ended = precise_scroll(ScrollSource::Trackpad, TouchPhase::Ended, 0., 0.);
        let momentum = precise_scroll(
            ScrollSource::TrackpadMomentum,
            TouchPhase::Started,
            -5.,
            40.,
        );
        assert!(matches!(
            scroll.update(&momentum, now, true, [400., 200.]),
            ScrollDispatch::Consume
        ));
        assert!(matches!(
            scroll.update(&started, now, true, [400., 200.]),
            ScrollDispatch::Action(ScrollAction::Seek(_))
        ));
        scroll.seek_origin = Some(80.);
        scroll.update(&ended, now, true, [400., 200.]);
        assert!(matches!(
            scroll.update(&momentum, now, true, [400., 200.]),
            ScrollDispatch::Action(ScrollAction::Seek(seconds)) if seconds < 0.
        ));
        let origin = scroll.seek_origin.take().unwrap();
        assert_eq!(scroll.seek_hint(origin, 90.), "快进 10 秒至 01:30");
        assert_eq!(scroll.seek_hint(origin, 75.), "快退 5 秒至 01:15");
    }

    #[test]
    fn new_trackpad_gesture_and_pointer_idle_start_with_a_fresh_origin() {
        let now = Instant::now();
        for (source, phase, next) in [
            (ScrollSource::Trackpad, TouchPhase::Started, now),
            (
                ScrollSource::Pointer,
                TouchPhase::Started,
                now + POINTER_SCROLL_IDLE,
            ),
        ] {
            let mut scroll = PlaybackScroll::default();
            let horizontal = precise_scroll(source, phase, 20., 0.);
            let vertical = precise_scroll(source, phase, 0., 20.);
            assert!(matches!(
                scroll.update(&horizontal, now, true, [400., 200.]),
                ScrollDispatch::Action(ScrollAction::Seek(_))
            ));
            scroll.seek_origin = Some(80.);
            if source == ScrollSource::Pointer {
                assert!(matches!(
                    scroll.update(&vertical, now, true, [400., 200.]),
                    ScrollDispatch::Consume
                ));
                assert_eq!(scroll.seek_origin, Some(80.));
            }
            assert!(matches!(
                scroll.update(&vertical, next, true, [400., 200.]),
                ScrollDispatch::Action(ScrollAction::Volume(_))
            ));
            assert_eq!(scroll.seek_origin, None);
        }
    }

    #[test]
    fn scroll_seek_hint_uses_actual_movement_at_the_playback_boundaries() {
        let mut scroll = PlaybackScroll::default();
        assert_eq!(scroll.seek_hint(0.25, 0.), "快退 <1 秒至 00:00");
        assert_eq!(scroll.seek_hint(118., 120.), "快进 2 秒至 02:00");
        assert_eq!(scroll.seek_hint(120., 120.), "定位至 02:00");
    }
}
