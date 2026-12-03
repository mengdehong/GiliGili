use std::time::Instant;

const MAX_EXTRAPOLATION: f64 = 0.15;
const MAX_PHASE_ERROR: f64 = 0.075;
const CORRECTION_HORIZON: f64 = 0.35;
const MAX_RATE_CORRECTION: f64 = 0.12;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Clock {
    sample: Option<Sample>,
}

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    position: f64,
    observed: Instant,
    playing: bool,
    rate: f64,
    anchor: f64,
    velocity: f64,
}

impl Sample {
    fn project(&self, now: Instant) -> (f64, bool) {
        let elapsed = now.saturating_duration_since(self.observed).as_secs_f64();
        let limit = self.position + MAX_EXTRAPOLATION * self.rate;
        let position = (self.anchor + elapsed.min(MAX_EXTRAPOLATION) * self.velocity).min(limit);
        let moving = self.playing && elapsed < MAX_EXTRAPOLATION && position < limit;
        (position, moving)
    }
}

impl Clock {
    pub fn reset(&mut self) {
        self.sample = None;
    }

    pub fn observe(&mut self, position: f64, playing: bool, rate: f64, observed: Instant) {
        let rate = rate.max(0.01);
        let mut anchor = position;
        if let Some(sample) = self.sample {
            if (sample.position, sample.playing, sample.rate) == (position, playing, rate) {
                return;
            }

            let (projected, moving) = sample.project(observed);
            if playing && moving && (projected - position).abs() <= MAX_PHASE_ERROR * rate {
                anchor = projected;
            }
        }

        let max_correction = MAX_RATE_CORRECTION * rate;
        let correction =
            ((position - anchor) / CORRECTION_HORIZON).clamp(-max_correction, max_correction);
        self.sample = Some(Sample {
            position,
            observed,
            playing,
            rate,
            anchor,
            velocity: if playing { rate + correction } else { 0. },
        });
    }

    pub fn position(&self, now: Instant) -> Option<(f64, bool)> {
        self.sample.map(|sample| sample.project(now))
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
            assert!(
                after >= before,
                "position went backwards from {before:.3} to {after:.3}"
            );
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
        assert_eq!(clock.position(at(410)), Some((10.35, true)));
    }

    #[test]
    fn playback_changes_and_seek_reset_reanchor() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10., true, 1., start);
        clock.observe(10.08, false, 1., at(100));
        assert_eq!(clock.position(at(100)), Some((10.08, false)));
        assert_eq!(clock.position(at(150)), Some((10.08, false)));
        clock.observe(10.08, true, 1., at(200));
        assert_eq!(clock.position(at(200)), Some((10.08, true)));
        clock.observe(20., true, 1., at(300));
        assert_eq!(clock.position(at(300)), Some((20., true)));

        clock.reset();
        assert_eq!(clock.position(at(310)), None);
        clock.observe(19.95, true, 1., at(320));
        assert_eq!(clock.position(at(320)), Some((19.95, true)));
    }
}
