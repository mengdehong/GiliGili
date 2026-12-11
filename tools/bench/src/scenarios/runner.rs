use super::{Parameters, Scenario};
use crate::{
    adapters::AppTarget,
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{AppController, EnvironmentProbe, ProcessTreeSampler, WindowObserver},
    report::{RunRecord, RunSet},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

pub struct BenchmarkRunner<'a, P> {
    platform: &'a P,
    parameters: &'a Parameters,
    scenario: Scenario,
}

impl<'a, P> BenchmarkRunner<'a, P>
where
    P: AppController + WindowObserver + EnvironmentProbe + Sync,
{
    pub fn new(platform: &'a P, scenario: Scenario, parameters: &'a Parameters) -> Self {
        Self { platform, parameters, scenario }
    }

    pub fn run(&self, targets: &[AppTarget], cancelled: impl Fn() -> bool) -> Result<RunSet> {
        self.platform.verify_window_session()?;
        let mut results = RunSet::default();
        for round in 1..=self.parameters.runs {
            if round > 1 {
                let deadline = Instant::now() + Duration::from_secs(self.parameters.cooldown_secs);
                while Instant::now() < deadline {
                    ensure!(!cancelled(), "benchmark interrupted");
                    thread::sleep(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(100)),
                    );
                }
            }
            for target in targets {
                if round == 1 && self.scenario == Scenario::WarmStart {
                    eprintln!("Warm-up · {}", target.name);
                    results.warmups.push(
                        self.run_one(target, None, &cancelled)
                            .with_context(|| format!("warm-up for {}", target.name))?,
                    );
                }
                eprintln!("Round {round}/{} · {}", self.parameters.runs, target.name);
                results.runs.push(
                    self.run_one(target, Some(round), &cancelled)
                        .with_context(|| format!("round {round} for {}", target.name))?,
                );
            }
        }
        Ok(results)
    }

    fn run_one(
        &self,
        target: &AppTarget,
        round: Option<u32>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<RunRecord> {
        ensure!(!cancelled(), "benchmark interrupted");
        let mut session = self.platform.session(target);
        let before_launch = self
            .platform
            .ensure_stopped(&mut session)
            .context("pre-launch cleanup")?;
        ensure!(!cancelled(), "benchmark interrupted");
        let measured = self
            .platform
            .launch(&mut session)
            .and_then(|t0| self.measure(&mut session, t0, cancelled));
        let stopped = self.platform.ensure_stopped(&mut session).context("post-run cleanup");
        let (time_to_process_ms, time_to_window_ms, samples, footprint, after_run) =
            match (measured, stopped) {
                (Ok((process, window, samples, footprint)), Ok(after)) => {
                    (process, window, samples, footprint, after)
                }
                (Err(error), Ok(_)) => return Err(error),
                (Ok(_), Err(error)) => return Err(error),
                (Err(error), Err(cleanup)) => bail!("{error:#}; additionally {cleanup:#}"),
            };
        let summary =
            metrics::summarize(time_to_process_ms, time_to_window_ms, &samples, footprint.as_ref());
        if let Some(reason) = footprint.as_ref().and_then(|check| check.unavailable_reason.as_ref()) {
            eprintln!("  footprint cross-check unavailable · {reason}");
        }
        Ok(RunRecord {
            round,
            target: target.name,
            before_launch,
            after_run,
            samples,
            footprint,
            summary,
            playback: None,
        })
    }

    fn measure(
        &self,
        session: &mut P::Session,
        t0: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(f64, f64, Vec<Sample>, Option<FootprintCheck>)> {
        let cadence = Duration::from_millis(self.parameters.sample_ms);
        let poll = Duration::from_millis(self.parameters.window_poll_ms);
        let startup_deadline = t0 + Duration::from_secs(self.parameters.startup_timeout_secs);
        let mut next_poll = t0;
        let mut next_sample = t0;
        let mut samples = Vec::new();
        let mut first_process = None;
        let first_window = loop {
            ensure!(!cancelled(), "benchmark interrupted");
            let tree = session.observe()?;
            let observed_at = Instant::now();
            if !tree.roots.is_empty() {
                first_process.get_or_insert(observed_at);
            }
            if first_process.is_some() && self.platform.has_main_window(&tree.members)? {
                let visible = Instant::now();
                take_sample(session, &tree, t0, Phase::Steady, &mut samples);
                break visible;
            }
            if !tree.members.is_empty() && observed_at >= next_sample {
                take_sample(session, &tree, t0, Phase::Startup, &mut samples);
                next_sample = next_tick(next_sample, cadence, Instant::now());
            }
            if Instant::now() >= startup_deadline {
                bail!(
                    "no qualifying visible window within {}s (target process observed: {})",
                    self.parameters.startup_timeout_secs,
                    first_process.is_some()
                );
            }
            next_poll = next_tick(next_poll, poll, Instant::now());
            sleep_until(next_poll);
        };
        let first_process = first_process.context("no target root process observed")?;
        let settle = Duration::from_secs(self.parameters.settle_secs);
        let steady_end = first_window + settle;
        let footprint_at = first_window + settle / 2;
        next_sample = first_window + cadence;
        let footprint = thread::scope(|scope| -> Result<Option<FootprintCheck>> {
            let mut check = None;
            loop {
                ensure!(!cancelled(), "benchmark interrupted");
                sleep_until(if check.is_none() {
                    next_sample.min(footprint_at).min(steady_end)
                } else {
                    next_sample.min(steady_end)
                });
                ensure!(!cancelled(), "benchmark interrupted");
                let now = Instant::now();
                if now >= steady_end && check.is_some() {
                    break;
                }
                let tree = session.observe()?;
                ensure!(!tree.members.is_empty(), "target exited during steady observation");
                let due = check.is_none() && now >= footprint_at;
                if due || now >= next_sample {
                    take_sample(session, &tree, t0, Phase::Steady, &mut samples);
                    if now >= next_sample {
                        next_sample = next_tick(next_sample, cadence, Instant::now());
                    }
                }
                if due {
                    let reference = samples.last().context("missing steady footprint reference")?;
                    let sampled_footprint_bytes = reference.tree_footprint_bytes;
                    let sample_elapsed_ms = reference.elapsed_ms;
                    let processes = tree.members;
                    check = Some(scope.spawn(move || {
                        let reading = self.platform.footprint(&processes);
                        let measured_elapsed_ms = metrics::millis(t0.elapsed());
                        let (reading, unavailable_reason) = match reading {
                            Ok(reading) => (Some(reading), None),
                            Err(error) => (None, Some(format!("{error:#}"))),
                        };
                        let difference_percent = match (sampled_footprint_bytes, &reading) {
                            (Some(raw), Some(reading)) if raw > 0 => {
                                Some((reading.dedup_bytes as f64 / raw as f64 - 1.0) * 100.0)
                            }
                            _ => None,
                        };
                        FootprintCheck {
                            sample_elapsed_ms,
                            measured_elapsed_ms,
                            processes,
                            sampled_footprint_bytes,
                            difference_percent,
                            reading,
                            unavailable_reason,
                        }
                    }));
                }
            }
            check
                .map(|handle| handle.join().map_err(|_| anyhow!("footprint worker panicked")))
                .transpose()
        })?;
        ensure!(!cancelled(), "benchmark interrupted");
        Ok((
            metrics::millis(first_process.duration_since(t0)),
            metrics::millis(first_window.duration_since(t0)),
            samples,
            footprint,
        ))
    }
}

fn take_sample(
    session: &impl ProcessTreeSampler,
    tree: &crate::platform::ProcessTree,
    t0: Instant,
    phase: Phase,
    samples: &mut Vec<Sample>,
) {
    let elapsed = t0.elapsed();
    let unix_micros = metrics::unix_micros();
    samples.push(metrics::sample(
        elapsed,
        unix_micros,
        phase,
        session.sample(tree),
        samples.last(),
    ));
}

fn sleep_until(when: Instant) {
    let delay = when.saturating_duration_since(Instant::now());
    if !delay.is_zero() {
        thread::sleep(delay);
    }
}

fn next_tick(deadline: Instant, interval: Duration, now: Instant) -> Instant {
    let periods_to_skip = now.saturating_duration_since(deadline).as_nanos() / interval.as_nanos() + 1;
    deadline + interval.saturating_mul(u32::try_from(periods_to_skip).unwrap_or(u32::MAX))
}
