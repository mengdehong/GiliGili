use super::*;
use media_core::playback::{FITS, PictureFit, ScrollAction, Volume, VolumeChange, VolumeSteps};
use nsh_core::TouchPoint;
use std::time::Duration;

pub(super) const EDGE_GUARD_DP: f32 = 30.;
const PINCH_SPREAD_SCALE: f32 = 1.22;
const PINCH_SHRINK_SCALE: f32 = 0.80;
const PINCH_MIN_DELTA_DP: f32 = 28.;
const PINCH_MIN_START_SPAN_DP: f32 = 12.;

pub(super) fn fit_index(fit: PictureFit) -> usize {
    FITS.iter().position(|p| p.0 == fit).unwrap_or_default()
}

pub(super) fn in_edge_guard(page_x: f32, viewport_width: f32) -> bool {
    viewport_width > EDGE_GUARD_DP * 4.
        && (page_x <= EDGE_GUARD_DP || page_x >= viewport_width - EDGE_GUARD_DP)
}

pub(super) fn level_zone(fraction: f32) -> Option<Channel> {
    if fraction > 2. / 3. {
        Some(Channel::Volume)
    } else if fraction < 1. / 3. {
        Some(Channel::Brightness)
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragDirection {
    Up,
    Down,
}

#[derive(Clone, Copy)]
pub(super) struct LevelDrag {
    channel: Channel,
    initial: u16,
    previous_light: Option<u8>,
    height: f32,
    started: bool,
    anchor_dy: f32,
    anchor_level: f32,
    last_dy: f32,
    dir: Option<DragDirection>,
    current: u16,
    at_bound: bool,
}

impl LevelDrag {
    pub(super) fn new(
        channel: Channel,
        initial: u16,
        previous_light: Option<u8>,
        height: f32,
    ) -> Self {
        Self {
            channel,
            initial,
            previous_light,
            height,
            started: false,
            anchor_dy: 0.,
            anchor_level: f32::from(initial),
            last_dy: 0.,
            dir: None,
            current: initial,
            at_bound: false,
        }
    }

    pub(super) fn channel(self) -> Channel {
        self.channel
    }

    pub(super) fn initial(self) -> u16 {
        self.initial
    }

    pub(super) fn previous_light(self) -> Option<u8> {
        self.previous_light
    }

    fn floor(self) -> f32 {
        if self.channel == Channel::Brightness {
            5.
        } else {
            0.
        }
    }

    pub(super) fn step(&mut self, dy: f32) -> (u16, bool) {
        if !self.started {
            if dy.abs() <= 14. {
                return (self.initial, false);
            }
            self.started = true;
            self.anchor_dy = 14. * dy.signum();
            self.anchor_level = f32::from(self.initial);
            self.last_dy = dy;
            self.dir = Some(if dy < 0. {
                DragDirection::Up
            } else {
                DragDirection::Down
            });
        } else {
            let next_dir = if dy < self.last_dy {
                Some(DragDirection::Up)
            } else if dy > self.last_dy {
                Some(DragDirection::Down)
            } else {
                None
            };
            if let Some(d) = next_dir
                && self.dir != Some(d)
            {
                self.anchor_dy = self.last_dy;
                self.anchor_level = f32::from(self.current);
                self.dir = Some(d);
            }
            self.last_dy = dy;
        }
        let span = (self.height * 0.68).clamp(135., 260.);
        let floor = self.floor();
        let raw = self.anchor_level - 100. * (dy - self.anchor_dy) / span;
        let clamped = raw.round().clamp(floor, 100.) as u16;
        let at_bound = (clamped == floor as u16 && raw <= floor) || (clamped == 100 && raw >= 100.);
        let hit_edge = at_bound && !self.at_bound;
        self.at_bound = at_bound;
        self.current = clamped;
        (clamped, hit_edge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PinchAction {
    Spread,
    Pinch,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PinchGesture {
    ids: (u32, u32),
    start_span: f32,
    triggered: bool,
}

impl PinchGesture {
    fn span(a: &TouchPoint, b: &TouchPoint) -> f32 {
        (a.page.x.0 - b.page.x.0).hypot(a.page.y.0 - b.page.y.0)
    }

    pub(super) fn start(a: &TouchPoint, b: &TouchPoint) -> Self {
        Self {
            ids: (a.id, b.id),
            start_span: Self::span(a, b),
            triggered: false,
        }
    }

    pub(super) fn update(&mut self, points: &[TouchPoint]) -> Option<PinchAction> {
        if self.triggered {
            return None;
        }
        let a = points.iter().find(|p| p.id == self.ids.0)?;
        let b = points.iter().find(|p| p.id == self.ids.1)?;
        let span = Self::span(a, b);
        if self.start_span < PINCH_MIN_START_SPAN_DP {
            if span >= PINCH_MIN_START_SPAN_DP {
                self.start_span = span;
            }
            return None;
        }
        let scale = span / self.start_span;
        let delta = span - self.start_span;
        if scale >= PINCH_SPREAD_SCALE && delta >= PINCH_MIN_DELTA_DP {
            self.triggered = true;
            Some(PinchAction::Spread)
        } else if scale <= PINCH_SHRINK_SCALE && delta <= -PINCH_MIN_DELTA_DP {
            self.triggered = true;
            Some(PinchAction::Pinch)
        } else {
            None
        }
    }
}

pub(super) fn pinch_action_from_scale(scale: f32) -> Option<PinchAction> {
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    if scale >= PINCH_SPREAD_SCALE {
        Some(PinchAction::Spread)
    } else if scale <= PINCH_SHRINK_SCALE {
        Some(PinchAction::Pinch)
    } else {
        None
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channel {
    Volume,
    Brightness,
}

#[derive(Clone, Copy)]
pub(super) struct Levels {
    shell: Shell,
    pub muted: Signal<bool>,
    pub volume: Signal<Volume>,
    steps: Stored<VolumeSteps>,
    volume_save: Task,
    volume_dirty: Stored<Option<u16>>,
    pub light: Signal<Option<u8>>,
    shown: Signal<Option<Channel>>,
    hide: Task,
}

impl Levels {
    pub fn new(shell: Shell, muted: bool, light: Option<u8>) -> Self {
        Self {
            shell,
            muted: signal(muted),
            volume: signal(shell.preferences.with_untracked(|p| p.volume())),
            steps: stored(VolumeSteps::default()),
            volume_save: Task::new(),
            volume_dirty: stored(None),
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
            self.steps.replace(VolumeSteps::default());
            self.change(25, true);
            self.flush_volume();
        }
        if self.muted.get_untracked() == mute {
            return None;
        }
        self.muted.set(mute);
        Some(mute)
    }

    fn change(self, level: u16, persist: bool) -> bool {
        let mut volume = self.volume.get_untracked();
        let previous = volume.level;
        let next = volume.set_fraction(f32::from(level) / 100.);
        let change = VolumeChange::between(previous, next);
        if change.level.is_some() {
            self.volume.set(volume);
        }
        if persist {
            self.remember_volume(next);
        }
        change.mute_changed && !self.muted.get_untracked()
    }

    pub fn preview_level(self, level: u16) -> bool {
        self.steps.replace(VolumeSteps::default());
        self.change(level, false)
    }

    fn unmute_on_raise(self, previous: u16, video: ElementRef) -> bool {
        if self.muted.get_untracked() && self.volume.get_untracked().level > previous {
            self.muted.set(false);
            video.command("mute", serde_json::Value::Bool(false));
            return true;
        }
        false
    }

    fn apply_level(self, level: u16, video: ElementRef) -> bool {
        let previous = self.volume.get_untracked().level;
        let changed = self.change(level, true);
        self.unmute_on_raise(previous, video) || changed
    }

    pub fn set_level(self, level: u16, video: ElementRef) -> bool {
        self.steps.replace(VolumeSteps::default());
        self.apply_level(level, video)
    }

    pub fn adjust(self, delta: f32, video: ElementRef) -> bool {
        let mut steps = self.steps.get();
        let next = steps.step(self.volume.get_untracked(), delta);
        self.steps.replace(steps);
        let changed = self.apply_level(next, video);
        self.flash_volume();
        changed
    }

    fn remember_volume(self, level: u16) {
        let next = level.min(Volume::default().limit);
        if self.shell.preferences.with_untracked(|p| p.volume_level) == next
            && self.volume_dirty.get().is_none()
        {
            return;
        }
        self.shell.preferences.update(|p| p.volume_level = next);
        self.volume_dirty.replace(Some(next));
        let client = self.shell.client.get();
        self.volume_save.start(async move {
            timer(Duration::from_millis(250)).await;
            if self.volume_dirty.get() == Some(next) {
                self.volume_dirty.replace(None);
                if let Ok(updated) = client.set_volume_level(next).await
                    && self.volume_dirty.get().is_none()
                {
                    self.shell
                        .preferences
                        .update(|p| p.volume_level = updated.volume_level);
                }
            }
        });
    }

    pub fn finish_drag(self, drag: LevelDrag, video: ElementRef) -> bool {
        self.hide_after(Duration::from_millis(250));
        if drag.channel() != Channel::Volume {
            return false;
        }
        self.commit_volume();
        self.unmute_on_raise(drag.initial(), video)
    }

    fn commit_volume(self) {
        let next = self
            .volume
            .get_untracked()
            .level
            .min(Volume::default().limit);
        self.volume_save.cancel();
        let pending = self.volume_dirty.replace(None);
        if self.shell.preferences.with_untracked(|p| p.volume_level) == next && pending.is_none() {
            return;
        }
        self.shell.preferences.update(|p| p.volume_level = next);
        let _ = self.shell.client.get().save_volume_level(next);
    }

    pub fn flush_volume(self) {
        self.volume_save.cancel();
        if let Some(level) = self.volume_dirty.replace(None) {
            self.shell.preferences.update(|p| p.volume_level = level);
            let _ = self.shell.client.get().save_volume_level(level);
        }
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

    pub fn follow_system_light(self) -> bool {
        if self.light.get_untracked().is_none() {
            return false;
        }
        self.light.set(None);
        if self.shown.get_untracked() == Some(Channel::Brightness) {
            self.clear();
        }
        true
    }

    pub fn finish(self) {
        self.hide_after(Duration::from_millis(800));
    }

    fn hide_after(self, delay: Duration) {
        self.hide.start(async move {
            timer(delay).await;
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
        let value = move || self.value(channel);
        let indicator = if self.shell.policy().is_tv() {
            ui_nsh_widgets::player::level_indicator(title, value)
        } else {
            ui_nsh_widgets::player::touch_level_indicator(
                channel == Channel::Brightness,
                title,
                value,
                move || self.silent(),
            )
        };
        Some(indicator.map(crate::kit::transition::fade(120.)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{PointerType, geometry::point};
    use serde_json::json;

    fn touch(id: u32, x: f32, y: f32) -> TouchPoint {
        TouchPoint {
            id,
            target: 1,
            path: Vec::new(),
            page: point(px(x), px(y)),
            location: point(px(x), px(y)),
            changed: true,
            pointer_type: PointerType::Touch,
            pressure: 0.5,
            tilt_x: 0.,
            tilt_y: 0.,
            coalesced: Vec::new(),
            eraser: false,
            barrel: false,
        }
    }

    #[test]
    fn pinch_gesture_requires_scale_and_distance_and_triggers_once() {
        let mut spread = PinchGesture::start(&touch(1, 100., 100.), &touch(2, 200., 100.));
        assert_eq!(
            spread.update(&[touch(1, 92., 100.), touch(2, 208., 100.)]),
            None
        );
        assert_eq!(
            spread.update(&[touch(1, 80., 100.), touch(2, 220., 100.)]),
            Some(PinchAction::Spread)
        );
        assert_eq!(
            spread.update(&[touch(1, 40., 100.), touch(2, 260., 100.)]),
            None
        );

        let mut shrink = PinchGesture::start(&touch(1, 50., 100.), &touch(2, 250., 100.));
        assert_eq!(
            shrink.update(&[touch(1, 60., 100.), touch(2, 240., 100.)]),
            None
        );
        assert_eq!(
            shrink.update(&[touch(1, 75., 100.), touch(2, 225., 100.)]),
            Some(PinchAction::Pinch)
        );
        assert_eq!(
            shrink.update(&[touch(1, 110., 100.), touch(2, 190., 100.)]),
            None
        );
    }

    #[test]
    fn pinch_gesture_rejects_tiny_delta_and_ignores_extra_pointers() {
        let mut small = PinchGesture::start(&touch(1, 100., 100.), &touch(2, 120., 100.));
        assert_eq!(
            small.update(&[touch(1, 90., 100.), touch(2, 130., 100.)]),
            None
        );
        assert_eq!(
            small.update(&[touch(1, 80., 100.), touch(2, 140., 100.)]),
            Some(PinchAction::Spread)
        );

        let mut extra = PinchGesture::start(&touch(1, 100., 100.), &touch(2, 200., 100.));
        assert_eq!(
            extra.update(&[
                touch(1, 100., 100.),
                touch(3, 400., 100.),
                touch(2, 205., 100.),
            ]),
            None
        );
        assert_eq!(
            extra.update(&[
                touch(1, 80., 100.),
                touch(3, 400., 100.),
                touch(2, 220., 100.),
            ]),
            Some(PinchAction::Spread)
        );
    }

    #[test]
    fn pinch_action_from_scale_handles_thresholds_and_invalid_values() {
        assert_eq!(pinch_action_from_scale(1.0), None);
        assert_eq!(pinch_action_from_scale(1.15), None);
        assert_eq!(pinch_action_from_scale(0.85), None);
        assert_eq!(pinch_action_from_scale(1.25), Some(PinchAction::Spread));
        assert_eq!(pinch_action_from_scale(0.75), Some(PinchAction::Pinch));
        assert_eq!(pinch_action_from_scale(0.0), None);
        assert_eq!(pinch_action_from_scale(-1.0), None);
        assert_eq!(pinch_action_from_scale(f32::NAN), None);
    }

    #[component]
    fn LevelsFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            let levels = Levels::new(shell, false, None);
            let video = element_ref();
            on_host_event("test.preview", move |value| {
                if let Some(level) = value.as_u64() {
                    levels.preview_level(level as u16);
                }
            });
            on_host_event("test.commit", move |_| {
                levels.commit_volume();
            });
            on_host_event("test.set", move |value| {
                if let Some(level) = value.as_u64() {
                    levels.set_level(level as u16, video);
                }
            });
            on_host_event("test.adjust", move |value| {
                if let Some(delta) = value.as_f64() {
                    levels.adjust(delta as f32, video);
                }
            });
            on_host_event("test.toggle", move |_| {
                levels.toggle();
            });
            on_host_event("test.flush", move |_| {
                levels.flush_volume();
            });
            view().child(
                text(move || {
                    format!(
                        "vol:{} muted:{} silent:{}",
                        levels.volume.get().level,
                        levels.muted.get(),
                        levels.silent()
                    )
                })
                .test_id("levels-state"),
            )
        })
    }

    fn open_levels_fixture(
        storage: &mobile_client::IsolatedProcessGuard,
    ) -> Result<(tempfile::TempDir, nsh_testing::Headless), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let private = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = windowed_root::<LevelsFixture>()
            .app_id("io.github.giligili.levels-memory")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","test.preview","test.commit","test.set","test.adjust","test.toggle","test.flush"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(412.),
            height: px(760.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 412,
                "secure_storage": false,
                "offline_replay": true,
                "files": storage.files(),
                "cache": storage.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:levels-state")?;
        Ok((private, ui))
    }

    #[test]
    fn levels_remembers_volume_across_sessions_and_handles_mute_and_cancel() -> Result<(), String> {
        let storage = crate::fixture_root();

        let wait_saved = |ui: &mut nsh_testing::Headless, expected: u16| -> Result<(), String> {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            loop {
                if mobile_client::load_preferences().is_ok_and(|p| p.volume_level == expected) {
                    return Ok(());
                }
                if std::time::Instant::now() >= deadline {
                    let actual = mobile_client::load_preferences()
                        .map(|p| p.volume_level)
                        .ok();
                    return Err(format!(
                        "expected persisted volume {expected}, got {actual:?}"
                    ));
                }
                let _ = ui.wait_until("pump", Duration::from_millis(25), |_| false);
            }
        };

        {
            let (_dir, mut ui) = open_levels_fixture(&storage)?;
            ui.wait_for("text:vol:100 muted:false silent:false")?;

            ui.send_host_event("test.preview", json!(40))?;
            ui.wait_for("text:vol:40 muted:false silent:false")?;
            assert_eq!(
                mobile_client::load_preferences()
                    .map_err(|e| e.to_string())?
                    .volume_level,
                100
            );
            ui.send_host_event("test.preview", json!(100))?;
            ui.wait_for("text:vol:100 muted:false silent:false")?;
            assert_eq!(
                mobile_client::load_preferences()
                    .map_err(|e| e.to_string())?
                    .volume_level,
                100
            );

            ui.send_host_event("test.preview", json!(45))?;
            ui.send_host_event("test.commit", json!(true))?;
            wait_saved(&mut ui, 45)?;
        }

        {
            let (_dir, mut ui) = open_levels_fixture(&storage)?;
            ui.wait_for("text:vol:45 muted:false silent:false")?;

            ui.send_host_event("test.toggle", json!(true))?;
            ui.wait_for("text:vol:45 muted:true silent:true")?;
            let saved = mobile_client::load_preferences().map_err(|e| e.to_string())?;
            assert_eq!(saved.volume_level, 45);
            assert!(!saved.muted);

            ui.send_host_event("test.set", json!(0))?;
            ui.send_host_event("test.flush", json!(true))?;
            wait_saved(&mut ui, 0)?;
        }

        {
            let (_dir, mut ui) = open_levels_fixture(&storage)?;
            ui.wait_for("text:vol:0 muted:false silent:true")?;

            ui.send_host_event("test.toggle", json!(true))?;
            ui.wait_for("text:vol:25 muted:false silent:false")?;
            wait_saved(&mut ui, 25)?;

            ui.send_host_event("test.adjust", json!(-5.0))?;
            ui.wait_for("text:vol:20 muted:false silent:false")?;
            wait_saved(&mut ui, 20)?;

            ui.send_host_event("test.set", json!(100))?;
            ui.send_host_event("test.flush", json!(true))?;
            wait_saved(&mut ui, 100)?;
        }

        Ok(())
    }
}
