use super::{Parameters, Scenario};
use crate::{
    adapters::{AppTarget, ChromeLoginSource, TargetName, chrome},
    local::{WindowBounds, WindowSize},
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{Macos, capture, native::Helpers, observation::FootprintProbe},
    },
    report::{ChromeWeb, RunRecord, RunSet},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

type Session = <Macos as AppController>::Session;

struct Measurement {
    process_ms: f64,
    window_ms: f64,
    samples: Vec<Sample>,
    footprint: Option<FootprintCheck>,
    window: Option<WindowBounds>,
}

pub struct Options<'a> {
    pub source: Option<&'a chrome::Source>,
    pub url: &'a str,
    pub window_size: Option<WindowSize>,
}

pub struct BenchmarkRunner<'a> {
    platform: &'a Macos,
    parameters: &'a Parameters,
    scenario: Scenario,
    options: Options<'a>,
    window_probe: Option<PathBuf>,
}

impl<'a> BenchmarkRunner<'a> {
    pub fn new(
        platform: &'a Macos,
        scenario: Scenario,
        parameters: &'a Parameters,
        options: Options<'a>,
    ) -> Self {
        Self {
            platform,
            parameters,
            scenario,
            options,
            window_probe: None,
        }
    }

    pub fn run(
        mut self,
        targets: &[AppTarget],
        directory: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<RunSet> {
        self.platform.verify_window_session()?;
        if self.options.window_size.is_some() {
            self.window_probe = Some(Helpers::build(directory, false)?.window);
        }
        let mut results = RunSet::default();
        let warm_chrome = (self.scenario == Scenario::WarmStart
            && targets.iter().any(|target| target.name == TargetName::Chrome))
        .then(|| chrome::Profile::new(directory, self.options.source))
        .transpose()?;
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
                let cold_chrome = (target.name == TargetName::Chrome && warm_chrome.is_none())
                    .then(|| chrome::Profile::new(directory, self.options.source))
                    .transpose()?;
                let chrome = if target.name == TargetName::Chrome {
                    cold_chrome.as_ref().or(warm_chrome.as_ref())
                } else {
                    None
                };
                if round == 1 && self.scenario == Scenario::WarmStart {
                    eprintln!("Warm-up · {}", target.name);
                    results.warmups.push(
                        self.run_one(target, None, chrome, &cancelled)
                            .with_context(|| format!("warm-up for {}", target.name))?,
                    );
                }
                eprintln!("Round {round}/{} · {}", self.parameters.runs, target.name);
                results.runs.push(
                    self.run_one(target, Some(round), chrome, &cancelled)
                        .with_context(|| format!("round {round} for {}", target.name))?,
                );
                if let Some(profile) = cold_chrome {
                    profile.close()?;
                }
            }
        }
        if let Some(profile) = warm_chrome {
            profile.close()?;
        }
        Ok(results)
    }

    fn run_one(
        &self,
        target: &AppTarget,
        round: Option<u32>,
        chrome: Option<&chrome::Profile>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<RunRecord> {
        ensure!(!cancelled(), "benchmark interrupted");
        let mut session = self.platform.session(
            target,
            chrome.map(|profile| {
                chrome::Launch::new(profile, chrome::InitialPage::Website(self.options.url.to_owned()))
            }),
        );
        let before_launch = self
            .platform
            .ensure_stopped(&mut session)
            .context("pre-launch cleanup")?;
        ensure!(!cancelled(), "benchmark interrupted");
        let measured = self.platform.launch(&mut session).and_then(|t0| {
            let measurement = self.measure(&mut session, t0, cancelled)?;
            let chrome_web = if let Some(browser) = session.devtools.as_mut() {
                let page = browser.page(self.options.url)?;
                let page_ready = browser.page_ready(&page)?;
                ensure!(page_ready, "Chrome did not load the requested website");
                let web_logged_in = browser.web_logged_in(&page).unwrap_or(None);
                let login_source = self
                    .options
                    .source
                    .map_or(ChromeLoginSource::Guest, chrome::Source::kind);
                if login_source == ChromeLoginSource::CookieFile && self.options.url == chrome::HOME_PAGE
                {
                    ensure!(web_logged_in == Some(true), "Chrome official home login was not verified");
                }
                Some(ChromeWeb {
                    page_ready,
                    web_logged_in,
                    login_requested: login_source != ChromeLoginSource::Guest,
                    login_source,
                    login_reused: login_source != ChromeLoginSource::Guest
                        && web_logged_in == Some(true),
                })
            } else {
                None
            };
            let native_session = if let Some(helper) = &self.window_probe
                && target.name != TargetName::Chrome
                && (target.name == TargetName::Piliplus
                    || self
                        .options
                        .source
                        .is_some_and(|source| source.kind() == ChromeLoginSource::CookieFile))
                && let Some(root) = session.observe()?.roots.first()
            {
                capture::native_session(helper, root.pid, target.name)?
            } else {
                None
            };
            Ok((measurement, chrome_web, native_session))
        });
        let stopped = self.platform.ensure_stopped(&mut session).context("post-run cleanup");
        let (measurement, chrome_web, native_session, after_run) = match (measured, stopped) {
            (Ok((measurement, chrome_web, native_session)), Ok(after)) => {
                (measurement, chrome_web, native_session, after)
            }
            (Err(error), Ok(_)) | (Ok(_), Err(error)) => return Err(error),
            (Err(error), Err(cleanup)) => bail!("{error:#}; additionally {cleanup:#}"),
        };
        let Measurement {
            process_ms,
            window_ms,
            samples,
            footprint,
            window: startup_window,
        } = measurement;
        let summary = metrics::summarize(process_ms, window_ms, &samples, footprint.as_ref());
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
            online: None,
            chrome_web,
            native_session,
            startup_window,
        })
    }

    fn measure(
        &self,
        session: &mut Session,
        t0: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Measurement> {
        let cadence = Duration::from_millis(self.parameters.sample_ms);
        let poll = Duration::from_millis(self.parameters.window_poll_ms);
        let startup_deadline = t0 + Duration::from_secs(self.parameters.startup_timeout_secs);
        let mut next_poll = t0;
        let mut next_sample = t0;
        let mut samples = Vec::new();
        let mut first_process = None;
        let (first_window, window_pid) = loop {
            ensure!(!cancelled(), "benchmark interrupted");
            let tree = session.observe()?;
            let observed_at = Instant::now();
            if !tree.roots.is_empty() && first_process.is_none() {
                first_process = Some(observed_at);
                self.platform.finish_chrome_launch(session)?;
            }
            if first_process.is_some() && self.platform.has_main_window(&tree.members)? {
                let visible = Instant::now();
                take_sample(session, &tree, t0, Phase::Steady, &mut samples);
                break (visible, tree.roots.first().context("missing window owner")?.pid);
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
        let startup_window =
            if let Some((size, probe)) = self.options.window_size.zip(self.window_probe.as_ref()) {
                let bounds = size.bounds();
                let (_, actual) = capture::align(probe, window_pid, bounds)?;
                samples.clear();
                Some(actual)
            } else {
                None
            };
        let steady_start = if startup_window.is_some() {
            Instant::now()
        } else {
            first_window
        };
        let steady_end = steady_start + settle;
        let footprint_at = steady_start + settle / 2;
        next_sample = steady_start + cadence;
        let footprint = thread::scope(|scope| -> Result<Option<FootprintCheck>> {
            let mut footprint = FootprintProbe::default();
            loop {
                ensure!(!cancelled(), "benchmark interrupted");
                let due = if footprint.ready()? {
                    next_sample.min(footprint_at.max(Instant::now()))
                } else {
                    next_sample
                };
                sleep_until(due.min(steady_end));
                ensure!(!cancelled(), "benchmark interrupted");
                let now = Instant::now();
                if now >= steady_end {
                    break;
                }
                let tree = session.observe()?;
                ensure!(!tree.members.is_empty(), "target exited during steady observation");
                let due = now >= footprint_at && footprint.ready()?;
                if due || now >= next_sample {
                    take_sample(session, &tree, t0, Phase::Steady, &mut samples);
                    if now >= next_sample {
                        next_sample = next_tick(next_sample, cadence, Instant::now());
                    }
                }
                if due {
                    let reference = samples.last().context("missing steady footprint reference")?;
                    footprint.start(scope, tree, reference, self.platform, move || {
                        metrics::millis(t0.elapsed())
                    });
                }
            }
            footprint.finish()
        })?;
        ensure!(!cancelled(), "benchmark interrupted");
        Ok(Measurement {
            process_ms: metrics::millis(first_process.duration_since(t0)),
            window_ms: metrics::millis(first_window.duration_since(t0)),
            samples,
            footprint,
            window: startup_window,
        })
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
