use super::{FootprintCheck, Phase, ProcessSample, Sample, Summary, median};
use std::{collections::HashMap, time::Duration};

#[cfg(target_os = "macos")]
pub fn unix_micros() -> u64 {
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|time| time.as_micros().try_into().ok())
        .unwrap_or_default()
}

pub fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

pub fn sample(
    elapsed: Duration,
    unix_micros: u64,
    phase: Phase,
    processes: Vec<ProcessSample>,
    previous: Option<&Sample>,
) -> Sample {
    let elapsed_ms = millis(elapsed);
    let total = |map: fn(&ProcessSample) -> Option<u64>| {
        (!processes.is_empty())
            .then(|| processes.iter().map(map).sum())
            .flatten()
    };
    Sample {
        elapsed_ms,
        unix_micros,
        phase,
        process_count: processes.len(),
        thread_count: total(|p| p.thread_count.map(u64::from)),
        tree_footprint_bytes: total(|p| p.footprint_bytes),
        tree_rss_bytes: total(|p| p.rss_bytes),
        cpu_percent: previous.and_then(|prev| cpu_percent(prev, elapsed_ms, &processes)),
        processes,
    }
}

fn cpu_time(process: &ProcessSample) -> Option<u64> {
    process.user_cpu_ns?.checked_add(process.system_cpu_ns?)
}

fn cpu_percent(previous: &Sample, elapsed_ms: f64, current: &[ProcessSample]) -> Option<f64> {
    let wall_ms = elapsed_ms - previous.elapsed_ms;
    if wall_ms <= 0.0 || current.is_empty() || previous.processes.is_empty() {
        return None;
    }
    let previous_times = previous
        .processes
        .iter()
        .map(|p| (p.identity, cpu_time(p)))
        .collect::<HashMap<_, _>>();
    let time_ns = current
        .iter()
        .map(|p| match previous_times.get(&p.identity) {
            Some(Some(before)) => cpu_time(p)?.checked_sub(*before),
            Some(None) => None,
            None if p.identity.started_at_unix_micros >= previous.unix_micros => cpu_time(p),
            None => None,
        })
        .sum::<Option<u64>>()?;
    Some(time_ns as f64 / (wall_ms * 1_000_000.0) * 100.0)
}

pub fn summarize(
    time_to_process_ms: f64,
    time_to_window_ms: f64,
    samples: &[Sample],
    footprint: Option<&FootprintCheck>,
) -> Summary {
    let steady = || samples.iter().filter(|s| s.phase == Phase::Steady);
    let steady_cpu = || {
        samples
            .windows(2)
            .filter(|pair| pair.iter().all(|s| s.phase == Phase::Steady))
            .filter_map(|pair| pair[1].cpu_percent)
    };
    let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
    Summary {
        time_to_process_ms: Some(time_to_process_ms),
        time_to_window_ms: Some(time_to_window_ms),
        peak_footprint_mb: samples.iter().filter_map(|s| s.tree_footprint_bytes).max().map(mb),
        idle_steady_footprint_mb: median(steady().filter_map(|s| s.tree_footprint_bytes.map(mb))),
        footprint_dedup_mb: footprint.and_then(|check| Some(mb(check.reading.as_ref()?.dedup_bytes))),
        peak_rss_mb: samples.iter().filter_map(|s| s.tree_rss_bytes).max().map(mb),
        idle_steady_rss_mb: median(steady().filter_map(|s| s.tree_rss_bytes.map(mb))),
        idle_cpu_median_percent: median(steady_cpu()),
        idle_cpu_peak_percent: steady_cpu().max_by(f64::total_cmp),
        peak_process_count: samples.iter().map(|s| s.process_count).max().unwrap_or_default(),
        peak_thread_count: samples.iter().filter_map(|s| s.thread_count).max(),
        complete_footprint_samples: samples.iter().filter(|s| s.tree_footprint_bytes.is_some()).count(),
        steady_cpu_samples: steady_cpu().count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::ProcessIdentity;

    fn process(pid: i32, started: u64, bytes: u64, cpu: u64) -> ProcessSample {
        ProcessSample {
            identity: ProcessIdentity { pid, started_at_unix_micros: started },
            footprint_bytes: Some(bytes),
            rss_bytes: Some(bytes),
            user_cpu_ns: Some(cpu),
            system_cpu_ns: Some(0),
            thread_count: Some(1),
        }
    }

    #[test]
    fn footprint_peak_is_a_simultaneous_tree_sum() {
        let first = sample(
            Duration::ZERO,
            0,
            Phase::Startup,
            vec![process(1, 0, 10 << 20, 0), process(2, 0, 30 << 20, 0)],
            None,
        );
        let second = sample(
            Duration::from_secs(1),
            1_000_000,
            Phase::Steady,
            vec![process(1, 0, 40 << 20, 0), process(2, 0, 20 << 20, 0)],
            Some(&first),
        );
        let summary = summarize(0.0, 1.0, &[first, second], None);
        assert_eq!(summary.peak_footprint_mb, Some(60.0));
        assert_eq!(summary.idle_steady_footprint_mb, Some(60.0));
    }

    #[test]
    fn cpu_deltas_follow_identity_and_include_new_processes() {
        let first = sample(
            Duration::ZERO,
            100,
            Phase::Steady,
            vec![process(1, 0, 0, 80_000_000), process(2, 1, 0, 900_000_000)],
            None,
        );
        let second = sample(
            Duration::from_millis(200),
            200_100,
            Phase::Steady,
            vec![process(1, 0, 0, 260_000_000), process(2, 105, 0, 60_000_000)],
            Some(&first),
        );
        assert_eq!(second.cpu_percent, Some(120.0));
    }

    #[test]
    fn cpu_uses_actual_wall_time_and_counts_each_process_once_regardless_of_threads() {
        let before = sample(
            Duration::from_millis(100),
            0,
            Phase::Steady,
            vec![process(1, 0, 0, 20_000_000)],
            None,
        );
        let mut busy = process(1, 0, 0, 220_000_000);
        busy.system_cpu_ns = Some(50_000_000);
        busy.thread_count = Some(12);
        for (end_ms, expected) in [(350, Some(100.0)), (225, Some(200.0)), (100, None)] {
            let after = sample(
                Duration::from_millis(end_ms),
                1,
                Phase::Steady,
                vec![busy.clone()],
                Some(&before),
            );
            assert_eq!(after.cpu_percent, expected);
        }
    }

    #[test]
    fn incomplete_tree_is_not_reported_as_a_total() {
        let mut missing = process(2, 1, 10, 0);
        missing.footprint_bytes = None;
        let measured =
            sample(Duration::ZERO, 0, Phase::Startup, vec![process(1, 0, 10, 0), missing], None);
        assert_eq!(measured.tree_footprint_bytes, None);
    }
}
