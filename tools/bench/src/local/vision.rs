use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnsetMethod {
    CrcBarcodePts,
    SustainedWindowMotionPts,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Visual {
    pub onset_method: OnsetMethod,
    pub first_presentation_host_ns: u64,
    pub time_to_first_frame_ms: Option<f64>,
    pub first_observed_frame: Option<u16>,
    #[serde(default)]
    pub steady_first_frame: Option<u16>,
    #[serde(default)]
    pub steady_last_frame: Option<u16>,
    #[serde(default)]
    pub steady_start_host_ns: Option<u64>,
    #[serde(default)]
    pub steady_end_host_ns: Option<u64>,
    pub source_fps: f64,
    pub rendered_fps: Option<f64>,
    pub unique_frames: Option<usize>,
    pub frame_interval_p50_ms: Option<f64>,
    pub frame_interval_p95_ms: Option<f64>,
    pub frame_interval_max_ms: Option<f64>,
    pub missed_frames: Option<u32>,
    pub missed_frames_pct: Option<f64>,
    pub backward_jumps: Option<usize>,
    pub observed_in_gap_frames: Option<u32>,
    pub steady_window_secs: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaptureQuality {
    pub callbacks: usize,
    pub complete_frames: usize,
    pub valid_barcode_frames: Option<usize>,
    pub capture_gaps: usize,
    pub gap_threshold_ms: f64,
    pub max_callback_gap_ms: Option<f64>,
    pub max_pts_gap_ms: Option<f64>,
    pub callback_delay_p95_ms: Option<f64>,
    pub capture_cpu_pct: Option<f64>,
    pub vision_cpu_pct: Option<f64>,
    pub capture_window_coverage_pct: f64,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Serialize)]
pub struct Frame {
    pub pts: u64,
    pub callback_ns: u64,
    pub capture_cpu_ns: u64,
    pub vision_cpu_ns: u64,
    pub status: i32,
    pub barcode: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fullscreen_video_fit: Option<bool>,
    pub motion: bool,
}

#[cfg(any(target_os = "macos", test))]
pub const NS_PER_MS: f64 = 1_000_000.0;
#[cfg(any(target_os = "macos", test))]
pub const NS_PER_SEC: u64 = 1_000_000_000;

#[cfg(any(target_os = "macos", test))]
fn quantile(values: &[f64], q: f64) -> Option<f64> {
    let index = ((values.len() as f64 * q).ceil() as usize).saturating_sub(1);
    values.get(index).copied()
}

#[cfg(target_os = "macos")]
pub fn onset(frames: &[Frame], t0: u64, frame_count: Option<u32>) -> Option<u64> {
    let frames = frames.iter().filter(|f| f.pts >= t0);
    if let Some(count) = frame_count {
        let mut pending = None;
        for f in frames {
            let Some(id) = f.barcode.filter(|id| u32::from(*id) < count) else {
                continue;
            };
            if let Some((pts, prev)) = pending
                && f.pts - pts < 450_000_000
                && id >= prev
            {
                if id > prev && id - prev <= 20 {
                    return Some(pts);
                }
                if id == prev {
                    continue;
                }
            }
            pending = Some((f.pts, id));
        }
        return None;
    }
    let mut consecutive = 0;
    let mut start = 0;
    let mut previous = 0;
    for f in frames.filter(|f| f.status == 0) {
        if f.motion {
            if consecutive == 0 || f.pts.saturating_sub(previous) > 150_000_000 {
                start = f.pts;
                consecutive = 0;
            }
            consecutive += 1;
            if consecutive >= 5 && f.pts - start >= 45_000_000 {
                return Some(start);
            }
        } else {
            consecutive = 0;
        }
        previous = f.pts;
    }
    None
}

#[cfg(any(target_os = "macos", test))]
pub fn summarize(
    frames: &[Frame],
    first: u64,
    steady: std::ops::Range<u64>,
    t0: Option<u64>,
    fps: f64,
    frame_count: Option<u32>,
    capture_hz: u32,
) -> (Visual, CaptureQuality) {
    let duration_ns = steady.end - steady.start;
    let first_observed_frame = frames.iter().find(|f| f.pts == first).and_then(|f| f.barcode);
    let frames = frames.iter().filter(|f| steady.contains(&f.pts)).collect::<Vec<_>>();
    let gap_threshold = 1.5 * NS_PER_SEC as f64 / f64::from(capture_hz);
    let interval = |a: u64, b: u64| b.saturating_sub(a) as f64;
    let callbacks = frames
        .windows(2)
        .map(|f| interval(f[0].callback_ns, f[1].callback_ns))
        .collect::<Vec<_>>();
    let pts = frames
        .windows(2)
        .map(|f| interval(f[0].pts, f[1].pts))
        .collect::<Vec<_>>();
    let delays = frames
        .iter()
        .map(|f| interval(f.pts, f.callback_ns) / NS_PER_MS)
        .collect::<Vec<_>>();
    let mut delays = delays;
    delays.sort_by(f64::total_cmp);
    let bounds = frames.first().zip(frames.last());
    let cpu = |clock: fn(&Frame) -> u64| {
        bounds.and_then(|(a, b)| {
            let elapsed = interval(a.callback_ns, b.callback_ns);
            (elapsed > 0.0).then(|| interval(clock(a), clock(b)) / elapsed * 100.0)
        })
    };
    let quality = CaptureQuality {
        callbacks: frames.len(),
        complete_frames: frames.iter().filter(|f| f.status == 0).count(),
        valid_barcode_frames: frame_count.map(|count| {
            frames
                .iter()
                .filter(|f| f.barcode.is_some_and(|id| u32::from(id) < count))
                .count()
        }),
        capture_gaps: callbacks.iter().filter(|n| **n > gap_threshold).count(),
        gap_threshold_ms: gap_threshold / NS_PER_MS,
        max_callback_gap_ms: callbacks.into_iter().max_by(f64::total_cmp).map(|n| n / NS_PER_MS),
        max_pts_gap_ms: pts.into_iter().max_by(f64::total_cmp).map(|n| n / NS_PER_MS),
        callback_delay_p95_ms: quantile(&delays, 0.95),
        capture_cpu_pct: cpu(|f| f.capture_cpu_ns),
        vision_cpu_pct: cpu(|f| f.vision_cpu_ns),
        capture_window_coverage_pct: bounds.map_or(0.0, |(a, b)| {
            (interval(a.pts, b.pts) + NS_PER_SEC as f64 / f64::from(capture_hz)).min(duration_ns as f64)
                / duration_ns as f64
                * 100.0
        }),
    };
    let seconds = duration_ns as f64 / NS_PER_SEC as f64;
    let sequence = frame_count.map(|count| {
        frames
            .iter()
            .filter_map(|f| Some((*f, f.barcode.filter(|id| u32::from(*id) < count)?)))
            .collect::<Vec<_>>()
    });
    let mut intervals = Vec::new();
    let (mut missed, mut ambiguous, mut backward, mut unique) = (0, 0, 0, 0);
    if let Some(sequence) = &sequence {
        let mut last = None;
        let mut callbacks_idx = 0;
        for &(f, id) in sequence {
            if let Some((p, previous)) = last {
                let p: &Frame = p;
                if id == previous {
                    continue;
                }
                if id < previous {
                    backward += 1;
                    continue;
                }
                intervals.push(interval(p.pts, f.pts) / NS_PER_MS);
                let skipped = u32::from(id - previous - 1);
                missed += skipped;
                let mut gap = false;
                while callbacks_idx + 1 < frames.len() && frames[callbacks_idx + 1].pts <= f.pts {
                    let a = frames[callbacks_idx];
                    let b = frames[callbacks_idx + 1];
                    gap |= a.pts >= p.pts
                        && (interval(a.callback_ns, b.callback_ns) > gap_threshold
                            || interval(a.pts, b.pts) > gap_threshold);
                    callbacks_idx += 1;
                }
                if gap {
                    ambiguous += skipped;
                }
            }
            last = Some((f, id));
            unique += 1;
        }
    }
    intervals.sort_by(f64::total_cmp);
    let stamped = sequence.is_some();
    let visual = Visual {
        onset_method: if stamped {
            OnsetMethod::CrcBarcodePts
        } else {
            OnsetMethod::SustainedWindowMotionPts
        },
        first_presentation_host_ns: first,
        time_to_first_frame_ms: t0.filter(|t| *t <= first).map(|t| interval(t, first) / NS_PER_MS),
        first_observed_frame,
        steady_first_frame: sequence.as_ref().and_then(|s| s.first()).map(|(_, id)| *id),
        steady_last_frame: sequence.as_ref().and_then(|s| s.last()).map(|(_, id)| *id),
        steady_start_host_ns: Some(steady.start),
        steady_end_host_ns: Some(steady.end),
        source_fps: fps,
        rendered_fps: stamped.then(|| unique as f64 / seconds),
        unique_frames: stamped.then_some(unique),
        frame_interval_p50_ms: quantile(&intervals, 0.5),
        frame_interval_p95_ms: quantile(&intervals, 0.95),
        frame_interval_max_ms: intervals.last().copied(),
        missed_frames: (stamped && unique >= 2 && backward == 0).then_some(missed),
        missed_frames_pct: (stamped && unique >= 2 && backward == 0)
            .then(|| f64::from(missed) / (f64::from(missed) + unique as f64) * 100.0),
        backward_jumps: stamped.then_some(backward),
        observed_in_gap_frames: (stamped && unique >= 2 && backward == 0).then_some(ambiguous),
        steady_window_secs: seconds,
    };
    (visual, quality)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_distinct_frames_and_gaps_without_dividing_by_observed_span() {
        let frames = [Some(3), Some(3), None, Some(6), Some(7), Some(8)]
            .into_iter()
            .enumerate()
            .map(|(index, barcode)| Frame {
                pts: 100_000_000 + index as u64 * 16_000_000,
                callback_ns: 102_000_000 + index as u64 * 16_000_000,
                capture_cpu_ns: index as u64 * 100_000,
                vision_cpu_ns: index as u64 * 200_000,
                status: i32::from(barcode.is_none()),
                barcode,
                fullscreen_video_fit: None,
                motion: false,
            })
            .collect::<Vec<_>>();
        let (v, q) = summarize(
            &frames,
            100_000_000,
            100_000_000..180_000_000,
            Some(90_000_000),
            60.0,
            Some(20),
            60,
        );
        assert_eq!(v.rendered_fps, Some(37.5));
        assert_eq!(v.missed_frames, Some(2));
        assert_eq!(v.time_to_first_frame_ms, Some(10.0));
        assert_eq!(v.frame_interval_max_ms, Some(48.0));
        assert_eq!(q.capture_gaps, 0);
        assert_eq!(
            summarize(&frames, 100_000_000, 100_000_000..180_000_000, None, 60.0, None, 60)
                .0
                .missed_frames,
            None
        );
        let (v, _) = summarize(
            &frames,
            100_000_000,
            148_000_000..181_000_000,
            Some(90_000_000),
            60.0,
            Some(20),
            60,
        );
        assert_eq!(
            (v.first_observed_frame, v.steady_first_frame, v.steady_last_frame),
            (Some(3), Some(6), Some(8))
        );
        assert_eq!(v.missed_frames, Some(0));
        assert_eq!(v.time_to_first_frame_ms, Some(10.0));
    }
}
