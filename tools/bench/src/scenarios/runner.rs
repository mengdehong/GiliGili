use super::{Parameters, Scenario};
use crate::{
    adapters::{AppTarget, ChromeLoginSource, ChromeStartupMode, TargetName, chrome},
    local::{WindowBounds, WindowSize},
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos, capture,
            native::{Helpers, host_clock_ns},
            observation::{FootprintProbe, resources},
        },
    },
    report::{ChromeBaseline, ChromeNavigation, ChromeWeb, RunRecord, RunSet},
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
    chrome_page: Option<capture::ChromePage>,
    chrome_navigation: Option<ChromeNavigation>,
}

pub struct Options<'a> {
    pub source: Option<&'a chrome::Source>,
    pub chrome_mode: ChromeStartupMode,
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
        if self.options.window_size.is_some() || self.options.chrome_mode != ChromeStartupMode::Isolated
        {
            self.window_probe = Some(Helpers::build(directory, false)?.window);
        }
        let mut results = RunSet::default();
        let warm_chrome = (self.scenario == Scenario::WarmStart
            && targets.iter().any(|target| target.name == TargetName::Chrome))
        .then(|| chrome::Profile::new(directory, self.options.source))
        .transpose()?;
        let cold_warmups = if self.scenario == Scenario::ColdStart {
            self.parameters.warmup_runs
        } else {
            0
        };
        let rounds = (1..=cold_warmups)
            .map(|_| None)
            .chain((1..=self.parameters.runs).map(Some));
        for (index, round) in rounds.enumerate() {
            if index > 0 {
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
                let cold_chrome = (target.name == TargetName::Chrome
                    && warm_chrome.is_none()
                    && self.options.chrome_mode == ChromeStartupMode::Isolated)
                    .then(|| chrome::Profile::new(directory, self.options.source))
                    .transpose()?;
                let chrome = if target.name == TargetName::Chrome {
                    cold_chrome.as_ref().or(warm_chrome.as_ref())
                } else {
                    None
                };
                if round == Some(1) && self.scenario == Scenario::WarmStart {
                    eprintln!("Warm-up · {}", target.name);
                    results.warmups.push(
                        self.run_one(target, None, chrome, &cancelled)
                            .with_context(|| format!("warm-up for {}", target.name))?,
                    );
                }
                let (records, label) = if let Some(round) = round {
                    (&mut results.runs, format!("Round {round}/{}", self.parameters.runs))
                } else {
                    (&mut results.warmups, format!("First-Run {}/{cold_warmups}", index + 1))
                };
                eprintln!("{label} · {}", target.name);
                records.push(
                    self.run_one(target, round, chrome, &cancelled)
                        .with_context(|| format!("{label} for {}", target.name))?,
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
        session.real_chrome =
            target.name == TargetName::Chrome && self.options.chrome_mode != ChromeStartupMode::Isolated;
        let before_launch = self
            .platform
            .ensure_stopped(&mut session)
            .context("pre-launch cleanup")?;
        ensure!(!cancelled(), "benchmark interrupted");
        let measured = (|| {
            let measurement = if session.real_chrome
                && self.options.chrome_mode == ChromeStartupMode::ResidentTabOpen
            {
                self.measure_resident(&mut session, cancelled)?
            } else {
                let host_start = host_clock_ns();
                let t0 = if session.real_chrome {
                    self.platform.launch_real_chrome(&mut session, self.options.url)?
                } else {
                    self.platform.launch(&mut session)?
                };
                self.measure(&mut session, t0, host_start, cancelled)?
            };
            let chrome_web = if let Some(page) = &measurement.chrome_page {
                Some(ChromeWeb {
                    page_ready: page.home,
                    web_logged_in: page.signed_in,
                    login_requested: true,
                    login_source: ChromeLoginSource::RealProfile,
                    login_reused: page.signed_in == Some(true),
                })
            } else if let Some(browser) = session.devtools.as_mut() {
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
        })();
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
            chrome_navigation,
            ..
        } = measurement;
        let mut summary = metrics::summarize(process_ms, window_ms, &samples, footprint.as_ref());
        if chrome_navigation
            .as_ref()
            .is_some_and(|nav| nav.resident_baseline.is_some())
        {
            summary.time_to_process_ms = None;
            summary.time_to_window_ms = None;
        }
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
            chrome_navigation,
        })
    }

    fn measure(
        &self,
        session: &mut Session,
        t0: Instant,
        host_start: u64,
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
                take_sample(session, &tree, t0, Phase::Startup, &mut samples);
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
        let chrome_page = if session.real_chrome {
            Some(self.wait_for_home(
                session,
                window_pid,
                t0,
                startup_deadline,
                &mut samples,
                cancelled,
            )?)
        } else {
            None
        };
        let chrome_navigation = chrome_page.as_ref().map(|page| ChromeNavigation {
            first_visible_home_link_ms: ns_to_ms(page.observed_ns.saturating_sub(host_start)),
            resident_baseline: None,
            delta_footprint_mib: None,
            delta_dedup_footprint_mib: None,
            delta_rss_mib: None,
        });
        let window = self.align_window(window_pid)?;
        let footprint = self.steady(session, t0, &mut samples, cancelled)?;
        Ok(Measurement {
            process_ms: metrics::millis(first_process.duration_since(t0)),
            window_ms: metrics::millis(first_window.duration_since(t0)),
            samples,
            footprint,
            window,
            chrome_page,
            chrome_navigation,
        })
    }

    fn measure_resident(
        &self,
        session: &mut Session,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Measurement> {
        let blank_start = self.platform.launch_real_chrome(session, "about:blank")?;
        let deadline = blank_start + Duration::from_secs(self.parameters.startup_timeout_secs);
        let probe = self.window_probe.as_deref().context("missing Chrome AX probe")?;
        let pid = loop {
            ensure!(!cancelled(), "benchmark interrupted");
            let tree = session.observe()?;
            if let Some(root) = tree.roots.first()
                && self.platform.has_main_window(&tree.members)?
                && capture::chrome_page(probe, root.pid)?.empty_baseline()
            {
                break root.pid;
            }
            ensure!(
                Instant::now() < deadline,
                "Chrome did not reach one window with a single about:blank tab; restored tabs are left untouched"
            );
            thread::sleep(Duration::from_millis(100));
        };
        let window = self.align_window(pid)?;
        let mut baseline = Vec::new();
        let baseline_footprint = self.steady(session, blank_start, &mut baseline, cancelled)?;
        let baseline_resources = resources(
            &metrics::summarize(0.0, 0.0, &baseline, baseline_footprint.as_ref()),
            &baseline,
        );
        let trigger = capture::chrome_open_tab(probe, pid, self.options.url)?;
        let t0 = Instant::now()
            .checked_sub(Duration::from_nanos(host_clock_ns().saturating_sub(trigger)))
            .context("Chrome trigger clock outside host time range")?;
        let mut samples = Vec::new();
        let deadline = t0 + Duration::from_secs(self.parameters.startup_timeout_secs);
        let page = self.wait_for_home(session, pid, t0, deadline, &mut samples, cancelled)?;
        ensure!(
            page.window_count == 1 && page.tab_count == 2,
            "Bilibili did not load in a second tab in the baseline window"
        );
        let footprint = self.steady(session, t0, &mut samples, cancelled)?;
        let summary = metrics::summarize(0.0, 0.0, &samples, footprint.as_ref());
        let chrome_navigation = ChromeNavigation {
            first_visible_home_link_ms: ns_to_ms(page.observed_ns.saturating_sub(trigger)),
            delta_footprint_mib: delta(
                summary.idle_steady_footprint_mb,
                baseline_resources.steady_footprint_mb,
            ),
            delta_dedup_footprint_mib: delta(
                summary.footprint_dedup_mb,
                baseline_resources.dedup_footprint_mb,
            ),
            delta_rss_mib: delta(summary.idle_steady_rss_mb, baseline_resources.steady_rss_mb),
            resident_baseline: Some(ChromeBaseline {
                samples: baseline,
                footprint: baseline_footprint,
                resources: baseline_resources,
            }),
        };
        Ok(Measurement {
            process_ms: 0.0,
            window_ms: 0.0,
            samples,
            footprint,
            window,
            chrome_page: Some(page),
            chrome_navigation: Some(chrome_navigation),
        })
    }

    fn align_window(&self, pid: i32) -> Result<Option<WindowBounds>> {
        self.options
            .window_size
            .zip(self.window_probe.as_deref())
            .map(|(size, probe)| capture::align(probe, pid, size.bounds()).map(|(_, actual)| actual))
            .transpose()
    }

    fn wait_for_home(
        &self,
        session: &mut Session,
        pid: i32,
        t0: Instant,
        deadline: Instant,
        samples: &mut Vec<Sample>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<capture::ChromePage> {
        let probe = self.window_probe.as_deref().context("missing Chrome AX probe")?;
        let cadence = Duration::from_millis(self.parameters.sample_ms);
        loop {
            ensure!(!cancelled(), "benchmark interrupted");
            let next = Instant::now() + cadence;
            let tree = session.observe()?;
            ensure!(
                tree.roots.iter().any(|root| root.pid == pid),
                "Chrome exited during navigation"
            );
            take_sample(session, &tree, t0, Phase::Startup, samples);
            let page = capture::chrome_page(probe, pid)?;
            if page.home {
                return Ok(page);
            }
            ensure!(
                Instant::now() < deadline,
                "Chrome did not show a visible Bilibili homepage video link"
            );
            sleep_until(next);
        }
    }

    fn steady(
        &self,
        session: &mut Session,
        t0: Instant,
        samples: &mut Vec<Sample>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<FootprintCheck>> {
        let cadence = Duration::from_millis(self.parameters.sample_ms);
        let settle = Duration::from_secs(self.parameters.settle_secs);
        let steady_start = Instant::now();
        let steady_end = steady_start + settle;
        let footprint_at = steady_start + settle / 2;
        let mut next_sample = steady_start;
        thread::scope(|scope| -> Result<Option<FootprintCheck>> {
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
                    take_sample(session, &tree, t0, Phase::Steady, samples);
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
        })
    }
}

fn ns_to_ms(ns: u64) -> f64 {
    metrics::millis(Duration::from_nanos(ns))
}

fn delta(after: Option<f64>, before: Option<f64>) -> Option<f64> {
    Some(after? - before?)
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

#[cfg(test)]
mod tests {
    use super::delta;

    #[test]
    fn delta_preserves_negative_changes_and_missing_snapshots() {
        assert_eq!(delta(Some(200.0), Some(180.0)), Some(20.0));
        assert_eq!(delta(Some(180.0), Some(200.0)), Some(-20.0));
        assert_eq!(delta(Some(180.0), None), None);
        assert_eq!(delta(None, Some(180.0)), None);
    }
}
