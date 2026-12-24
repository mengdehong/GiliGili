use std::time::Instant;

const MAX_EXTRAPOLATION: f64 = 0.15;
const CORRECTION_HORIZON: f64 = 0.35;
const MIN_RATE_FACTOR: f64 = 0.4;
const MAX_FORWARD_GAP: f64 = 1.5;

/// A bounded linear segment of the comment clock, in media seconds per
/// wall-clock second. Native compositors can evaluate it on display ticks
/// without crossing a language boundary on every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    progress: f64,
    rate: f64,
    pub anchor: f64,
    pub velocity: f64,
    pub limit: f64,
    speed_up_at: Option<f64>,
}

impl Motion {
    pub fn from_raw(
        progress: f64,
        rate: f64,
        anchor: f64,
        velocity: f64,
        limit: f64,
        speed_up_at: Option<f64>,
    ) -> Option<Self> {
        if !progress.is_finite()
            || !rate.is_finite()
            || rate <= 0.
            || !anchor.is_finite()
            || !velocity.is_finite()
            || velocity < 0.
            || !limit.is_finite()
            || speed_up_at.is_some_and(|target| !target.is_finite())
        {
            return None;
        }
        Some(Self {
            progress,
            rate,
            anchor,
            velocity,
            limit,
            speed_up_at,
        })
    }

    pub fn progress(self) -> f64 {
        self.progress
    }

    pub fn rate(self) -> f64 {
        self.rate
    }

    pub fn speed_up_at(self) -> Option<f64> {
        self.speed_up_at
    }

    pub fn observe(
        previous: Option<Self>,
        elapsed: f64,
        position: f64,
        playing: bool,
        rate: f64,
    ) -> Option<Self> {
        let rate = rate.max(0.01);
        let mut next = Self {
            progress: position,
            rate,
            anchor: position,
            velocity: if playing { rate } else { 0. },
            limit: position + MAX_EXTRAPOLATION * rate,
            speed_up_at: None,
        };
        if let Some(prev) = previous {
            if position <= prev.progress && playing == (prev.velocity > 0.) && rate == prev.rate {
                return None;
            }
            next.follow(prev, elapsed.max(0.));
        }
        Some(next)
    }

    fn follow(&mut self, prev: Self, elapsed: f64) {
        let (projected, _) = prev.project(elapsed);
        if self.progress - projected > MAX_FORWARD_GAP {
            return;
        }

        self.progress = self.progress.max(prev.progress);
        let advance = self.progress - prev.progress;
        self.limit = if advance > 0. {
            self.limit.max(prev.limit + MIN_RATE_FACTOR * advance)
        } else {
            prev.limit
        };
        self.anchor = projected;
        if self.velocity == 0. {
            if prev.velocity == 0. && advance > 0. {
                self.anchor = projected.max(self.progress);
            }
            return;
        }

        self.speed_up_at = if prev.velocity == 0. || self.rate < prev.rate {
            None
        } else if self.rate > prev.rate {
            Some(prev.limit)
        } else {
            prev.speed_up_at
        }
        .filter(|&target| self.progress < target);

        let horizon = if self.speed_up_at.is_some() {
            self.velocity = prev.velocity.min(prev.rate);
            CORRECTION_HORIZON
        } else {
            let correction = (self.progress - self.anchor) / CORRECTION_HORIZON;
            self.velocity = (self.rate + correction).clamp(self.rate * MIN_RATE_FACTOR, self.rate * 2.);
            MAX_EXTRAPOLATION
        };
        self.limit = self.limit.min(self.progress.max(self.anchor + horizon * self.velocity));
    }

    pub fn project(self, elapsed: f64) -> (f64, bool) {
        let position = (self.anchor + elapsed.max(0.) * self.velocity).min(self.limit);
        (position, self.velocity > 0. && position < self.limit)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Clock {
    sample: Option<Sample>,
}

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    observed: Instant,
    motion: Motion,
}

impl Clock {
    pub fn reset(&mut self) {
        self.sample = None;
    }

    pub fn observe(&mut self, position: f64, playing: bool, rate: f64, observed: Instant) {
        let elapsed = self
            .sample
            .map_or(0., |prev| observed.saturating_duration_since(prev.observed).as_secs_f64());
        if let Some(motion) =
            Motion::observe(self.sample.map(|prev| prev.motion), elapsed, position, playing, rate)
        {
            self.sample = Some(Sample { observed, motion });
        }
    }

    pub fn position(&self, now: Instant) -> Option<(f64, bool)> {
        self.sample.map(|sample| {
            sample
                .motion
                .project(now.saturating_duration_since(sample.observed).as_secs_f64())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn late_quantized_samples_keep_playback_moving_forward() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let mut reported = 10.;
        clock.observe(reported, true, 1., start);
        for elapsed in [0, 100, 200] {
            let at = start + Duration::from_millis(elapsed);
            let (before, _) = clock.position(at + Duration::from_millis(99)).unwrap();
            reported += 0.08;
            let observed = at + Duration::from_millis(100);
            clock.observe(reported, true, 1., observed);
            let (after, _) = clock.position(observed).unwrap();
            assert!(after >= before, "position went backwards from {before:.3} to {after:.3}");
        }
    }

    #[test]
    fn changing_rate_preserves_the_continuous_position() {
        let mut clock = Clock::default();
        let start = Instant::now();
        clock.observe(10., true, 1., start);
        let changed_at = start + Duration::from_millis(100);
        let before = clock.position(changed_at).unwrap().0;
        clock.observe(10.08, true, 2., changed_at);
        let after = clock.position(changed_at).unwrap().0;
        assert_eq!(after, before);
    }

    #[test]
    fn projection_stops_at_the_extrapolation_limit() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 2., start);
        clock.observe(10.1, true, 2., at(100));

        let limit = 10.1 + MAX_EXTRAPOLATION * 2.;
        assert_eq!(clock.position(at(240)), Some((limit, false)));
        clock.observe(10.1, true, 2., at(300));
        assert_eq!(clock.position(at(400)), Some((limit, false)));
        clock.observe(10.35, true, 2., at(410));
        assert_eq!(clock.position(at(410)), Some((limit, true)));
    }

    #[test]
    fn playback_changes_and_seek_reset_reanchor() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 1., start);
        clock.observe(10.08, false, 1., at(100));
        assert_eq!(clock.position(at(100)), Some((10.1, false)));
        assert_eq!(clock.position(at(150)), Some((10.1, false)));
        clock.observe(10.08, true, 1., at(200));
        assert_eq!(clock.position(at(200)), Some((10.1, true)));
        clock.observe(20., true, 1., at(300));
        assert_eq!(clock.position(at(300)), Some((20., true)));

        clock.reset();
        assert_eq!(clock.position(at(310)), None);
        clock.observe(19.95, true, 1., at(320));
        assert_eq!(clock.position(at(320)), Some((19.95, true)));
    }

    #[test]
    fn rate_changes_and_position_jitter_cannot_extend_a_stalled_clock() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 1., start);
        let limit = clock.position(at(1000)).unwrap().0;
        for i in 1..=80 {
            let now = at(i * 50);
            let (position, rate) = if i % 2 == 0 { (10., 1.) } else { (9.99, 3.) };
            let before = clock.position(now).unwrap().0;
            clock.observe(position, true, rate, now);
            let (after, moving) = clock.position(now).unwrap();
            assert_eq!(after, before);
            assert!(after <= limit, "advanced to {after} past {limit}");
            if i >= 10 {
                assert!(!moving);
            }
        }
        clock.observe(10.05, true, 1., at(4100));
        assert_eq!(clock.position(at(4100)), Some((limit, true)));
    }

    #[test]
    fn slowing_after_a_freeze_converges_without_a_deadline_jump() {
        for slow in [0.25, 0.5, 1.] {
            let mut clock = Clock::default();
            let start = Instant::now();
            let at = |ms| start + Duration::from_millis(ms);
            clock.observe(10., true, 2., start);
            clock.observe(10.2, true, 3., at(100));
            let mut lead = clock.position(at(450)).unwrap().0 - 10.2;
            for i in 0..=60 {
                let now = at(450 + i * 100);
                let position = 10.2 + i as f64 * slow * 0.1;
                let before = clock.position(now).unwrap().0;
                clock.observe(position, true, slow, now);
                let after = clock.position(now).unwrap().0;
                assert_eq!(after, before, "jump at sample {i} with rate {slow}");
                let error = after - position;
                assert!(error >= -1e-9 && error <= lead + 1e-9);
                lead = error;
            }
            assert!(lead < 0.001);
        }
    }

    #[test]
    fn pause_freezes_the_displayed_position_until_progress_resumes() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 2.5, start);
        clock.observe(10.25, true, 3., at(100));
        let frozen = clock.position(at(400)).unwrap().0;
        clock.observe(10.25, false, 3., at(400));
        assert_eq!(clock.position(at(800)), Some((frozen, false)));
        clock.observe(10.25, true, 1., at(800));
        assert_eq!(clock.position(at(800)).unwrap().0, frozen);
        clock.observe(10.35, true, 1., at(900));
        assert!(clock.position(at(900)).unwrap().0 >= frozen);
    }

    #[test]
    fn pausing_during_catch_up_preserves_the_remaining_error() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 1., start);
        clock.observe(10.5, true, 1., at(100));
        let frozen = clock.position(at(150)).unwrap().0;
        assert!(frozen < 10.5);
        clock.observe(10.5, false, 1., at(150));
        assert_eq!(clock.position(at(500)), Some((frozen, false)));
        clock.observe(10.5, true, 1., at(500));
        assert_eq!(clock.position(at(500)), Some((frozen, true)));
        assert!(clock.position(at(550)).unwrap().0 > frozen + 0.05);
    }

    fn assert_continuous(samples: &[(u64, f64, f64)]) {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let (mut last_ms, mut last_position, rate) = samples[0];
        clock.observe(last_position, true, rate, at(last_ms));
        for &(ms, position, rate) in &samples[1..] {
            for frame in (last_ms..ms).step_by(16) {
                let (current, moving) = clock.position(at(frame)).unwrap();
                assert!(moving, "stalled at {frame}ms");
                assert!(current >= last_position, "moved backwards at {frame}ms");
                last_position = current;
            }
            let before = clock.position(at(ms)).unwrap().0;
            clock.observe(position, true, rate, at(ms));
            let (after, moving) = clock.position(at(ms)).unwrap();
            assert!(moving, "stalled at {ms}ms");
            assert_eq!(after, before, "jumped at {ms}ms");
            last_ms = ms;
        }
        let (_, target, _) = *samples.last().unwrap();
        let final_position = clock.position(at(last_ms)).unwrap().0;
        assert!(
            (final_position - target).abs() < 0.06,
            "did not converge: {final_position} vs {target}"
        );
    }

    #[test]
    fn speed_up_freeze_and_recovery_stay_monotonic_and_continuous() {
        assert_continuous(&[
            (0, 5.9, 1.),
            (100, 6.0, 1.),
            (150, 6.05, 3.),
            (155, 6.05, 3.),
            (255, 6.05, 3.),
            (355, 6.15, 3.),
            (455, 6.45, 3.),
            (555, 6.75, 3.),
            (655, 7.05, 3.),
            (755, 7.35, 3.),
            (855, 7.65, 3.),
        ]);
    }

    #[test]
    fn speed_down_forward_jump_absorbs_phase_error_smoothly() {
        assert_continuous(&[
            (0, 8.1, 3.),
            (100, 8.40, 1.),
            (105, 8.40, 1.),
            (205, 8.95, 1.),
            (305, 9.05, 1.),
            (405, 9.15, 1.),
            (505, 9.25, 1.),
            (605, 9.35, 1.),
            (705, 9.45, 1.),
            (805, 9.55, 1.),
            (905, 9.65, 1.),
            (1005, 9.75, 1.),
        ]);
    }

    #[test]
    fn rapid_speed_toggle_stays_continuous_and_converges() {
        assert_continuous(&[
            (0, 5.0, 1.),
            (100, 5.10, 3.),
            (200, 5.10, 3.),
            (300, 5.10, 1.),
            (305, 5.55, 1.),
            (405, 5.65, 1.),
            (505, 5.75, 1.),
            (605, 5.85, 1.),
            (705, 5.95, 1.),
            (805, 6.05, 1.),
            (905, 6.15, 1.),
        ]);
    }

    #[test]
    fn speed_up_ignores_in_flight_frame_before_audio_freeze() {
        assert_continuous(&[
            (0, 1.0, 1.),
            (100, 1.100, 3.),
            (106, 1.116, 3.),
            (206, 1.116, 3.),
            (310, 1.216, 3.),
            (410, 1.516, 3.),
            (510, 1.816, 3.),
            (610, 2.116, 3.),
            (710, 2.416, 3.),
        ]);
    }
}
