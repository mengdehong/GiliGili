use super::{
    Config, Greybox, OpenMethod, OpenPreference, Playback, Power, PowerBackend, Resources, WindowBounds,
    vision,
};
use crate::{
    adapters::{AppTarget, TargetKind, TargetName},
    fixtures::MediaMode,
    metrics::{self, FootprintCheck, Phase, Sample, Summary},
    platform::{
        AppController, EnvironmentProbe, ProcessTree, ProcessTreeSampler, WindowObserver,
        macos::{
            Macos,
            capture::{self, Capture, Event},
            commands::bounded,
            interrupted,
            native::{Helpers, host_clock_ns},
            power::Sampler,
            trace,
        },
    },
    report::{Metadata, RunRecord, RunSet},
    scenarios::Parameters,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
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
        metadata
            .targets
            .iter()
            .all(|t| matches!(t.name, TargetName::Giligili | TargetName::Bilibili)
                && t.kind == TargetKind::Bundle
                && t.bundle_id.is_some()),
        "local-4k-play requires installed GiliGili and/or Bilibili bundles"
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
        .environment
        .primary_display
        .as_ref()
        .and_then(|d| d.refresh_hz)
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
            let mut session = platform.session(target);
            let before_launch = platform.ensure_stopped(&mut session).context("pre-launch cleanup")?;
            let execution = RunContext {
                platform: &platform,
                config,
                parameters,
                helpers: &helpers,
                directory: &path,
                capture_hz,
            };
            let MeasuredRun {
                mut playback,
                samples,
                footprint,
                summary,
                mut recorder,
            } = execution.measure(target, &mut session, *open_method, open_method_reason.clone());
            let saved = recorder.as_mut().map(|recorder| {
                eprintln!("  saving xctrace recording");
                recorder.save()
            });
            let after_run = platform.ensure_stopped(&mut session).context("post-playback cleanup")?;
            if let Some((recorder, saved)) = recorder.zip(saved) {
                playback.xctrace = Some(recorder.finish(saved, &playback, &samples));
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

struct RunContext<'a> {
    platform: &'a Macos,
    config: &'a Config,
    parameters: &'a Parameters,
    helpers: &'a Helpers,
    directory: &'a Path,
    capture_hz: u32,
}

struct Observation {
    playback: Playback,
    samples: Vec<Sample>,
    idle_samples: Vec<Sample>,
    frames: Vec<vision::Frame>,
    footprint: Option<FootprintCheck>,
    start_ns: u64,
    process_ms: f64,
    ready_ms: f64,
    first: Option<u64>,
}

struct MeasuredRun {
    playback: Playback,
    samples: Vec<Sample>,
    footprint: Option<FootprintCheck>,
    summary: Summary,
    recorder: Option<trace::Recorder>,
}

impl RunContext<'_> {
    fn steady(&self, first: u64) -> Range<u64> {
        let start = first + self.config.play_warmup_secs * vision::NS_PER_SEC;
        start..start + self.config.play_secs * vision::NS_PER_SEC
    }

    fn measure(
        &self,
        target: &AppTarget,
        session: &mut Session,
        open_method: OpenMethod,
        open_method_reason: Option<String>,
    ) -> MeasuredRun {
        let trace_log = (self.config.greybox && target.name == TargetName::Giligili)
            .then(|| self.directory.join("giligili.stderr"));
        let mut state = Observation {
            playback: Playback {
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
            },
            samples: Vec::new(),
            idle_samples: Vec::new(),
            frames: Vec::new(),
            footprint: None,
            start_ns: host_clock_ns(),
            process_ms: 0.0,
            ready_ms: 0.0,
            first: None,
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
            let steady = state.first.map(|first| {
                let steady = self.steady(first);
                (steady.start, steady.end)
            });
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
        }
    }

    fn observe(
        &self,
        target: &AppTarget,
        session: &mut Session,
        state: &mut Observation,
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
        let requested = WindowBounds {
            x_pt: 64.0,
            y_pt: 96.0,
            width_pt: f64::from(size.width_pt),
            height_pt: f64::from(size.height_pt),
        };
        state.playback.requested_window_bounds = Some(requested);
        let id = capture::resize(&self.helpers.window, pid, requested)?;
        let frame_count = match self.config.media.mode {
            MediaMode::Stamped { frame_count, .. } => Some(frame_count),
            MediaMode::Unstamped => None,
        };
        let log = self.directory.join("capture.stderr");
        let capture =
            Capture::start(&self.helpers.window, pid, id, self.capture_hz, frame_count.is_some(), &log)?;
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
        let actual = state
            .playback
            .window
            .and_then(|window| window.bounds)
            .context("missing verified window bounds")?;
        if requested != actual {
            warn_geometry(
                &mut state.playback,
                format!("requested {requested:?}, CGWindowList measured {actual:?} before playback"),
            );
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
        match self.config.power_backend {
            PowerBackend::Auto | PowerBackend::Ioreport => {
                match self
                    .helpers
                    .power
                    .as_ref()
                    .map(|p| Sampler::start(p, self.parameters.sample_ms, self.directory))
                {
                    Some(Ok(sampler)) => *power = Some(sampler),
                    Some(Err(error)) => {
                        state.playback.power.unavailable_reason = Some(format!("{error:#}"))
                    }
                    None => state.playback.power.unavailable_reason = self.helpers.power_error.clone(),
                }
            }
            PowerBackend::Powermetrics => {
                state.playback.power.unavailable_reason = Some("powermetrics is not a verified backend on this host; privileged sampling was unavailable".into());
            }
            PowerBackend::None => {}
        }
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
        let armed = host_clock_ns();
        state.playback.t0_host_ns =
            submit(self.helpers, target, pid, state.playback.open_method, &self.config.media.path)
                .context("submit media open request")?;
        let gate = state.playback.t0_host_ns.unwrap_or(armed);
        let startup_deadline =
            host_clock_ns() + self.parameters.startup_timeout_secs * vision::NS_PER_SEC;
        next = host_clock_ns();
        let measured = thread::scope(|scope| -> Result<()> {
            let mut footprint_worker = None;
            loop {
                check_interrupted()?;
                drain(&capture, state)
                    .with_context(|| format!("capture window (see {})", log.display()))?;
                let now = host_clock_ns();
                if state.first.is_none() {
                    state.first = vision::onset(&state.frames, gate, frame_count);
                    if let Some(first) = state.first {
                        next = self.steady(first).start;
                        eprintln!(
                            "  first visual evidence · {} ms",
                            state.playback.t0_host_ns.map_or_else(
                                || "guided".to_owned(),
                                |t| format!("{:.1}", ms(first.saturating_sub(t)))
                            )
                        );
                    } else if now >= startup_deadline {
                        bail!(
                            "no {} onset within {}s ({} complete frames captured after open)",
                            if frame_count.is_some() {
                                "validated barcode"
                            } else {
                                "sustained window-motion"
                            },
                            self.parameters.startup_timeout_secs,
                            state.frames.iter().filter(|f| f.pts >= gate && f.status == 0).count()
                        );
                    }
                }
                let Some(steady) = state.first.map(|first| self.steady(first)) else {
                    thread::sleep(POLL);
                    continue;
                };
                if now >= steady.end + 70_000_000 {
                    break;
                }
                let check_due = footprint_worker.is_none()
                    && now >= steady.start.midpoint(steady.end)
                    && steady.contains(&now);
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
                    if check_due {
                        let reference = state.samples.last().context("missing footprint reference")?;
                        let (stamp, bytes) = (reference.elapsed_ms, reference.tree_footprint_bytes);
                        let start = state.start_ns;
                        footprint_worker = Some(scope.spawn(move || {
                            check_footprint(self.platform, tree.members, stamp, bytes, start)
                        }));
                    }
                }
                thread::sleep(POLL);
            }
            if let Some(worker) = footprint_worker.take() {
                state.footprint = Some(worker.join().map_err(|_| anyhow!("footprint worker panicked"))?);
            }
            Ok(())
        });
        measured?;
        let final_bounds = capture::geometry(&self.helpers.window, pid, id)?;
        state.playback.final_window_bounds = Some(final_bounds);
        ensure!(
            final_bounds == actual,
            "main window geometry changed during playback: {actual:?} → {final_bounds:?}"
        );
        let first = state.first.context("missing first presentation")?;
        let steady = self.steady(first);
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
        state.playback.visual = Some(visual);
        state.playback.capture = Some(capture_quality);
        Ok(())
    }
}

fn warn_geometry(playback: &mut Playback, warning: String) {
    eprintln!("  window warning · {warning}");
    playback.window_warnings.push(warning);
}

fn opening_method(config: &Config, target: &AppTarget) -> Result<(OpenMethod, Option<String>)> {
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

fn drain(capture: &Capture, state: &mut Observation) -> Result<()> {
    while let Some(event) = capture.poll()? {
        match event {
            Event::Window(window) => state.playback.window = Some(window),
            Event::Frame(frame) => state.frames.push(frame),
        }
    }
    Ok(())
}

fn take_sample(
    session: &mut Session,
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

fn check_footprint(
    platform: &Macos,
    processes: Vec<metrics::ProcessIdentity>,
    sample_elapsed_ms: f64,
    sampled_footprint_bytes: Option<u64>,
    start: u64,
) -> FootprintCheck {
    let result = platform.footprint(&processes);
    let measured_elapsed_ms = ms(host_clock_ns() - start);
    let (reading, unavailable_reason) = match result {
        Ok(value) => (Some(value), None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    let difference_percent = sampled_footprint_bytes
        .filter(|&v| v > 0)
        .zip(reading.as_ref())
        .map(|(v, reading)| (reading.dedup_bytes as f64 / v as f64 - 1.0) * 100.0);
    FootprintCheck {
        sample_elapsed_ms,
        measured_elapsed_ms,
        processes,
        sampled_footprint_bytes,
        difference_percent,
        reading,
        unavailable_reason,
    }
}

fn resources(summary: &Summary, samples: &[Sample]) -> Resources {
    Resources {
        steady_footprint_mb: summary.idle_steady_footprint_mb,
        peak_footprint_mb: summary.peak_footprint_mb,
        dedup_footprint_mb: summary.footprint_dedup_mb,
        steady_rss_mb: summary.idle_steady_rss_mb,
        steady_cpu_pct: summary.idle_cpu_median_percent,
        peak_cpu_pct: samples.iter().filter_map(|s| s.cpu_percent).max_by(f64::total_cmp),
        peak_processes: (!samples.is_empty()).then_some(summary.peak_process_count),
        peak_threads: summary.peak_thread_count,
    }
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

fn check_interrupted() -> Result<()> {
    ensure!(!interrupted(), "benchmark interrupted");
    Ok(())
}

fn wait_until(deadline: Instant) -> Result<()> {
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

fn next_tick(previous: u64, period: u64) -> u64 {
    previous + (host_clock_ns().saturating_sub(previous) / period + 1) * period
}

fn ms(ns: u64) -> f64 {
    ns as f64 / vision::NS_PER_MS
}
