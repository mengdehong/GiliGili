use super::{Config, OpenMethod, Playback, ProgressEvidence};
use crate::{
    adapters::{AppTarget, ChromeLoginSource, TargetKind, TargetName, chrome},
    local::{Power, PowerBackend, Resources},
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos, interrupted, capture,
            native::{Helpers, host_clock_ns},
            observation::{FootprintProbe, check_interrupted, resources, take_sample, wait_until},
            power,
        },
    },
    report::{ChromeWeb, Metadata, RunRecord, RunSet},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, IsTerminal},
    path::Path,
    thread,
    time::{Duration, Instant},
};

type Session = <Macos as AppController>::Session;
const PAGE_POLL: Duration = Duration::from_millis(250);

pub fn run(metadata: &Metadata, directory: &Path, seed: Option<&chrome::Source>) -> Result<RunSet> {
    let platform = Macos;
    platform.verify_window_session()?;
    let config = metadata.online.as_ref().context("missing online-play configuration")?;
    ensure!(
        !config.guided || io::stdin().is_terminal(),
        "--guided requires an interactive terminal"
    );
    let helpers = Helpers::build(
        directory,
        matches!(config.power_backend, PowerBackend::Auto | PowerBackend::Ioreport),
    )?;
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
            let mut session = platform.session(
                target,
                profile.as_ref().map(|p| {
                    chrome::Launch::new(p, chrome::InitialPage::Website(config.video.web_url()))
                }),
            );
            let before_launch = platform.ensure_stopped(&mut session).context("pre-launch cleanup")?;
            let mut state = Observation::new(opening_method(target, config.guided)?);
            let execution = RunContext {
                config,
                metadata,
                helpers: &helpers,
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
                chrome_web: state.chrome_web,
                startup_window: None,
            });
            if interrupted() {
                return Ok(results);
            }
        }
    }
    Ok(results)
}

fn opening_method(target: &AppTarget, guided: bool) -> Result<OpenMethod> {
    match target.name {
        TargetName::Chrome => Ok(OpenMethod::ChromeBilibiliNavigation),
        TargetName::Giligili if target.kind == TargetKind::Bundle => {
            Ok(OpenMethod::GiligiliBilibiliDeepLink)
        }
        TargetName::Bilibili if target.kind == TargetKind::Bundle => Ok(if guided {
            OpenMethod::BilibiliGuided
        } else {
            OpenMethod::BilibiliAxSearch
        }),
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
    chrome_web: Option<ChromeWeb>,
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
                initial_progress_confirmed: false,
                video_width: None,
                video_height: None,
                player_paused: None,
                progress_evidence: None,
                window: None,
                resources: Resources::default(),
                power: Power::default(),
                failure: None,
            },
            start_ns: host_clock_ns(),
            process_ms: 0.0,
            window_ms: 0.0,
            samples: Vec::new(),
            footprint: None,
            chrome_web: None,
        }
    }
}

enum Progress {
    Clock(f64, ProgressEvidence),
    Motion,
}

impl Progress {
    fn evidence(&self) -> ProgressEvidence {
        match self {
            Self::Clock(_, evidence) => *evidence,
            Self::Motion => ProgressEvidence::ScreenMotion,
        }
    }
}

struct RunContext<'a> {
    config: &'a Config,
    metadata: &'a Metadata,
    helpers: &'a Helpers,
    directory: &'a Path,
}

impl RunContext<'_> {
    fn observe(&self, session: &mut Session, target: &AppTarget, state: &mut Observation) -> Result<()> {
        let parameters = &self.metadata.parameters;
        let timeout = Duration::from_secs(parameters.startup_timeout_secs);
        let launched_at = host_clock_ns();
        if state.playback.open_method == OpenMethod::GiligiliBilibiliDeepLink {
            Macos.launch_giligili_link(session, &self.config.video.native_url())?;
        } else {
            Macos.launch(session)?;
        }
        let deadline = Instant::now() + timeout;
        let mut first_process = None;
        let root = loop {
            check_interrupted()?;
            let tree = session.observe()?;
            if let Some(root) = tree.roots.first() {
                if first_process.is_none() {
                    first_process = Some(host_clock_ns());
                    Macos.finish_chrome_launch(session)?;
                }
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
                let page = browser.page(&self.config.video.web_url())?;
                state.playback.t0_host_ns = Some(launched_at);
                let login_source = self.config.chrome_login_source;
                let web_logged_in = browser.web_logged_in(&page).unwrap_or(None);
                state.chrome_web = Some(ChromeWeb {
                    login_requested: login_source != ChromeLoginSource::Guest,
                    login_source,
                    login_reused: login_source != ChromeLoginSource::Guest
                        && web_logged_in == Some(true),
                    web_logged_in,
                    page_ready: browser.page_ready(&page)?,
                });
                Some(page)
            }
            OpenMethod::GiligiliBilibiliDeepLink => {
                state.playback.t0_host_ns = Some(launched_at);
                None
            }
            OpenMethod::BilibiliAxSearch => {
                let t0 = host_clock_ns();
                capture::open_bvid(&self.helpers.window, root.pid, self.config.video.bvid())?;
                state.playback.t0_host_ns = Some(t0);
                None
            }
            OpenMethod::BilibiliGuided => None,
        };
        if self.config.guided {
            guide(&self.config.video.web_url(), target.name)?;
            state.playback.confirmed_by_operator = true;
            if let Some((browser, page)) = session.chrome_browser.as_mut().zip(page.as_ref())
                && let Some(web) = state.chrome_web.as_mut()
            {
                web.web_logged_in = browser.web_logged_in(page).unwrap_or(None);
            }
        }
        if matches!(state.playback.open_method, OpenMethod::BilibiliAxSearch) {
            wait_until(Instant::now() + Duration::from_millis(1100))?;
        }
        let requested = self.config.window_size.bounds();
        let (window_id, bounds) = capture::align(&self.helpers.window, root.pid, requested)?;
        state.playback.window = Some(bounds);
        let beginning = if let Some(page) = &page {
            let browser = session
                .chrome_browser
                .as_mut()
                .context("missing isolated Chrome connection")?;
            let beginning = wait_for_playback(browser, page, !self.config.guided, timeout)?;
            let beginning = if !self.config.guided
                && beginning.height < 1080
                && state
                    .chrome_web
                    .as_ref()
                    .is_some_and(|web| web.web_logged_in == Some(true))
            {
                browser.prefer_high_quality(page)?;
                wait_for_playback(browser, page, true, timeout)?
            } else {
                beginning
            };
            state.playback.video_width = Some(beginning.width);
            state.playback.video_height = Some(beginning.height);
            state.playback.player_paused = Some(beginning.paused);
            Progress::Clock(beginning.time, ProgressEvidence::Browser)
        } else {
            wait_for_native_playback(
                &self.helpers.window,
                root.pid,
                window_id,
                target.name,
                !self.config.guided,
                timeout,
            )?
        };
        state.playback.progress_evidence = Some(beginning.evidence());
        state.playback.initial_progress_confirmed = true;
        let sampler = power::start(
            &self.helpers.power,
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
        match beginning {
            Progress::Clock(beginning, _) => {
                let end = if let Some(page) = &page {
                    let browser = session
                        .chrome_browser
                        .as_mut()
                        .context("missing isolated Chrome connection")?;
                    let end = browser
                        .video_state(page, false)?
                        .context("Chrome video disappeared during sampling")?;
                    state.playback.video_width = Some(end.width);
                    state.playback.video_height = Some(end.height);
                    state.playback.player_paused = Some(end.paused);
                    end.time
                } else {
                    reacquire_position(&self.helpers.window, root.pid, window_id)?
                };
                let advanced = end - beginning;
                state.playback.video_advanced_secs = Some(advanced);
                let minimum = duration.as_secs_f64() * 0.5;
                ensure!(
                    advanced >= minimum,
                    "video advanced {advanced:.2}s in {}s; steady playback could not be verified",
                    duration.as_secs()
                );
            }
            Progress::Motion => {
                ensure!(
                    capture::giligili_motion(&self.helpers.window, root.pid, window_id)?,
                    "GiliGili video-region motion not verified at the end of sampling"
                );
            }
        }
        let actual = capture::geometry(&self.helpers.window, root.pid, window_id)?;
        ensure!(actual == bounds, "online playback window changed during sampling");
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
) -> Result<chrome::VideoState> {
    let deadline = Instant::now() + timeout;
    let mut previous = None;
    loop {
        check_interrupted()?;
        if let Some(video) = browser.video_state(page, automatic)? {
            if !video.paused && previous.is_some_and(|previous| video.time - previous >= 0.45) {
                return Ok(video);
            }
            if video.paused || previous.is_none_or(|previous| video.time < previous) {
                previous = Some(video.time);
            }
        }
        ensure!(
            Instant::now() < deadline,
            "no sustained Chrome playback within {}s",
            timeout.as_secs()
        );
        thread::sleep(PAGE_POLL);
    }
}

fn wait_for_native_playback(
    helper: &Path,
    pid: i32,
    window: u32,
    target: TargetName,
    automatic: bool,
    timeout: Duration,
) -> Result<Progress> {
    let start = Instant::now();
    let deadline = start + timeout;
    let mut previous = None;
    let mut attempted = false;
    loop {
        check_interrupted()?;
        if let Some((position, evidence)) = capture::playback_position(helper, pid, window)? {
            if previous.is_some_and(|before| position > before) {
                return Ok(Progress::Clock(position, evidence));
            }
            previous = Some(position);
        }
        if target == TargetName::Giligili && capture::giligili_motion(helper, pid, window)? {
            return Ok(Progress::Motion);
        }
        if automatic && !attempted && start.elapsed() >= Duration::from_secs(3) {
            attempted = capture::start_playback(helper, pid, target)?;
        }
        ensure!(
            Instant::now() < deadline,
            "no advancing native player clock within {}s; use --guided if playback needs interaction",
            timeout.as_secs()
        );
        thread::sleep(Duration::from_millis(500));
    }
}

fn reacquire_position(helper: &Path, pid: i32, window: u32) -> Result<f64> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        check_interrupted()?;
        if let Some((seconds, _)) = capture::playback_position(helper, pid, window)? {
            return Ok(seconds);
        }
        thread::sleep(PAGE_POLL);
    }
    anyhow::bail!("native playback clock disappeared during sampling")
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
