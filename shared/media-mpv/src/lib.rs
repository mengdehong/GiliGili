mod audio;
mod audio_add;
pub mod diagnostics;
mod load_file;
mod options;
mod output;
pub mod wake;
#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use libmpv2::{
    Error as MpvError, Format, Mpv,
    events::{Event, PropertyData},
    mpv_end_file_reason, mpv_error,
};
use media_core::{
    playback::{
        Command, Mode, Options, Phase, StartupStage, StartupTrace, Status, SubtitleFile,
        session::{OutputGate, Reporter},
        stream::{PositionSample, Retry, START_TIMEOUT, StreamError, StreamEvent, StreamState},
    },
    source::{AudioCandidates, LocalTracks, MediaCandidate, PlaybackRelay, RelayFactory, Source},
};

pub use audio::{AudioMeter, PlaybackPause};
pub use audio_add::AudioAdd;
use diagnostics::{Measurements, playback_info};
pub use options::{BACKWARD_CACHE_MIB, configure};
pub use output::{Changes, Render, VideoOutput};
use wake::{ClientWake, Wake};

const POSITION_INTERVAL: Duration = Duration::from_millis(100);
const POSITION_SLACK: Duration = Duration::from_millis(32);
const VIDEO_RESTORE_TIMEOUT: Duration = Duration::from_millis(250);
const STATUS_INTERVAL: Duration = Duration::from_secs(1);
const STATUS_PROPERTIES: &[(&str, Format)] = &[
    ("eof-reached", Format::Flag),
    ("pause", Format::Flag),
    ("paused-for-cache", Format::Flag),
    ("seeking", Format::Flag),
    ("seekable", Format::Flag),
    ("duration", Format::Double),
    ("speed", Format::Double),
    ("volume", Format::Double),
    ("sub-text", Format::String),
    ("dwidth", Format::Int64),
    ("dheight", Format::Int64),
    ("video-out-params/rotate", Format::Int64),
];

pub struct Job<T, F, C> {
    pub relay: Option<RelayFactory>,
    pub media: Source,
    pub options: Options<T>,
    pub initial_read_ahead: Option<Duration>,
    pub title: String,
    pub reporter: Arc<Reporter<F>>,
    pub commands: mpsc::Receiver<Command<C>>,
    pub gate: OutputGate,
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
                mpv.set_property("sid", "no").map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })()
        .err();
        if self.error.is_some() {
            let _ = mpv.set_property("sid", "no");
        }
    }
}

pub struct Session<'a> {
    mpv: &'a Mpv,
    wake: Arc<Wake>,
    _client: ClientWake<'a>,
    meter: Option<AudioMeter>,
    gain: f64,
}

impl<'a> Session<'a> {
    pub fn new(mpv: &'a Mpv, gain: f64) -> Result<Self, String> {
        let wake = Wake::new();
        let client = ClientWake::new(mpv, wake.clone());
        for (id, &(name, format)) in STATUS_PROPERTIES.iter().enumerate() {
            mpv.observe_property(name, format, id as u64)
                .map_err(|error| format!("无法读取播放器状态（{error}）。"))?;
        }

        Ok(Self { mpv, wake, _client: client, meter: None, gain })
    }

    fn begin(&mut self, mode: Mode) -> Result<(), String> {
        let mpv = self.mpv;
        let meter = &mut self.meter;
        let audio_only = mode.audio_only();
        if let Some(mut previous) = meter.take() {
            previous.detach(mpv);
        }
        *meter = audio_only.then(AudioMeter::default);
        if !matches!(mode, Mode::Live { .. }) {
            mpv.set_property("vid", if audio_only { "no" } else { "auto" })
                .map_err(|e| e.to_string())?;
        }

        Ok(())
    }

    pub fn play<T, V: VideoOutput>(
        &mut self,
        mut job: Job<T, V::Frame, V::Capture>,
        prepare: impl FnOnce(&Options<T>, Arc<Wake>) -> Result<V, String>,
    ) -> Result<(), String> {
        self.begin(job.options.mode)?;
        let mut video = prepare(&job.options, self.wake.clone())?;
        let reporter = job.reporter.clone();
        let relay = match (&mut job.media, job.relay) {
            (Source::Online(media), Some(start)) => start(media).inspect(|relay| {
                media.candidates = vec![relay.candidate()];
            }),
            _ => None,
        };

        let result = play(
            self.mpv,
            &mut video,
            &self.wake,
            job,
            relay.as_deref(),
            self.gain,
            &mut self.meter,
        );
        if let Err(message) = result {
            reporter.publish(Some(Status { phase: Phase::Failed(message), ..Status::default() }), None);
        }
        reporter.close();
        Ok(())
    }
}

fn play<T, V: VideoOutput>(
    mpv: &Mpv,
    output_video: &mut V,
    wake: &Arc<Wake>,
    job: Job<T, V::Frame, V::Capture>,
    relay: Option<&dyn PlaybackRelay>,
    gain: f64,
    meter: &mut Option<AudioMeter>,
) -> Result<(), String> {
    let Job {
        relay: _,
        media,
        options,
        initial_read_ahead,
        title,
        reporter,
        commands,
        gate,
    } = job;
    let reporter = reporter.as_ref();
    let Options { start, video, output, startup_trace, .. } = options;
    let (candidates, referer) = match media {
        Source::Online(media) => (media.candidates, Some(media.referer)),
        Source::Local(media) => {
            let (url, audio) = match media.tracks {
                LocalTracks::Video { audio: Some(path), .. } if options.mode == Mode::Audio => {
                    (local_path(&path)?.to_owned(), None)
                }
                LocalTracks::Video { parts, audio } => {
                    let audio = audio.as_deref().map(local_path).transpose()?.map(|primary| {
                        Arc::new(AudioCandidates { primary: primary.to_owned(), backups: Vec::new() })
                    });
                    (local_video(&parts)?, audio)
                }
                LocalTracks::Audio(path) => (local_path(&path)?.to_owned(), None),
            };
            (vec![MediaCandidate { url, audio }], None)
        }
        Source::File(path) => {
            let url = local_path(&path)?.to_owned();
            (vec![MediaCandidate { url, audio: None }], None)
        }
    };
    if reporter.is_closed() {
        return Ok(());
    }
    let configure = || -> libmpv2::Result<()> {
        mpv.set_property("force-media-title", title.as_str())?;
        mpv.set_property("pause", start.paused)?;
        mpv.set_property("speed", f64::from(video.rate) / 100.)?;
        mpv.set_property("video-rotate", i64::from(video.rotation))?;
        mpv.set_property("volume", f64::from(output.volume.level))?;
        mpv.set_property("mute", false)?;
        mpv.set_property("sid", "no")?;
        if let Some(referer) = &referer {
            mpv.set_property("options/referrer", referer.as_str())?;
        }
        Ok(())
    };
    configure().map_err(|error| format!("无法配置播放器（{error}）。"))?;
    let mut last_error = "没有可用的播放地址。".to_string();
    let mut playback = Playback {
        relay,
        mpv,
        commands,
        queued: None,
        seeks: SeekQueue::default(),
        reporter,
        online: referer.is_some(),
        recover_stalls: referer.is_some() && !matches!(options.mode, Mode::Live { .. }),
        startup_trace,
        subtitle: SubtitlePlayback::default(),
        gate,
        segment_muted: false,
        muted: false,
        video: output_video,
        video_enabled: !options.mode.audio_only(),
        pause: PlaybackPause::new(mpv, start.paused, initial_read_ahead),
        meter,
    };
    playback
        .pause
        .begin_fade(mpv, gain, options.mode_switch && !start.paused);
    let mut exhausted_audio = Vec::new();
    let mut candidates = candidates.into_iter().peekable();
    let video = !options.mode.audio_only();
    let mut stream = StreamState::new(video, !video);
    let mut position = start.position;
    'candidates: while let Some(mut candidate) = candidates.next() {
        if reporter.is_closed() {
            return Ok(());
        }
        if candidate
            .audio
            .as_ref()
            .is_some_and(|audio| exhausted_audio.iter().any(|exhausted| Arc::ptr_eq(audio, exhausted)))
        {
            continue;
        }
        loop {
            if reporter.is_closed() {
                return Ok(());
            }
            if let Some(trace) = playback.startup_trace {
                trace.mark(StartupStage::CandidateStarted);
            }
            position = stream
                .reopen(candidate.audio.is_some() || playback.meter.is_some())
                .or(position);
            reporter.begin_attempt();
            let result = play_url(&mut playback, wake, &candidate, position, &mut stream);
            if reporter.is_closed() || result.is_err() {
                playback.pause.restore_cache(mpv);
            }
            if reporter.is_closed() {
                for command in playback.queued.take().into_iter().chain(playback.commands.try_iter()) {
                    playback.capture(command);
                }
                return Ok(());
            }
            if result.is_err() {
                if let Some(trace) = playback.startup_trace {
                    trace.mark(StartupStage::CandidateFailed);
                }
                if playback.report_exhausted_routes() {
                    return Ok(());
                }
            }
            match result {
                Ok(PlayOutcome::Finished) => return Ok(()),
                Ok(PlayOutcome::Retarget) => continue,
                Ok(PlayOutcome::Stalled(resume)) => {
                    if let Some(relay) = relay {
                        relay.cancel_pending();
                    }
                    position = Some(resume);
                    if let Some(next) = candidates.peek_mut() {
                        std::mem::swap(&mut candidate, next);
                    }
                    if let Some(audio) = &candidate.audio
                        && let Some((primary, rest)) = audio.backups.split_first()
                    {
                        candidate.audio = Some(Arc::new(AudioCandidates {
                            primary: primary.clone(),
                            backups: rest.iter().chain([&audio.primary]).cloned().collect(),
                        }));
                    }
                    eprintln!("点播进度停滞，正在从原位置重新连接");
                }
                Err(PlayFailure::Render(error))
                    if !playback.pause.is_suspended() && playback.video.can_fallback() =>
                {
                    position = playback_position(mpv).or(position);
                    mpv.command("stop", &[]).map_err(|error| error.to_string())?;

                    playback.video.fallback().map_err(|fallback| {
                        format!("无法显示视频画面（{error}），软件输出初始化失败（{fallback}）。")
                    })?;
                    if let Some(trace) = playback.startup_trace {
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
                    if playback.pause.is_suspended() {
                        break 'candidates;
                    }
                    match stream.retry() {
                        Retry::Stop => break 'candidates,
                        Retry::NextUrl => {
                            while candidates.next_if(|next| next.url == candidate.url).is_some() {}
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

#[repr(transparent)]
struct MpvFlag(std::ffi::c_int);

unsafe impl libmpv2::GetData for MpvFlag {
    fn get_format() -> Format {
        Format::Flag
    }
}

pub fn read_flag(mpv: &Mpv, name: &str) -> libmpv2::Result<bool> {
    mpv.get_property::<MpvFlag>(name).map(|flag| flag.0 != 0)
}

fn playback_position(mpv: &Mpv) -> Option<Duration> {
    if !read_flag(mpv, "seekable").unwrap_or(false) {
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
    path.to_str().ok_or_else(|| "播放器无法识别此本地路径。".into())
}

fn local_video(parts: &[(PathBuf, u64)]) -> Result<String, String> {
    match parts {
        [] => Err("缓存视频没有可播放的文件。".into()),
        [(path, _)] => Ok(local_path(path)?.to_owned()),
        _ => {
            let mut playlist = String::from("edl://");
            for (file, duration_ms) in parts {
                let file = local_path(file)?;
                playlist.push('%');
                playlist.push_str(&file.len().to_string());
                playlist.push('%');
                playlist.push_str(file);
                if *duration_ms > 0 {
                    playlist.push_str(&format!(",0,{:.3}", *duration_ms as f64 / 1000.));
                }
                playlist.push(';');
            }
            Ok(playlist)
        }
    }
}

struct Playback<'a, V: VideoOutput> {
    relay: Option<&'a dyn PlaybackRelay>,
    mpv: &'a Mpv,
    commands: mpsc::Receiver<Command<V::Capture>>,
    queued: Option<Command<V::Capture>>,
    seeks: SeekQueue<V::Capture>,
    reporter: &'a Reporter<V::Frame>,
    online: bool,
    recover_stalls: bool,
    startup_trace: Option<StartupTrace>,

    video: &'a mut V,
    video_enabled: bool,
    subtitle: SubtitlePlayback,
    gate: OutputGate,
    segment_muted: bool,
    muted: bool,
    pause: PlaybackPause,
    meter: &'a mut Option<AudioMeter>,
}

const SEEK_COALESCE: Duration = Duration::from_millis(70);
const SEEK_REPEAT: Duration = Duration::from_millis(155);

struct SeekQueue<C> {
    latest: Option<(Command<C>, Instant)>,
    received: Option<Instant>,
}

impl<C> Default for SeekQueue<C> {
    fn default() -> Self {
        Self { latest: None, received: None }
    }
}

impl<C> SeekQueue<C> {
    fn deadline(&self) -> Option<Instant> {
        self.latest.as_ref().map(|(_, at)| *at)
    }

    fn update(&mut self, command: Option<Command<C>>, now: Instant) -> Option<Command<C>> {
        match command {
            Some(seek @ Command::SeekTo { .. }) => {
                let gap = self.received.replace(now).map(|at| now.saturating_duration_since(at));
                let delay = if gap.is_some_and(|gap| (SEEK_COALESCE..SEEK_REPEAT).contains(&gap)) {
                    SEEK_REPEAT
                } else {
                    SEEK_COALESCE
                };
                self.latest = Some((seek, now + delay));
                None
            }
            Some(replay @ Command::Replay { .. }) => {
                *self = Self::default();
                Some(replay)
            }
            None => self.latest.take_if(|(_, at)| now >= *at).map(|(seek, _)| seek),
            other => other,
        }
    }
}

impl<V: VideoOutput> Playback<'_, V> {
    fn next_command(
        &mut self,
        wake: &Wake,
        deadline: Option<Instant>,
        stream: &StreamState,
        video_visible: bool,
    ) -> Result<Option<Command<V::Capture>>, mpsc::RecvError> {
        let deadline = deadline.into_iter().chain(self.seeks.deadline()).min();
        let mut command = if let Some(command) = self.queued.take() {
            Some(command)
        } else {
            wake.wait(&self.commands, deadline, || {
                self.reporter.is_closed()
                    || self.desired_mute() != self.muted
                    || self
                        .meter
                        .as_ref()
                        .is_some_and(|meter| meter.requested != self.gate.levels_requested())
                    || stream.ready() && self.gate.video_visible() != video_visible
            })?
        };
        if matches!(command, Some(Command::SeekTo { .. })) {
            while let Ok(next) = self.commands.try_recv() {
                if !matches!(next, Command::SeekTo { .. }) {
                    self.queued = Some(next);
                    break;
                }
                command = Some(next);
            }
        }
        if self.relay.is_some() {
            command = self.seeks.update(command, Instant::now());
        }
        Ok(command)
    }

    fn report_exhausted_routes(&self) -> bool {
        let Some(track) = self.relay.and_then(|relay| relay.exhausted(self.meter.is_some())) else {
            return false;
        };
        self.reporter.publish(Some(track.failure(self.pause.paused)), None);
        true
    }

    fn desired_mute(&self) -> bool {
        self.segment_muted || self.gate.muted()
    }

    fn update_mute(&mut self) -> libmpv2::Result<()> {
        let muted = self.desired_mute();
        if muted != self.muted {
            self.mpv.set_property("mute", muted)?;
            self.muted = muted;
        }
        Ok(())
    }

    fn reset_timing(&mut self, measurements: &mut Measurements) {
        self.video.reset();
        measurements.reset_render();
    }

    fn capture(&self, command: Command<V::Capture>) {
        if let Command::CaptureFrame(request) = command {
            self.video.capture(request);
        }
    }

    fn discard_frames(&mut self, pending: &mut Option<V::Frame>, measurements: &mut Measurements) {
        *pending = None;
        self.video.discard();
        self.reporter.discard_frame();
        self.reset_timing(measurements);
    }

    fn control(
        &mut self,
        command: Command<V::Capture>,
        stream: &mut StreamState,
        pending_frame: &mut Option<V::Frame>,
        measurements: &mut Measurements,
        phase: &Phase,
    ) -> libmpv2::Result<Changes> {
        let mut changes = Changes::default();
        let mpv = self.mpv;
        match command {
            Command::SetAudioOnly(_) => return Ok(changes),

            Command::Video(command) => return Ok(self.video.command(command, phase, measurements)),
            Command::CaptureFrame(request) => self.video.capture(request),
            Command::SetSubtitle { file, revision } => {
                self.subtitle = SubtitlePlayback { file, revision, error: None };
                if stream.ready() {
                    self.subtitle.apply(mpv);
                }
                changes.status = true;
            }
            Command::Suspend => {
                stream.suspend();
                if self.pause.suspend(mpv)? {
                    self.discard_frames(pending_frame, measurements);
                    if self.meter.is_none() {
                        self.video.visible(false);
                    }
                    changes.status = true;
                }
            }
            Command::Resume { paused } => {
                let was_suspended = self.pause.is_suspended();
                self.pause.resume(mpv, paused)?;
                if was_suspended && self.meter.is_none() {
                    self.video.redraw();
                    changes.redraw = true;
                }
                changes.status = true;
            }
            Command::SetSegmentMute(muted) => self.segment_muted = muted,
            Command::SetVolume(volume) => {
                mpv.set_property("volume", f64::from(volume))?;
                changes.status = true;
            }
            Command::Rotate(degrees) => {
                self.video.reset();
                measurements.reset_render();
                mpv.set_property("video-rotate", i64::from(degrees))?;
                changes.status = true;
            }
            Command::SetSpeed(speed) => {
                self.reset_timing(measurements);
                mpv.set_property("speed", speed)?;
                changes.status = true;
            }
            Command::TogglePause | Command::SetPaused(_) => {
                self.reset_timing(measurements);
                let paused = if let Command::SetPaused(paused) = command {
                    paused
                } else {
                    !self.pause.paused
                };
                self.pause.set_paused(mpv, paused)?;
                changes.status = true;
            }
            Command::SeekTo { revision, .. } | Command::Replay { revision } => {
                let position = match command {
                    Command::SeekTo { position, .. } => position,
                    _ => 0.,
                };
                stream.begin_seek(position, revision, self.seeks.received.unwrap_or_else(Instant::now));
                self.discard_frames(pending_frame, measurements);
                mpv.command("seek", &[&position.to_string(), "absolute+exact"])?;
                if matches!(command, Command::Replay { .. }) {
                    self.pause.set_paused(mpv, false)?;
                }
                changes.status = true;
            }
        }
        Ok(changes)
    }
}

enum PlayOutcome {
    Finished,
    Retarget,
    Stalled(Duration),
}

#[derive(Default)]
struct PropertyChanges {
    geometry: bool,
    subtitle: bool,
    transport: bool,
    volume: Option<u16>,
    speed: Option<f64>,
    seekable: Option<bool>,
}

impl PropertyChanges {
    fn observe(&mut self, name: &str, value: PropertyData<'_>) {
        match (name, value) {
            ("dwidth" | "dheight" | "video-out-params/rotate", _) => self.geometry = true,
            ("sub-text", _) => self.subtitle = true,
            ("volume", PropertyData::Double(v)) if v.is_finite() => self.volume = Some(v.round() as u16),
            ("speed", PropertyData::Double(v)) if v.is_finite() => self.speed = Some(v.max(0.01)),
            ("seekable", PropertyData::Flag(v)) => self.seekable = Some(v),
            _ => self.transport = true,
        }
    }

    fn changed(&self) -> bool {
        self.geometry
            || self.subtitle
            || self.transport
            || self.volume.is_some()
            || self.speed.is_some()
            || self.seekable.is_some()
    }

    fn apply(&self, status: &mut Status) {
        if let Some(volume) = self.volume {
            status.volume = Some(volume);
        }
        if let Some(speed) = self.speed {
            status.speed = speed;
        }
        if let Some(seekable) = self.seekable {
            status.seekable = seekable;
        }
    }
}

fn play_url<V: VideoOutput>(
    playback: &mut Playback<'_, V>,
    wake: &Arc<Wake>,
    candidate: &MediaCandidate,
    start: Option<Duration>,
    stream: &mut StreamState,
) -> Result<PlayOutcome, PlayFailure> {
    let mpv = playback.mpv;
    let reporter = playback.reporter;
    let online = playback.online;
    let stream_error = |error| format!("无法播放媒体流（{error}）。");
    let split_audio = candidate.audio.as_ref().filter(|_| online && playback.video_enabled);
    let mut audio_backups = split_audio.into_iter().flat_map(|audio| &audio.backups);
    let mut audio_add: Option<AudioAdd<'_>> = None;
    let mut opening = true;
    let mut check_audio = split_audio.is_some_and(|audio| !audio.backups.is_empty());
    playback.update_mute().map_err(stream_error)?;
    playback
        .pause
        .set_startup_hold(mpv, playback.meter.is_none())
        .map_err(stream_error)?;
    let started = Instant::now();

    playback.video.discard();
    playback.video.reset();
    load_file::replace(mpv, candidate, start).map_err(stream_error)?;
    wake.request_events();
    playback.video.loaded();
    if let Some(trace) = playback.startup_trace {
        trace.mark(StartupStage::LoadfileSent);
    }
    let mut status = Status::default();
    let mut next_status = started;
    let mut next_position = started;
    let mut position_sample = PositionSample::default();
    let mut pending_frame = None;
    let mut display_size = None;
    let mut rotation = 0;
    let mut info = None;
    let mut measurements = Measurements::new(online);

    let mut restore_deadline = None;
    let mut video_visible = true;
    while !reporter.is_closed() {
        let running = !matches!(status.phase, Phase::Paused | Phase::Ended)
            || (playback.recover_stalls && stream.awaiting_seek());
        let deadline = if playback.pause.is_suspended() {
            None
        } else {
            let poll = if restore_deadline.is_some() {
                restore_deadline
            } else if !stream.ready() {
                Some((Instant::now() + POSITION_INTERVAL).min(started + START_TIMEOUT))
            } else if !running {
                None
            } else if video_visible {
                let slack = if playback.video_enabled && status.phase == Phase::Playing {
                    POSITION_SLACK
                } else {
                    Duration::ZERO
                };
                Some((next_position + slack).min(next_status))
            } else {
                Some(next_status)
            };
            let seek = if playback.recover_stalls && playback.seeks.latest.is_none() {
                stream.seek_deadline()
            } else {
                None
            };
            poll.into_iter().chain(seek).chain(playback.video.deadline()).min()
        };
        let fade = playback
            .pause
            .tick(mpv, stream.ready(), Instant::now())
            .map_err(stream_error)?;
        let sample = playback.meter.as_mut().and_then(|meter| {
            meter.sample(
                mpv,
                &playback.gate,
                !playback.muted
                    && status.volume != Some(0)
                    && !playback.pause.paused
                    && status.phase == Phase::Playing,
            )
        });
        let deadline = deadline.into_iter().chain(fade).chain(sample).min();
        let command = playback.next_command(wake, deadline, stream, video_visible);
        if reporter.is_closed() {
            if let Ok(Some(command)) = command {
                playback.capture(command);
            }
            break;
        }
        if let Ok(Some(Command::SeekTo { position, revision })) = &command
            && let Some(relay) = playback.relay
            && (stream.awaiting_seek() || position_sample.seeking == Some(true))
        {
            stream.begin_seek(
                *position,
                *revision,
                playback.seeks.received.unwrap_or_else(Instant::now),
            );
            relay.cancel_pending();
            return Ok(PlayOutcome::Retarget);
        }
        if let Ok(Some(Command::SetAudioOnly(audio))) = command {
            if playback.meter.is_some() != audio && playback.video_enabled {
                playback.discard_frames(&mut pending_frame, &mut measurements);
                if audio {
                    let paused_position = if playback.pause.paused
                        && status.phase == Phase::Paused
                        && !stream.awaiting_seek()
                    {
                        playback_position(mpv)
                    } else {
                        None
                    };
                    mpv.set_property("vid", "no").map_err(stream_error)?;
                    if let Some(position) = paused_position {
                        mpv.command("seek", &[&position.as_secs_f64().to_string(), "absolute+exact"])
                            .map_err(stream_error)?;
                    }
                    restore_deadline = None;
                    display_size = None;
                    playback.video.set_audio_only(true, &status);
                    *playback.meter = Some(AudioMeter::default());
                } else {
                    if let Some(mut meter) = playback.meter.take() {
                        meter.detach(mpv);
                    }
                    restore_deadline = Some(Instant::now() + VIDEO_RESTORE_TIMEOUT);
                    playback.video.set_audio_only(false, &status);
                    mpv.set_property("vid", "auto").map_err(stream_error)?;
                }
                stream.set_frame_required(!audio);
                info = None;
                next_status = Instant::now();
                wake.request_events();
            }
            continue;
        }
        let video = playback.meter.is_none();
        let Changes { status: mut status_changed, mut redraw } = match command {
            Ok(Some(command)) => playback
                .control(command, stream, &mut pending_frame, &mut measurements, &status.phase)
                .map_err(stream_error)?,
            Err(mpsc::RecvError) => {
                drop(audio_add.take());
                let _ = mpv.command("stop", &[]);
                return Ok(PlayOutcome::Finished);
            }
            Ok(None) => Changes::default(),
        };
        if reporter.is_closed() {
            break;
        }
        playback.update_mute().map_err(stream_error)?;
        if playback.report_exhausted_routes() {
            return Ok(PlayOutcome::Finished);
        }

        stream.begin_poll();
        let mut reconfigured = false;
        let mut properties = PropertyChanges::default();
        let active = !playback.pause.is_suspended();
        let render_requested = wake.take_render();
        let read_events = wake.take_events();
        while let Some(event) = read_events.then(|| mpv.wait_event(0.0)).flatten() {
            if opening {
                match event {
                    Ok(Event::StartFile) => opening = false,
                    Ok(Event::Shutdown | Event::QueueOverflow) => {
                        return Err(StreamError::Interrupted.to_string().into());
                    }
                    _ => continue,
                }
            }
            let event = event.map_err(|error| {
                if matches!(error, MpvError::Raw(mpv_error::LoadingFailed)) {
                    stream.observe(StreamEvent::OpenFailed);
                }
                stream_error(error)
            })?;
            match event {
                Event::FileLoaded => {
                    if let Some(trace) = playback.startup_trace {
                        trace.mark(StartupStage::MpvFileLoaded);
                    }
                    stream.observe(StreamEvent::Loaded);
                    reconfigured = true;
                }
                Event::VideoReconfig => {
                    playback.video.reconfigure();
                    measurements.reset_render();
                    reconfigured = true;
                }
                Event::AudioReconfig => reconfigured = true,
                Event::Seek => {
                    playback.discard_frames(&mut pending_frame, &mut measurements);
                    playback.video.seek();
                    stream.observe(StreamEvent::Seeking);
                    status_changed = true;
                }
                Event::PlaybackRestart => {
                    measurements.invalidate_sample();
                    stream.observe(StreamEvent::Restarted);
                    status_changed = true;
                }
                Event::PropertyChange { name, change, .. } => properties.observe(name, change),
                Event::QueueOverflow => status_changed = true,
                Event::EndFile(reason) => stream
                    .end(reason == mpv_end_file_reason::Stop)
                    .map_err(|error| error.to_string())?,
                Event::Shutdown => stream.end(false).map_err(|error| error.to_string())?,
                _ => {}
            }
        }
        let visible = !stream.ready() || playback.gate.video_visible();
        let visibility_changed = visible != video_visible;
        if visibility_changed {
            video_visible = visible;
            playback.discard_frames(&mut pending_frame, &mut measurements);

            if video {
                playback.video.visible(visible);
                redraw |= visible;
            }
            status_changed = true;
        }
        let now = Instant::now();
        if let Some(deadline) = restore_deadline
            && video
        {
            if playback.video.advance().map_err(PlayFailure::Render)? {
                playback.video.redraw();
            } else if now < deadline && active && stream.ready() {
                continue;
            }
            restore_deadline = None;
            status_changed = true;
            redraw = true;
        }
        let seek_due = active
            && playback.recover_stalls
            && playback.seeks.latest.is_none()
            && stream.seek_deadline().is_some_and(|deadline| now >= deadline);
        if seek_due
            && !stream.ready()
            && let Some(position) = stream
                .stalled_position(&status, now, start)
                .map_err(|error| PlayFailure::Stream(error.to_string()))?
            && !playback.relay.is_some_and(|relay| relay.retry_video_range())
        {
            return Ok(PlayOutcome::Stalled(position));
        }
        let status_due = seek_due || (active && running && now >= next_status);
        if !active || !video_visible {
            if render_requested && video {
                playback.video.advance().map_err(PlayFailure::Render)?;
            }
            if !status_changed && !properties.changed() && !reconfigured && !status_due {
                continue;
            }
        }
        if stream.waiting_for_restart()
            && active
            && video
            && playback.video.advance().map_err(PlayFailure::Render)?
        {
            playback.video.redraw();
        }
        let can_render = stream.loaded() && !stream.waiting_for_restart();
        if can_render
            && video
            && (reconfigured
                || status_changed
                || status_due
                || properties.geometry
                || display_size.is_none())
        {
            let size = dimensions(mpv, "dwidth", "dheight");
            let angle = mpv.get_property::<i64>("video-out-params/rotate").unwrap_or_default();
            redraw |= size != display_size || angle != rotation;
            display_size = size;
            rotation = angle;
        }

        let mut pass = Render {
            now,
            status: &status,
            ready: stream.ready(),
            can_render,
            reporter,
            measurements: &mut measurements,
            display_size,
            rotation,
            requested: render_requested,
            redraw,
            reconfigured,
            visible: active && video_visible,
            paused: playback.pause.paused,
            due: can_render
                && (render_requested
                    || (stream.waiting_for_playback() && pending_frame.is_none())
                    || reconfigured
                    || redraw),
            advanced: false,
            changed: status_changed || properties.changed(),
            status_changed: false,
        };
        let mut frame = playback.video.render(&mut pass).map_err(PlayFailure::Render)?;
        let advanced = pass.advanced;
        status_changed |= pass.status_changed;
        if stream.waiting_for_playback() && frame.is_some() {
            if pending_frame.is_none()
                && let Some(trace) = playback.startup_trace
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
                    check_audio = !attached;
                    if let Some(trace) = playback.startup_trace {
                        trace.mark(if attached {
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
        let prepared = if !active {
            Ok(false)
        } else if audio_add.is_some() {
            Err(StreamError::Timeout)
        } else if stream.waiting_for_playback() && std::mem::take(&mut check_audio) && !audio_available()
        {
            Err(StreamError::MissingAudio)
        } else {
            stream.prepare(elapsed, pending_frame.is_some(), audio_available)
        };
        let (became_ready, trace_to_release) = match prepared {
            Ok(true) => {
                if playback.subtitle.file.is_some() {
                    playback.subtitle.apply(mpv);
                }
                playback.pause.set_startup_hold(mpv, false).map_err(stream_error)?;
                frame = pending_frame.take();
                (true, playback.startup_trace.take())
            }
            Ok(false) => (false, None),
            Err(StreamError::MissingAudio) if let Some(audio) = split_audio => {
                if reporter.is_closed() {
                    return Ok(PlayOutcome::Finished);
                }
                let Some(url) = audio_backups.next() else {
                    return Err(PlayFailure::ExhaustedAudio(audio.clone()));
                };
                if elapsed >= START_TIMEOUT {
                    let _ = mpv.command("stop", &[]);
                    return Err(StreamError::Timeout.to_string().into());
                }
                audio_add = Some(
                    AudioAdd::start(mpv, wake, url)
                        .ok_or_else(|| PlayFailure::Stream(StreamError::MissingAudio.to_string()))?,
                );
                if let Some(trace) = playback.startup_trace {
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
        if stream.ready() && (reconfigured || became_ready || info.is_none()) {
            info = Some(Arc::new(playback_info(mpv, online.then_some(candidate))));
        }
        if (became_ready || reconfigured || status_due)
            && let (Some(relay), Some(info)) = (playback.relay, info.as_mut())
        {
            let (main, external) = relay.upstream();
            let (video, audio) = if info.video.is_some() {
                (Some(main), external)
            } else {
                (None, Some(main))
            };
            let video = video.and_then(diagnostics::cdn_endpoint);
            let audio = audio.and_then(diagnostics::cdn_endpoint);
            if info.video_cdn != video || info.audio_cdn != audio {
                let info = Arc::make_mut(info);
                info.video_cdn = video;
                info.audio_cdn = audio;
            }
        }
        let delivered_frame = advanced || frame.is_some();

        if video {
            playback.video.delivered(
                active
                    && video_visible
                    && !playback.pause.paused
                    && status.phase == Phase::Playing
                    && position_sample.seeking == Some(false)
                    && playback.seeks.latest.is_none(),
                delivered_frame,
            );
        }
        let position_due = active
            && video_visible
            && ((running && now >= next_position) || (delivered_frame && stream.waiting_for_progress()));

        let check_import = frame.as_ref().is_some_and(V::needs_import_check);
        if stream.ready() && !became_ready && frame.is_some() {
            measurements.frame();
            reporter.publish(None, frame.take());
        }
        let calibrate = became_ready || status_changed || reconfigured || status_due;
        let refresh_status = calibrate || properties.changed();
        let status_update = if stream.should_report(refresh_status || position_due) {
            next_position =
                if !refresh_status && now >= next_position && now < next_position + POSITION_INTERVAL {
                    next_position + POSITION_INTERVAL
                } else {
                    now + POSITION_INTERVAL
                };
            let mut current = status.clone();
            if refresh_status {
                if calibrate {
                    next_status = now + STATUS_INTERVAL;
                }
                if calibrate || properties.transport {
                    read_status(mpv, &mut current, &mut position_sample);
                } else {
                    properties.apply(&mut current);
                }
                current.display_size = display_size.map(|[width, height]| {
                    if matches!(rotation, 90 | 270) {
                        [height, width]
                    } else {
                        [width, height]
                    }
                });
                current.info = info.clone();
                current.subtitle_revision = playback.subtitle.revision;
                current.subtitle_error = playback.subtitle.error.clone();
                if calibrate || properties.subtitle {
                    current.subtitle_text = (playback.subtitle.file.is_some()
                        && playback.subtitle.error.is_none())
                    .then(|| mpv.get_property::<String>("sub-text").ok())
                    .flatten()
                    .filter(|text| !text.trim().is_empty());
                }
                if video {
                    playback.video.capabilities(&mut current);
                }
            }
            let position = mpv
                .get_property::<f64>("time-pos")
                .ok()
                .filter(|value| value.is_finite() && *value >= 0.);
            let observed_at = Instant::now();
            stream.update_status(
                &mut current,
                PositionSample { position, ..position_sample },
                observed_at,
            );
            if playback.recover_stalls
                && playback.seeks.latest.is_none()
                && active
                && let Some(resume) = stream
                    .stalled_position(&current, observed_at, start)
                    .map_err(|error| PlayFailure::Stream(error.to_string()))?
                && (!stream.awaiting_seek()
                    || !playback.relay.is_some_and(|relay| relay.retry_video_range()))
            {
                return Ok(PlayOutcome::Stalled(resume));
            }
            if !active || !video_visible {
                current.stats.render_fps = None;
                current.stats.render_call = None;
                current.stats.delivery_interval = None;
            } else if refresh_status && let Some(info) = &info {
                let playing = position_sample.seeking == Some(false) && current.phase == Phase::Playing;
                current.stats = measurements.read(mpv, observed_at, info, playing);
                playback.video.statistics(&mut current, &status, playing, observed_at);
            }
            #[cfg(feature = "playback-test")]
            if info.as_ref().is_some_and(|i| i.video.is_some() && i.audio.is_some()) {
                current.stats.av_offset_seconds = diagnostics::av_offset(mpv);
            }
            (status != current || visibility_changed && visible).then(|| {
                status = current;
                status.clone()
            })
        } else {
            None
        };
        if check_import && matches!(status.phase, Phase::Paused | Phase::Ended) {
            playback.video.retry_at(Instant::now() + POSITION_INTERVAL);
        }
        let frame = frame.filter(|_| stream.ready());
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
    Ok(PlayOutcome::Finished)
}

fn read_status(mpv: &Mpv, status: &mut Status, sample: &mut PositionSample) {
    let flag = |name| read_flag(mpv, name).unwrap_or_default();
    let seconds = |name| {
        mpv.get_property::<f64>(name)
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or_default()
    };
    sample.ended = flag("eof-reached");
    sample.paused = flag("pause");
    sample.buffering = flag("paused-for-cache");
    sample.duration = seconds("duration");
    sample.seeking = read_flag(mpv, "seeking").ok();
    status.seekable = flag("seekable");
    status.speed = seconds("speed").max(0.01);
    status.volume = mpv
        .get_property::<f64>("volume")
        .ok()
        .map(|volume| volume.round() as u16);
}

pub fn dimensions(mpv: &Mpv, width: &str, height: &str) -> Option<[u32; 2]> {
    let dimension = |name| u32::try_from(mpv.get_property::<i64>(name).ok()?).ok();
    let width = dimension(width)?;
    let height = dimension(height)?;
    (width > 0 && height > 0).then_some([width, height])
}

fn external_audio_selected(mpv: &Mpv) -> bool {
    read_flag(mpv, "current-tracks/audio/external").unwrap_or(false)
}
