use super::{
    Config, DecodeEvidence, Greybox, OfflineEvidence, OpenMethod, OpenPreference, Playback, Power,
    PowerBackend, Resources, http, vision,
};
use crate::{
    adapters::{AppTarget, TargetKind, TargetName, chrome, piliplus},
    fixtures::MediaMode,
    metrics::{self, FootprintCheck, Phase, Sample, Summary},
    platform::{
        AppController, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos,
            capture::{self, Capture, Event},
            commands::bounded,
            interrupted,
            native::{Helpers, host_clock_ns},
            network::NetworkProbe,
            observation::{FootprintProbe, check_interrupted, resources, take_sample, wait_until},
            power::{self, Sampler},
            trace,
            viewport::{Fullscreen, PLAYER_FADE},
        },
    },
    report::{Metadata, RunRecord, RunSet},
    scenarios::Parameters,
    viewport::{Layout, Plan},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    ops::Range,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

type Session = <Macos as AppController>::Session;
const POLL: Duration = Duration::from_millis(10);

pub fn run(metadata: &Metadata, directory: &Path) -> Result<RunSet> {
    let platform = Macos;
    platform.verify_window_session()?;
    let config = metadata.playback.as_ref().context("missing playback configuration")?;
    if let MediaMode::Stamped { frame_count, .. } = config.media.mode {
        ensure!(
            f64::from(frame_count) / config.media.source_rate.fps()
                >= (config.play_secs + config.play_warmup_secs) as f64 + 0.5,
            "fixture must exceed the warmup plus steady playback window by at least 0.5s"
        );
    }
    ensure!(
        metadata.targets.iter().all(|t| t.name == TargetName::Chrome
            || (matches!(t.name, TargetName::Giligili | TargetName::Bilibili | TargetName::Piliplus)
                && t.kind == TargetKind::Bundle
                && t.bundle_id.is_some())),
        "local-4k-play requires Chrome, GiliGili, Bilibili or PiliPlus targets"
    );
    let targets = metadata
        .targets
        .iter()
        .map(|target| opening_method(config, target).map(|(method, reason)| (target, method, reason)))
        .collect::<Result<Vec<_>>>()?;
    let use_ioreport = matches!(config.power_backend, PowerBackend::Auto | PowerBackend::Ioreport);
    let helpers = Helpers::build(directory, use_ioreport)?;
    let parameters = &metadata.parameters;
    let capture_hz = metadata
        .viewport
        .as_ref()
        .map_or_else(
            || metadata.environment.primary_display.as_ref().and_then(|d| d.refresh_hz),
            |plan| plan.display.refresh_hz.or(plan.display.max_refresh_hz),
        )
        .unwrap_or(60.0)
        .round()
        .clamp(60.0, 120.0) as u32;
    let mut result = RunSet::default();
    let mut ordinal = 0;
    for round in 1..=parameters.runs {
        for (target, open_method, open_method_reason) in &targets {
            check_interrupted()?;
            if ordinal > 0 {
                wait_until(Instant::now() + Duration::from_secs(parameters.cooldown_secs))?;
            }
            ordinal += 1;
            eprintln!("Round {round}/{} · {}", parameters.runs, target.name);
            let path = directory.join(format!("{ordinal:03}-{}", target.name));
            fs::create_dir(&path)?;
            let chrome = *open_method == OpenMethod::ChromeLocalHttpVideo;
            let server = chrome.then(|| http::Server::bind(&config.media.path)).transpose()?;
            let profile = chrome.then(|| chrome::Profile::new(directory, None)).transpose()?;
            let launch = profile.as_ref().zip(server.as_ref()).map(|(profile, server)| {
                chrome::Launch::new(profile, chrome::InitialPage::LocalPlayer(server.idle_url()))
            });
            let mut session = platform.session(target, launch);
            let before_launch = platform.ensure_stopped(&mut session).context("pre-launch cleanup")?;
            let execution = RunContext {
                platform: &platform,
                config,
                viewport: metadata.viewport.as_ref(),
                parameters,
                helpers: &helpers,
                directory: &path,
                capture_hz,
                server: server.as_ref(),
            };
            let MeasuredRun {
                mut playback,
                samples,
                footprint,
                summary,
                mut recorder,
                fullscreen,
            } = execution.measure(target, &mut session, *open_method, open_method_reason.clone());
            let mut saved = fullscreen.is_none().then(|| save_trace(recorder.as_mut())).flatten();
            if playback.failure.is_none()
                && let Some((pid, window)) = playback.target_pid.zip(playback.window)
            {
                let evidence = match target.name {
                    TargetName::Giligili if config.greybox => {
                        capture::giligili_decode(&helpers.window, pid, window.id)
                    }
                    TargetName::Piliplus => {
                        piliplus::video_info(&helpers.window, pid, window.id).map(|info| {
                            Some(DecodeEvidence {
                                width: info.width,
                                height: info.height,
                                codec: info.codec,
                                hardware_decoder: info.hardware_decoder,
                            })
                        })
                    }
                    _ => Ok(None),
                };
                match evidence {
                    Ok(info) => playback.decoder = info,
                    Err(error) => eprintln!("  decoder evidence unavailable · {error:#}"),
                }
            }
            if let Some(fullscreen) = fullscreen
                && let Err(error) = fullscreen.leave(playback.viewport.as_mut())
            {
                let message = format!("fullscreen cleanup: {error:#}");
                warn_geometry(&mut playback, message.clone());
                playback.failure.get_or_insert(message);
            }
            let after_run = platform.ensure_stopped(&mut session).context("post-playback cleanup")?;
            if let Some(profile) = profile {
                profile.close()?;
            }
            if saved.is_none() {
                saved = save_trace(recorder.as_mut());
            }
            if let Some((recorder, saved)) = recorder.zip(saved) {
                let steady = playback
                    .visual
                    .as_ref()
                    .and_then(|visual| Some(visual.steady_start_host_ns?..visual.steady_end_host_ns?));
                playback.xctrace = Some(recorder.finish(saved, steady, playback.target_pid, &samples));
            }
            if let Some(greybox) = playback.greybox.as_mut()
                && let Some(log) = greybox.log.clone()
            {
                *greybox = read_greybox(&log);
            }
            if let Some(reason) = playback.failure.as_ref() {
                eprintln!("  not measured · {reason}");
            }
            result.runs.push(RunRecord {
                round: Some(round),
                target: target.name,
                before_launch,
                after_run,
                samples,
                footprint,
                summary,
                playback: Some(playback),
                online: None,
                chrome_web: None,
                native_session: None,
                startup_window: None,
                chrome_navigation: None,
            });
            if interrupted() {
                break;
            }
        }
        if interrupted() {
            break;
        }
    }
    Ok(result)
}

fn save_trace(recorder: Option<&mut trace::Recorder>) -> Option<Result<()>> {
    recorder.map(|recorder| {
        eprintln!("  saving xctrace recording");
        recorder.save()
    })
}

struct RunContext<'a> {
    platform: &'a Macos,
    config: &'a Config,
    viewport: Option<&'a Plan>,
    parameters: &'a Parameters,
    helpers: &'a Helpers,
    directory: &'a Path,
    capture_hz: u32,
    server: Option<&'a http::Server>,
}

struct Observation<'a> {
    playback: Playback,
    samples: Vec<Sample>,
    idle_samples: Vec<Sample>,
    frames: Vec<vision::Frame>,
    footprint: Option<FootprintCheck>,
    start_ns: u64,
    process_ms: f64,
    ready_ms: f64,
    steady: Option<Range<u64>>,
    fullscreen: Option<Fullscreen<'a>>,
}

struct MeasuredRun<'a> {
    playback: Playback,
    samples: Vec<Sample>,
    footprint: Option<FootprintCheck>,
    summary: Summary,
    recorder: Option<trace::Recorder>,
    fullscreen: Option<Fullscreen<'a>>,
}

impl<'a> RunContext<'a> {
    fn steady(&self, first: u64, warmup_secs: u64) -> Range<u64> {
        let start = first + warmup_secs * vision::NS_PER_SEC;
        start..start + self.config.play_secs * vision::NS_PER_SEC
    }

    fn measure(
        &self,
        target: &AppTarget,
        session: &mut Session,
        open_method: OpenMethod,
        open_method_reason: Option<String>,
    ) -> MeasuredRun<'a> {
        let trace_log = (self.config.greybox && target.name == TargetName::Giligili)
            .then(|| self.directory.join("giligili.stderr"));
        let mut state = Observation {
            playback: Playback {
                viewport: None,
                open_method,
                open_method_reason,
                target_pid: None,
                window: None,
                requested_window_bounds: None,
                final_window_bounds: None,
                window_warnings: Vec::new(),
                t0_host_ns: None,
                application_ready_host_ns: None,
                baseline_start_host_ns: None,
                baseline_end_host_ns: None,
                failure: None,
                visual: None,
                capture: None,
                frame_observations: None,
                idle_samples: Vec::new(),
                resources: Resources::default(),
                idle_resources: Resources::default(),
                power: Power::default(),
                greybox: trace_log
                    .as_ref()
                    .map(|log| Greybox { log: Some(log.clone()), ..Greybox::default() }),
                xctrace: None,
                offline: (open_method == OpenMethod::PiliplusOfflineCache)
                    .then(OfflineEvidence::default),
                decoder: None,
            },
            samples: Vec::new(),
            idle_samples: Vec::new(),
            frames: Vec::new(),
            footprint: None,
            start_ns: host_clock_ns(),
            process_ms: 0.0,
            ready_ms: 0.0,
            steady: None,
            fullscreen: None,
        };
        let mut power = None;
        let mut recorder = None;
        let result =
            self.observe(target, session, &mut state, trace_log.as_deref(), &mut power, &mut recorder);
        if let Err(error) = result {
            state.playback.failure = Some(format!("{error:#}"));
        }
        if let Some(power) = power {
            let baseline = state
                .playback
                .baseline_start_host_ns
                .zip(state.playback.baseline_end_host_ns);
            let steady = state.steady.as_ref().map(|steady| (steady.start, steady.end));
            state.playback.power = match power.finish(baseline, steady) {
                Ok(power) => power,
                Err(error) => Power {
                    unavailable_reason: Some(format!("{error:#}")),
                    ..Power::default()
                },
            };
        }
        let summary = metrics::summarize(
            state.process_ms,
            state.ready_ms,
            &state.samples,
            state.footprint.as_ref(),
        );
        let idle = metrics::summarize(state.process_ms, state.ready_ms, &state.idle_samples, None);
        if state.playback.visual.is_some() {
            state.playback.resources = resources(&summary, &state.samples);
        }
        state.playback.idle_resources = resources(&idle, &state.idle_samples);
        state.playback.idle_samples = state.idle_samples;
        if !state.frames.is_empty() {
            let path = self.directory.join("capture-frames.jsonl");
            match write_frames(&path, &state.frames) {
                Ok(()) => state.playback.frame_observations = Some(path),
                Err(error) => state.playback.failure = Some(format!("save capture frames: {error:#}")),
            }
        }
        MeasuredRun {
            playback: state.playback,
            samples: state.samples,
            footprint: state.footprint,
            summary,
            recorder,
            fullscreen: state.fullscreen,
        }
    }

    fn observe(
        &self,
        target: &AppTarget,
        session: &mut Session,
        state: &mut Observation<'a>,
        log: Option<&Path>,
        power: &mut Option<Sampler>,
        recorder: &mut Option<trace::Recorder>,
    ) -> Result<()> {
        if let Some(log) = log {
            File::create_new(log)?;
        }
        self.platform.launch_with_trace(session, log)?;
        let deadline = Instant::now() + Duration::from_secs(self.parameters.startup_timeout_secs);
        let mut first_process = None;
        let pid = loop {
            check_interrupted()?;
            let tree = session.observe()?;
            if let Some(root) = tree.roots.first() {
                let first = *first_process.get_or_insert_with(host_clock_ns);
                if self.platform.has_main_window(&tree.members)? {
                    state.process_ms = ms(first - state.start_ns);
                    state.ready_ms = ms(host_clock_ns() - state.start_ns);
                    break root.pid;
                }
            }
            ensure!(
                Instant::now() < deadline,
                "target application did not show a qualifying window"
            );
            thread::sleep(Duration::from_millis(50));
        };
        state.playback.target_pid = Some(pid);
        wait_until(Instant::now() + Duration::from_secs(self.parameters.settle_secs))?;
        let size = self.config.window_size.context("missing requested window size")?;
        let requested = self
            .viewport
            .map_or_else(|| size.bounds(), |plan| plan.preparation_bounds_pt);
        state.playback.requested_window_bounds = Some(requested);
        let mut id = if self.viewport.is_some() {
            capture::place(&self.helpers.window, pid, requested)?.0
        } else {
            capture::resize(&self.helpers.window, pid, requested)?
        };
        let frame_count = match self.config.media.mode {
            MediaMode::Stamped { frame_count, .. } => Some(frame_count),
            MediaMode::Unstamped => None,
        };
        let log = self.directory.join("capture.stderr");
        let mut capture = Capture::start(
            &self.helpers.window,
            pid,
            capture::Source::Window(id),
            self.capture_hz,
            frame_count.is_some(),
            &log,
        )?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while state.playback.window.is_none() || !state.frames.iter().any(|f| f.status == 0) {
            check_interrupted()?;
            drain(&capture, state)
                .with_context(|| format!("prepare ScreenCaptureKit (see {})", log.display()))?;
            ensure!(
                Instant::now() < deadline,
                "ScreenCaptureKit did not produce an initial window frame"
            );
            thread::sleep(POLL);
        }
        let mut actual = state
            .playback
            .window
            .and_then(|window| window.bounds)
            .context("missing verified window bounds")?;
        ensure!(
            actual.width_pt == requested.width_pt && actual.height_pt == requested.height_pt,
            "outer window did not match requested playback dimensions: {requested:?} → {actual:?}"
        );
        if requested != actual {
            warn_geometry(
                &mut state.playback,
                format!("requested {requested:?}, CGWindowList measured {actual:?} before playback"),
            );
        }
        if let Some(plan) = self.viewport.filter(|plan| !plan.player_fullscreen) {
            let window = state.playback.window.context("missing capture window")?;
            state.playback.viewport =
                Some(plan.verify(id, actual, window.backing_scale.context("missing capture scale")?)?);
        }
        let offline = (state.playback.open_method == OpenMethod::PiliplusOfflineCache)
            .then_some(self.config.piliplus_offline.as_ref())
            .flatten();
        let prepare_before_trace = self.config.xctrace != super::TraceMode::None;
        if let Some(cache) = offline.filter(|_| prepare_before_trace) {
            piliplus::prepare_offline(&self.helpers.window, pid, cache)?;
        }
        state.playback.application_ready_host_ns = Some(host_clock_ns());
        let (hardware_trace, trace_result) = trace::begin(
            self.config.xctrace,
            self.directory,
            self.config.baseline_secs
                + self.parameters.startup_timeout_secs
                + self.config.play_warmup_secs
                + self.config.play_secs
                + 15,
        );
        *recorder = hardware_trace;
        state.playback.xctrace = trace_result;
        *power = power::start(
            &self.helpers.power,
            self.config.power_backend,
            self.parameters.sample_ms,
            self.directory,
            &mut state.playback.power,
        );
        let mut chrome_page = self
            .server
            .map(|server| -> Result<_> {
                session
                    .devtools
                    .as_mut()
                    .context("missing isolated Chrome connection")?
                    .page(&server.idle_url())
            })
            .transpose()?;
        let baseline_start = host_clock_ns();
        let baseline_end = baseline_start + self.config.baseline_secs * vision::NS_PER_SEC;
        state.playback.baseline_start_host_ns = Some(baseline_start);
        state.playback.baseline_end_host_ns = Some(baseline_end);
        let period = self.parameters.sample_ms * 1_000_000;
        let mut next = baseline_start;
        while host_clock_ns() < baseline_end {
            check_interrupted()?;
            drain(&capture, state)?;
            if host_clock_ns() >= next {
                take_sample(session, &mut state.idle_samples, state.start_ns, Phase::Steady)?;
                next = next_tick(next, period);
            }
            thread::sleep(POLL);
        }
        let pre_open = capture::geometry(&self.helpers.window, pid, id)?;
        ensure!(
            pre_open == actual,
            "window geometry changed during the idle baseline: {actual:?} → {pre_open:?}"
        );
        let mut network = None;
        let armed = host_clock_ns();
        state.playback.t0_host_ns = if let Some((server, page)) = self.server.zip(chrome_page.take()) {
            Some(
                session
                    .devtools
                    .as_mut()
                    .context("missing isolated Chrome connection")?
                    .navigate(&page, &server.player_url())?,
            )
        } else if let Some(cache) = offline {
            let opened = if prepare_before_trace {
                piliplus::play_prepared_offline(&self.helpers.window, pid, cache)
            } else {
                piliplus::open_offline(&self.helpers.window, pid, cache)
            };
            Some(opened?)
        } else {
            submit(self.helpers, target, pid, state.playback.open_method, &self.config.media.path)
                .context("submit media open request")?
        };
        let gate = state.playback.t0_host_ns.unwrap_or(armed);
        let startup_deadline =
            host_clock_ns() + self.parameters.startup_timeout_secs * vision::NS_PER_SEC;
        let gate = if let Some(cache) = offline {
            let mut tried_play = false;
            loop {
                check_interrupted()?;
                drain(&capture, state)?;
                if piliplus::owns_cache_files(pid, cache)? {
                    state
                        .playback
                        .offline
                        .as_mut()
                        .context("missing offline evidence")?
                        .matched_file_handles = true;
                    break host_clock_ns();
                }
                ensure!(
                    host_clock_ns() < startup_deadline,
                    "PiliPlus did not open the verified local cache files"
                );
                if !tried_play && host_clock_ns().saturating_sub(gate) > 1_500_000_000 {
                    let _ = capture::start_playback(&self.helpers.window, pid, TargetName::Piliplus)?;
                    tried_play = true;
                }
                thread::sleep(Duration::from_millis(200));
            }
        } else {
            gate
        };
        let first = loop {
            check_interrupted()?;
            drain(&capture, state).with_context(|| format!("capture window (see {})", log.display()))?;
            if let Some(first) = vision::onset(&state.frames, gate, frame_count) {
                break first;
            }
            ensure!(
                host_clock_ns() < startup_deadline,
                "no {} onset within {}s ({} complete frames captured after open)",
                if frame_count.is_some() {
                    "validated barcode"
                } else {
                    "sustained window-motion"
                },
                self.parameters.startup_timeout_secs,
                state.frames.iter().filter(|f| f.pts >= gate && f.status == 0).count()
            );
            thread::sleep(POLL);
        };
        if let Some((cache, evidence)) = offline.zip(state.playback.offline.as_mut()) {
            evidence.start_position_secs = piliplus::position(&self.helpers.window, pid, id)?;
            evidence.matched_file_handles = piliplus::owns_cache_files(pid, cache)?;
            ensure!(
                evidence.matched_file_handles,
                "PiliPlus did not open the verified local cache files before steady sampling"
            );
        }
        eprintln!(
            "  first visual evidence · {} ms",
            state
                .playback
                .t0_host_ns
                .map_or_else(|| "guided".to_owned(), |t| format!("{:.1}", ms(first.saturating_sub(t))))
        );
        let mut log = log;
        let steady = if let Some(plan) = self.viewport.filter(|plan| plan.player_fullscreen) {
            drop(capture);
            let fullscreen =
                state
                    .fullscreen
                    .insert(Fullscreen::new(&self.helpers.window, pid, target.name, plan));
            if let Some(server) = self.server {
                let browser = session
                    .devtools
                    .as_mut()
                    .context("missing isolated Chrome connection")?;
                let page = browser.page(&server.player_url())?;
                browser.fullscreen_video(&page)?;
            }
            let initial_id = id;
            fullscreen.enter(id)?;
            state.playback.window = None;
            let rebound = state.frames.len();
            log = self.directory.join("capture-fullscreen.stderr");
            capture = Capture::start(
                &self.helpers.window,
                pid,
                capture::Source::PlayerFullscreen { display: plan.display.id },
                self.capture_hz,
                frame_count.is_some(),
                &log,
            )?;
            let gate = host_clock_ns();
            let deadline = Instant::now() + Duration::from_secs(4);
            let fullscreen_first = loop {
                check_interrupted()?;
                drain(&capture, state)
                    .with_context(|| format!("capture fullscreen window (see {})", log.display()))?;
                if let Some(at) = vision::onset(&state.frames[rebound..], gate, frame_count) {
                    break at;
                }
                ensure!(
                    Instant::now() < deadline,
                    "no advancing video frames in the rebound fullscreen window"
                );
                thread::sleep(POLL);
            };
            let window = state.playback.window.context("missing fullscreen capture window")?;
            id = window.id;
            actual = window.bounds.context("missing fullscreen bounds")?;
            let scale = window.backing_scale.context("missing fullscreen backing scale")?;
            let evidence = state.playback.viewport.insert(plan.verify(id, actual, scale)?);
            evidence.initial_window_id = Some(initial_id);
            eprintln!(
                "  fullscreen player · window {initial_id} → {id} · {}",
                evidence.actual_backing_px
            );
            self.steady(fullscreen_first, self.config.play_warmup_secs.max(PLAYER_FADE.as_secs()))
        } else {
            self.steady(first, self.config.play_warmup_secs)
        };
        state.steady = Some(steady.clone());
        next = steady.start;
        let measured = thread::scope(|scope| -> Result<()> {
            let mut footprint = FootprintProbe::default();
            loop {
                check_interrupted()?;
                drain(&capture, state)
                    .with_context(|| format!("capture window (see {})", log.display()))?;
                let now = host_clock_ns();
                if now >= steady.end + 70_000_000 {
                    break;
                }
                let check_due = now >= steady.start.midpoint(steady.end)
                    && steady.contains(&now)
                    && footprint.ready()?;
                let sample_due = now >= next && steady.contains(&now);
                if sample_due || check_due {
                    let tree = take_sample(session, &mut state.samples, state.start_ns, Phase::Steady)?;
                    ensure!(
                        tree.roots.iter().any(|root| root.pid == pid),
                        "playback did not remain in benchmark target PID {pid}"
                    );
                    next = if sample_due {
                        next_tick(next, period)
                    } else {
                        now + period
                    };
                    if self.config.piliplus_offline.is_some() && network.is_none() {
                        network =
                            Some(NetworkProbe::start(tree.members.iter().map(|member| member.pid)));
                    }
                    if check_due {
                        let reference = state.samples.last().context("missing footprint reference")?;
                        let start = state.start_ns;
                        footprint.start(scope, tree, reference, self.platform, move || {
                            ms(host_clock_ns() - start)
                        });
                    }
                }
                thread::sleep(POLL);
            }
            state.footprint = footprint.finish()?;
            Ok(())
        });
        measured?;
        let final_bounds = capture::geometry(&self.helpers.window, pid, id)?;
        state.playback.final_window_bounds = Some(final_bounds);
        ensure!(
            final_bounds == actual,
            "main window geometry changed during playback: {actual:?} → {final_bounds:?}"
        );
        state.samples.retain(|sample| {
            steady.contains(&(state.start_ns + (sample.elapsed_ms * vision::NS_PER_MS).round() as u64))
        });
        let (visual, capture_quality) = vision::summarize(
            &state.frames,
            first,
            steady.clone(),
            state.playback.t0_host_ns,
            self.config.media.source_rate.fps(),
            frame_count,
            self.capture_hz,
        );
        if frame_count.is_some() {
            ensure!(
                visual.unique_frames.unwrap_or_default() > 1,
                "only one distinct video frame was observed"
            );
            ensure!(
                state
                    .frames
                    .iter()
                    .any(|f| (steady.end - 500_000_000..steady.end).contains(&f.pts)
                        && f.barcode.is_some()),
                "fixture stopped before the end of the requested playback window"
            );
        }
        let verified_crc = capture_quality.valid_barcode_frames == Some(capture_quality.complete_frames)
            && capture_quality.complete_frames > 0;
        let coverage = capture_quality.capture_window_coverage_pct;
        state.playback.visual = Some(visual);
        state.playback.capture = Some(capture_quality);
        if state.fullscreen.is_some() {
            ensure!(
                coverage >= 98.0,
                "fullscreen capture covers only {coverage:.2}% of the steady interval"
            );
            if frame_count.is_some() {
                ensure!(
                    verified_crc,
                    "fullscreen capture did not decode a valid CRC on every complete frame"
                );
                ensure!(
                    state
                        .frames
                        .iter()
                        .filter(|f| steady.contains(&f.pts) && f.status == 0)
                        .all(|f| f.fullscreen_video_fit == Some(true)),
                    "fullscreen barcode geometry did not match an edge-to-edge, aspect-fit video"
                );
                if let Some(viewport) = &mut state.playback.viewport {
                    viewport.layout = Layout::BarcodeVerifiedPlayerFullscreen;
                }
            }
        }
        if let Some((cache, evidence)) = offline.zip(state.playback.offline.as_mut()) {
            evidence.end_position_secs = piliplus::position(&self.helpers.window, pid, id)?;
            evidence.matched_file_handles &= piliplus::owns_cache_files(pid, cache)?;
            let progress = evidence
                .end_position_secs
                .zip(evidence.start_position_secs)
                .map(|(end, start)| end - start)
                .context("PiliPlus offline clock was not observable")?;
            ensure!(
                evidence.matched_file_handles,
                "PiliPlus released a verified local cache file during playback"
            );
            ensure!(
                progress + 1.0 >= self.config.play_secs as f64,
                "PiliPlus offline clock advanced {progress:.1}s, below the measured playback duration"
            );
            match network
                .context("missing offline network probe")
                .and_then(|probe| probe)
                .and_then(NetworkProbe::finish)
            {
                Ok(traffic) => {
                    evidence.rx_bytes = Some(traffic.rx);
                    evidence.tx_bytes = Some(traffic.tx);
                    evidence.network_intervals = 1;
                    evidence.network_duration_secs = Some(self.config.play_secs);
                }
                Err(error) => evidence.network_unavailable_reason = Some(format!("{error:#}")),
            }
        } else if let Some(Ok(network)) = network {
            let _ = network.finish();
        }
        Ok(())
    }
}

fn warn_geometry(playback: &mut Playback, warning: String) {
    eprintln!("  window warning · {warning}");
    playback.window_warnings.push(warning);
}

fn opening_method(config: &Config, target: &AppTarget) -> Result<(OpenMethod, Option<String>)> {
    if target.name == TargetName::Chrome {
        return Ok((OpenMethod::ChromeLocalHttpVideo, None));
    }
    if target.name == TargetName::Piliplus {
        ensure!(
            config.piliplus_offline.is_some(),
            "PiliPlus requires --piliplus-offline-cache for local playback"
        );
        ensure!(
            !config.guided && config.open_method != OpenPreference::Ax,
            "PiliPlus uses AX offline-library navigation"
        );
        return Ok((OpenMethod::PiliplusOfflineCache, None));
    }
    if config.guided {
        return Ok((OpenMethod::Guided, None));
    }
    if config.open_method == OpenPreference::Ax {
        ensure!(
            target.name == TargetName::Giligili,
            "--open-method ax is only supported for GiliGili"
        );
        return Ok((OpenMethod::AxFileDialog, Some("explicit --open-method ax".into())));
    }
    if config.open_method == OpenPreference::Auto && target.name == TargetName::Giligili {
        let documents = Command::new("/usr/libexec/PlistBuddy")
            .arg("-c")
            .arg("Print :CFBundleDocumentTypes:0")
            .arg(target.path.join("Contents/Info.plist"))
            .output()?;
        if !documents.status.success() {
            let reason =
                "GiliGili bundle does not declare document types; falling back to AX file dialog";
            eprintln!("  open method · {reason}");
            return Ok((OpenMethod::AxFileDialog, Some(reason.into())));
        }
    }
    Ok((OpenMethod::OsOpenFile, None))
}

fn guide(path: &Path) {
    eprintln!(
        "  guided · open {} in the target application now; manual confirmation time is not measured",
        path.display()
    );
}

fn submit(
    helpers: &Helpers,
    target: &AppTarget,
    pid: i32,
    method: OpenMethod,
    media: &Path,
) -> Result<Option<u64>> {
    match method {
        OpenMethod::ChromeLocalHttpVideo | OpenMethod::PiliplusOfflineCache => {
            bail!("target-specific playback setup is missing")
        }
        OpenMethod::Guided => {
            guide(media);
            Ok(None)
        }
        OpenMethod::OsOpenFile => {
            let mut command = Command::new("/usr/bin/open");
            command.arg("-a").arg(&target.path).arg(media);
            let t0 = host_clock_ns();
            let status = command.status().context("invoke macOS open")?;
            ensure!(status.success(), "macOS open failed ({status})");
            Ok(Some(t0))
        }
        OpenMethod::AxFileDialog => {
            let mut command = Command::new(&helpers.window);
            command.arg("open").arg(pid.to_string()).arg(media);
            let result = bounded(&mut command, Duration::from_secs(24))?;
            ensure!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr).trim());
            let clock = std::str::from_utf8(&result.stdout)?.trim().parse()?;
            Ok(Some(clock))
        }
    }
}

fn drain(capture: &Capture, state: &mut Observation<'_>) -> Result<()> {
    while let Some(event) = capture.poll()? {
        match event {
            Event::Window(window) => state.playback.window = Some(window),
            Event::Frame(frame) => state.frames.push(frame),
        }
    }
    Ok(())
}

fn write_frames(path: &Path, frames: &[vision::Frame]) -> Result<()> {
    let mut writer = BufWriter::new(File::create_new(path)?);
    for frame in frames {
        serde_json::to_writer(&mut writer, frame)?;
        writer.write_all(b"\n")?;
    }
    writer.flush()?;
    Ok(())
}

fn read_greybox(log: &Path) -> Greybox {
    let mut result = Greybox { log: Some(log.into()), ..Greybox::default() };
    let Ok(text) = fs::read_to_string(log) else {
        return result;
    };
    for line in text.lines() {
        let Some(record) = line.strip_prefix("giligili.startup ") else {
            continue;
        };
        let mut parts = record.split_ascii_whitespace();
        let attempt = parts
            .next()
            .and_then(|s| s.strip_prefix("attempt="))
            .and_then(|s| s.parse().ok());
        let stage = parts.next().and_then(|s| s.strip_prefix("stage="));
        let value = parts
            .next()
            .and_then(|s| s.strip_prefix("elapsed_us="))
            .and_then(|s| s.parse::<u64>().ok())
            .map(|us| us as f64 / 1000.0);
        if attempt.is_none() || (result.attempt.is_some() && result.attempt != attempt) {
            continue;
        }
        let field = match stage {
            Some("MpvFileLoaded") => &mut result.mpv_file_loaded_ms,
            Some("FirstFrameProduced") => &mut result.first_frame_produced_ms,
            Some("FirstFramePaintPass") => &mut result.first_frame_paint_pass_ms,
            _ => continue,
        };
        if field.is_none() {
            *field = value;
        }
        result.attempt = attempt;
    }
    result
}

fn next_tick(previous: u64, period: u64) -> u64 {
    previous + (host_clock_ns().saturating_sub(previous) / period + 1) * period
}

fn ms(ns: u64) -> f64 {
    ns as f64 / vision::NS_PER_MS
}
