use crate::time::Instant;

const MAX_EXTRAPOLATION: f64 = 0.22;
const SPEED_UP_HOLD: f64 = 0.15;
const CORRECTION_HORIZON: f64 = 0.35;
const SETTLE_HORIZON: f64 = 1.0;
const SMALL_PHASE_ERROR: f64 = 0.025;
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
            Some((prev.progress + SPEED_UP_HOLD * prev.rate).min(prev.limit))
        } else {
            prev.speed_up_at
        }
        .filter(|&target| self.progress < target);

        let horizon = if self.speed_up_at.is_some() {
            self.velocity = prev.velocity.min(prev.rate);
            self.limit = self.limit.min(
                (self.progress + MAX_EXTRAPOLATION * self.velocity.max(prev.rate)).max(self.anchor),
            );
            CORRECTION_HORIZON
        } else {
            let error = self.progress - self.anchor;
            let small = SMALL_PHASE_ERROR * self.rate.min(1.);
            let gentle = error.clamp(-small, small);
            let excess = error - gentle;
            let correction = gentle / SETTLE_HORIZON + excess / CORRECTION_HORIZON;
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
        assert_eq!(clock.position(at(340)), Some((limit, false)));
        clock.observe(10.1, true, 2., at(400));
        assert_eq!(clock.position(at(500)), Some((limit, false)));
        clock.observe(10.35, true, 2., at(510));
        assert_eq!(clock.position(at(510)), Some((limit, true)));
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

    #[test]
    fn realistic_mpv_cadence_with_slack_and_frame_lag_never_stalls() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        for rate in [0.5, 1., 1.5, 2.] {
            let mut mpv_clock = Clock::default();
            let frame_step = 1000. / 24.;
            let mut last = 10.;
            mpv_clock.observe(last, true, rate, at(0));
            let mut ui_clock = mpv_clock;
            let mut ui_ms = 0u64;
            let mut sample_ms = 0u64;
            for cycle in 0..80u64 {
                let interval = if cycle % 3 == 0 { 132 } else { 116 };
                let next_sample = sample_ms + interval;
                let delivered = next_sample + 16;
                for ms in (ui_ms + 8..delivered).step_by(8) {
                    let (pos, moving) = ui_clock.position(at(ms)).unwrap();
                    assert!(moving, "stalled at {ms}ms (rate={rate}, cycle={cycle})");
                    assert!(pos >= last - 1e-12, "moved backwards at {ms}ms (rate={rate})");
                    last = pos;
                }
                let (before, moving_before) = ui_clock.position(at(delivered)).unwrap();
                assert!(moving_before, "stalled at delivery {delivered}ms (rate={rate})");
                assert!(before >= last - 1e-12, "moved backwards at {delivered}ms (rate={rate})");
                let true_media = 10. + next_sample as f64 / 1000. * rate;
                let quantized_ms = ((true_media * 1000.) / frame_step).floor() * frame_step;
                let reported = quantized_ms / 1000.;
                mpv_clock.observe(reported, true, rate, at(next_sample));
                ui_clock = mpv_clock;
                let (after, moving) = ui_clock.position(at(delivered)).unwrap();
                assert!(moving, "stalled on sample delivery at {delivered}ms (rate={rate})");
                assert!(
                    (after - before).abs() < 0.002 * rate.max(1.),
                    "delivery jump too large at {delivered}ms (rate={rate}): {before} -> {after}"
                );
                assert!((after - (true_media + 0.016 * rate)).abs() < 0.08 * rate.max(1.));
                last = after;
                ui_ms = delivered;
                sample_ms = next_sample;
            }
        }
    }

    #[test]
    fn quantized_sampling_jitter_keeps_velocity_smooth() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut clock = Clock::default();
        clock.observe(10., true, 1., at(0));
        let mut prev = 10.;
        let mut min_step = f64::INFINITY;
        let mut max_step = 0.0_f64;
        for cycle in 1..=50u64 {
            let sample_ms = cycle * 100;
            for step in 1..=6u64 {
                let ms = (cycle - 1) * 100 + step * 16;
                let (pos, moving) = clock.position(at(ms)).unwrap();
                assert!(moving, "stalled at {ms}ms");
                let delta = pos - prev;
                assert!(delta > 0., "non-monotonic at {ms}ms");
                min_step = min_step.min(delta);
                max_step = max_step.max(delta);
                prev = pos;
            }
            let jitter = if cycle % 2 == 0 { 0.02 } else { -0.02 };
            let reported = 10. + sample_ms as f64 / 1000. + jitter;
            clock.observe(reported, true, 1., at(sample_ms));
            prev = clock.position(at(sample_ms)).unwrap().0;
        }
        let nominal = 0.016;
        assert!(
            min_step >= nominal * 0.94 && max_step <= nominal * 1.06,
            "velocity jitter too wide: min={min_step:.6}, max={max_step:.6}, nominal={nominal:.6}"
        );
    }

    #[test]
    fn slowing_then_speeding_up_while_stalled_never_jumps_backwards() {
        let mut clock = Clock::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        clock.observe(10.0, true, 3.0, at(0));
        clock.observe(10.0, true, 1.0, at(200));
        let before = clock.position(at(200)).unwrap().0;
        clock.observe(10.0, true, 2.0, at(200));
        let (after, moving) = clock.position(at(200)).unwrap();
        assert_eq!(after, before);
        assert!(!moving);
    }

    mod property_tests {
        use std::time::Duration;

        use crate::time::Instant;

        use proptest::prelude::*;

        use super::{Clock, MAX_FORWARD_GAP, Motion};

        #[derive(Clone, Copy, Debug)]
        enum ClockOp {
            Observe {
                dt_ms: u64,
                delta_pos_ms: i32,
                playing: bool,
                rate_centis: u16,
            },
            Query {
                dt_ms: u64,
            },
            Reset,
        }

        fn clock_op_strategy() -> impl Strategy<Value = ClockOp> {
            prop_oneof![
                6 => (0u64..=500, -50i32..=2000, any::<bool>(), 25u16..=300).prop_map(
                    |(dt_ms, delta_pos_ms, playing, rate_centis)| ClockOp::Observe {
                        dt_ms,
                        delta_pos_ms,
                        playing,
                        rate_centis,
                    },
                ),
                3 => (0u64..=1000).prop_map(|dt_ms| ClockOp::Query { dt_ms }),
                1 => Just(ClockOp::Reset),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn clock_stateful_invariants(
                initial_pos_ms in 0u64..=600_000,
                ops in prop::collection::vec(clock_op_strategy(), 1..=40),
            ) {
                let mut clock = Clock::default();
                let mut now = Instant::now();
                let mut media_pos = initial_pos_ms as f64 / 1000.0;
                let mut last_displayed: Option<f64> = None;
                let mut was_playing = false;
                let mut frozen_at: Option<f64> = None;

                for op in ops {
                    match op {
                        ClockOp::Observe { dt_ms, delta_pos_ms, playing, rate_centis } => {
                            now += Duration::from_millis(dt_ms);
                            media_pos = (media_pos + f64::from(delta_pos_ms) / 1000.0).max(0.0);
                            let rate = f64::from(rate_centis) / 100.0;
                            let before = clock.position(now);
                            clock.observe(media_pos, playing, rate, now);
                            let after = clock.position(now);
                            let (pos, moving) = after.unwrap();
                            prop_assert!(pos.is_finite());
                            if let Some(prev) = last_displayed {
                                prop_assert!(
                                    pos >= prev - 1e-12,
                                    "clock moved backwards: {prev} -> {pos}"
                                );
                            }
                            if let Some((before_pos, _)) = before {
                                prop_assert!(
                                    pos >= before_pos - 1e-12,
                                    "observe moved backwards: {before_pos} -> {pos}"
                                );
                                if was_playing && playing && media_pos - before_pos <= MAX_FORWARD_GAP {
                                    prop_assert!(
                                        (pos - before_pos).abs() <= 1e-12,
                                        "continuous handoff jumped: {before_pos} -> {pos}"
                                    );
                                }
                            }
                            if !playing {
                                prop_assert!(!moving);
                                frozen_at = Some(pos);
                            } else {
                                frozen_at = None;
                            }
                            let (far_pos, far_moving) =
                                clock.position(now + Duration::from_secs(100)).unwrap();
                            prop_assert!(far_pos.is_finite());
                            prop_assert!(!far_moving);
                            prop_assert!(far_pos >= pos - 1e-12);

                            last_displayed = Some(pos);
                            was_playing = playing;
                        }
                        ClockOp::Query { dt_ms } => {
                            now += Duration::from_millis(dt_ms);
                            if let Some((pos, moving)) = clock.position(now) {
                                prop_assert!(pos.is_finite());
                                if let Some(prev) = last_displayed {
                                    prop_assert!(
                                        pos >= prev - 1e-12,
                                        "query moved backwards: {prev} -> {pos}"
                                    );
                                }
                                if let Some(frozen) = frozen_at {
                                    prop_assert_eq!(pos, frozen);
                                    prop_assert!(!moving);
                                }
                                last_displayed = Some(pos);
                            } else {
                                prop_assert_eq!(last_displayed, None);
                            }
                        }
                        ClockOp::Reset => {
                            clock.reset();
                            prop_assert_eq!(clock.position(now), None);
                            last_displayed = None;
                            was_playing = false;
                            frozen_at = None;
                        }
                    }
                }
            }

            #[test]
            fn stalled_clock_never_exceeds_ceiling_under_rate_and_jitter(
                initial_pos_ms in 0u64..=600_000,
                initial_rate_centis in 25u16..=300,
                steps in prop::collection::vec((0u64..=200, 0u32..=500, 25u16..=300), 1..=25),
            ) {
                let mut clock = Clock::default();
                let mut now = Instant::now();
                let base_pos = initial_pos_ms as f64 / 1000.0;
                clock.observe(base_pos, true, f64::from(initial_rate_centis) / 100.0, now);
                let (ceiling, far_moving) =
                    clock.position(now + Duration::from_secs(100)).unwrap();
                prop_assert!(!far_moving);

                let mut last_pos = base_pos;
                for (dt_ms, back_jitter_ms, rate_centis) in steps {
                    now += Duration::from_millis(dt_ms);
                    let jittered = (base_pos - f64::from(back_jitter_ms) / 1000.0).max(0.0);
                    let before = clock.position(now).unwrap().0;
                    clock.observe(jittered, true, f64::from(rate_centis) / 100.0, now);
                    let (after, _) = clock.position(now).unwrap();
                    prop_assert!(
                        after >= last_pos - 1e-12,
                        "stalled clock moved backwards: {last_pos} -> {after}"
                    );
                    prop_assert!(
                        (after - before).abs() <= 1e-12,
                        "stalled clock jumped: {before} -> {after}"
                    );
                    prop_assert!(after <= ceiling + 1e-12);
                    let (far_pos, far_moving) =
                        clock.position(now + Duration::from_secs(100)).unwrap();
                    prop_assert!(!far_moving);
                    prop_assert!(far_pos <= ceiling + 1e-12);
                    last_pos = after;
                }
            }

            #[test]
            fn motion_from_raw_validates_and_round_trips(
                progress in -1000.0f64..=1000.0,
                rate in 0.01f64..=10.0,
                anchor in -1000.0f64..=1000.0,
                velocity in 0.0f64..=10.0,
                limit in -1000.0f64..=1000.0,
                speed_up_at in prop::option::of(-1000.0f64..=1000.0),
            ) {
                let motion = Motion::from_raw(progress, rate, anchor, velocity, limit, speed_up_at);
                let motion = motion.unwrap();
                prop_assert_eq!(motion.progress(), progress);
                prop_assert_eq!(motion.rate(), rate);
                prop_assert_eq!(motion.anchor, anchor);
                prop_assert_eq!(motion.velocity, velocity);
                prop_assert_eq!(motion.limit, limit);
                prop_assert_eq!(motion.speed_up_at(), speed_up_at);

                for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                    prop_assert_eq!(
                        Motion::from_raw(bad, rate, anchor, velocity, limit, speed_up_at),
                        None
                    );
                    prop_assert_eq!(
                        Motion::from_raw(progress, bad, anchor, velocity, limit, speed_up_at),
                        None
                    );
                    prop_assert_eq!(
                        Motion::from_raw(progress, rate, bad, velocity, limit, speed_up_at),
                        None
                    );
                    prop_assert_eq!(
                        Motion::from_raw(progress, rate, anchor, bad, limit, speed_up_at),
                        None
                    );
                    prop_assert_eq!(
                        Motion::from_raw(progress, rate, anchor, velocity, bad, speed_up_at),
                        None
                    );
                    prop_assert_eq!(
                        Motion::from_raw(progress, rate, anchor, velocity, limit, Some(bad)),
                        None
                    );
                }
                prop_assert_eq!(
                    Motion::from_raw(progress, 0.0, anchor, velocity, limit, speed_up_at),
                    None
                );
                prop_assert_eq!(
                    Motion::from_raw(progress, -rate, anchor, velocity, limit, speed_up_at),
                    None
                );
                prop_assert_eq!(
                    Motion::from_raw(progress, rate, anchor, -0.01, limit, speed_up_at),
                    None
                );
            }
        }
    }
}
