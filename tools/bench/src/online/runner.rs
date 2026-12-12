use super::{Config, OpenMethod, Playback, PlayerQuality, ProgressEvidence};
use crate::{
    adapters::{AppTarget, ChromeLoginSource, TargetKind, TargetName, chrome, piliplus},
    danmaku_mask::{self, probe as dm},
    local::{Power, PowerBackend, Resources},
    metrics::{self, FootprintCheck, Phase, Sample},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos, capture, interrupted,
            native::{Helpers, host_clock_ns},
            observation::{FootprintProbe, check_interrupted, resources, take_sample, wait_until},
            power, trace,
            viewport::{self, Fullscreen, PLAYER_FADE},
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

#[path = "../danmaku_mask/measure.rs"]
mod danmaku_measure;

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
    let public_video = (metadata
        .targets
        .iter()
        .any(|target| target.name == TargetName::Giligili)
        || ((config.chrome_login_source == ChromeLoginSource::CookieFile
            || config.danmaku_mask.is_some())
            && metadata
                .targets
                .iter()
                .any(|target| target.name == TargetName::Bilibili)))
    .then(|| capture::public_video(&helpers.window, config.video.bvid(), config.video.part_number()))
    .and_then(Result::ok);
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
            let attempts = if config.danmaku_mask.is_none()
                && !config.guided
                && config.chrome_login_source == ChromeLoginSource::CookieFile
            {
                3
            } else {
                1
            };
            for attempt in 1..=attempts {
                let run_dir = directory.join(format!("{ordinal:03}-{}-attempt-{attempt}", target.name));
                fs::create_dir(&run_dir)?;
                let profile = (target.name == TargetName::Chrome)
                    .then(|| chrome::Profile::new(directory, seed))
                    .transpose()?;
                let web_url = config
                    .video
                    .web_url_at(config.danmaku_mask.as_ref().map(|s| s.start_secs));
                let mut session = platform.session(
                    target,
                    profile
                        .as_ref()
                        .map(|p| chrome::Launch::new(p, chrome::InitialPage::Website(web_url.clone()))),
                );
                let before_launch =
                    platform.ensure_stopped(&mut session).context("pre-launch cleanup")?;
                let mut state = Observation::new(
                    opening_method(target, config.guided)?,
                    config.danmaku_mask.is_some(),
                );
                state.playback.attempts = attempt;
                let execution = RunContext {
                    config,
                    metadata,
                    helpers: &helpers,
                    public_video: public_video.as_ref(),
                    directory: &run_dir,
                    web_url: &web_url,
                };
                let mut fullscreen = None;
                if let Err(error) = execution.observe(&mut session, target, &mut state, &mut fullscreen)
                {
                    eprintln!("  not measured · {error:#}");
                    state.playback.failure = Some(format!("{error:#}"));
                }
                if let Some(fullscreen) = fullscreen
                    && let Err(error) = fullscreen.leave(state.playback.viewport.as_mut())
                {
                    eprintln!("  fullscreen cleanup · {error:#}");
                    state
                        .playback
                        .failure
                        .get_or_insert_with(|| format!("fullscreen cleanup: {error:#}"));
                }
                if let Some((page, before)) = state.restore_web.take()
                    && let Some(browser) = session.devtools.as_mut()
                    && let Err(error) = dm::restore_web(browser, &page, &before)
                {
                    eprintln!("  native player control restoration not verified · {error:#}");
                }
                let after_run =
                    platform.ensure_stopped(&mut session).context("post-playback cleanup")?;
                if let Some(reader) = state.diagnostics.take()
                    && let Some(evidence) = &mut state.playback.danmaku_mask
                    && let Some((start, end)) = state
                        .playback
                        .steady_start_host_ns
                        .zip(state.playback.steady_end_host_ns)
                    && let Err(error) = reader.finish(evidence, start..end)
                {
                    eprintln!("  danmaku diagnostics unavailable · {error:#}");
                }
                if let Some(profile) = profile {
                    profile.close()?;
                }
                if let Some((recorder, saved)) = state.trace.take() {
                    let steady = state
                        .playback
                        .steady_start_host_ns
                        .zip(state.playback.steady_end_host_ns)
                        .map(|(start, end)| start..end);
                    state.playback.xctrace =
                        Some(recorder.finish(saved, steady, state.playback.target_pid, &state.samples));
                }
                let known_signed_out = state
                    .chrome_web
                    .as_ref()
                    .is_some_and(|web| web.web_logged_in == Some(false))
                    || (target.name != TargetName::Piliplus
                        && matches!(state.native_session, Some(crate::report::NativeSession::Guest)));
                if state.playback.failure.is_some()
                    && !known_signed_out
                    && attempt < attempts
                    && !interrupted()
                {
                    eprintln!("  retrying the same target in this round");
                    wait_until(Instant::now() + Duration::from_secs(metadata.parameters.cooldown_secs))?;
                    continue;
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
                    native_session: state.native_session,
                    startup_window: None,
                    chrome_navigation: None,
                });
                break;
            }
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
        TargetName::Piliplus if target.kind == TargetKind::Bundle => {
            Ok(piliplus::opening_method(guided))
        }
        _ => anyhow::bail!("online-play requires Chrome or a native GiliGili/Bilibili/PiliPlus bundle"),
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
    native_session: Option<crate::report::NativeSession>,
    restore_web: Option<(chrome::Page, danmaku_mask::Snapshot)>,
    isolated_home: Option<tempfile::TempDir>,
    diagnostics: Option<danmaku_mask::diagnostics::Reader>,
    danmaku_power: Option<(power::Sampler, power::Baseline)>,
    trace: Option<(trace::Recorder, Result<()>)>,
}

impl Observation {
    fn new(open_method: OpenMethod, danmaku: bool) -> Self {
        Self {
            playback: Playback {
                open_method,
                viewport: None,
                target_pid: None,
                t0_host_ns: None,
                steady_start_host_ns: None,
                steady_end_host_ns: None,
                confirmed_by_operator: false,
                attempts: 1,
                video_advanced_secs: None,
                fullscreen_clock_observation_secs: None,
                video_start_secs: None,
                video_end_secs: None,
                initial_progress_confirmed: false,
                video_width: None,
                video_height: None,
                player_paused: None,
                chrome_quality: None,
                desktop_quality: None,
                native_quality: None,
                native_quality_unavailable_reason: None,
                progress_evidence: None,
                window: None,
                danmaku_mask: danmaku.then(danmaku_mask::Evidence::default),
                xctrace: None,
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
            native_session: None,
            restore_web: None,
            isolated_home: None,
            diagnostics: None,
            danmaku_power: None,
            trace: None,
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

struct SampleWindow {
    started: Instant,
    duration: Duration,
    screenshot: Option<u32>,
}

struct RunContext<'a> {
    config: &'a Config,
    metadata: &'a Metadata,
    helpers: &'a Helpers,
    public_video: Option<&'a capture::PublicVideo>,
    directory: &'a Path,
    web_url: &'a str,
}

impl<'a> RunContext<'a> {
    fn align(&self, pid: i32) -> Result<(u32, crate::local::WindowBounds)> {
        if let Some(plan) = self.metadata.viewport.as_ref() {
            capture::place(&self.helpers.window, pid, plan.preparation_bounds_pt)
        } else {
            capture::align(&self.helpers.window, pid, self.config.window_size.bounds())
        }
    }

    fn apply_viewport(
        &self,
        session: &mut Session,
        playback: &mut Playback,
        clock: &mut NativeClock<'_>,
        page: Option<&chrome::Page>,
        fullscreen: &mut Option<Fullscreen<'a>>,
    ) -> Result<()> {
        let Some(plan) = &self.metadata.viewport else { return Ok(()) };
        let initial_window = clock.window;
        if plan.player_fullscreen {
            let guard = fullscreen.insert(Fullscreen::new(
                &self.helpers.window,
                clock.pid,
                clock.target,
                plan,
            ));
            if clock.target == TargetName::Chrome {
                session
                    .devtools
                    .as_mut()
                    .context("missing private player connection")?
                    .fullscreen_video(page.context("missing Chrome player page")?)?;
            }
            clock.window = guard.enter(initial_window)?;
        }
        let mut evidence =
            viewport::verify_online(&self.helpers.window, clock.pid, clock.window, plan)?;
        if plan.player_fullscreen {
            evidence.initial_window_id = Some(initial_window);
            playback.window = Some(evidence.sampling_bounds_pt);
        }
        playback.viewport = Some(evidence);
        Ok(())
    }

    fn observe(
        &self,
        session: &mut Session,
        target: &AppTarget,
        state: &mut Observation,
        fullscreen: &mut Option<Fullscreen<'a>>,
    ) -> Result<()> {
        let parameters = &self.metadata.parameters;
        let timeout = Duration::from_secs(parameters.startup_timeout_secs);
        let mask_scene = self.config.danmaku_mask.as_ref();
        let verify_quality =
            mask_scene.is_none() && self.config.chrome_login_source == ChromeLoginSource::CookieFile;
        let desktop_player =
            (verify_quality || mask_scene.is_some()) && target.name == TargetName::Bilibili;
        let launched_at = host_clock_ns();
        if state.playback.open_method == OpenMethod::GiligiliBilibiliDeepLink {
            let url = self.config.video.native_url_at(mask_scene.map(|d| d.start_secs));
            if let Some(scene) = mask_scene {
                let home = dm::isolate_giligili(self.directory, scene.mode)?;
                Macos.launch_giligili_isolated(session, &url, home.path())?;
                state.isolated_home = Some(home);
                let pipe = session
                    .launcher
                    .as_mut()
                    .and_then(|child| child.stderr.take())
                    .context("missing GiliGili diagnostics pipe")?;
                state.diagnostics = Some(danmaku_mask::diagnostics::Reader::start(pipe));
            } else {
                Macos.launch_giligili_link(session, &url)?;
            }
        } else if desktop_player {
            Macos.launch_bilibili_player(session)?;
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
        if target.name == TargetName::Piliplus {
            state.native_session = capture::native_session(&self.helpers.window, root.pid, target.name)?;
        }
        if mask_scene.is_some() && target.name == TargetName::Piliplus {
            self.start_danmaku_power(state)?;
        }
        let mut account = chrome::WebAccount::default();
        let mut page = match state.playback.open_method {
            OpenMethod::ChromeBilibiliNavigation => {
                let browser = session.devtools.as_mut().context("missing private player connection")?;
                let page = browser.page(self.web_url).or_else(|error| {
                    if mask_scene.is_some() {
                        browser.page(&self.config.video.web_url())
                    } else {
                        Err(error)
                    }
                })?;
                state.playback.t0_host_ns = Some(launched_at);
                let login_source = self.config.chrome_login_source;
                account = browser.web_account(&page).unwrap_or_default();
                let web_logged_in = account.logged_in;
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
            OpenMethod::BilibiliAxSearch | OpenMethod::BilibiliDesktopSearch => {
                let t0 = host_clock_ns();
                if let (Some(browser), Some(video)) = (session.devtools.as_mut(), self.public_video) {
                    if browser
                        .open_desktop_video(self.config.video.bvid(), &video.title)
                        .is_ok()
                    {
                        state.playback.open_method = OpenMethod::BilibiliDesktopSearch;
                    } else {
                        self.open_native_video(root.pid)?;
                    }
                } else {
                    self.open_native_video(root.pid)?;
                }
                state.playback.t0_host_ns = Some(t0);
                None
            }
            OpenMethod::PiliplusAxSearch => {
                self.align(root.pid)?;
                let t0 = host_clock_ns();
                piliplus::open(&self.helpers.window, root.pid, &self.config.video)?;
                state.playback.t0_host_ns = Some(t0);
                None
            }
            OpenMethod::BilibiliGuided | OpenMethod::PiliplusGuided => None,
        };
        if self.config.guided {
            guide(self.web_url, target.name, mask_scene)?;
            state.playback.confirmed_by_operator = true;
            if let Some((browser, page)) = session.devtools.as_mut().zip(page.as_ref())
                && let Some(web) = state.chrome_web.as_mut()
            {
                account = browser.web_account(page).unwrap_or_default();
                web.web_logged_in = account.logged_in;
            }
        }
        if matches!(
            state.playback.open_method,
            OpenMethod::BilibiliAxSearch | OpenMethod::BilibiliDesktopSearch
        ) {
            wait_until(Instant::now() + Duration::from_millis(1100))?;
        }
        let (window_id, bounds) = self.align(root.pid)?;
        state.playback.window = Some(bounds);
        if self.config.chrome_login_source != ChromeLoginSource::Guest
            && target.name == TargetName::Chrome
        {
            ensure!(
                state
                    .chrome_web
                    .as_ref()
                    .is_some_and(|web| web.web_logged_in == Some(true)),
                "Chrome login gate failed; playback sampling was not started"
            );
        }
        if target.name == TargetName::Giligili || (verify_quality && target.name == TargetName::Bilibili)
        {
            state.native_session = capture::native_session(&self.helpers.window, root.pid, target.name)?;
            ensure!(
                !verify_quality
                    || !matches!(state.native_session, Some(crate::report::NativeSession::Guest)),
                "native player is signed out"
            );
        }
        if desktop_player {
            let browser = session
                .devtools
                .as_mut()
                .context("missing private desktop player connection")?;
            let player = browser.active_player_page()?;
            if let Some(logged_in) = browser.desktop_logged_in(&player)? {
                state.native_session = Some(if logged_in {
                    crate::report::NativeSession::SignedIn
                } else {
                    crate::report::NativeSession::Guest
                });
                ensure!(logged_in || mask_scene.is_some(), "official desktop player is signed out");
            }
            page = Some(player);
        }
        let requires_hd = verify_quality && page.is_some();
        let mut clock = NativeClock {
            helper: &self.helpers.window,
            pid: root.pid,
            window: window_id,
            target: target.name,
            duration: mask_scene
                .and_then(|s| s.density.as_ref()?.duration_ms)
                .map(|ms| ms as f64 / 1000.0)
                .or_else(|| self.public_video.map(|video| video.duration)),
        };
        if mask_scene.is_some() {
            return self.observe_danmaku(session, state, root, clock, page.as_ref(), fullscreen);
        }
        let mut beginning = if let Some(page) = &page {
            let browser = session.devtools.as_mut().context("missing private player connection")?;
            let initial = wait_for_playback(browser, page, !self.config.guided, timeout)?;
            observe_browser_video(&mut state.playback, &initial);
            let beginning = if requires_hd {
                let mut quality = PlayerQuality::default();
                let selected =
                    choose_quality(browser, page, initial, account, self.config.guided, &mut quality);
                if desktop_player {
                    state.playback.desktop_quality = Some(quality);
                } else {
                    state.playback.chrome_quality = Some(quality);
                }
                wait_for_buffer(browser, page, selected?, self.config.play_secs)?
            } else {
                initial
            };
            observe_browser_video(&mut state.playback, &beginning);
            if let Some(quality) = state.playback.quality_mut() {
                check_video_quality(quality, &beginning)?;
            }
            let evidence = if desktop_player {
                ProgressEvidence::Desktop
            } else {
                ProgressEvidence::Browser
            };
            Progress::Clock(beginning.time, evidence)
        } else {
            let beginning = clock.wait(!self.config.guided, timeout)?;
            if target.name == TargetName::Giligili {
                self.observe_native_quality(state, &clock, verify_quality)?;
                match beginning {
                    Progress::Clock(_, evidence) => Progress::Clock(clock.reacquire()?, evidence),
                    Progress::Motion => Progress::Motion,
                }
            } else {
                beginning
            }
        };
        self.apply_viewport(session, &mut state.playback, &mut clock, page.as_ref(), fullscreen)?;
        let bounds = state.playback.window.context("missing aligned playback window")?;
        let fullscreen_progress_start = if fullscreen.is_some() {
            beginning = match beginning {
                Progress::Clock(_, evidence) => {
                    let start = if let Some(page) = &page {
                        session
                            .devtools
                            .as_mut()
                            .context("missing private player connection")?
                            .video_state(page, false)?
                            .context("video disappeared in fullscreen")?
                            .time
                    } else {
                        clock.reacquire()?
                    };
                    Progress::Clock(start, evidence)
                }
                Progress::Motion => {
                    ensure!(
                        capture::giligili_motion(&self.helpers.window, root.pid, clock.window)?,
                        "fullscreen video-region motion was not verified"
                    );
                    Progress::Motion
                }
            };
            let observed = Instant::now();
            wait_until(observed + PLAYER_FADE)?;
            Some(observed)
        } else {
            None
        };
        state.playback.progress_evidence = Some(beginning.evidence());
        state.playback.initial_progress_confirmed = true;
        if let Progress::Clock(seconds, _) = beginning {
            state.playback.video_start_secs = Some(seconds);
        }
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
        let observed = self.sample(
            session,
            state,
            root,
            page.as_ref(),
            SampleWindow { started, duration, screenshot: None },
        );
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
                    let browser =
                        session.devtools.as_mut().context("missing private player connection")?;
                    let end = browser
                        .video_state(page, false)?
                        .context("video disappeared during sampling")?;
                    state.playback.video_width = Some(end.width);
                    state.playback.video_height = Some(end.height);
                    state.playback.player_paused = Some(end.paused);
                    if let Some(quality) = state.playback.quality_mut() {
                        check_video_quality(quality, &end)?;
                    }
                    end.time
                } else {
                    clock.reacquire()?
                };
                let advanced = end - beginning;
                state.playback.video_end_secs = Some(end);
                state.playback.video_advanced_secs = Some(advanced);
                let rigorous_clock = verify_quality || target.name == TargetName::Piliplus;
                let observed_for = fullscreen_progress_start
                    .map_or(duration.as_secs_f64(), |start| start.elapsed().as_secs_f64());
                state.playback.fullscreen_clock_observation_secs =
                    fullscreen_progress_start.map(|_| observed_for);
                let minimum = observed_for * if rigorous_clock { 0.88 } else { 0.5 };
                let maximum = observed_for + 4.0;
                ensure!(
                    advanced >= minimum && advanced <= maximum,
                    "video advanced {advanced:.2}s in {observed_for:.2}s; steady playback could not be verified"
                );
            }
            Progress::Motion => {
                ensure!(
                    capture::giligili_motion(&self.helpers.window, root.pid, clock.window)?,
                    "GiliGili video-region motion not verified at the end of sampling"
                );
            }
        }
        if matches!(target.name, TargetName::Piliplus | TargetName::Giligili) {
            self.observe_native_quality(state, &clock, verify_quality)?;
        }
        let actual = capture::geometry(&self.helpers.window, root.pid, clock.window)?;
        ensure!(actual == bounds, "online playback window changed during sampling");
        Ok(())
    }

    fn open_native_video(&self, pid: i32) -> Result<()> {
        for _ in 0..2 {
            check_interrupted()?;
            if capture::open_bvid(&self.helpers.window, pid, self.config.video.bvid()).is_ok() {
                return Ok(());
            }
        }
        check_interrupted()?;
        capture::open_bvid(&self.helpers.window, pid, self.config.video.bvid())
    }

    fn observe_native_quality(
        &self,
        state: &mut Observation,
        clock: &NativeClock<'_>,
        verify_quality: bool,
    ) -> Result<()> {
        let (size, quality) = if clock.target == TargetName::Piliplus {
            match piliplus::video_info(clock.helper, clock.pid, clock.window) {
                Ok(info) => (Some((info.width, info.height)), info.quality),
                Err(error) => {
                    state.playback.native_quality_unavailable_reason = Some(format!("{error:#}"));
                    return Ok(());
                }
            }
        } else {
            let size = capture::giligili_video_size(clock.helper, clock.pid, clock.window)?;
            if verify_quality {
                let (width, height) = size.context("native player did not expose decoded dimensions")?;
                ensure!(
                    width >= 1920 || height >= 1080,
                    "native player reported sub-HD video at {width}x{height}"
                );
            }
            (size, None)
        };
        if let Some((width, height)) = size {
            state.playback.video_width = Some(width);
            state.playback.video_height = Some(height);
            state.playback.native_quality = quality;
        }
        Ok(())
    }

    fn sample(
        &self,
        session: &mut Session,
        state: &mut Observation,
        root: metrics::ProcessIdentity,
        page: Option<&chrome::Page>,
        window: SampleWindow,
    ) -> Result<()> {
        let SampleWindow { started, duration, screenshot } = window;
        let cadence = Duration::from_millis(self.metadata.parameters.sample_ms);
        let midpoint = started + duration / 2;
        let deadline = started + duration;
        thread::scope(|scope| -> Result<()> {
            let mut footprint = FootprintProbe::default();
            let mut next = started;
            let mut next_quality_sample = started + Duration::from_secs(1);
            let mut image = None;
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
                if now >= next_quality_sample {
                    next_quality_sample += Duration::from_secs(1);
                    if let Some((quality, page)) = state.playback.quality_mut().zip(page) {
                        let video = session
                            .devtools
                            .as_mut()
                            .context("missing private player connection")?
                            .video_state(page, false)?
                            .context("player unavailable during HD sampling")?;
                        check_video_quality(quality, &video)?;
                    }
                }
                if now >= midpoint
                    && image.is_none()
                    && let Some(window) = screenshot
                {
                    image = Some(scope.spawn(move || {
                        dm::steady_screenshot(&self.helpers.window, root.pid, window, self.directory)
                    }));
                    if let Some((browser, page)) = session.devtools.as_mut().zip(page)
                        && let Ok(snapshot) = dm::web_state(browser, page)
                        && let Some(evidence) = state.playback.danmaku_mask.as_mut()
                    {
                        evidence.middle = snapshot;
                    }
                }
                if now >= midpoint && footprint.ready()? {
                    let reference = state.samples.last().context("missing footprint reference")?;
                    let start = state.start_ns;
                    footprint.start(scope, tree, reference, &Macos, move || {
                        metrics::millis(Duration::from_nanos(host_clock_ns() - start))
                    });
                }
            }
            if let Some(task) = image
                && let Some(evidence) = state.playback.danmaku_mask.as_mut()
            {
                match task
                    .join()
                    .map_err(|_| anyhow::anyhow!("midpoint screenshot worker failed"))?
                {
                    Ok(()) => {
                        let round = self.directory.file_name().context("missing round directory")?;
                        evidence.steady_screenshot =
                            Some(std::path::PathBuf::from(round).join("steady.png"));
                    }
                    Err(error) => evidence.screenshot_failure = Some(format!("{error:#}")),
                }
            }
            state.footprint = footprint.finish()?;
            Ok(())
        })
    }
}

const QUALITY_PREFERENCE: [u16; 7] = [127, 120, 126, 125, 116, 112, 80];

fn reaches_tier(code: u16, state: &chrome::VideoState) -> bool {
    let (width, height) = match code {
        127 => (7680, 4320),
        120 | 125 | 126 => (3840, 2160),
        _ => (1920, 1080),
    };
    state.width >= width || state.height >= height
}

fn observe_browser_video(observation: &mut Playback, state: &chrome::VideoState) {
    observation.video_width = Some(state.width);
    observation.video_height = Some(state.height);
    observation.player_paused = Some(state.paused);
}

fn check_video_quality(quality: &mut PlayerQuality, state: &chrome::VideoState) -> Result<()> {
    quality.checked_samples += 1;
    quality.minimum_width = Some(quality.minimum_width.map_or(state.width, |min| min.min(state.width)));
    quality.minimum_height =
        Some(quality.minimum_height.map_or(state.height, |min| min.min(state.height)));
    let selected = quality.selected.unwrap_or(80);
    ensure!(
        reaches_tier(selected, state) && !state.paused,
        "player left sustained {} playback at {}x{}",
        super::quality_label(selected),
        state.width,
        state.height
    );
    if let (Some(expected), Some(active)) = (quality.selected, state.quality) {
        ensure!(
            expected == active,
            "player quality changed during the steady window ({expected} to {active})"
        );
    }
    Ok(())
}

fn choose_quality(
    browser: &mut chrome::Browser,
    page: &chrome::Page,
    initial: chrome::VideoState,
    account: chrome::WebAccount,
    guided: bool,
    evidence: &mut PlayerQuality,
) -> Result<chrome::VideoState> {
    let options = browser.quality_options(page)?;
    evidence.offered = options.iter().map(|choice| choice.code).collect();
    evidence.offered.sort_unstable();
    evidence.offered.dedup();
    evidence.eligible = QUALITY_PREFERENCE
        .into_iter()
        .filter(|code| {
            options.iter().any(|option| {
                option.code == *code
                    && !option.disabled
                    && (!option.premium
                        || account.premium != Some(false)
                        || initial.quality == Some(*code))
            })
        })
        .collect();
    if let Some(code) = initial.quality
        && QUALITY_PREFERENCE.contains(&code)
        && reaches_tier(code, &initial)
        && evidence.eligible.first().is_none_or(|first| *first == code)
    {
        evidence.selected = Some(code);
        return Ok(initial);
    }
    if !guided && let Some(code) = evidence.eligible.first().copied() {
        for _ in 0..3 {
            check_interrupted()?;
            if !browser.select_quality(page, code)? {
                continue;
            }
            evidence.attempted.push(code);
            let deadline = Instant::now() + Duration::from_secs(12);
            let mut start = None;
            while Instant::now() < deadline {
                check_interrupted()?;
                if let Some(video) = browser.video_state(page, true)? {
                    if !video.paused && video.quality == Some(code) && reaches_tier(code, &video) {
                        let first = *start.get_or_insert(video.time);
                        if video.time >= first + 0.70 {
                            evidence.selected = Some(code);
                            return Ok(video);
                        }
                    } else {
                        start = None;
                    }
                }
                thread::sleep(PAGE_POLL);
            }
        }
    }
    if evidence.eligible.is_empty() && reaches_tier(120, &initial) {
        evidence.selected = initial.quality.filter(|code| QUALITY_PREFERENCE.contains(code));
        return Ok(initial);
    }
    anyhow::bail!(
        "could not verify the highest playable HD quality before sampling (initial {}x{})",
        initial.width,
        initial.height
    )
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
            "no sustained player playback within {}s",
            timeout.as_secs()
        );
        thread::sleep(PAGE_POLL);
    }
}

fn wait_for_buffer(
    browser: &mut chrome::Browser,
    page: &chrome::Page,
    mut video: chrome::VideoState,
    play_secs: u64,
) -> Result<chrome::VideoState> {
    let target = (play_secs as f64 * 0.5).min(6.0);
    let deadline = Instant::now() + Duration::from_secs(15);
    while video.buffered_ahead < target || video.paused {
        check_interrupted()?;
        ensure!(
            Instant::now() < deadline,
            "HD video did not buffer enough for steady observation"
        );
        thread::sleep(PAGE_POLL);
        if let Some(current) = browser.video_state(page, false)? {
            video = current;
        }
    }
    Ok(video)
}

struct NativeClock<'a> {
    helper: &'a Path,
    pid: i32,
    window: u32,
    target: TargetName,
    duration: Option<f64>,
}

impl NativeClock<'_> {
    fn wait(&self, automatic: bool, timeout: Duration) -> Result<Progress> {
        let start = Instant::now();
        let deadline = start + timeout;
        let mut previous: Option<(f64, Instant)> = None;
        let mut attempted = false;
        loop {
            check_interrupted()?;
            if let Some((position, evidence)) = self.position()? {
                let now = Instant::now();
                if previous.is_some_and(|(before, observed)| {
                    position > before
                        && (self.target != TargetName::Piliplus
                            || position - before <= (now - observed).as_secs_f64() + 1.0)
                }) {
                    return Ok(Progress::Clock(position, evidence));
                }
                previous = Some((position, now));
            }
            if self.target == TargetName::Giligili
                && (self.duration.is_none() || start.elapsed() >= Duration::from_secs(4))
                && capture::giligili_motion(self.helper, self.pid, self.window)?
            {
                return Ok(Progress::Motion);
            }
            if automatic && !attempted && start.elapsed() >= Duration::from_secs(3) {
                attempted = capture::start_playback(self.helper, self.pid, self.target)?;
            }
            ensure!(
                Instant::now() < deadline,
                "no advancing native player clock within {}s; use --guided if playback needs interaction",
                timeout.as_secs()
            );
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn position(&self) -> Result<Option<(f64, ProgressEvidence)>> {
        if self.target == TargetName::Piliplus {
            return Ok(piliplus::position(self.helper, self.pid, self.window)?
                .map(|position| (position, ProgressEvidence::Accessibility)));
        }
        if self.target == TargetName::Giligili
            && let Some(duration) = self.duration
            && let Some(position) = capture::giligili_progress(self.helper, self.pid, duration)?
        {
            return Ok(Some((position, ProgressEvidence::Accessibility)));
        }
        capture::playback_position(self.helper, self.pid, self.window)
    }

    fn reacquire(&self) -> Result<f64> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            check_interrupted()?;
            if let Some((seconds, _)) = self.position()? {
                return Ok(seconds);
            }
            thread::sleep(PAGE_POLL);
        }
        anyhow::bail!("native playback clock disappeared during sampling")
    }
}

fn guide(url: &str, target: TargetName, mask: Option<&danmaku_mask::Config>) -> Result<()> {
    if let Some(mask) = mask {
        eprintln!(
            "  guided · requested mode {:?}, start {}s. Enable the actual portrait-mask control if present, not subtitle avoidance.",
            mask.mode, mask.start_secs
        );
    }
    if target == TargetName::Piliplus {
        eprintln!(
            "  guided · paste {url} into PiliPlus Search and submit, then start playback and press Enter here"
        );
    } else {
        eprintln!(
            "  guided · play {url} in {target}, choose a quality, then press Enter here to start sampling"
        );
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_piliplus_player_with_explicit_guided_fallback() {
        let mut target = AppTarget {
            name: TargetName::Piliplus,
            path: "PiliPlus.app".into(),
            executable: "PiliPlus.app/Contents/MacOS/PiliPlus".into(),
            bundle_id: None,
            build: None,
            version: None,
            architectures: vec![],
            kind: TargetKind::Bundle,
        };
        assert_eq!(opening_method(&target, false).unwrap(), OpenMethod::PiliplusAxSearch);
        assert_eq!(opening_method(&target, true).unwrap(), OpenMethod::PiliplusGuided);
        target.kind = TargetKind::Executable;
        assert!(opening_method(&target, false).is_err());
        assert!(opening_method(&target, true).is_err());
    }

    fn video(width: u32, height: u32, paused: bool, quality: u16) -> chrome::VideoState {
        chrome::VideoState {
            time: 1.0,
            paused,
            seeking: false,
            width,
            height,
            quality: Some(quality),
            buffered_ahead: 8.0,
        }
    }

    #[test]
    fn rejects_resolution_fallback_even_if_player_still_labels_it_4k() {
        let mut evidence = PlayerQuality { selected: Some(120), ..PlayerQuality::default() };
        assert!(check_video_quality(&mut evidence, &video(3840, 2160, false, 120)).is_ok());
        assert!(check_video_quality(&mut evidence, &video(1920, 1080, false, 120)).is_err());
        assert_eq!((evidence.minimum_width, evidence.minimum_height), (Some(1920), Some(1080)));
        assert_eq!(evidence.checked_samples, 2);
    }

    #[test]
    fn rejects_paused_or_mismatched_playback() {
        let mut evidence = PlayerQuality { selected: Some(120), ..PlayerQuality::default() };
        assert!(check_video_quality(&mut evidence, &video(3840, 2160, true, 120)).is_err());
        assert!(check_video_quality(&mut evidence, &video(3840, 2160, false, 125)).is_err());
    }
}
