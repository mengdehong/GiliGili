use super::{footprint::ProcessSetChanged, interrupted, native::host_clock_ns};
use crate::{
    local::Resources,
    metrics::{self, FootprintCheck, Phase, Sample, Summary},
    platform::{EnvironmentProbe, ProcessTree, ProcessTreeSampler},
};
use anyhow::{Result, anyhow, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

pub fn take_sample(
    session: &mut impl ProcessTreeSampler,
    samples: &mut Vec<Sample>,
    start_ns: u64,
    phase: Phase,
) -> Result<ProcessTree> {
    let tree = session.observe()?;
    ensure!(!tree.members.is_empty(), "target exited during sampling");
    samples.push(metrics::sample(
        Duration::from_nanos(host_clock_ns() - start_ns),
        metrics::unix_micros(),
        phase,
        session.sample(&tree),
        samples.last(),
    ));
    Ok(tree)
}

struct Attempt {
    check: FootprintCheck,
    process_set_changed: bool,
}

#[derive(Default)]
pub struct FootprintProbe<'scope> {
    worker: Option<thread::ScopedJoinHandle<'scope, Attempt>>,
    latest: Option<Attempt>,
    retried: bool,
}

impl<'scope> FootprintProbe<'scope> {
    pub fn ready(&mut self) -> Result<bool> {
        if let Some(worker) = self.worker.take_if(|worker| worker.is_finished()) {
            self.latest = Some(worker.join().map_err(|_| anyhow!("footprint worker panicked"))?);
        }
        Ok(self.worker.is_none()
            && self
                .latest
                .as_ref()
                .is_none_or(|attempt| attempt.process_set_changed && !self.retried))
    }

    pub fn start(
        &mut self,
        scope: &'scope thread::Scope<'scope, '_>,
        tree: ProcessTree,
        reference: &Sample,
        platform: &'scope (impl EnvironmentProbe + Sync),
        elapsed_ms: impl FnOnce() -> f64 + Send + 'scope,
    ) {
        self.retried = self.latest.is_some();
        let stamp = reference.elapsed_ms;
        let bytes = reference.tree_footprint_bytes;
        self.worker =
            Some(scope.spawn(move || check_footprint(platform, tree.members, stamp, bytes, elapsed_ms)));
    }

    pub fn finish(self) -> Result<Option<FootprintCheck>> {
        if let Some(worker) = self.worker {
            let attempt = worker.join().map_err(|_| anyhow!("footprint worker panicked"))?;
            return Ok(Some(attempt.check));
        }
        Ok(self.latest.map(|attempt| attempt.check))
    }
}

fn check_footprint(
    platform: &impl EnvironmentProbe,
    processes: Vec<metrics::ProcessIdentity>,
    sample_elapsed_ms: f64,
    sampled_footprint_bytes: Option<u64>,
    elapsed_ms: impl FnOnce() -> f64,
) -> Attempt {
    let result = platform.footprint(&processes);
    let process_set_changed = result.as_ref().is_err_and(|error| error.is::<ProcessSetChanged>());
    let measured_elapsed_ms = elapsed_ms();
    let (reading, unavailable_reason) = match result {
        Ok(value) => (Some(value), None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    let difference_percent = sampled_footprint_bytes
        .filter(|&v| v > 0)
        .zip(reading.as_ref())
        .map(|(v, reading)| (reading.dedup_bytes as f64 / v as f64 - 1.0) * 100.0);
    let check = FootprintCheck {
        sample_elapsed_ms,
        measured_elapsed_ms,
        processes,
        sampled_footprint_bytes,
        difference_percent,
        reading,
        unavailable_reason,
    };
    Attempt { check, process_set_changed }
}

pub fn resources(summary: &Summary, samples: &[Sample]) -> Resources {
    Resources {
        steady_footprint_mb: summary.idle_steady_footprint_mb,
        peak_footprint_mb: summary.peak_footprint_mb,
        dedup_footprint_mb: summary.footprint_dedup_mb,
        steady_rss_mb: summary.idle_steady_rss_mb,
        peak_rss_mb: summary.peak_rss_mb,
        steady_cpu_pct: summary.idle_cpu_median_percent,
        peak_cpu_pct: samples.iter().filter_map(|s| s.cpu_percent).max_by(f64::total_cmp),
        peak_processes: (!samples.is_empty()).then_some(summary.peak_process_count),
        peak_threads: summary.peak_thread_count,
    }
}

pub fn check_interrupted() -> Result<()> {
    ensure!(!interrupted(), "benchmark interrupted");
    Ok(())
}

pub fn wait_until(deadline: Instant) -> Result<()> {
    while Instant::now() < deadline {
        check_interrupted()?;
        thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(50)),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn retries_a_changed_process_snapshot_only_once() -> Result<()> {
        let changed = || Attempt {
            check: FootprintCheck {
                sample_elapsed_ms: 0.0,
                measured_elapsed_ms: 0.0,
                processes: Vec::new(),
                sampled_footprint_bytes: None,
                difference_percent: None,
                reading: None,
                unavailable_reason: Some(ProcessSetChanged.to_string()),
            },
            process_set_changed: true,
        };
        let mut probe = FootprintProbe { latest: Some(changed()), ..Default::default() };
        assert!(probe.ready()?);
        probe.retried = true;
        assert!(!probe.ready()?);
        probe.retried = false;
        probe.latest.as_mut().context("missing attempt")?.process_set_changed = false;
        assert!(!probe.ready()?);
        Ok(())
    }
}
