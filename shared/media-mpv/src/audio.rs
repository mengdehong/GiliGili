use std::time::{Duration, Instant};

use libmpv2::Mpv;
use media_core::playback::session::OutputGate;

#[derive(Default)]
pub struct AudioMeter {
    pub(super) requested: bool,
    next: Option<Instant>,
    level: f32,
}

impl AudioMeter {
    pub(super) fn detach(&mut self, mpv: &Mpv) {
        if self.next.take().is_some() {
            let _ = mpv.command("af", &["remove", "@gili-level"]);
        }
        self.level = 0.;
        self.requested = false;
    }

    pub fn sample(&mut self, mpv: &Mpv, gate: &OutputGate, audible: bool) -> Option<Instant> {
        let requested = gate.levels_requested();
        if self.requested != requested {
            if !requested {
                self.detach(mpv);
                return None;
            }
            self.requested = true;
            const FILTER: &str = "@gili-level:lavfi=[astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=RMS_level]";
            if mpv.command("af", &["add", FILTER]).is_ok() {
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
            self.next = Some(now + Duration::from_millis(42));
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

struct GainFade {
    gain: f64,
    level: f64,
    last: Option<Instant>,
}

impl GainFade {
    fn advance(&mut self, now: Instant, paused: bool) -> f64 {
        let elapsed = self
            .last
            .replace(now)
            .map_or(0., |last| now.duration_since(last).as_secs_f64());
        let step = elapsed / 0.15;
        self.level = (self.level + if paused { -step } else { step }).clamp(0., 1.);
        (self.gain + 20. * self.level.log10()).max(-96.)
    }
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

trait PauseTarget {
    fn get_f64(&self, name: &str) -> libmpv2::Result<f64>;
    fn set_f64(&self, name: &str, value: f64) -> libmpv2::Result<()>;
    fn set_bool(&self, name: &str, value: bool) -> libmpv2::Result<()>;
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
}

#[derive(Default)]
pub struct PlaybackPause {
    fade: Option<GainFade>,
    pub(super) paused: bool,
    startup_hold: bool,
    cache: CacheCap,
}

impl PlaybackPause {
    pub(super) fn restore_cache(&self, mpv: &Mpv) {
        self.restore_cache_with(mpv);
    }

    fn restore_cache_with(&self, target: &impl PauseTarget) {
        match &self.cache {
            CacheCap::Uncapped => {}
            CacheCap::Preload(cache) | CacheCap::Suspended(cache) => cache.restore(target),
        }
    }

    pub(super) fn is_suspended(&self) -> bool {
        self.cache.is_suspended()
    }

    pub fn new(mpv: &Mpv, paused: bool, initial_read_ahead: Option<Duration>) -> Self {
        Self::new_with(mpv, paused, initial_read_ahead)
    }

    fn new_with(
        target: &impl PauseTarget,
        paused: bool,
        initial_read_ahead: Option<Duration>,
    ) -> Self {
        let cache = match initial_read_ahead {
            Some(limit) => CacheCap::Preload(CacheReadAhead::limit(target, limit)),
            None => CacheCap::Uncapped,
        };
        Self { paused, cache, ..Self::default() }
    }

    pub fn begin_fade(&mut self, mpv: &Mpv, gain: f64, seamless: bool) {
        self.begin_fade_with(mpv, gain, seamless);
    }

    fn begin_fade_with(&mut self, target: &impl PauseTarget, gain: f64, seamless: bool) {
        if target
            .set_f64("volume-gain", if seamless { gain } else { -96. })
            .is_ok()
        {
            self.fade = Some(GainFade {
                gain,
                level: if seamless { 1. } else { 0. },
                last: None,
            });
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
        let Some(fade) = &mut self.fade else {
            return Ok(None);
        };
        if !ready || self.startup_hold || self.cache.is_suspended() {
            fade.last = None;
            return Ok(None);
        }
        let goal = if self.paused { 0. } else { 1. };
        if fade.level == goal {
            return Ok(None);
        }
        target.set_f64("volume-gain", fade.advance(now, self.paused))?;
        if fade.level == goal {
            fade.last = None;
            if self.paused {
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
        self.paused = paused;
        self.apply_with(target)
    }

    fn apply_with(&mut self, target: &impl PauseTarget) -> libmpv2::Result<()> {
        let paused = self.paused || self.startup_hold || self.is_suspended();
        if !paused {
            match std::mem::take(&mut self.cache) {
                CacheCap::Uncapped => {}
                CacheCap::Preload(cache) => cache.restore(target),
                CacheCap::Suspended(cache) => self.cache = CacheCap::Suspended(cache),
            }
        }
        if self.paused
            && !self.startup_hold
            && !self.is_suspended()
            && self.fade.as_ref().is_some_and(|fade| fade.level > 0.)
        {
            return Ok(());
        }
        target.set_bool("pause", paused)
    }

    pub fn suspend(&mut self, mpv: &Mpv) -> libmpv2::Result<bool> {
        self.suspend_with(mpv)
    }

    fn suspend_with(&mut self, target: &impl PauseTarget) -> libmpv2::Result<bool> {
        match std::mem::take(&mut self.cache) {
            CacheCap::Suspended(cache) => {
                self.cache = CacheCap::Suspended(cache);
                Ok(false)
            }
            CacheCap::Preload(cache) => {
                if let Err(error) = target.set_bool("pause", true) {
                    self.cache = CacheCap::Preload(cache);
                    return Err(error);
                }
                self.cache = CacheCap::Suspended(cache.tighten(target, Duration::ZERO));
                Ok(true)
            }
            CacheCap::Uncapped => {
                target.set_bool("pause", true)?;
                self.cache = CacheCap::Suspended(CacheReadAhead::limit(target, Duration::ZERO));
                Ok(true)
            }
        }
    }

    pub fn resume(&mut self, mpv: &Mpv, paused: bool) -> libmpv2::Result<()> {
        self.resume_with(mpv, paused)
    }

    fn resume_with(&mut self, target: &impl PauseTarget, paused: bool) -> libmpv2::Result<()> {
        match std::mem::take(&mut self.cache) {
            CacheCap::Suspended(cache) => cache.restore(target),
            other @ (CacheCap::Uncapped | CacheCap::Preload(_)) => self.cache = other,
        }
        self.paused = paused;
        self.apply_with(target)
    }

    pub fn set_startup_hold(&mut self, mpv: &Mpv, held: bool) -> libmpv2::Result<()> {
        self.set_startup_hold_with(mpv, held)
    }

    fn set_startup_hold_with(&mut self, target: &impl PauseTarget, held: bool) -> libmpv2::Result<()> {
        if self.startup_hold != held {
            self.startup_hold = held;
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
        fail_pause: RefCell<bool>,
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
                fail_pause: RefCell::new(false),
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
            self.floats
                .borrow()
                .get(name)
                .copied()
                .ok_or(libmpv2::Error::Raw(-1))
        }

        fn set_f64(&self, name: &str, value: f64) -> libmpv2::Result<()> {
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
}
