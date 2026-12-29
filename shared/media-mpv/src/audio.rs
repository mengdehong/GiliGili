use std::time::{Duration, Instant};

use libmpv2::Mpv;
use media_core::playback::session::OutputGate;

const LEVEL_FILTER: &str =
    "@gili-level:lavfi=[astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=RMS_level]";

#[derive(Default)]
pub struct AudioMeter {
    pub(super) requested: bool,
    attached: bool,
    next: Option<Instant>,
    level: f32,
}

impl AudioMeter {
    fn remove_filter(&mut self, mpv: &Mpv) {
        if self.attached {
            let _ = mpv.command("af", &["remove", "@gili-level"]);
            self.attached = false;
        }
    }

    pub(super) fn detach(&mut self, mpv: &Mpv) {
        self.remove_filter(mpv);
        self.next = None;
        self.level = 0.;
        self.requested = false;
    }

    pub fn sample(&mut self, mpv: &Mpv, gate: &OutputGate, audible: bool) -> Option<Instant> {
        let requested = gate.levels_requested();
        if !requested {
            if self.requested || self.attached || self.next.is_some() || self.level != 0. {
                self.detach(mpv);
            }
            return None;
        }
        let newly_requested = !self.requested;
        self.requested = true;
        if audible {
            if !self.attached {
                if mpv.command("af", &["add", LEVEL_FILTER]).is_ok() {
                    self.attached = true;
                    if self.next.is_none() {
                        self.next = Some(Instant::now());
                    }
                } else {
                    return None;
                }
            } else if self.next.is_none() {
                self.next = Some(Instant::now());
            }
        } else {
            self.remove_filter(mpv);
            if self.level == 0. {
                self.next = None;
                if newly_requested {
                    gate.publish_level(0.);
                }
                return None;
            }
            if self.next.is_none() {
                self.next = Some(Instant::now());
            }
        }
        let now = Instant::now();
        if now >= self.next? {
            let db = audible
                .then(|| {
                    mpv.get_property::<String>(
                        "af-metadata/gili-level/by-key/lavfi.astats.Overall.RMS_level",
                    )
                    .ok()
                })
                .flatten()
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(-70.);
            self.smooth(db);
            gate.publish_level(self.level);
            self.next = if !audible && self.level == 0. {
                None
            } else {
                Some(now + Duration::from_millis(42))
            };
        }
        self.next
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    fn smooth(&mut self, db: f32) {
        let target = ((db + 60.) / 48.).clamp(0., 1.);
        self.level += (target - self.level) * if target > self.level { 0.72 } else { 0.32 };
        if self.level < 0.005 {
            self.level = 0.;
        }
    }
}

#[derive(Default)]
enum FadeState {
    #[default]
    Disabled,
    Silent {
        gain: f64,
    },
    Audible {
        gain: f64,
    },
    Ramping {
        gain: f64,
        level: f64,
        last: Option<Instant>,
    },
}

impl FadeState {
    fn is_audible(&self) -> bool {
        match self {
            Self::Disabled | Self::Silent { .. } => false,
            Self::Audible { .. } => true,
            Self::Ramping { level, .. } => *level > 0.,
        }
    }

    fn pause_ramp(&mut self) {
        match self {
            Self::Disabled | Self::Silent { .. } | Self::Audible { .. } => {}
            Self::Ramping { last, .. } => *last = None,
        }
    }

    fn plan_step(&self, now: Instant, fading_out: bool) -> Option<(Self, f64, bool)> {
        let (gain, level, last) = match *self {
            Self::Disabled => return None,
            Self::Silent { .. } if fading_out => return None,
            Self::Audible { .. } if !fading_out => return None,
            Self::Silent { gain } => (gain, 0., None),
            Self::Audible { gain } => (gain, 1., None),
            Self::Ramping { gain, level, last } => (gain, level, last),
        };
        let elapsed = last.map_or(0., |previous| now.duration_since(previous).as_secs_f64());
        let step = elapsed / 0.15;
        let next_level = (level + if fading_out { -step } else { step }).clamp(0., 1.);
        let db = (gain + 20. * next_level.log10()).max(-96.);
        let goal = if fading_out { 0. } else { 1. };
        if next_level == goal {
            let next = if fading_out {
                Self::Silent { gain }
            } else {
                Self::Audible { gain }
            };
            Some((next, db, true))
        } else {
            Some((Self::Ramping { gain, level: next_level, last: Some(now) }, db, false))
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum UserPause {
    #[default]
    Playing,
    Paused,
}

impl UserPause {
    fn from_bool(paused: bool) -> Self {
        if paused { Self::Paused } else { Self::Playing }
    }

    fn is_paused(self) -> bool {
        match self {
            Self::Playing => false,
            Self::Paused => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PauseEffect {
    Held,
    Playing,
    Paused,
}

#[derive(Default)]
enum CacheCap {
    #[default]
    Uncapped,
    Preload(CacheReadAhead),
    Suspended(CacheReadAhead),
}

impl CacheCap {
    fn is_suspended(&self) -> bool {
        match self {
            Self::Suspended(_) => true,
            Self::Uncapped | Self::Preload(_) => false,
        }
    }
}

#[derive(Default)]
struct PauseGate {
    user: UserPause,
    startup_hold: bool,
    cache: CacheCap,
}

impl PauseGate {
    fn effect(&self) -> PauseEffect {
        match (self.startup_hold, &self.cache, self.user) {
            (true, _, _) | (false, CacheCap::Suspended(_), _) => PauseEffect::Held,
            (false, CacheCap::Uncapped | CacheCap::Preload(_), UserPause::Playing) => {
                PauseEffect::Playing
            }
            (false, CacheCap::Uncapped | CacheCap::Preload(_), UserPause::Paused) => PauseEffect::Paused,
        }
    }

    fn release_preload(&mut self, target: &impl PauseTarget) {
        match std::mem::take(&mut self.cache) {
            CacheCap::Uncapped => {}
            CacheCap::Preload(cache) => cache.restore(target),
            CacheCap::Suspended(cache) => self.cache = CacheCap::Suspended(cache),
        }
    }
}

trait PauseTarget {
    fn get_f64(&self, name: &str) -> libmpv2::Result<f64>;
    fn set_f64(&self, name: &str, value: f64) -> libmpv2::Result<()>;
    fn set_bool(&self, name: &str, value: bool) -> libmpv2::Result<()>;
    fn af_add(&self, filter: &str) -> libmpv2::Result<()>;
    fn af_remove(&self, label: &str) -> libmpv2::Result<()>;
}

impl PauseTarget for Mpv {
    fn get_f64(&self, name: &str) -> libmpv2::Result<f64> {
        self.get_property(name)
    }

    fn set_f64(&self, name: &str, value: f64) -> libmpv2::Result<()> {
        self.set_property(name, value)
    }

    fn set_bool(&self, name: &str, value: bool) -> libmpv2::Result<()> {
        self.set_property(name, value)
    }

    fn af_add(&self, filter: &str) -> libmpv2::Result<()> {
        self.command("af", &["add", filter])
    }

    fn af_remove(&self, label: &str) -> libmpv2::Result<()> {
        self.command("af", &["remove", label])
    }
}

#[derive(Default)]
pub struct PlaybackPause {
    fade: FadeState,
    gate: PauseGate,
}

impl PlaybackPause {
    pub(super) fn is_paused(&self) -> bool {
        self.gate.user.is_paused()
    }

    pub(super) fn restore_cache(&self, mpv: &Mpv) {
        self.restore_cache_with(mpv);
    }

    fn restore_cache_with(&self, target: &impl PauseTarget) {
        match &self.gate.cache {
            CacheCap::Uncapped => {}
            CacheCap::Preload(cache) | CacheCap::Suspended(cache) => cache.restore(target),
        }
    }

    pub(super) fn is_suspended(&self) -> bool {
        self.gate.cache.is_suspended()
    }

    pub fn new(mpv: &Mpv, paused: bool, initial_read_ahead: Option<Duration>) -> Self {
        Self::new_with(mpv, paused, initial_read_ahead)
    }

    fn new_with(target: &impl PauseTarget, paused: bool, initial_read_ahead: Option<Duration>) -> Self {
        let cache = match initial_read_ahead {
            Some(limit) => CacheCap::Preload(CacheReadAhead::limit(target, limit)),
            None => CacheCap::Uncapped,
        };
        Self {
            fade: FadeState::Disabled,
            gate: PauseGate {
                user: UserPause::from_bool(paused),
                startup_hold: false,
                cache,
            },
        }
    }

    pub fn begin_fade(&mut self, mpv: &Mpv, gain: f64, seamless: bool) {
        self.begin_fade_with(mpv, gain, seamless);
    }

    fn begin_fade_with(&mut self, target: &impl PauseTarget, gain: f64, seamless: bool) {
        let gain = if gain.is_finite() {
            gain.clamp(-96., 12.)
        } else {
            0.
        };
        if target
            .set_f64("volume-gain", if seamless { gain } else { -96. })
            .is_ok()
        {
            self.fade = if seamless {
                FadeState::Audible { gain }
            } else {
                FadeState::Silent { gain }
            };
        } else {
            self.fade = FadeState::Disabled;
            let _ = target.af_remove(crate::options::GAIN_FILTER_LABEL);
            if gain != 0. {
                let _ = target.af_add(&format!("{}:volume={gain}dB", crate::options::GAIN_FILTER_LABEL));
            }
        }
    }

    pub fn tick(&mut self, mpv: &Mpv, ready: bool, now: Instant) -> libmpv2::Result<Option<Instant>> {
        self.tick_with(mpv, ready, now)
    }

    fn tick_with(
        &mut self,
        target: &impl PauseTarget,
        ready: bool,
        now: Instant,
    ) -> libmpv2::Result<Option<Instant>> {
        if !ready {
            self.fade.pause_ramp();
            return Ok(None);
        }
        let fading_out = match self.gate.effect() {
            PauseEffect::Held => {
                self.fade.pause_ramp();
                return Ok(None);
            }
            PauseEffect::Playing => false,
            PauseEffect::Paused => true,
        };
        let Some((next, db, finished)) = self.fade.plan_step(now, fading_out) else {
            return Ok(None);
        };
        target.set_f64("volume-gain", db)?;
        self.fade = next;
        if finished {
            if fading_out {
                target.set_bool("pause", true)?;
            }
            return Ok(None);
        }
        Ok(Some(now + Duration::from_millis(8)))
    }

    pub fn set_paused(&mut self, mpv: &Mpv, paused: bool) -> libmpv2::Result<()> {
        self.set_paused_with(mpv, paused)
    }

    fn set_paused_with(&mut self, target: &impl PauseTarget, paused: bool) -> libmpv2::Result<()> {
        self.gate.user = UserPause::from_bool(paused);
        self.apply_with(target)
    }

    fn apply_with(&mut self, target: &impl PauseTarget) -> libmpv2::Result<()> {
        match self.gate.effect() {
            PauseEffect::Held => target.set_bool("pause", true),
            PauseEffect::Playing => {
                self.gate.release_preload(target);
                target.set_bool("pause", false)
            }
            PauseEffect::Paused => {
                if self.fade.is_audible() {
                    Ok(())
                } else {
                    target.set_bool("pause", true)
                }
            }
        }
    }

    pub fn suspend(&mut self, mpv: &Mpv) -> libmpv2::Result<bool> {
        self.suspend_with(mpv)
    }

    fn suspend_with(&mut self, target: &impl PauseTarget) -> libmpv2::Result<bool> {
        match std::mem::take(&mut self.gate.cache) {
            CacheCap::Suspended(cache) => {
                self.gate.cache = CacheCap::Suspended(cache);
                Ok(false)
            }
            CacheCap::Preload(cache) => {
                if let Err(error) = target.set_bool("pause", true) {
                    self.gate.cache = CacheCap::Preload(cache);
                    return Err(error);
                }
                self.gate.cache = CacheCap::Suspended(cache.tighten(target, Duration::ZERO));
                Ok(true)
            }
            CacheCap::Uncapped => {
                target.set_bool("pause", true)?;
                self.gate.cache = CacheCap::Suspended(CacheReadAhead::limit(target, Duration::ZERO));
                Ok(true)
            }
        }
    }

    pub fn resume(&mut self, mpv: &Mpv, paused: bool) -> libmpv2::Result<()> {
        self.resume_with(mpv, paused)
    }

    fn resume_with(&mut self, target: &impl PauseTarget, paused: bool) -> libmpv2::Result<()> {
        match std::mem::take(&mut self.gate.cache) {
            CacheCap::Suspended(cache) => cache.restore(target),
            other @ (CacheCap::Uncapped | CacheCap::Preload(_)) => self.gate.cache = other,
        }
        self.gate.user = UserPause::from_bool(paused);
        self.apply_with(target)
    }

    pub fn set_startup_hold(&mut self, mpv: &Mpv, held: bool) -> libmpv2::Result<()> {
        self.set_startup_hold_with(mpv, held)
    }

    fn set_startup_hold_with(&mut self, target: &impl PauseTarget, held: bool) -> libmpv2::Result<()> {
        if self.gate.startup_hold != held {
            self.gate.startup_hold = held;
            self.apply_with(target)?;
        }
        Ok(())
    }
}

struct CacheReadAhead([Option<f64>; 2]);

impl CacheReadAhead {
    const PROPERTIES: [&str; 2] = ["options/cache-secs", "options/demuxer-readahead-secs"];

    fn limit(target: &impl PauseTarget, limit: Duration) -> Self {
        Self(Self::PROPERTIES.map(|property| {
            let value = target.get_f64(property).ok()?;
            target.set_f64(property, value.min(limit.as_secs_f64())).ok()?;
            Some(value)
        }))
    }

    fn tighten(self, target: &impl PauseTarget, limit: Duration) -> Self {
        let limit = limit.as_secs_f64();
        Self(std::array::from_fn(|index| {
            let property = Self::PROPERTIES[index];
            match self.0[index] {
                Some(original) => {
                    let _ = target.set_f64(property, original.min(limit));
                    Some(original)
                }
                None => {
                    let value = target.get_f64(property).ok()?;
                    target.set_f64(property, value.min(limit)).ok()?;
                    Some(value)
                }
            }
        }))
    }

    fn restore(&self, target: &impl PauseTarget) {
        for (property, value) in Self::PROPERTIES.into_iter().zip(self.0) {
            if let Some(value) = value
                && let Err(error) = target.set_f64(property, value)
            {
                eprintln!("无法恢复播放缓冲设置（{property}：{error}）");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    struct FakeMpv {
        floats: RefCell<HashMap<String, f64>>,
        bools: RefCell<HashMap<String, bool>>,
        filters: RefCell<Vec<String>>,
        fail_pause: RefCell<bool>,
        fail_volume_gain: RefCell<bool>,
    }

    impl FakeMpv {
        fn new(cache_secs: f64, readahead_secs: f64, paused: bool) -> Self {
            let mut floats = HashMap::new();
            floats.insert("options/cache-secs".into(), cache_secs);
            floats.insert("options/demuxer-readahead-secs".into(), readahead_secs);
            let mut bools = HashMap::new();
            bools.insert("pause".into(), paused);
            Self {
                floats: RefCell::new(floats),
                bools: RefCell::new(bools),
                filters: RefCell::new(Vec::new()),
                fail_pause: RefCell::new(false),
                fail_volume_gain: RefCell::new(false),
            }
        }

        fn state(&self) -> (f64, f64, bool) {
            let floats = self.floats.borrow();
            let bools = self.bools.borrow();
            (
                floats["options/cache-secs"],
                floats["options/demuxer-readahead-secs"],
                bools["pause"],
            )
        }
    }

    impl PauseTarget for FakeMpv {
        fn get_f64(&self, name: &str) -> libmpv2::Result<f64> {
            self.floats.borrow().get(name).copied().ok_or(libmpv2::Error::Raw(-1))
        }

        fn set_f64(&self, name: &str, value: f64) -> libmpv2::Result<()> {
            if name == "volume-gain" && *self.fail_volume_gain.borrow() {
                return Err(libmpv2::Error::Raw(-1));
            }
            self.floats.borrow_mut().insert(name.into(), value);
            Ok(())
        }

        fn set_bool(&self, name: &str, value: bool) -> libmpv2::Result<()> {
            if name == "pause" && *self.fail_pause.borrow() {
                return Err(libmpv2::Error::Raw(-1));
            }
            self.bools.borrow_mut().insert(name.into(), value);
            Ok(())
        }

        fn af_add(&self, filter: &str) -> libmpv2::Result<()> {
            self.filters.borrow_mut().push(filter.into());
            Ok(())
        }

        fn af_remove(&self, label: &str) -> libmpv2::Result<()> {
            let prefix = format!("{label}:");
            self.filters
                .borrow_mut()
                .retain(|entry| entry != label && !entry.starts_with(&prefix));
            Ok(())
        }
    }

    #[test]
    fn preload_then_suspend_then_resume_restores_original_cache_limits() {
        let mpv = FakeMpv::new(37.0, 2.0, true);
        let mut pause = PlaybackPause::new_with(&mpv, true, Some(Duration::from_secs(5)));
        assert_eq!(mpv.state(), (5.0, 2.0, true));
        assert!(!pause.is_suspended());

        assert!(pause.suspend_with(&mpv).unwrap());
        assert_eq!(mpv.state(), (0.0, 0.0, true));
        assert!(pause.is_suspended());

        assert!(!pause.suspend_with(&mpv).unwrap());
        assert_eq!(mpv.state(), (0.0, 0.0, true));

        pause.resume_with(&mpv, false).unwrap();
        assert_eq!(mpv.state(), (37.0, 2.0, false));
        assert!(!pause.is_suspended());
    }

    #[test]
    fn preload_then_suspend_then_resume_paused_restores_original_cache_limits() {
        let mpv = FakeMpv::new(37.0, 8.0, true);
        let mut pause = PlaybackPause::new_with(&mpv, true, Some(Duration::from_secs(4)));
        assert_eq!(mpv.state(), (4.0, 4.0, true));

        assert!(pause.suspend_with(&mpv).unwrap());
        assert_eq!(mpv.state(), (0.0, 0.0, true));

        pause.resume_with(&mpv, true).unwrap();
        assert_eq!(mpv.state(), (37.0, 8.0, true));
        assert!(!pause.is_suspended());

        assert!(pause.suspend_with(&mpv).unwrap());
        assert_eq!(mpv.state(), (0.0, 0.0, true));
        pause.resume_with(&mpv, false).unwrap();
        assert_eq!(mpv.state(), (37.0, 8.0, false));
    }

    #[test]
    fn restore_cache_restores_original_limits_from_both_preload_and_suspended() {
        let preload_mpv = FakeMpv::new(37.0, 2.0, true);
        let preload_pause = PlaybackPause::new_with(&preload_mpv, true, Some(Duration::from_secs(5)));
        assert_eq!(preload_mpv.state(), (5.0, 2.0, true));
        preload_pause.restore_cache_with(&preload_mpv);
        assert_eq!(preload_mpv.state(), (37.0, 2.0, true));
        assert!(!preload_pause.is_suspended());

        let suspended_mpv = FakeMpv::new(37.0, 6.0, true);
        let mut suspended_pause =
            PlaybackPause::new_with(&suspended_mpv, true, Some(Duration::from_secs(3)));
        assert!(suspended_pause.suspend_with(&suspended_mpv).unwrap());
        assert_eq!(suspended_mpv.state(), (0.0, 0.0, true));
        suspended_pause.restore_cache_with(&suspended_mpv);
        assert_eq!(suspended_mpv.state(), (37.0, 6.0, true));
        assert!(suspended_pause.is_suspended());
    }

    #[test]
    fn preload_waits_for_startup_hold_to_clear_and_survives_failed_suspend() {
        let mpv = FakeMpv::new(37.0, 2.0, true);
        let mut pause = PlaybackPause::new_with(&mpv, true, Some(Duration::from_secs(5)));
        pause.set_startup_hold_with(&mpv, true).unwrap();
        pause.resume_with(&mpv, false).unwrap();
        assert_eq!(mpv.state(), (5.0, 2.0, true));

        *mpv.fail_pause.borrow_mut() = true;
        assert!(pause.suspend_with(&mpv).is_err());
        assert!(!pause.is_suspended());
        assert_eq!(mpv.state(), (5.0, 2.0, true));

        *mpv.fail_pause.borrow_mut() = false;
        pause.set_startup_hold_with(&mpv, false).unwrap();
        assert_eq!(mpv.state(), (37.0, 2.0, false));
    }

    #[test]
    fn fade_ramp_delays_pause_until_silent_and_pauses_while_held() {
        let mpv = FakeMpv::new(37.0, 2.0, false);
        let mut pause = PlaybackPause::new_with(&mpv, false, None);
        pause.begin_fade_with(&mpv, -4.0, false);
        assert_eq!(mpv.floats.borrow()["volume-gain"], -96.0);

        let t0 = Instant::now();
        assert!(pause.tick_with(&mpv, false, t0).unwrap().is_none());
        assert!(pause.tick_with(&mpv, true, t0).unwrap().is_some());
        let t1 = t0 + Duration::from_millis(160);
        assert!(pause.tick_with(&mpv, true, t1).unwrap().is_none());
        assert_eq!(mpv.floats.borrow()["volume-gain"], -4.0);

        pause.set_paused_with(&mpv, true).unwrap();
        assert!(!mpv.state().2);
        assert!(pause.tick_with(&mpv, true, t1).unwrap().is_some());

        pause.suspend_with(&mpv).unwrap();
        assert!(mpv.state().2);
        assert!(
            pause
                .tick_with(&mpv, true, t1 + Duration::from_millis(200))
                .unwrap()
                .is_none()
        );

        pause.resume_with(&mpv, true).unwrap();
        let t2 = t1 + Duration::from_millis(300);
        assert!(pause.tick_with(&mpv, true, t2).unwrap().is_some());
        assert_eq!(mpv.floats.borrow()["volume-gain"], -4.0);
        assert!(
            pause
                .tick_with(&mpv, true, t2 + Duration::from_millis(160))
                .unwrap()
                .is_none()
        );
        assert!(mpv.state().2);
        assert!(mpv.floats.borrow()["volume-gain"] <= -90.0);
    }

    #[test]
    fn rapid_suspend_resume_cycles_preserve_pause_state_fade_and_cache_limits() {
        let mpv = FakeMpv::new(45.0, 6.0, false);
        let mut pause = PlaybackPause::new_with(&mpv, false, Some(Duration::from_secs(3)));
        pause.begin_fade_with(&mpv, -2.0, true);
        let t0 = Instant::now();

        for cycle in 0..8u64 {
            let now = t0 + Duration::from_millis(cycle * 40);
            assert!(pause.suspend_with(&mpv).unwrap());
            assert!(pause.is_suspended());
            assert_eq!(mpv.state(), (0.0, 0.0, true));
            assert!(!pause.suspend_with(&mpv).unwrap());
            assert!(pause.tick_with(&mpv, true, now).unwrap().is_none());

            let resume_paused = cycle % 2 == 1;
            pause.resume_with(&mpv, resume_paused).unwrap();
            assert!(!pause.is_suspended());
            assert_eq!(pause.is_paused(), resume_paused);
            assert_eq!(mpv.state().0, 45.0);
            assert_eq!(mpv.state().1, 6.0);
            if !resume_paused {
                assert!(!mpv.state().2);
            }
            let _ = pause.tick_with(&mpv, true, now + Duration::from_millis(160)).unwrap();
            assert_eq!(mpv.state().2, resume_paused);
        }
    }

    #[test]
    fn gain_fallback_updates_and_clears_af_without_disturbing_other_filters() {
        let mpv = FakeMpv::new(37.0, 2.0, false);
        *mpv.fail_volume_gain.borrow_mut() = true;
        mpv.af_add("@gili-level:lavfi=[astats=metadata=1]").unwrap();

        let mut pause = PlaybackPause::new_with(&mpv, false, None);
        pause.begin_fade_with(&mpv, -4.5, false);
        assert_eq!(
            mpv.filters.borrow().as_slice(),
            ["@gili-level:lavfi=[astats=metadata=1]", "@gili-gain:volume=-4.5dB",]
        );
        assert!(pause.tick_with(&mpv, true, Instant::now()).unwrap().is_none());

        let mut next = PlaybackPause::new_with(&mpv, false, None);
        next.begin_fade_with(&mpv, 2.0, true);
        assert_eq!(
            mpv.filters.borrow().as_slice(),
            ["@gili-level:lavfi=[astats=metadata=1]", "@gili-gain:volume=2dB",]
        );

        let mut zero = PlaybackPause::new_with(&mpv, false, None);
        zero.begin_fade_with(&mpv, 0.0, false);
        assert_eq!(mpv.filters.borrow().as_slice(), ["@gili-level:lavfi=[astats=metadata=1]"]);

        let mut nan = PlaybackPause::new_with(&mpv, false, None);
        nan.begin_fade_with(&mpv, f64::NAN, false);
        assert_eq!(mpv.filters.borrow().as_slice(), ["@gili-level:lavfi=[astats=metadata=1]"]);
    }

    #[test]
    fn consecutive_pauses_apply_distinct_volume_gains_including_zero() {
        let mpv = FakeMpv::new(37.0, 2.0, false);
        let t0 = Instant::now();
        for (gain, seamless) in [(-4.5, false), (2.25, true), (0.0, false), (-1.5, false)] {
            let mut pause = PlaybackPause::new_with(&mpv, false, None);
            pause.begin_fade_with(&mpv, gain, seamless);
            if seamless {
                assert_eq!(mpv.floats.borrow()["volume-gain"], gain);
                assert!(pause.tick_with(&mpv, true, t0).unwrap().is_none());
            } else {
                assert_eq!(mpv.floats.borrow()["volume-gain"], -96.0);
                assert!(pause.tick_with(&mpv, true, t0).unwrap().is_some());
                assert!(
                    pause
                        .tick_with(&mpv, true, t0 + Duration::from_millis(160))
                        .unwrap()
                        .is_none()
                );
                assert_eq!(mpv.floats.borrow()["volume-gain"], gain);
            }
        }
    }
}
