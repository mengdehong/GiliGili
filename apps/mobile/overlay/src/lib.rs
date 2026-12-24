//! One synchronous call per measured window or mask update. Motion follows
//! a short segment from the shared player clock between media observations.
//! The app links this into its existing native library. The isolated Android
//! benchmark links the same routines without loading NSH or application state.
use danmaku_core::motion::{Mode, Planner, Viewport};

#[cfg(any(test, target_os = "android", target_os = "ios", target_os = "tvos"))]
pub mod picture;
pub mod subjects;

// Supply one bounded trajectory to the native compositor. It evaluates
// positions locally, without owning a pointer to a Rust clock.
// State layout: [anchorMs, velocity, limitMs, progressMs, rate, speedUpAtMs].
// Returns 1 when state was updated, 0 when the sample was ignored, -1 on invalid input.
#[cfg(any(test, target_os = "android"))]
fn motion(elapsed_ms: f64, position_ms: i64, rate: f32, active: bool, state: &mut [f64; 6]) -> i32 {
    use media_core::danmaku::Motion;
    if position_ms < 0
        || !rate.is_finite()
        || rate <= 0.
        || !elapsed_ms.is_finite()
        || elapsed_ms < 0.
    {
        return -1;
    }
    let previous = if active {
        let speed_up_at = state[5].is_finite().then_some(state[5] / 1000.);
        let Some(prev) = Motion::from_raw(
            state[3] / 1000.,
            state[4],
            state[0] / 1000.,
            state[1],
            state[2] / 1000.,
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
        sample
            .speed_up_at()
            .map_or(f64::NAN, |target| target * 1000.),
    ];
    1
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_lab_VideoOverlay_nextMotion(
    env: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    elapsed_ms: f64,
    position_ms: i64,
    rate: f32,
    active: jni::sys::jboolean,
    data: jni::objects::JDoubleArray<'_>,
) -> jni::sys::jint {
    let mut state = [0.; 6];
    if env.get_array_length(&data).ok() != Some(6)
        || env.get_double_array_region(&data, 0, &mut state).is_err()
    {
        return -1;
    }
    let status = motion(elapsed_ms, position_ms, rate, active != 0, &mut state);
    if status > 0 && env.set_double_array_region(&data, 0, &state).is_err() {
        return -1;
    }
    status
}

const HEADER: usize = 8;
const STRIDE: usize = 4;
const MAX_COUNT: usize = HEADER + 800 * STRIDE;

#[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos"))]
fn valid_size(n: usize) -> bool {
    placement_size(n) || subjects::valid_size(n)
}

fn placement_size(n: usize) -> bool {
    (HEADER..=MAX_COUNT).contains(&n) && (n - HEADER).is_multiple_of(STRIDE)
}

/// V1 header = [version, width, usableHeight, laneHeight, scrollMs,
/// fixedMs, fixedSpeed, massive]. Each row [timeMs, width, mode, own]
/// becomes [left, y, speed, durationMs]. A negative y means no lane.
/// Coordinates are relative to the fitted picture, in native units.
pub fn plan(values: &mut [f64]) -> bool {
    if matches!(values.first(), Some(3. | 4.)) {
        return subjects::plan(values);
    }
    if !placement_size(values.len()) || values[0] != 1. {
        return false;
    }
    let Some(mut planner) = Planner::new(Viewport {
        width: values[1],
        height: values[2],
        step: values[3],
        scroll_ms: values[4],
        fixed_ms: values[5],
        fixed_speed: values[6] == 1.,
        massive: values[7] == 1.,
    }) else {
        return false;
    };
    for row in values[HEADER..].as_chunks_mut::<STRIDE>().0 {
        let mode = match row[2] {
            0. => Mode::Scroll,
            1. => Mode::Reverse,
            2. => Mode::Top,
            3. => Mode::Bottom,
            _ => return false,
        };
        if !(0. ..=9_000_000_000_000.).contains(&row[0]) {
            return false;
        }
        match planner.place(row[0] as u64, mode, row[1], row[3] == 1.) {
            Some(p) => row.copy_from_slice(&[p.left, p.y, p.velocity, p.duration_ms as f64]),
            None => row.copy_from_slice(&[0., -1., 0., 0.]),
        }
    }
    true
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_lab_VideoOverlay_layoutBatch(
    env: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    data: jni::objects::JDoubleArray<'_>,
) -> jni::sys::jboolean {
    let Ok(n) = env.get_array_length(&data) else {
        return 0;
    };
    if !valid_size(n as usize) {
        return 0;
    }
    // Do not pin the Java heap or enter a JNI critical section during planning.
    let mut copy = vec![0.; n as usize];
    (env.get_double_array_region(&data, 0, &mut copy).is_ok()
        && plan(&mut copy)
        && env.set_double_array_region(&data, 0, &copy).is_ok()) as u8
}

/// # Safety
/// The caller passes the exclusive writable buffer of `count` initialized
/// doubles, aligned and valid until this synchronous function returns.
#[cfg(any(target_os = "ios", target_os = "tvos"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lab_plan_comments(values: *mut f64, count: usize) -> i32 {
    if !valid_size(count) || values.is_null() || !values.is_aligned() {
        return 0;
    }
    // SAFETY: provided by Swift's withUnsafeMutableBufferPointer scope.
    plan(unsafe { std::slice::from_raw_parts_mut(values, count) }) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_motion_matches_the_desktop_clock_at_every_display_tick() {
        use media_core::danmaku::Clock;
        use std::time::{Duration, Instant};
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
        assert!(!plan(&mut [
            1., 700., 80., 40., 7000., 4000., 0., 0., -4., 500., 0., 0.
        ]));
    }
}
