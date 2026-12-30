#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

use crate::motion::{MAX_VISIBLE, Mode, Planner, Viewport};

const HEADER: usize = 8;
const LIVE_HEADER: usize = 9;
const LIVE_ACTIVE_STRIDE: usize = 6;
const STRIDE: usize = 4;
const MAX_COUNT: usize = HEADER + 800 * STRIDE;
const MAX_LIVE_COUNT: usize = LIVE_HEADER + MAX_VISIBLE * LIVE_ACTIVE_STRIDE + 800 * STRIDE;

pub fn motion(elapsed_ms: f64, position_ms: i64, rate: f32, active: bool, state: &mut [f64; 6]) -> i32 {
    use media_core::danmaku::Motion;
    if position_ms < 0 || !rate.is_finite() || rate <= 0. || !elapsed_ms.is_finite() || elapsed_ms < 0. {
        return -1;
    }
    let previous = if active {
        let [anchor_ms, velocity, limit_ms, progress_ms, prev_rate, speed_up_raw] = *state;
        let speed_up_at = speed_up_raw.is_finite().then_some(speed_up_raw / 1000.);
        let Some(prev) = Motion::from_raw(
            progress_ms / 1000.,
            prev_rate,
            anchor_ms / 1000.,
            velocity,
            limit_ms / 1000.,
            speed_up_at,
        ) else {
            return -1;
        };
        Some(prev)
    } else {
        None
    };
    let Some(sample) = Motion::observe(
        previous,
        elapsed_ms / 1000.,
        position_ms as f64 / 1000.,
        true,
        f64::from(rate),
    ) else {
        return 0;
    };
    *state = [
        sample.anchor * 1000.,
        sample.velocity,
        sample.limit * 1000.,
        sample.progress() * 1000.,
        sample.rate(),
        sample.speed_up_at().map_or(f64::NAN, |target| target * 1000.),
    ];
    1
}

pub fn valid_size(n: usize) -> bool {
    placement_size(n)
        || live_placement_size(n)
        || crate::subjects::valid_size(n)
        || crate::advanced::valid_size(n)
}

fn placement_size(n: usize) -> bool {
    (HEADER..=MAX_COUNT).contains(&n) && (n - HEADER).is_multiple_of(STRIDE)
}

fn live_placement_size(n: usize) -> bool {
    (LIVE_HEADER..=MAX_LIVE_COUNT).contains(&n) && (n - LIVE_HEADER).is_multiple_of(2)
}

pub fn plan(values: &mut [f64]) -> bool {
    if matches!(values.first(), Some(2.)) {
        return plan_live(values);
    }
    if matches!(values.first(), Some(3. | 4.)) {
        return crate::subjects::plan(values);
    }
    if matches!(values.first(), Some(&v) if v == crate::advanced::VERSION) {
        return crate::advanced::plan(values);
    }
    if !placement_size(values.len()) {
        return false;
    }
    let Some((header, rows)) = values.split_first_chunk_mut::<HEADER>() else {
        return false;
    };
    let [version, width, height, step, scroll_ms, fixed_ms, fixed_speed, massive] = *header;
    if version != 1. {
        return false;
    }
    let Some(mut planner) = Planner::new(Viewport {
        width,
        height,
        step,
        scroll_ms,
        fixed_ms,
        fixed_speed: fixed_speed == 1.,
        massive: massive == 1.,
    }) else {
        return false;
    };
    place_rows(&mut planner, rows)
}

fn plan_live(values: &mut [f64]) -> bool {
    if !live_placement_size(values.len()) {
        return false;
    }
    let Some((header, body)) = values.split_first_chunk_mut::<LIVE_HEADER>() else {
        return false;
    };
    let [
        version,
        width,
        height,
        step,
        scroll_ms,
        fixed_ms,
        fixed_speed,
        massive,
        active_raw,
    ] = *header;
    if version != 2.
        || !active_raw.is_finite()
        || active_raw < 0.
        || active_raw.fract() != 0.
        || active_raw > MAX_VISIBLE as f64
    {
        return false;
    }
    let active_count = active_raw as usize;
    let active_len = active_count * LIVE_ACTIVE_STRIDE;
    if body.len() < active_len || !(body.len() - active_len).is_multiple_of(STRIDE) {
        return false;
    }
    let Some(mut planner) = Planner::new(Viewport {
        width,
        height,
        step,
        scroll_ms,
        fixed_ms,
        fixed_speed: fixed_speed == 1.,
        massive: massive == 1.,
    }) else {
        return false;
    };
    let (active_rows, new_rows) = body.split_at_mut(active_len);
    for row in active_rows.as_chunks::<LIVE_ACTIVE_STRIDE>().0 {
        let [lane_raw, start_ms, end_ms, row_width, left, velocity] = *row;
        if !lane_raw.is_finite()
            || lane_raw < 0.
            || lane_raw.fract() != 0.
            || lane_raw >= MAX_VISIBLE as f64
            || !(0. ..=9_000_000_000_000.).contains(&start_ms)
            || !(0. ..=9_000_000_000_000.).contains(&end_ms)
        {
            return false;
        }
        let _ =
            planner.seed(lane_raw as usize, start_ms as u64, end_ms as u64, row_width, left, velocity);
    }
    place_rows(&mut planner, new_rows)
}

fn place_rows(planner: &mut Planner, rows: &mut [f64]) -> bool {
    for row in rows.as_chunks_mut::<STRIDE>().0 {
        let [time_ms, row_width, mode_raw, own_raw] = *row;
        let mode = match mode_raw {
            0. => Mode::Scroll,
            1. => Mode::Reverse,
            2. => Mode::Top,
            3. => Mode::Bottom,
            _ => return false,
        };
        if !(0. ..=9_000_000_000_000.).contains(&time_ms) {
            return false;
        }
        match planner.place(time_ms as u64, mode, row_width, own_raw == 1.) {
            Some(p) => *row = [p.left, p.y, p.velocity, p.duration_ms as f64],
            None => *row = [0., -1., 0., 0.],
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_motion_matches_the_desktop_clock_at_every_display_tick() {
        use media_core::{danmaku::Clock, time::Instant};
        use std::time::Duration;
        let epoch = Instant::now();
        let mut clock = Clock::default();
        let mut state = [0.; 6];
        let mut active = false;
        let mut sampled_ms = 0u64;
        for (ms, position, rate) in [
            (0, 1000, 1.),
            (58, 1050, 1.),
            (116, 1110, 2.),
            (174, 1110, 2.),
            (232, 1220, 2.),
            (290, 1340, 1.),
            (350, 7000, 2.),
        ] {
            let at = epoch + Duration::from_millis(ms);
            let age = if active { (ms - sampled_ms) as f64 } else { 0. };
            clock.observe(position as f64 / 1000., true, f64::from(rate), at);
            let status = motion(age, position, rate, active, &mut state);
            assert!(status >= 0);
            if status > 0 {
                active = true;
                sampled_ms = ms;
            }
            for elapsed in [0u64, 8, 16, 50, 149, 150, 500] {
                let tick = at + Duration::from_millis(elapsed);
                let desktop = clock.position(tick).unwrap().0;
                let android_age = (ms + elapsed - sampled_ms) as f64;
                let android = (state[0] + state[1] * android_age).min(state[2]);
                assert!((desktop * 1000. - android).abs() < 1e-6);
            }
        }
        assert_eq!(motion(0., 0, f32::INFINITY, false, &mut state), -1);
        assert_eq!(motion(0., -1, 1., false, &mut state), -1);
        assert_eq!(motion(-1., 0, 1., false, &mut state), -1);
    }

    #[test]
    fn native_motion_stays_continuous_across_zero_elapsed_and_jittery_samples() {
        let mut state = [0.; 6];
        assert_eq!(motion(0., 5000, 1., false, &mut state), 1);
        assert_eq!(state[0], 5000.);
        assert_eq!(motion(58., 5060, 1., true, &mut state), 1);
        let anchored = state[0];
        assert_eq!(motion(0., 5055, 1., true, &mut state), 0);
        assert_eq!(state[0], anchored);
        assert_eq!(motion(0., 5055, 2., true, &mut state), 1);
        assert_eq!(state[0], anchored);

        let mut jitter_state = [0.; 6];
        assert_eq!(motion(0., 10_000, 1., false, &mut jitter_state), 1);
        let mut sampled_ms = 0u64;
        let mut prev = 10_000.0;
        for step in 1..=60u64 {
            let now_ms = step * 50;
            let jitter = if step % 2 == 0 { 18 } else { -18 };
            let reported = 10_000 + now_ms as i64 + jitter;
            let age = (now_ms - sampled_ms) as f64;
            let status = motion(age, reported, 1., true, &mut jitter_state);
            assert!(status >= 0);
            if status > 0 {
                sampled_ms = now_ms;
            }
            for frame in [8u64, 16, 24, 32, 40, 48] {
                let elapsed = (now_ms + frame - sampled_ms) as f64;
                let projected = (jitter_state[0] + jitter_state[1] * elapsed).min(jitter_state[2]);
                assert!(projected >= prev, "moved backwards at {now_ms}+{frame}ms");
                assert!(projected < jitter_state[2], "stalled at {now_ms}+{frame}ms");
                prev = projected;
            }
        }
    }

    #[test]
    fn wire_round_trip_marks_only_the_overlapping_row() {
        let mut a = [
            1., 1000., 80., 40., 7000., 4000., 0., 0., 100., 80., 2., 0., 100., 120., 3., 0., 100.,
            120., 0., 0., 4200., 200., 1., 0.,
        ];
        assert!(plan(&mut a));
        assert_eq!(a[8..12], [460., 0., 0., 4000.]);
        assert_eq!(a[12..16], [440., 40., 0., 4000.]);
        assert_eq!(a[17], -1.);
        assert_eq!(a[20], -200.);
        assert!(a[22] > 0.);
        assert_eq!(a[23], 7000.);
    }

    #[test]
    fn reject_malformed_buffers_before_reading_any_record() {
        assert!(!plan(&mut []));
        assert!(!plan(&mut [1.; HEADER + 1]));
        assert!(!plan(&mut [1.; MAX_COUNT + STRIDE]));
        assert!(!plan(&mut [1., f64::NAN, 80., 40., 7000., 4000., 0., 0.]));
        assert!(!plan(&mut [1., 700., 80., 40., 7000., 4000., 0., 0., -4., 500., 0., 0.]));
        assert!(!plan(&mut [2., 1000., 80., 40., 7000., 4000., 0., 0., 1.]));
    }

    #[test]
    fn live_v2_batch_avoids_seeded_active_lanes_without_disturbing_them() {
        let mut first = [2., 1000., 80., 40., 7000., 4000., 0., 0., 0., 1000., 120., 0., 0.];
        assert!(plan(&mut first));
        assert_eq!(first[9], 1000.);
        assert_eq!(first[10], 0.);
        assert!(first[11] < 0.);
        assert_eq!(first[12], 7000.);

        let mut second = [
            2., 1000., 80., 40., 7000., 4000., 0., 0., 1., 0., 1000., 8000., 120., first[9], first[11],
            1200., 120., 0., 0.,
        ];
        assert!(plan(&mut second));
        assert_eq!(second[15], 1000.);
        assert_eq!(second[16], 40.);
        assert!(second[17] < 0.);
        assert_eq!(second[18], 7000.);
    }
}
