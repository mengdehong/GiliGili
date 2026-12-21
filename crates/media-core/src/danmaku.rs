use std::time::{Duration, Instant};

const MAX_EXTRAPOLATION: f64 = 0.15;
const TRANSITION_EXTRAPOLATION: f64 = 0.35;
const MAX_PHASE_ERROR: f64 = 0.075;
const TRANSITION_PHASE_ERROR: f64 = 1.5;
const CORRECTION_HORIZON: f64 = 0.35;
const MAX_RATE_CORRECTION: f64 = 0.12;
const TRANSITION_MIN_VELOCITY_FACTOR: f64 = 0.4;
const TRANSITION_MAX_VELOCITY_FACTOR: f64 = 1.5;
const TRANSITION_MIN_DURATION: Duration = Duration::from_millis(350);
const TRANSITION_MAX_DURATION: Duration = Duration::from_millis(1500);
const SPEED_UP_PROGRESS_THRESHOLD: f64 = 0.06;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Clock {
    sample: Option<Sample>,
}

#[derive(Clone, Copy, PartialEq)]
struct Transition {
    started: Instant,
    peak_rate: f64,
    hold_rate: Option<(f64, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    position: f64,
    observed: Instant,
    playing: bool,
    rate: f64,
    anchor: f64,
    velocity: f64,
    transition: Option<Transition>,
}

impl Sample {
    fn project(&self, now: Instant) -> (f64, bool) {
        let elapsed = now.saturating_duration_since(self.observed).as_secs_f64();
        if let Some(transition) = self.transition {
            let max_extrapolation = if transition.hold_rate.is_some() {
                TRANSITION_EXTRAPOLATION
            } else {
                MAX_EXTRAPOLATION
            };
            let position = self.anchor + elapsed.min(max_extrapolation) * self.velocity;
            let moving = self.playing && elapsed < max_extrapolation && self.velocity > 0.;
            return (position, moving);
        }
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
        let mut transition = None;
        let mut slowing_initial = None;
        if let Some(sample) = self.sample {
            if (sample.position, sample.playing, sample.rate) == (position, playing, rate) {
                return;
            }

            let (projected, moving) = sample.project(observed);
            let error = (projected - position).abs();
            if playing && sample.playing {
                if sample.rate != rate {
                    let peak_rate = sample
                        .transition
                        .map_or(sample.rate, |current| current.peak_rate)
                        .max(sample.rate)
                        .max(rate);
                    let hold_rate = (rate > sample.rate)
                        .then_some((position, sample.velocity.min(sample.rate).max(0.01)));
                    if rate < sample.rate {
                        slowing_initial = Some((sample.rate + rate) * 0.5);
                    }
                    transition = Some(Transition { started: observed, peak_rate, hold_rate });
                } else if let Some(mut current) = sample.transition {
                    let threshold = SPEED_UP_PROGRESS_THRESHOLD * rate.min(1.);
                    if current.hold_rate.is_some_and(|(at, _)| position >= at + threshold) {
                        current.hold_rate = None;
                    }
                    let age = observed.saturating_duration_since(current.started);
                    if age < TRANSITION_MAX_DURATION
                        && (age < TRANSITION_MIN_DURATION
                            || current.hold_rate.is_some()
                            || error > MAX_PHASE_ERROR * 0.5 * rate)
                    {
                        transition = Some(current);
                    }
                }
            }

            if transition.is_some() {
                if error <= TRANSITION_PHASE_ERROR {
                    anchor = projected;
                } else {
                    transition = None;
                }
            } else if playing && moving && error <= MAX_PHASE_ERROR * rate {
                anchor = projected;
            }
        }

        let velocity = if !playing {
            0.
        } else if let Some(current) = transition {
            if let Some((_, hold_rate)) = current.hold_rate {
                hold_rate
            } else if let Some(initial) = slowing_initial
                && (position - anchor).abs() <= MAX_PHASE_ERROR * rate
            {
                initial
            } else {
                let min_velocity = rate * TRANSITION_MIN_VELOCITY_FACTOR;
                let max_velocity = current.peak_rate.max(rate * TRANSITION_MAX_VELOCITY_FACTOR);
                (rate + (position - anchor) / CORRECTION_HORIZON).clamp(min_velocity, max_velocity)
            }
        } else {
            let max_correction = MAX_RATE_CORRECTION * rate;
            let correction =
                ((position - anchor) / CORRECTION_HORIZON).clamp(-max_correction, max_correction);
            rate + correction
        };

        self.sample = Some(Sample {
            position,
            observed,
            playing,
            rate,
            anchor,
            velocity,
            transition,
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

    #[test]
    fn speed_up_freeze_and_recovery_stay_monotonic_and_continuous() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        clock.observe(5.9, true, 1., at(0));
        clock.observe(6.0, true, 1., at(100));
        let mut prev = clock.position(at(100)).unwrap().0;

        let samples = [
            (150, 6.05, 3.),
            (155, 6.05, 3.),
            (255, 6.05, 3.),
            (355, 6.15, 3.),
            (455, 6.45, 3.),
            (555, 6.75, 3.),
            (655, 7.05, 3.),
            (755, 7.35, 3.),
            (855, 7.65, 3.),
        ];
        let mut next = 0;
        for ms in (116..=860).step_by(16) {
            while next < samples.len() && samples[next].0 <= ms {
                let (at_ms, pos, rate) = samples[next];
                let before = clock.position(at(at_ms)).unwrap().0;
                clock.observe(pos, true, rate, at(at_ms));
                let (after, moving) = clock.position(at(at_ms)).unwrap();
                assert!(moving, "stalled at {at_ms}ms");
                assert!(
                    (after - before).abs() < 1e-9,
                    "jumped at {at_ms}ms: {before:.4} -> {after:.4}"
                );
                next += 1;
            }
            let (pos, moving) = clock.position(at(ms)).unwrap();
            assert!(moving, "stopped moving at {ms}ms");
            assert!(pos >= prev - 1e-9, "moved backwards at {ms}ms: {prev:.4} -> {pos:.4}");
            prev = pos;
        }
        let final_pos = clock.position(at(855)).unwrap().0;
        assert!((final_pos - 7.65).abs() < 0.06, "did not converge: {final_pos:.4} vs 7.65");
    }

    #[test]
    fn speed_down_forward_jump_absorbs_phase_error_smoothly() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        clock.observe(8.1, true, 3., at(0));
        let samples = [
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
        ];
        let mut prev = clock.position(at(0)).unwrap().0;
        let mut next = 0;
        for ms in (16..=1010).step_by(16) {
            while next < samples.len() && samples[next].0 <= ms {
                let (at_ms, pos, rate) = samples[next];
                let before = clock.position(at(at_ms)).unwrap().0;
                clock.observe(pos, true, rate, at(at_ms));
                let (after, moving) = clock.position(at(at_ms)).unwrap();
                assert!(moving, "stalled at {at_ms}ms");
                assert!(
                    (after - before).abs() < 1e-9,
                    "jumped at {at_ms}ms: {before:.4} -> {after:.4}"
                );
                next += 1;
            }
            let (pos, moving) = clock.position(at(ms)).unwrap();
            assert!(moving, "stopped moving at {ms}ms");
            assert!(pos >= prev - 1e-9, "moved backwards at {ms}ms: {prev:.4} -> {pos:.4}");
            prev = pos;
        }
        let final_pos = clock.position(at(1005)).unwrap().0;
        assert!((final_pos - 9.75).abs() < 0.06, "did not converge: {final_pos:.4} vs 9.75");
    }

    #[test]
    fn rapid_speed_toggle_stays_continuous_and_converges() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        clock.observe(5.0, true, 1., at(0));
        let samples = [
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
        ];
        let mut prev = clock.position(at(0)).unwrap().0;
        let mut next = 0;
        for ms in (16..=910).step_by(16) {
            while next < samples.len() && samples[next].0 <= ms {
                let (at_ms, pos, rate) = samples[next];
                let before = clock.position(at(at_ms)).unwrap().0;
                clock.observe(pos, true, rate, at(at_ms));
                let (after, moving) = clock.position(at(at_ms)).unwrap();
                assert!(moving, "stalled at {at_ms}ms");
                assert!(
                    (after - before).abs() < 1e-9,
                    "jumped at {at_ms}ms: {before:.4} -> {after:.4}"
                );
                next += 1;
            }
            let (pos, moving) = clock.position(at(ms)).unwrap();
            assert!(moving, "stopped moving at {ms}ms");
            assert!(pos >= prev - 1e-9, "moved backwards at {ms}ms: {prev:.4} -> {pos:.4}");
            prev = pos;
        }
        let final_pos = clock.position(at(905)).unwrap().0;
        assert!((final_pos - 6.15).abs() < 0.06, "did not converge: {final_pos:.4} vs 6.15");
    }

    #[test]
    fn speed_up_ignores_in_flight_frame_before_audio_freeze() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        clock.observe(1.0, true, 1., at(0));
        let samples = [
            (100, 1.100, 3.),
            (106, 1.116, 3.),
            (206, 1.116, 3.),
            (310, 1.216, 3.),
            (410, 1.516, 3.),
            (510, 1.816, 3.),
            (610, 2.116, 3.),
            (710, 2.416, 3.),
        ];
        let mut prev = clock.position(at(0)).unwrap().0;
        let mut next = 0;
        for ms in (16..=720).step_by(16) {
            while next < samples.len() && samples[next].0 <= ms {
                let (at_ms, pos, rate) = samples[next];
                let before = clock.position(at(at_ms)).unwrap().0;
                clock.observe(pos, true, rate, at(at_ms));
                let (after, moving) = clock.position(at(at_ms)).unwrap();
                assert!(moving, "stalled at {at_ms}ms");
                assert!(
                    (after - before).abs() < 1e-9,
                    "jumped at {at_ms}ms: {before:.4} -> {after:.4}"
                );
                next += 1;
            }
            let (pos, moving) = clock.position(at(ms)).unwrap();
            assert!(moving, "stopped moving at {ms}ms");
            assert!(pos >= prev - 1e-9, "moved backwards at {ms}ms: {prev:.4} -> {pos:.4}");
            prev = pos;
        }
        let final_pos = clock.position(at(710)).unwrap().0;
        assert!((final_pos - 2.416).abs() < 0.06, "did not converge: {final_pos:.4} vs 2.416");
    }
}
