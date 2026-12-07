mod audio_add;
mod diagnostics;
mod renderer;
mod software;

use std::{
    cell::Cell,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use libmpv2::{
    Error as MpvError, Mpv, MpvInitializer, events::Event, mpv_end_file_reason, mpv_error,
};
use media_core::{
    playback::{
        AudioGate, Backend, Command, Mode, Options, Phase, Player, Reporter, StartupStage,
        StartupTrace, Status, SubtitleFile, Updates, VideoSync,
        stream::{PositionSample, Retry, START_TIMEOUT, StreamError, StreamEvent, StreamState},
    },
    source::{AudioCandidates, LocalTracks, MediaCandidate, Source, TrackVolume},
};

use audio_add::AudioAdd;
use diagnostics::{Measurements, playback_info};
use renderer::Renderer;

const FRAME_INTERVAL: Duration = Duration::from_millis(8);
const STATUS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct MpvBackend {
    stopping: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
}

struct MpvPlayer {
    commands: mpsc::Sender<Command>,
    audio: AudioGate,
    viewport: Cell<[u32; 2]>,
    worker: Option<thread::JoinHandle<()>>,
    stopping: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
}

struct PlayerMute {
    background: AudioGate,
    segment: bool,
    applied: bool,
}

impl PlayerMute {
    fn update(&mut self, mpv: &Mpv) -> libmpv2::Result<()> {
        let muted = self.segment || self.background.muted();
        if muted != self.applied {
            mpv.set_property("mute", muted)?;
            self.applied = muted;
        }
        Ok(())
    }
}

#[derive(Default)]
struct PlaybackPause {
    paused: bool,
    suspended: bool,
    waiting_for_audio: bool,
}

impl PlaybackPause {
    fn apply(&self, mpv: &Mpv) -> libmpv2::Result<()> {
        mpv.set_property(
            "pause",
            self.paused || self.suspended || self.waiting_for_audio,
        )
    }

    fn set_startup_hold(&mut self, mpv: &Mpv, held: bool) -> libmpv2::Result<()> {
        if self.waiting_for_audio != held {
            self.waiting_for_audio = held;
            self.apply(mpv)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct CacheReadAhead {
    cache_seconds: Option<f64>,
    demuxer_seconds: Option<f64>,
    limited: bool,
}

impl CacheReadAhead {
    fn update(&mut self, mpv: &Mpv, limited: bool) {
        if self.limited == limited {
            return;
        }
        self.limited = limited;
        Self::set_limit(mpv, "options/cache-secs", &mut self.cache_seconds, limited);
        Self::set_limit(
            mpv,
            "options/demuxer-readahead-secs",
            &mut self.demuxer_seconds,
            limited,
        );
    }

    fn set_limit(mpv: &Mpv, property: &str, previous: &mut Option<f64>, limited: bool) {
        if limited {
            if let Ok(value) = mpv.get_property(property)
                && mpv.set_property(property, 0.0).is_ok()
            {
                *previous = Some(value);
            }
        } else if let Some(value) = previous.take()
            && let Err(error) = mpv.set_property(property, value)
        {
            eprintln!("无法恢复播放缓冲设置（{property}：{error}）");
        }
    }
}

#[derive(Default)]
struct SubtitlePlayback {
    file: Option<SubtitleFile>,
    revision: u64,
    error: Option<String>,
}

impl SubtitlePlayback {
    fn apply(&mut self, mpv: &Mpv) {
        self.error = (|| {
            if let Some(file) = &self.file {
                let path = local_path(file.path())?;
                mpv.command("sub-add", &[path, "select"])
                    .map_err(|error| error.to_string())?;
            } else {
                mpv.set_property("sid", "no")
                    .map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })()
        .err();
        if self.error.is_some() {
            let _ = mpv.set_property("sid", "no");
        }
    }
}

impl Backend for MpvBackend {
    fn start(
        &self,
        media: Source,
        title: String,
        options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        if let Some(trace) = options.startup_trace {
            trace.mark(StartupStage::BackendStarted);
        }
        let (commands, receiver) = mpsc::channel();
        let (updates, reporter) = Updates::channel();
        let audio = AudioGate::default();
        let background_audio = audio.clone();
        let worker = thread::Builder::new()
            .name("giligili-player".into())
            .spawn(move || {
                if let Err(message) = run(
                    media,
                    &title,
                    options,
                    user_agent,
                    &receiver,
                    &reporter,
                    background_audio,
                ) {
                    reporter.publish(
                        Some(Status {
                            phase: Phase::Failed(message),
                            ..Status::default()
                        }),
                        None,
                    );
                }
            })?;
        Ok((
            Box::new(MpvPlayer {
                commands,
                audio,
                viewport: Cell::default(),
                worker: Some(worker),
                stopping: self.stopping.clone(),
            }),
            updates,
        ))
    }

    fn prepare_vtt(&self, text: &str) -> io::Result<SubtitleFile> {
        let mut file = tempfile::Builder::new().suffix(".vtt").tempfile()?;
        file.write_all(text.as_bytes())?;
        Ok(SubtitleFile::Vtt(Arc::new(file.into_temp_path())))
    }

    fn wait_for_stopped_players(&self) {
        let stopping = std::mem::take(&mut *self.stopping.lock().unwrap());
        for worker in stopping {
            let _ = worker.join();
        }
    }
}

impl Player for MpvPlayer {
    fn audio_gate(&self) -> AudioGate {
        self.audio.clone()
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn resize(&self, width: f32, height: f32, scale: f32) {
        let size = [width, height].map(|side| (side * scale).ceil().max(1.) as u32);
        if self.viewport.replace(size) != size {
            self.send(Command::Resize(size));
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        let mut stopping = self.stopping.lock().unwrap();
        stopping.retain(|worker| !worker.is_finished());
        if let Some(worker) = self.worker.take().filter(|worker| !worker.is_finished()) {
            stopping.push(worker);
        }
    }
}

fn run(
    media: Source,
    title: &str,
    options: Options,
    user_agent: &str,
    commands: &mpsc::Receiver<Command>,
    reporter: &Reporter,
    background_audio: AudioGate,
) -> Result<(), String> {
    let Options {
        start,
        mode,
        video,
        output,
        target,
        mut startup_trace,
    } = options;
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::WorkerStarted);
    }
    let audio_only = matches!(mode, Mode::Audio | Mode::Live { audio_only: true });
    let live = matches!(mode, Mode::Live { .. });
    let (candidates, referer, gain) = match media {
        Source::Online(media) => (media.candidates, Some(media.referer), 0.),
        Source::Local(media) => {
            let gain = media.volume.as_ref().map_or(0., TrackVolume::gain);
            let (url, audio) = match media.tracks {
                LocalTracks::Video { parts, audio } => {
                    let audio = audio
                        .as_deref()
                        .map(local_path)
                        .transpose()?
                        .map(|primary| {
                            Arc::new(AudioCandidates {
                                primary: primary.to_owned(),
                                backups: Vec::new(),
                            })
                        });
                    (local_video(&parts)?, audio)
                }
                LocalTracks::Audio(path) => (local_path(&path)?.to_owned(), None),
            };
            (vec![MediaCandidate { url, audio }], None, gain)
        }
        Source::File(path) => {
            let url = local_path(&path)?.to_owned();
            (vec![MediaCandidate { url, audio: None }], None, 0.)
        }
    };
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::MpvConfigStarted);
    }
    let mpv = initialize_mpv(|init| {
        init.set_property("config", "no")?;
        if audio_only {
            init.set_option("vid", "no")?;
        } else {
            init.set_property("vo", "libmpv")?;
        }
        init.set_property("force-window", "no")?;
        init.set_property("osc", "no")?;
        init.set_property("osd-level", 0_i64)?;
        init.set_option("sub-auto", "no")?;
        init.set_option("sub-visibility", false)?;
        init.set_option("sid", "no")?;
        init.set_property("idle", "yes")?;
        init.set_property("keep-open", if live { "no" } else { "yes" })?;
        init.set_property("ytdl", "no")?;
        init.set_property("tls-verify", "yes")?;
        init.set_property("network-timeout", 8.0_f64)?;
        init.set_property("audio-client-name", "GiliGili")?;
        init.set_property("force-media-title", title)?;
        init.set_option("pause", start.paused)?;
        init.set_property("speed", f64::from(video.rate) / 100.)?;
        init.set_property("video-rotate", i64::from(video.rotation))?;
        init.set_property("user-agent", user_agent)?;
        init.set_option("volume-max", f64::from(output.volume.limit))?;
        init.set_property("volume", f64::from(output.volume.level))?;
        let sync = match output.sync {
            VideoSync::Audio => "audio",
            VideoSync::Desync => "desync",
        };
        init.set_property("video-sync", sync)?;
        let size = format!("{}MiB", output.buffer.mib);
        init.set_option("demuxer-max-bytes", size.as_str())?;
        init.set_option(
            "demuxer-max-back-bytes",
            if live { "0" } else { size.as_str() },
        )?;
        init.set_option("cache-secs", f64::from(output.buffer.seconds))?;
        if let Some(referer) = &referer {
            init.set_property("referrer", referer.as_str())?;
            init.set_option("cache", "yes")?;
        } else {
            init.set_option("volume-gain", gain)?;
        }
        Ok(())
    })
    .map_err(|error| format!("无法启动播放器（{error}）。"))?;
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::MpvConfigured);
    }
    let mut renderer = (!audio_only)
        .then(|| {
            Renderer::new(
                &mpv,
                output.hardware,
                output.super_resolution,
                target.as_ref(),
            )
        })
        .transpose()
        .map_err(|error| format!("无法初始化视频画面（{error}）。"))?;
    if renderer.is_some()
        && let Some(trace) = startup_trace
    {
        trace.mark(StartupStage::RendererReady);
    }

    let mut last_error = "没有可用的播放地址。".to_string();
    let mut subtitle = SubtitlePlayback::default();
    let mut mute = PlayerMute {
        background: background_audio,
        segment: false,
        applied: false,
    };
    let mut geometry = VideoGeometry {
        viewport: [0, 0],
        mirrored: video.mirrored,
    };
    let mut pause = PlaybackPause {
        paused: start.paused,
        ..PlaybackPause::default()
    };
    let mut exhausted_audio = Vec::new();
    let mut candidates = candidates.into_iter().peekable();
    'candidates: while let Some(candidate) = candidates.next() {
        if reporter.is_closed() {
            return Ok(());
        }
        if candidate.audio.as_ref().is_some_and(|audio| {
            exhausted_audio
                .iter()
                .any(|exhausted| Arc::ptr_eq(audio, exhausted))
        }) {
            continue;
        }
        let video = renderer.is_some();
        let mut stream = StreamState::new(video, candidate.audio.is_some() || !video);
        let mut position = start.position;
        loop {
            if let Some(trace) = startup_trace {
                trace.mark(StartupStage::CandidateStarted);
            }
            reporter.begin_attempt();
            let mut cache = CacheReadAhead::default();
            let result = play_url(
                &mpv,
                &mut renderer,
                commands,
                reporter,
                &candidate,
                referer.is_some(),
                &mut subtitle,
                position,
                &mut geometry,
                &mut stream,
                &mut mute,
                &mut pause,
                &mut cache,
                &mut startup_trace,
            );
            cache.update(&mpv, false);
            if result.is_err()
                && let Some(trace) = startup_trace
            {
                trace.mark(StartupStage::CandidateFailed);
            }
            match result {
                Ok(()) => return Ok(()),
                Err(PlayFailure::Render(error))
                    if !pause.suspended
                        && renderer.as_ref().is_some_and(Renderer::has_gpu_output) =>
                {
                    position = stream.reopen().or_else(|| playback_position(&mpv));
                    mpv.command("stop", &[])
                        .map_err(|error| error.to_string())?;
                    drop(renderer.take());
                    renderer = Some(Renderer::software(&mpv, output.hardware).map_err(
                        |fallback| {
                            format!(
                                "无法显示视频画面（{error}），软件输出初始化失败（{fallback}）。"
                            )
                        },
                    )?);
                    if let Some(trace) = startup_trace {
                        trace.mark(StartupStage::RendererFallbackReady);
                    }
                    eprintln!("GPU 视频输出失败（{error}），正在使用软件输出恢复播放");
                }
                Err(error) => {
                    last_error = match error {
                        PlayFailure::Stream(error) => error,
                        PlayFailure::Render(error) => format!("无法显示视频画面（{error}）。"),
                        PlayFailure::ExhaustedAudio(audio) => {
                            exhausted_audio.push(audio);
                            StreamError::MissingAudio.to_string()
                        }
                    };
                    if pause.suspended {
                        break 'candidates;
                    }
                    match stream.retry() {
                        Retry::Stop => break 'candidates,
                        Retry::NextUrl => {
                            while candidates
                                .next_if(|next| next.url == candidate.url)
                                .is_some()
                            {}
                        }
                        Retry::NextCandidate => {}
                    }
                    continue 'candidates;
                }
            }
        }
    }
    Err(last_error)
}

fn initialize_mpv(
    configure: impl FnOnce(MpvInitializer) -> libmpv2::Result<()>,
) -> libmpv2::Result<Mpv> {
    let mut configured = Ok(());
    let mpv = Mpv::with_initializer(|init| {
        configured = configure(init);
        Ok(())
    });
    configured?;
    mpv
}

fn playback_position(mpv: &Mpv) -> Option<Duration> {
    if !mpv.get_property::<bool>("seekable").unwrap_or(false) {
        return None;
    }
    Duration::try_from_secs_f64(mpv.get_property::<f64>("time-pos").ok()?).ok()
}

enum PlayFailure {
    Stream(String),
    Render(String),
    ExhaustedAudio(Arc<AudioCandidates>),
}

impl From<String> for PlayFailure {
    fn from(error: String) -> Self {
        Self::Stream(error)
    }
}

fn local_path(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "播放器无法识别此本地路径。".into())
}

fn local_video(parts: &[(PathBuf, u64)]) -> Result<String, String> {
    match parts {
        [] => Err("缓存视频没有可播放的文件。".into()),
        [(path, _)] => Ok(local_path(path)?.to_owned()),
        _ => {
            let mut playlist = String::from("edl://");
            for (file, duration_ms) in parts {
                use std::fmt::Write as _;

                let file = local_path(file)?;
                write!(playlist, "%{}%{file}", file.len()).unwrap();
                if *duration_ms > 0 {
                    write!(playlist, ",0,{:.3}", *duration_ms as f64 / 1000.).unwrap();
                }
                playlist.push(';');
            }
            Ok(playlist)
        }
    }
}

struct VideoGeometry {
    viewport: [u32; 2],
    mirrored: bool,
}

fn play_url(
    mpv: &Mpv,
    renderer: &mut Option<Renderer<'_>>,
    commands: &mpsc::Receiver<Command>,
    reporter: &Reporter,
    candidate: &MediaCandidate,
    online: bool,
    subtitle: &mut SubtitlePlayback,
    start: Option<Duration>,
    geometry: &mut VideoGeometry,
    stream: &mut StreamState,
    mute: &mut PlayerMute,
    pause: &mut PlaybackPause,
    cache: &mut CacheReadAhead,
    startup_trace: &mut Option<StartupTrace>,
) -> Result<(), PlayFailure> {
    let stream_error = |error| format!("无法播放媒体流（{error}）。");
    let split_audio = candidate
        .audio
        .as_ref()
        .filter(|_| online && renderer.is_some());
    let mut audio_backups = split_audio.into_iter().flat_map(|audio| &audio.backups);
    let mut audio_add: Option<AudioAdd<'_>> = None;
    let mut file_options = Vec::new();
    if let Some(audio) = candidate.audio.as_ref().map(|audio| &audio.primary) {
        file_options.push(format!("audio-files-append=%{}%{audio}", audio.len()));
    }
    if let Some(start) = start {
        file_options.push(format!("start={}", start.as_secs_f64()));
    }
    let file_options = file_options.join(",");
    mute.update(mpv).map_err(stream_error)?;
    if split_audio.is_some() {
        pause.set_startup_hold(mpv, true).map_err(stream_error)?;
    }
    let started = Instant::now();
    mpv.command(
        "loadfile",
        &[&candidate.url, "replace", "-1", &file_options],
    )
    .map_err(stream_error)?;
    if split_audio.is_none() {
        pause.set_startup_hold(mpv, false).map_err(stream_error)?;
    }
    if let Some(trace) = *startup_trace {
        trace.mark(StartupStage::LoadfileSent);
    }
    let mut status = Status::default();
    let mut next_status = started;
    let mut pending_frame = None;
    let mut display_size = None;
    let mut rotation = 0;
    let mut info = None;
    let mut measurements = Measurements::new(online);

    let mut renderer_idle = false;
    while !reporter.is_closed() {
        let poll_interval = if pause.suspended && stream.ready() {
            STATUS_INTERVAL
        } else {
            FRAME_INTERVAL
        };
        match commands.recv_timeout(poll_interval) {
            Ok(command) => {
                match command {
                    Command::Resize(size) => {
                        geometry.viewport = size;
                        continue;
                    }
                    Command::SetMirror(mirrored) => {
                        geometry.mirrored = mirrored;
                        continue;
                    }
                    Command::Resume { .. } => {
                        if let Some(renderer) = renderer {
                            renderer.request_redraw();
                        }
                    }
                    Command::CaptureFrame { frame, reply } => {
                        let result = renderer
                            .as_ref()
                            .ok_or_else(|| "视频画面不可用".to_owned())
                            .and_then(|renderer| renderer.capture(&frame));
                        let _ = reply.try_send(result);
                        continue;
                    }
                    Command::SetSuperResolution(mode) => {
                        if let Some(renderer) = renderer {
                            renderer.set_super_resolution(mode)?;
                        }
                        continue;
                    }
                    Command::SetSubtitle { file, revision } => {
                        subtitle.file = file;
                        subtitle.revision = revision;
                        subtitle.error = None;
                        if stream.loaded() {
                            subtitle.apply(mpv);
                        }
                        continue;
                    }
                    _ => {}
                }
                stream.command(&command);
                if matches!(command, Command::SeekTo { .. } | Command::Replay { .. }) {
                    measurements.reset_render();
                    next_status = Instant::now();
                }
                if matches!(
                    command,
                    Command::TogglePause
                        | Command::SetPaused(_)
                        | Command::Suspend
                        | Command::Resume { .. }
                        | Command::SetSpeed(_)
                ) {
                    next_status = Instant::now();
                }
                control(mpv, command, mute, pause).map_err(stream_error)?;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                drop(audio_add.take());
                let _ = mpv.command("stop", &[]);
                return Ok(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        mute.update(mpv).map_err(stream_error)?;

        stream.begin_poll();
        let mut reconfigured = false;
        while let Some(event) = mpv.wait_event(0.0) {
            let event = event.map_err(|error| {
                if matches!(error, MpvError::Raw(mpv_error::LoadingFailed)) {
                    stream.observe(StreamEvent::OpenFailed);
                }
                stream_error(error)
            })?;
            match event {
                Event::FileLoaded => {
                    if let Some(trace) = *startup_trace {
                        trace.mark(StartupStage::MpvFileLoaded);
                    }
                    if subtitle.file.is_some() {
                        subtitle.apply(mpv);
                    }
                    stream.observe(StreamEvent::Loaded);
                    reconfigured = true;
                }
                Event::AudioReconfig | Event::VideoReconfig => reconfigured = true,
                Event::Seek => {
                    stream.observe(StreamEvent::Seeking);
                    measurements.reset_render();
                    next_status = Instant::now();
                }
                Event::PlaybackRestart => stream.observe(StreamEvent::Restarted),
                Event::EndFile(reason) => stream
                    .end(reason == mpv_end_file_reason::Stop)
                    .map_err(|error| error.to_string())?,
                Event::Shutdown => stream.end(false).map_err(|error| error.to_string())?,
                _ => {}
            }
        }

        let now = Instant::now();
        if stream.loaded() && (reconfigured || now >= next_status) {
            display_size = dimensions(mpv, "dwidth", "dheight");
            rotation = mpv
                .get_property::<i64>("video-out-params/rotate")
                .unwrap_or_default();
        }
        let idle = pause.suspended && stream.ready();
        cache.update(mpv, idle);
        let mut frame = if let Some(renderer) = renderer {
            if idle {
                if !renderer_idle {
                    reporter.discard_frame();
                }
                renderer.idle(!renderer_idle).map_err(PlayFailure::Render)?;
                None
            } else {
                renderer
                    .frame(display_size, rotation, geometry.viewport, geometry.mirrored)
                    .map_err(PlayFailure::Render)?
            }
        } else {
            None
        };
        renderer_idle = idle;
        if stream.waiting_for_playback() && frame.is_some() {
            if pending_frame.is_none()
                && let Some(trace) = *startup_trace
            {
                trace.mark(StartupStage::FirstFrameProduced);
            }
            pending_frame = frame.take();
        }
        let elapsed = now.duration_since(started);
        let audio_available = || {
            if split_audio.is_some() {
                external_audio_selected(mpv)
            } else {
                mpv.get_property::<i64>("aid").is_ok_and(|track| track >= 1)
            }
        };
        if let Some(command) = &mut audio_add {
            match command.poll() {
                Some(attached) => {
                    audio_add = None;
                    if let Some(trace) = *startup_trace {
                        trace.mark(if attached && audio_available() {
                            StartupStage::AudioFallbackAttached
                        } else {
                            StartupStage::AudioFallbackFailed
                        });
                    }
                }
                None if elapsed < START_TIMEOUT => continue,
                None => {}
            }
        }
        let prepared = if audio_add.is_some() {
            Err(StreamError::Timeout)
        } else {
            stream.prepare(elapsed, pending_frame.is_some(), audio_available)
        };
        let trace_to_release = match prepared {
            Ok(true) => {
                pause.set_startup_hold(mpv, false).map_err(stream_error)?;
                frame = pending_frame.take();
                startup_trace.take()
            }
            Ok(false) => None,
            Err(StreamError::MissingAudio) if let Some(audio) = split_audio => {
                if reporter.is_closed() {
                    return Ok(());
                }
                let Some(url) = audio_backups.next() else {
                    return Err(PlayFailure::ExhaustedAudio(audio.clone()));
                };
                if elapsed >= START_TIMEOUT {
                    let _ = mpv.command("stop", &[]);
                    return Err(StreamError::Timeout.to_string().into());
                }
                audio_add =
                    Some(AudioAdd::start(mpv, url).ok_or_else(|| {
                        PlayFailure::Stream(StreamError::MissingAudio.to_string())
                    })?);
                if let Some(trace) = *startup_trace {
                    trace.mark(StartupStage::AudioFallbackStarted);
                }
                continue;
            }
            Err(error) => {
                if error == StreamError::Timeout {
                    drop(audio_add.take());
                    let _ = mpv.command("stop", &[]);
                }
                return Err(error.to_string().into());
            }
        };
        if stream.ready() && (reconfigured || info.is_none()) {
            info = Some(Arc::new(playback_info(mpv, online.then_some(candidate))));
        }
        let status_update = if stream.should_report(now >= next_status) {
            next_status = now + STATUS_INTERVAL;
            let (mut current, mut sample, observed_at) = read_status(mpv);
            current.display_size = display_size.map(|[width, height]| {
                if matches!(rotation, 90 | 270) {
                    [height, width]
                } else {
                    [width, height]
                }
            });
            current.info = info.clone();
            current.subtitle_revision = subtitle.revision;
            current.subtitle_error = subtitle.error.clone();
            if subtitle.file.is_some() && subtitle.error.is_none() {
                current.subtitle_text = mpv
                    .get_property::<String>("sub-text")
                    .ok()
                    .filter(|text| !text.trim().is_empty());
            }
            if let Some(renderer) = renderer {
                current.super_resolution = renderer.super_resolution();
                current.supports_super_resolution = renderer.supports_super_resolution();
            }
            sample.seeking = mpv.get_property::<bool>("seeking").ok();
            let not_seeking = sample.seeking == Some(false);
            stream.update_status(&mut current, sample, observed_at);
            if let Some(info) = &info {
                current.stats = measurements.read(
                    mpv,
                    observed_at,
                    info,
                    not_seeking && current.phase == Phase::Playing,
                );
            }
            (status != current).then(|| {
                status = current;
                status.clone()
            })
        } else {
            None
        };
        let frame = frame.filter(|_| stream.ready() && !pause.suspended);
        if let Some(trace) = trace_to_release {
            trace.mark(if frame.is_some() {
                StartupStage::FirstFrameReleased
            } else {
                StartupStage::AudioReady
            });
        }
        if frame.is_some() {
            measurements.frame();
        }
        reporter.publish(status_update, frame);
    }
    Ok(())
}

fn read_status(mpv: &Mpv) -> (Status, PositionSample, Instant) {
    let flag = |name| mpv.get_property::<bool>(name).unwrap_or_default();
    let seconds = |name| {
        mpv.get_property::<f64>(name)
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or_default()
    };
    let position = mpv
        .get_property::<f64>("time-pos")
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.);
    let observed_at = Instant::now();
    let sample = PositionSample {
        ended: flag("eof-reached"),
        paused: flag("pause"),
        buffering: flag("paused-for-cache"),
        position,
        duration: seconds("duration"),
        seeking: None,
    };
    let status = Status {
        seekable: flag("seekable"),
        speed: seconds("speed").max(0.01),
        volume: mpv
            .get_property::<f64>("volume")
            .ok()
            .map(|volume| volume.round() as u16),
        ..Status::default()
    };
    (status, sample, observed_at)
}

fn dimensions(mpv: &Mpv, width: &str, height: &str) -> Option<[u32; 2]> {
    let dimension = |name| u32::try_from(mpv.get_property::<i64>(name).ok()?).ok();
    let width = dimension(width)?;
    let height = dimension(height)?;
    (width > 0 && height > 0).then_some([width, height])
}

fn external_audio_selected(mpv: &Mpv) -> bool {
    matches!(
        mpv.get_property::<bool>("current-tracks/audio/external"),
        Ok(true)
    )
}

fn control(
    mpv: &Mpv,
    command: Command,
    mute: &mut PlayerMute,
    pause: &mut PlaybackPause,
) -> libmpv2::Result<()> {
    match command {
        Command::TogglePause => {
            pause.paused = !pause.paused;
            pause.apply(mpv)
        }
        Command::SetPaused(paused) => {
            pause.paused = paused;
            pause.apply(mpv)
        }
        Command::Suspend => {
            pause.suspended = true;
            pause.apply(mpv)
        }
        Command::Resume { paused } => {
            pause.suspended = false;
            pause.paused = paused;
            pause.apply(mpv)
        }
        Command::SetSpeed(speed) => mpv.set_property("speed", speed),
        Command::SetVolume(volume) => mpv.set_property("volume", f64::from(volume)),
        Command::SetSegmentMute(muted) => {
            mute.segment = muted;
            Ok(())
        }
        Command::SetSuperResolution(_) | Command::Resize(_) | Command::SetSubtitle { .. } => Ok(()),
        Command::CaptureFrame { .. } => Ok(()),
        Command::Rotate(degrees) => mpv.set_property("video-rotate", i64::from(degrees)),
        Command::SetMirror(_) => Ok(()),
        Command::SeekTo { position, .. } => {
            mpv.command("seek", &[&position.to_string(), "absolute+exact"])
        }
        Command::Replay { .. } => {
            mpv.command("seek", &["0", "absolute+exact"])?;
            pause.paused = false;
            pause.apply(mpv)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    use media_core::playback::{Buffer, HardwareDecode, OutputOptions, Start, Update};

    use super::*;

    #[test]
    fn suspended_read_ahead_restores_the_configured_options() {
        let mpv = initialize_mpv(|init| {
            init.set_option("cache-secs", 37.0)?;
            init.set_option("demuxer-readahead-secs", 2.0)
        })
        .unwrap();
        let current = || {
            (
                mpv.get_property::<f64>("options/cache-secs").unwrap(),
                mpv.get_property::<f64>("options/demuxer-readahead-secs")
                    .unwrap(),
            )
        };
        let mut cache = CacheReadAhead::default();
        cache.update(&mpv, true);
        assert_eq!(current(), (0.0, 0.0));
        cache.update(&mpv, false);
        assert_eq!(current(), (37.0, 2.0));
    }

    #[test]
    fn paused_resume_delivers_a_frame_after_suspension() {
        let mut video = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
        video
            .write_all(b"YUV4MPEG2 W16 H16 F10:1 Ip A1:1 C420jpeg\n")
            .unwrap();
        for _ in 0..80 {
            video.write_all(b"FRAME\n").unwrap();
            video.write_all(&[128; 384]).unwrap();
        }
        let backend = MpvBackend::default();
        let (player, mut updates) = backend
            .start(
                Source::File(video.path().to_owned()),
                String::new(),
                Options {
                    start: Start {
                        position: None,
                        paused: true,
                    },
                    mode: Mode::Video,
                    video: Default::default(),
                    output: OutputOptions {
                        hardware: HardwareDecode::Off,
                        super_resolution: Default::default(),
                        sync: VideoSync::Audio,
                        buffer: Buffer::VOD,
                        volume: Default::default(),
                    },
                    #[cfg(target_os = "macos")]
                    target: Some(media_core::playback::Target::CoreVideo),
                    #[cfg(not(target_os = "macos"))]
                    target: None,
                    startup_trace: None,
                },
                "GiliGili test",
            )
            .unwrap();
        let update = next_update_matching(&mut updates, |update| update.frame.is_some());
        let status = update.status.unwrap();
        assert!(status.phase == Phase::Paused);
        drop(update.frame);

        player.send(Command::Suspend);
        player.send(Command::SetVolume(12));
        let hidden = next_update_matching(&mut updates, |update| {
            update
                .status
                .as_ref()
                .is_some_and(|status| status.volume == Some(12))
        });
        assert!(hidden.frame.is_none());

        player.send(Command::Resume { paused: true });
        let visible = next_update_matching(&mut updates, |update| update.frame.is_some());
        assert!(
            visible
                .status
                .is_none_or(|status| status.phase == Phase::Paused)
        );
        drop(player);
        backend.wait_for_stopped_players();
    }

    fn next_update_matching(updates: &mut Updates, matches: impl Fn(&Update) -> bool) -> Update {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let mut update = pin!(updates.next());
            loop {
                assert!(Instant::now() < deadline, "timed out waiting for playback");
                if let Poll::Ready(update) = update
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                {
                    let update = update.expect("playback closed");
                    if let Some(Phase::Failed(error)) =
                        update.status.as_ref().map(|status| &status.phase)
                    {
                        panic!("playback failed: {error}");
                    }
                    if matches(&update) {
                        return update;
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
