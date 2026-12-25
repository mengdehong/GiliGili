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
pub struct PlaybackPause {
    fade: Option<GainFade>,
    pub(super) paused: bool,
    startup_hold: bool,
    suspended: Option<CacheReadAhead>,
    preload: Option<CacheReadAhead>,
}

impl PlaybackPause {
    pub(super) fn restore_cache(&self, mpv: &Mpv) {
        if let Some(cache) = &self.suspended {
            cache.restore(mpv);
        }
    }

    pub(super) fn is_suspended(&self) -> bool {
        self.suspended.is_some()
    }

    pub fn new(mpv: &Mpv, paused: bool, initial_read_ahead: Option<Duration>) -> Self {
        Self {
            paused,
            preload: initial_read_ahead.map(|limit| CacheReadAhead::limit(mpv, limit)),
            ..Self::default()
        }
    }

    pub fn begin_fade(&mut self, mpv: &Mpv, gain: f64, seamless: bool) {
        if mpv
            .set_property("volume-gain", if seamless { gain } else { -96. })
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
        let Some(fade) = &mut self.fade else {
            return Ok(None);
        };
        if !ready || self.startup_hold || self.suspended.is_some() {
            fade.last = None;
            return Ok(None);
        }
        let target = if self.paused { 0. } else { 1. };
        if fade.level == target {
            return Ok(None);
        }
        mpv.set_property("volume-gain", fade.advance(now, self.paused))?;
        if fade.level == target {
            fade.last = None;
            if self.paused {
                mpv.set_property("pause", true)?;
            }
            return Ok(None);
        }
        Ok(Some(now + Duration::from_millis(8)))
    }

    pub fn set_paused(&mut self, mpv: &Mpv, paused: bool) -> libmpv2::Result<()> {
        self.paused = paused;
        self.apply(mpv)
    }

    fn apply(&mut self, mpv: &Mpv) -> libmpv2::Result<()> {
        let paused = self.paused || self.startup_hold || self.is_suspended();
        if !paused && let Some(cache) = self.preload.take() {
            cache.restore(mpv);
        }
        if self.paused
            && !self.startup_hold
            && !self.is_suspended()
            && self.fade.as_ref().is_some_and(|fade| fade.level > 0.)
        {
            return Ok(());
        }
        mpv.set_property("pause", paused)
    }

    pub fn suspend(&mut self, mpv: &Mpv) -> libmpv2::Result<bool> {
        if self.is_suspended() {
            return Ok(false);
        }
        mpv.set_property("pause", true)?;
        self.suspended = Some(CacheReadAhead::limit(mpv, Duration::ZERO));
        Ok(true)
    }

    pub fn resume(&mut self, mpv: &Mpv, paused: bool) -> libmpv2::Result<()> {
        if let Some(cache) = self.suspended.take() {
            cache.restore(mpv);
        }
        self.paused = paused;
        self.apply(mpv)
    }

    pub fn set_startup_hold(&mut self, mpv: &Mpv, held: bool) -> libmpv2::Result<()> {
        if self.startup_hold != held {
            self.startup_hold = held;
            self.apply(mpv)?;
        }
        Ok(())
    }
}

struct CacheReadAhead([Option<f64>; 2]);

impl CacheReadAhead {
    const PROPERTIES: [&str; 2] = ["options/cache-secs", "options/demuxer-readahead-secs"];

    fn limit(mpv: &Mpv, limit: Duration) -> Self {
        Self(Self::PROPERTIES.map(|property| {
            let value: f64 = mpv.get_property(property).ok()?;
            mpv.set_property(property, value.min(limit.as_secs_f64())).ok()?;
            Some(value)
        }))
    }

    fn restore(&self, mpv: &Mpv) {
        for (property, value) in Self::PROPERTIES.into_iter().zip(self.0) {
            if let Some(value) = value
                && let Err(error) = mpv.set_property(property, value)
            {
                eprintln!("无法恢复播放缓冲设置（{property}：{error}）");
            }
        }
    }
}
