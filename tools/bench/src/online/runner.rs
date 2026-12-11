use super::{Config, OpenMethod, Playback};
use crate::{
    adapters::{AppTarget, TargetKind, TargetName, chrome},
    local::{Power, PowerBackend, Resources},
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos, interrupted,
            commands::bounded,
            native::{PowerProbe, host_clock_ns},
            observation::{FootprintProbe, check_interrupted, resources, take_sample, wait_until},
            power,
        },
    },
    report::{Metadata, RunRecord, RunSet},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, IsTerminal},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

type Session = <Macos as AppController>::Session;
const PAGE_POLL: Duration = Duration::from_millis(250);

pub fn run(metadata: &Metadata, directory: &Path, seed: Option<&Path>) -> Result<RunSet> {
    let platform = Macos;
    platform.verify_window_session()?;
    let config = metadata.online.as_ref().context("missing online-play configuration")?;
    ensure!(
        !config.guided || io::stdin().is_terminal(),
        "--guided requires an interactive terminal"
    );
    let power = PowerProbe::build(
        directory,
        matches!(config.power_backend, PowerBackend::Auto | PowerBackend::Ioreport),
    );
    let mut results = RunSet::default();
    let mut ordinal = 0;
    for round in 1..=metadata.parameters.runs {
        for target in &metadata.targets {
            check_interrupted()?;
            if ordinal > 0 {
                wait_until(Instant::now() + Duration::from_secs(metadata.parameters.cooldown_secs))?;
            }
            ordinal += 1;
            eprintln!("Round {round}/{} · {}", metadata.parameters.runs, target.name);
            let run_dir = directory.join(format!("{ordinal:03}-{}", target.name));
            fs::create_dir(&run_dir)?;
            let profile = (target.name == TargetName::Chrome)
                .then(|| chrome::Profile::new(directory, seed))
                .transpose()?;
            let mut session =
                platform.session(target, profile.as_ref().map(|p| chrome::Launch::new(p, None)));
            let before_launch = platform.ensure_stopped(&mut session).context("pre-launch cleanup")?;
            let mut state = Observation::new(opening_method(target)?);
            let execution = RunContext {
                config,
                metadata,
                power: &power,
                directory: &run_dir,
            };
            if let Err(error) = execution.observe(&mut session, target, &mut state) {
                eprintln!("  not measured · {error:#}");
                state.playback.failure = Some(format!("{error:#}"));
            }
            let after_run = platform.ensure_stopped(&mut session).context("post-playback cleanup")?;
            if let Some(profile) = profile {
                profile.close()?;
            }
            let summary = metrics::summarize(
                state.process_ms,
                state.window_ms,
                &state.samples,
                state.footprint.as_ref(),
            );
            state.playback.resources = resources(&summary, &state.samples);
            results.runs.push(RunRecord {
                round: Some(round),
                target: target.name,
                before_launch,
                after_run,
                samples: state.samples,
                footprint: state.footprint,
                summary,
                playback: None,
                online: Some(state.playback),
            });
            if interrupted() {
                return Ok(results);
            }
        }
    }
    Ok(results)
}

fn opening_method(target: &AppTarget) -> Result<OpenMethod> {
    match target.name {
        TargetName::Chrome => Ok(OpenMethod::ChromeBilibiliNavigation),
        TargetName::Giligili if target.kind == TargetKind::Bundle => {
            Ok(OpenMethod::GiligiliBilibiliDeepLink)
        }
        TargetName::Bilibili if target.kind == TargetKind::Bundle => Ok(OpenMethod::BilibiliGuided),
        _ => anyhow::bail!("online-play requires Chrome or a native GiliGili/Bilibili bundle"),
    }
}

struct Observation {
    playback: Playback,
    start_ns: u64,
    process_ms: f64,
    window_ms: f64,
    samples: Vec<Sample>,
    footprint: Option<FootprintCheck>,
}

impl Observation {
    fn new(open_method: OpenMethod) -> Self {
        Self {
            playback: Playback {
                open_method,
                target_pid: None,
                t0_host_ns: None,
                steady_start_host_ns: None,
                steady_end_host_ns: None,
                confirmed_by_operator: false,
                video_advanced_secs: None,
                resources: Resources::default(),
                power: Power::default(),
                failure: None,
            },
            start_ns: host_clock_ns(),
            process_ms: 0.0,
            window_ms: 0.0,
            samples: Vec::new(),
            footprint: None,
        }
    }
}

struct RunContext<'a> {
    config: &'a Config,
    metadata: &'a Metadata,
    power: &'a PowerProbe,
    directory: &'a Path,
}

impl RunContext<'_> {
    fn observe(&self, session: &mut Session, target: &AppTarget, state: &mut Observation) -> Result<()> {
        let parameters = &self.metadata.parameters;
        let timeout = Duration::from_secs(parameters.startup_timeout_secs);
        Macos.launch(session)?;
        let deadline = Instant::now() + timeout;
        let mut first_process = None;
        let root = loop {
            check_interrupted()?;
            let tree = session.observe()?;
            if let Some(root) = tree.roots.first() {
                first_process.get_or_insert_with(host_clock_ns);
                if Macos.has_main_window(&tree.members)? {
                    break *root;
                }
            }
            ensure!(Instant::now() < deadline, "online target did not show a qualifying window");
            thread::sleep(PAGE_POLL);
        };
        let millis = |nanos| metrics::millis(Duration::from_nanos(nanos));
        state.process_ms =
            millis(first_process.context("target process not observed")? - state.start_ns);
        state.window_ms = millis(host_clock_ns() - state.start_ns);
        state.playback.target_pid = Some(root.pid);
        wait_until(Instant::now() + Duration::from_secs(parameters.settle_secs))?;
        let page = match state.playback.open_method {
            OpenMethod::ChromeBilibiliNavigation => {
                let browser = session
                    .chrome_browser
                    .as_mut()
                    .context("missing isolated Chrome connection")?;
                let page = browser.page("about:blank")?;
                state.playback.t0_host_ns = Some(browser.navigate(&page, &self.config.video.web_url())?);
                Some(page)
            }
            OpenMethod::GiligiliBilibiliDeepLink => {
                let t0 = host_clock_ns();
                let output = bounded(
                    Command::new("/usr/bin/open")
                        .arg("-a")
                        .arg(&target.path)
                        .arg(self.config.video.native_url()),
                    timeout,
                )?;
                ensure!(
                    output.status.success(),
                    "GiliGili deep link could not be delivered ({})",
                    output.status
                );
                state.playback.t0_host_ns = Some(t0);
                None
            }
            OpenMethod::BilibiliGuided => None,
        };
        if self.config.guided {
            guide(&self.config.video.web_url(), target.name)?;
            state.playback.confirmed_by_operator = true;
        }
        let beginning = if let Some(page) = &page {
            let browser = session
                .chrome_browser
                .as_mut()
                .context("missing isolated Chrome connection")?;
            Some(wait_for_playback(browser, page, !self.config.guided, timeout)?)
        } else {
            None
        };
        let sampler = power::start(
            self.power,
            self.config.power_backend,
            parameters.sample_ms,
            self.directory,
            &mut state.playback.power,
        );
        let started = Instant::now();
        let duration = Duration::from_secs(self.config.play_secs);
        let begin_ns = host_clock_ns();
        state.playback.steady_start_host_ns = Some(begin_ns);
        let observed = self.sample(session, state, root, started, duration);
        let end_ns = begin_ns + duration.as_nanos() as u64;
        if let Some(sampler) = sampler {
            state.playback.power =
                sampler
                    .finish(None, Some((begin_ns, end_ns)))
                    .unwrap_or_else(|error| Power {
                        unavailable_reason: Some(format!("{error:#}")),
                        ..Power::default()
                    });
        }
        observed?;
        state.playback.steady_end_host_ns = Some(end_ns);
        if let Some((page, beginning)) = page.as_ref().zip(beginning) {
            let browser = session
                .chrome_browser
                .as_mut()
                .context("missing isolated Chrome connection")?;
            let end = browser
                .video_state(page, false)?
                .context("Chrome video disappeared during sampling")?;
            let advanced = end.time - beginning;
            ensure!(advanced > 0.0, "Chrome video did not advance during the sampling window");
            state.playback.video_advanced_secs = Some(advanced);
        }
        Ok(())
    }

    fn sample(
        &self,
        session: &mut Session,
        state: &mut Observation,
        root: metrics::ProcessIdentity,
        started: Instant,
        duration: Duration,
    ) -> Result<()> {
        let cadence = Duration::from_millis(self.metadata.parameters.sample_ms);
        let midpoint = started + duration / 2;
        let deadline = started + duration;
        thread::scope(|scope| -> Result<()> {
            let mut footprint = FootprintProbe::default();
            let mut next = started;
            while Instant::now() < deadline {
                let due = if footprint.ready()? {
                    next.min(midpoint.max(Instant::now()))
                } else {
                    next
                };
                wait_until(due.min(deadline))?;
                if Instant::now() >= deadline {
                    break;
                }
                let tree = take_sample(session, &mut state.samples, state.start_ns, Phase::Steady)?;
                ensure!(
                    tree.roots.contains(&root),
                    "online playback left the benchmark target process"
                );
                let now = Instant::now();
                if next <= now {
                    next += cadence * ((now - next).as_nanos() / cadence.as_nanos() + 1) as u32;
                }
                if now >= midpoint && footprint.ready()? {
                    let reference = state.samples.last().context("missing footprint reference")?;
                    let start = state.start_ns;
                    footprint.start(scope, tree, reference, &Macos, move || {
                        metrics::millis(Duration::from_nanos(host_clock_ns() - start))
                    });
                }
            }
            state.footprint = footprint.finish()?;
            Ok(())
        })
    }
}

fn wait_for_playback(
    browser: &mut chrome::Browser,
    page: &chrome::Page,
    automatic: bool,
    timeout: Duration,
) -> Result<f64> {
    let deadline = Instant::now() + timeout;
    let mut previous = None;
    loop {
        check_interrupted()?;
        if let Some(video) = browser.video_state(page, automatic)? {
            if !video.paused && previous.is_some_and(|previous| video.time > previous) {
                return Ok(video.time);
            }
            previous = Some(video.time);
        }
        ensure!(
            Instant::now() < deadline,
            "no advancing Chrome video within {}s; use --guided if the page requires interaction",
            timeout.as_secs()
        );
        thread::sleep(PAGE_POLL);
    }
}

fn guide(url: &str, target: TargetName) -> Result<()> {
    eprintln!(
        "  guided · play {url} in {target}, choose a quality, then press Enter here to start sampling"
    );
    let mut stdin = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        check_interrupted()?;
        let result = unsafe { libc::poll(&mut stdin, 1, PAGE_POLL.as_millis() as i32) };
        if result > 0 {
            let mut line = String::new();
            ensure!(
                io::stdin().read_line(&mut line)? > 0,
                "guided input closed before confirmation"
            );
            return Ok(());
        }
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error).context("read guided playback confirmation");
            }
        }
    }
}
