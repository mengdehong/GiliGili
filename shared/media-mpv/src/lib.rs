mod audio;
mod audio_add;
pub mod diagnostics;
mod load_file;
mod options;
mod output;
pub mod shaders;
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
        Command, Mode, Options, Phase, StartupStage, StartupTrace, Status, SubtitleDelay, SubtitleFile,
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
const POSITION_SLACK: Duration = Duration::from_millis(16);
const VIDEO_RESTORE_TIMEOUT: Duration = Duration::from_millis(250);
const HIDDEN_VIDEO_DISABLE_DELAY: Duration = Duration::from_millis(1500);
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
    ("secondary-sub-text", Format::String),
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
    secondary: Option<SubtitleFile>,
    delay: SubtitleDelay,
    revision: u64,
    error: Option<String>,
    primary_sid: Option<i64>,
    secondary_sid: Option<i64>,
}

impl SubtitlePlayback {
    fn clear_tracks(&mut self, mpv: &Mpv) {
        let _ = mpv.set_property("secondary-sid", "no");
        let _ = mpv.set_property("sid", "no");
        for sid in [self.secondary_sid.take(), self.primary_sid.take()]
            .into_iter()
            .flatten()
        {
            let id = sid.to_string();
            let _ = mpv.command("sub-remove", &[id.as_str()]);
        }
    }

    fn set_delays(mpv: &Mpv, delay: SubtitleDelay) -> Result<(), String> {
        let seconds = delay.seconds();
        mpv.set_property("sub-delay", seconds)
            .map_err(|error| error.to_string())?;
        match mpv.set_property("secondary-sub-delay", seconds) {
            Ok(())
            | Err(libmpv2::Error::Raw(
                libmpv2::mpv_error::PropertyNotFound | libmpv2::mpv_error::OptionNotFound,
            )) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn apply(&mut self, mpv: &Mpv) {
        self.clear_tracks(mpv);
        self.error = (|| {
            Self::set_delays(mpv, self.delay)?;
            if let Some(file) = &self.file {
                if let Some(secondary) = &self.secondary {
                    let sec_path = local_path(secondary.path())?;
                    mpv.command("sub-add", &[sec_path, "select"])
                        .map_err(|error| error.to_string())?;
                    let sec_id = mpv.get_property::<i64>("sid").map_err(|error| error.to_string())?;
                    self.secondary_sid = Some(sec_id);
                }
                let path = local_path(file.path())?;
                mpv.command("sub-add", &[path, "select"])
                    .map_err(|error| error.to_string())?;
                let pri_id = mpv.get_property::<i64>("sid").map_err(|error| error.to_string())?;
                self.primary_sid = Some(pri_id);
                if let Some(sec_id) = self.secondary_sid {
                    mpv.set_property("secondary-sid", sec_id)
                        .map_err(|error| error.to_string())?;
                }
            }
            Ok::<_, String>(())
        })()
        .err();
        if self.error.is_some() {
            self.clear_tracks(mpv);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoVisibility {
    Visible { restoring_until: Option<Instant> },
    HiddenPending { disable_at: Instant },
    HiddenSkipped,
    HiddenDisabled,
}

impl VideoVisibility {
    fn is_visible(self) -> bool {
        matches!(self, Self::Visible { .. })
    }

    fn is_decoding_disabled(self) -> bool {
        matches!(self, Self::HiddenDisabled)
    }

    fn restoring_until(self) -> Option<Instant> {
        match self {
            Self::Visible { restoring_until } => restoring_until,
            Self::HiddenPending { .. } | Self::HiddenSkipped | Self::HiddenDisabled => None,
        }
    }

    fn disable_at(self) -> Option<Instant> {
        match self {
            Self::HiddenPending { disable_at } => Some(disable_at),
            Self::Visible { .. } | Self::HiddenSkipped | Self::HiddenDisabled => None,
        }
    }
}

enum OutputMode {
    Video(VideoVisibility),
    AudioOnly(AudioMeter),
}

impl OutputMode {
    fn is_video(&self) -> bool {
        match self {
            Self::Video(_) => true,
            Self::AudioOnly(_) => false,
        }
    }

    fn is_audio_only(&self) -> bool {
        !self.is_video()
    }

    fn video_visible(&self) -> bool {
        match self {
            Self::Video(visibility) => visibility.is_visible(),
            Self::AudioOnly(_) => true,
        }
    }

    fn video_decoding_disabled(&self) -> bool {
        match self {
            Self::Video(visibility) => visibility.is_decoding_disabled(),
            Self::AudioOnly(_) => false,
        }
    }

    fn restoring_until(&self) -> Option<Instant> {
        match self {
            Self::Video(visibility) => visibility.restoring_until(),
            Self::AudioOnly(_) => None,
        }
    }

    fn hide_disable_at(&self) -> Option<Instant> {
        match self {
            Self::Video(visibility) => visibility.disable_at(),
            Self::AudioOnly(_) => None,
        }
    }

    fn clear_restore(&mut self) {
        match self {
            Self::Video(VideoVisibility::Visible { restoring_until }) => *restoring_until = None,
            Self::Video(_) | Self::AudioOnly(_) => {}
        }
    }

    fn reset_for_stream(&mut self) -> bool {
        match self {
            Self::Video(visibility) => {
                let was_disabled = visibility.is_decoding_disabled();
                *visibility = VideoVisibility::Visible { restoring_until: None };
                was_disabled
            }
            Self::AudioOnly(_) => false,
        }
    }
}

enum OpenPhase<'a, F> {
    AwaitingStartFile {
        check_audio: bool,
        pending_seek: Option<f64>,
    },
    Preparing {
        check_audio: bool,
        pending_frame: Option<F>,
        pending_seek: Option<f64>,
    },
    AttachingAudioFallback {
        add: AudioAdd<'a>,
        pending_frame: Option<F>,
    },
    Running,
}

impl<'a, F> OpenPhase<'a, F> {
    fn new(check_audio: bool) -> Self {
        Self::AwaitingStartFile { check_audio, pending_seek: None }
    }

    fn is_awaiting_start_file(&self) -> bool {
        match self {
            Self::AwaitingStartFile { .. } => true,
            Self::Preparing { .. } | Self::AttachingAudioFallback { .. } | Self::Running => false,
        }
    }

    fn on_start_file(&mut self) {
        match std::mem::replace(self, Self::Running) {
            Self::AwaitingStartFile { check_audio, pending_seek } => {
                *self = Self::Preparing { check_audio, pending_frame: None, pending_seek };
            }
            other @ (Self::Preparing { .. } | Self::AttachingAudioFallback { .. } | Self::Running) => {
                *self = other
            }
        }
    }

    fn defer_seek(&mut self, position: f64) {
        match self {
            Self::AwaitingStartFile { pending_seek, .. } | Self::Preparing { pending_seek, .. } => {
                *pending_seek = Some(position)
            }
            Self::AttachingAudioFallback { .. } | Self::Running => {}
        }
    }

    fn take_pending_seek(&mut self) -> Option<f64> {
        match self {
            Self::AwaitingStartFile { pending_seek, .. } | Self::Preparing { pending_seek, .. } => {
                pending_seek.take()
            }
            Self::AttachingAudioFallback { .. } | Self::Running => None,
        }
    }

    fn has_pending_frame(&self) -> bool {
        match self {
            Self::AwaitingStartFile { .. } | Self::Running => false,
            Self::Preparing { pending_frame, .. }
            | Self::AttachingAudioFallback { pending_frame, .. } => pending_frame.is_some(),
        }
    }

    fn discard_pending_frame(&mut self) {
        match self {
            Self::AwaitingStartFile { .. } | Self::Running => {}
            Self::Preparing { pending_frame, .. }
            | Self::AttachingAudioFallback { pending_frame, .. } => {
                *pending_frame = None;
            }
        }
    }

    fn store_pending_frame(&mut self, frame: F) -> bool {
        match self {
            Self::Preparing { pending_frame, .. }
            | Self::AttachingAudioFallback { pending_frame, .. } => {
                let first = pending_frame.is_none();
                *pending_frame = Some(frame);
                first
            }
            Self::AwaitingStartFile { .. } | Self::Running => false,
        }
    }

    fn begin_audio_fallback(&mut self, add: AudioAdd<'a>) {
        let pending_frame = match std::mem::replace(self, Self::Running) {
            Self::Preparing { pending_frame, .. }
            | Self::AttachingAudioFallback { pending_frame, .. } => pending_frame,
            Self::AwaitingStartFile { .. } | Self::Running => None,
        };
        *self = Self::AttachingAudioFallback { add, pending_frame };
    }

    fn finish_audio_fallback(&mut self, attached: bool) {
        match std::mem::replace(self, Self::Running) {
            Self::AttachingAudioFallback { pending_frame, .. } => {
                *self = Self::Preparing {
                    check_audio: !attached,
                    pending_frame,
                    pending_seek: None,
                };
            }
            other @ (Self::AwaitingStartFile { .. } | Self::Preparing { .. } | Self::Running) => {
                *self = other
            }
        }
    }

    fn mark_running(&mut self) -> Option<F> {
        match std::mem::replace(self, Self::Running) {
            Self::Preparing { pending_frame, .. }
            | Self::AttachingAudioFallback { pending_frame, .. } => pending_frame,
            Self::AwaitingStartFile { .. } | Self::Running => None,
        }
    }
}

pub struct Session<'a> {
    mpv: &'a Mpv,
    wake: Arc<Wake>,
    _client: ClientWake<'a>,
    output: OutputMode,
    gain: f64,
    hidden_disable_delay: Duration,
}

impl<'a> Session<'a> {
    pub fn new(mpv: &'a Mpv, gain: f64) -> Result<Self, String> {
        let wake = Wake::new();
        let client = ClientWake::new(mpv, wake.clone());
        for (id, &(name, format)) in STATUS_PROPERTIES.iter().enumerate() {
            mpv.observe_property(name, format, id as u64)
                .map_err(|error| format!("无法读取播放器状态（{error}）。"))?;
        }

        Ok(Self {
            mpv,
            wake,
            _client: client,
            output: OutputMode::Video(VideoVisibility::Visible { restoring_until: None }),
            gain,
            hidden_disable_delay: HIDDEN_VIDEO_DISABLE_DELAY,
        })
    }

    pub fn set_gain(&mut self, gain: f64) {
        self.gain = gain;
    }

    pub fn set_hidden_disable_delay(&mut self, delay: Duration) {
        self.hidden_disable_delay = delay;
    }

    fn begin(&mut self, mode: Mode) -> Result<(), String> {
        let mpv = self.mpv;
        match &mut self.output {
            OutputMode::AudioOnly(meter) => meter.detach(mpv),
            OutputMode::Video(_) => {}
        }
        let audio_only = mode.audio_only();
        self.output = if audio_only {
            OutputMode::AudioOnly(AudioMeter::default())
        } else {
            OutputMode::Video(VideoVisibility::Visible { restoring_until: None })
        };
        mpv.set_property("vid", if audio_only { "no" } else { "auto" })
            .map_err(|e| e.to_string())?;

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
            self.hidden_disable_delay,
            &mut self.output,
        );
        if let Err(message) = result {
            reporter.publish(Some(Status { phase: Phase::Failed(message), ..Status::default() }), None);
        }
        reporter.close();
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn play<T, V: VideoOutput>(
    mpv: &Mpv,
    output_video: &mut V,
    wake: &Arc<Wake>,
    job: Job<T, V::Frame, V::Capture>,
    relay: Option<&dyn PlaybackRelay>,
    gain: f64,
    hidden_disable_delay: Duration,
    output_mode: &mut OutputMode,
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
        mpv.set_property(
            "audio-delay",
            f64::from(media_core::playback::clamp_audio_delay_ms(output.audio_delay_ms)) / 1000.,
        )?;
        mpv.set_property("mute", false)?;
        mpv.set_property("sid", "no")?;
        let _ = mpv.set_property("secondary-sid", "no");
        let _ = mpv.set_property("sub-delay", 0_f64);
        let _ = mpv.set_property("secondary-sub-delay", 0_f64);
        if let Some(referer) = &referer {
            mpv.set_property("options/referrer", referer.as_str())?;
        } else {
            let _ = mpv.set_property("options/referrer", "");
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
        output: output_mode,
        hidden_disable_delay,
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
                .reopen(candidate.audio.is_some() || playback.output.is_audio_only())
                .or(position);
            reporter.begin_attempt();
            let result = play_url(&mut playback, wake, &candidate, position, &mut stream);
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
    output: &'a mut OutputMode,
    hidden_disable_delay: Duration,
}

impl<V: VideoOutput> Drop for Playback<'_, V> {
    fn drop(&mut self) {
        self.pause.restore_cache(self.mpv);
    }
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
    ) -> Result<Option<Command<V::Capture>>, mpsc::RecvError> {
        let deadline = deadline.into_iter().chain(self.seeks.deadline()).min();
        let mut command = if let Some(command) = self.queued.take() {
            Some(command)
        } else {
            wake.wait(&self.commands, deadline, || {
                self.reporter.is_closed()
                    || self.desired_mute() != self.muted
                    || match &*self.output {
                        OutputMode::AudioOnly(meter) => meter.requested != self.gate.levels_requested(),
                        OutputMode::Video(visibility) => {
                            !self.pause.is_suspended()
                                && stream.ready()
                                && self.gate.video_visible() != visibility.is_visible()
                        }
                    }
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
        command = self.seeks.update(command, Instant::now());
        Ok(command)
    }

    fn report_exhausted_routes(&self) -> bool {
        let Some(track) = self
            .relay
            .and_then(|relay| relay.exhausted(self.output.is_audio_only()))
        else {
            return false;
        };
        self.reporter.publish(Some(track.failure(self.pause.is_paused())), None);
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

    fn discard_frames(&mut self, measurements: &mut Measurements) {
        self.video.discard();
        self.reporter.discard_frame();
        self.reset_timing(measurements);
    }

    fn control(
        &mut self,
        command: Command<V::Capture>,
        stream: &mut StreamState,
        open: &mut OpenPhase<'_, V::Frame>,
        measurements: &mut Measurements,
        phase: &Phase,
    ) -> libmpv2::Result<Changes> {
        let mut changes = Changes::default();
        let mpv = self.mpv;
        match command {
            Command::SetAudioOnly(_) => return Ok(changes),

            Command::Video(command) => return Ok(self.video.command(command, phase, measurements)),
            Command::CaptureFrame(request) => self.video.capture(request),
            Command::SetSubtitle { file, secondary, delay, revision } => {
                self.subtitle.secondary = file.as_ref().and(secondary);
                self.subtitle.file = file;
                self.subtitle.delay = delay;
                self.subtitle.revision = revision;
                self.subtitle.error = None;
                if stream.ready() {
                    self.subtitle.apply(mpv);
                }
                changes.status = true;
            }
            Command::SetSubtitleDelay(delay) => {
                self.subtitle.delay = delay;
                if stream.ready()
                    && self.subtitle.error.is_none()
                    && let Err(error) = SubtitlePlayback::set_delays(mpv, delay)
                {
                    self.subtitle.error = Some(error);
                }
                changes.status = true;
            }
            Command::Suspend => {
                stream.suspend();
                self.output.clear_restore();
                if self.pause.suspend(mpv)? {
                    open.discard_pending_frame();
                    self.discard_frames(measurements);
                    if self.output.is_video() {
                        self.video.visible(false);
                    }
                    changes.status = true;
                }
            }
            Command::Resume { paused } => {
                let was_suspended = self.pause.is_suspended();
                self.pause.resume(mpv, paused)?;
                if was_suspended && self.output.video_visible() && self.gate.video_visible() {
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
            Command::SetAudioDelay(ms) => {
                let seconds = f64::from(media_core::playback::clamp_audio_delay_ms(ms)) / 1000.;
                mpv.set_property("audio-delay", seconds)?;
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
                    !self.pause.is_paused()
                };
                self.pause.set_paused(mpv, paused)?;
                changes.status = true;
            }
            Command::SeekTo { revision, .. } | Command::Replay { revision } => {
                let position = match command {
                    Command::SeekTo { position, .. } => position,
                    _ => 0.,
                };
                self.output.clear_restore();
                stream.begin_seek(position, revision, self.seeks.received.unwrap_or_else(Instant::now));
                open.discard_pending_frame();
                self.discard_frames(measurements);
                if stream.loaded() {
                    mpv.command("seek", &[&position.to_string(), "absolute+exact"])?;
                } else {
                    open.defer_seek(position);
                }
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
            ("sub-text" | "secondary-sub-text", _) => self.subtitle = true,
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
    let mut open = OpenPhase::new(split_audio.is_some_and(|audio| !audio.backups.is_empty()));
    if playback.output.reset_for_stream() {
        playback.video.set_video_decoded(true, &Status::default());
        mpv.set_property("vid", "auto").map_err(stream_error)?;
    }
    playback.update_mute().map_err(stream_error)?;
    playback
        .pause
        .set_startup_hold(mpv, playback.output.is_video())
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
    let mut display_size = None;
    let mut rotation = 0;
    let mut info: Option<Arc<media_core::playback::PlaybackInfo>> = None;
    let mut measurements = Measurements::new(online);
    let mut force_status = false;

    while !reporter.is_closed() {
        let running = !matches!(status.phase, Phase::Paused | Phase::Ended)
            || (playback.recover_stalls && stream.awaiting_seek());
        let can_disable_hidden =
            !stream.awaiting_seek() && !stream.waiting_for_restart() && playback.seeks.latest.is_none();
        let deadline = if playback.pause.is_suspended() {
            None
        } else {
            let poll = if let Some(deadline) = playback.output.restoring_until() {
                Some(deadline)
            } else if !stream.ready() {
                Some((Instant::now() + POSITION_INTERVAL).min(started + START_TIMEOUT))
            } else if !running {
                None
            } else if playback.output.video_visible() {
                let slack = if playback.video_enabled && status.phase == Phase::Playing {
                    POSITION_SLACK
                } else {
                    Duration::ZERO
                };
                Some((next_position + slack).min(next_status))
            } else {
                Some(next_status)
            };
            let hide_disable = can_disable_hidden.then(|| playback.output.hide_disable_at()).flatten();
            let seek = if playback.recover_stalls && playback.seeks.latest.is_none() {
                stream.seek_deadline()
            } else {
                None
            };
            poll.into_iter()
                .chain(hide_disable)
                .chain(seek)
                .chain(playback.video.deadline())
                .min()
        };
        let fade = playback
            .pause
            .tick(mpv, stream.ready(), Instant::now())
            .map_err(stream_error)?;
        let sample = match &mut *playback.output {
            OutputMode::AudioOnly(meter) => meter.sample(
                mpv,
                &playback.gate,
                !playback.muted
                    && status.volume != Some(0)
                    && !playback.pause.is_paused()
                    && status.phase == Phase::Playing,
            ),
            OutputMode::Video { .. } => None,
        };
        let deadline = deadline.into_iter().chain(fade).chain(sample).min();
        let command = playback.next_command(wake, deadline, stream);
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
            playback.output.clear_restore();
            stream.begin_seek(
                *position,
                *revision,
                playback.seeks.received.unwrap_or_else(Instant::now),
            );
            relay.cancel_pending();
            return Ok(PlayOutcome::Retarget);
        }
        if let Ok(Some(Command::SetAudioOnly(audio))) = command {
            if playback.video_enabled {
                match (&mut *playback.output, audio) {
                    (OutputMode::Video(visibility), true) => {
                        let already_disabled = visibility.is_decoding_disabled();
                        open.discard_pending_frame();
                        playback.discard_frames(&mut measurements);
                        if !already_disabled {
                            set_video_track(mpv, false, &playback.pause, &status, stream)
                                .map_err(stream_error)?;
                        }
                        display_size = None;
                        playback.video.set_audio_only(true, &status);
                        *playback.output = OutputMode::AudioOnly(AudioMeter::default());
                        stream.set_frame_required(false);
                        info = None;
                        next_status = Instant::now();
                        force_status = true;
                        wake.request_events();
                    }
                    (OutputMode::AudioOnly(meter), false) => {
                        meter.detach(mpv);
                        open.discard_pending_frame();
                        playback.discard_frames(&mut measurements);
                        playback.video.set_audio_only(false, &status);
                        stream.set_frame_required(true);
                        info = None;
                        next_status = Instant::now();
                        force_status = true;
                        wake.request_events();
                        let visible = !stream.ready() || playback.gate.video_visible();
                        if visible {
                            set_video_track(mpv, true, &playback.pause, &status, stream)
                                .map_err(stream_error)?;
                            *playback.output = OutputMode::Video(VideoVisibility::Visible {
                                restoring_until: (!playback.pause.is_suspended())
                                    .then(|| Instant::now() + VIDEO_RESTORE_TIMEOUT),
                            });
                        } else if playback.pause.is_suspended() || has_audio_track(mpv) {
                            playback.video.set_video_decoded(false, &status);
                            let _ = wake.take_render();
                            *playback.output = OutputMode::Video(VideoVisibility::HiddenDisabled);
                        } else {
                            set_video_track(mpv, true, &playback.pause, &status, stream)
                                .map_err(stream_error)?;
                            playback.video.visible(false);
                            *playback.output = OutputMode::Video(VideoVisibility::HiddenSkipped);
                        }
                    }
                    (OutputMode::Video(_), false) | (OutputMode::AudioOnly(_), true) => {}
                }
            }
            continue;
        }
        let video = playback.output.is_video();
        let Changes { status: mut status_changed, mut redraw } = match command {
            Ok(Some(command)) => playback
                .control(command, stream, &mut open, &mut measurements, &status.phase)
                .map_err(stream_error)?,
            Err(mpsc::RecvError) => {
                drop(open);
                let _ = mpv.command("stop", &[]);
                return Ok(PlayOutcome::Finished);
            }
            Ok(None) => Changes::default(),
        };
        status_changed |= std::mem::take(&mut force_status);
        if reporter.is_closed() {
            break;
        }
        playback.update_mute().map_err(stream_error)?;
        if playback.report_exhausted_routes() {
            return Ok(PlayOutcome::Finished);
        }

        let mut reconfigured = false;
        let mut properties = PropertyChanges::default();
        let active = !playback.pause.is_suspended();
        let render_requested = wake.take_render();
        let read_events = wake.take_events();
        while let Some(event) = read_events.then(|| mpv.wait_event(0.0)).flatten() {
            if open.is_awaiting_start_file() {
                match event {
                    Ok(Event::StartFile) => {
                        open.on_start_file();
                        continue;
                    }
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
                    if let Some(position) = open.take_pending_seek() {
                        mpv.command("seek", &[&position.to_string(), "absolute+exact"])
                            .map_err(stream_error)?;
                    }
                    reconfigured = true;
                }
                Event::VideoReconfig => {
                    playback.video.reconfigure();
                    measurements.reset_render();
                    reconfigured = true;
                }
                Event::AudioReconfig => reconfigured = true,
                Event::Seek => {
                    playback.output.clear_restore();
                    open.discard_pending_frame();
                    playback.discard_frames(&mut measurements);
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
        let now = Instant::now();
        let current_visibility = match *playback.output {
            OutputMode::Video(visibility) if active => Some(visibility),
            OutputMode::Video(_) | OutputMode::AudioOnly(_) => None,
        };
        let visibility_changed = if let Some(visibility) = current_visibility {
            let desired_visible = !stream.ready() || playback.gate.video_visible();
            match (visibility, desired_visible) {
                (VideoVisibility::Visible { .. }, false) => {
                    *playback.output = OutputMode::Video(VideoVisibility::HiddenPending {
                        disable_at: now + playback.hidden_disable_delay,
                    });
                    open.discard_pending_frame();
                    playback.discard_frames(&mut measurements);
                    playback.video.visible(false);
                    status_changed = true;
                    true
                }
                (VideoVisibility::HiddenPending { .. } | VideoVisibility::HiddenSkipped, true) => {
                    *playback.output =
                        OutputMode::Video(VideoVisibility::Visible { restoring_until: None });
                    open.discard_pending_frame();
                    playback.discard_frames(&mut measurements);
                    playback.video.visible(true);
                    redraw = true;
                    status_changed = true;
                    true
                }
                (VideoVisibility::HiddenDisabled, true) => {
                    open.discard_pending_frame();
                    playback.discard_frames(&mut measurements);
                    playback.video.set_video_decoded(true, &status);
                    set_video_track(mpv, true, &playback.pause, &status, stream)
                        .map_err(stream_error)?;
                    *playback.output = OutputMode::Video(VideoVisibility::Visible {
                        restoring_until: Some(now + VIDEO_RESTORE_TIMEOUT),
                    });
                    info = None;
                    redraw = true;
                    status_changed = true;
                    reconfigured = true;
                    wake.request_events();
                    true
                }
                (VideoVisibility::HiddenPending { disable_at }, false)
                    if now >= disable_at
                        && stream.ready()
                        && !stream.awaiting_seek()
                        && !stream.waiting_for_restart()
                        && playback.seeks.latest.is_none() =>
                {
                    if has_audio_track(mpv) {
                        open.discard_pending_frame();
                        playback.discard_frames(&mut measurements);
                        set_video_track(mpv, false, &playback.pause, &status, stream)
                            .map_err(stream_error)?;
                        playback.video.set_video_decoded(false, &status);
                        let _ = wake.take_render();
                        *playback.output = OutputMode::Video(VideoVisibility::HiddenDisabled);
                        wake.request_events();
                    } else {
                        *playback.output = OutputMode::Video(VideoVisibility::HiddenSkipped);
                    }
                    false
                }
                _ => false,
            }
        } else {
            false
        };
        let video_visible = playback.output.video_visible();
        let video_decoding_disabled = playback.output.video_decoding_disabled();
        match &mut *playback.output {
            OutputMode::Video(VideoVisibility::Visible { restoring_until }) => {
                if let Some(deadline) = *restoring_until {
                    if playback.video.advance().map_err(PlayFailure::Render)? {
                        playback.video.redraw();
                    } else if now < deadline && active && stream.ready() {
                        continue;
                    }
                    *restoring_until = None;
                    status_changed = true;
                    redraw = true;
                }
            }
            OutputMode::Video(_) | OutputMode::AudioOnly(_) => {}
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
            if render_requested && video && !video_decoding_disabled {
                playback.video.advance().map_err(PlayFailure::Render)?;
            }
            if !status_changed && !properties.changed() && !reconfigured && !status_due {
                continue;
            }
        }
        if stream.waiting_for_restart()
            && active
            && video
            && !video_decoding_disabled
            && playback.video.advance().map_err(PlayFailure::Render)?
        {
            playback.video.redraw();
        }
        let can_render = stream.loaded() && !stream.waiting_for_restart();
        if can_render
            && video
            && !video_decoding_disabled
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
            paused: playback.pause.is_paused(),
            due: can_render
                && (render_requested
                    || (stream.waiting_for_playback() && !open.has_pending_frame())
                    || reconfigured
                    || redraw),
            advanced: false,
            changed: status_changed || properties.changed(),
            status_changed: false,
        };
        let mut frame = playback.video.render(&mut pass).map_err(PlayFailure::Render)?;
        let advanced = pass.advanced;
        status_changed |= pass.status_changed;
        if stream.waiting_for_playback()
            && let Some(produced) = frame.take()
            && open.store_pending_frame(produced)
            && let Some(trace) = playback.startup_trace
        {
            trace.mark(StartupStage::FirstFrameProduced);
        }
        let elapsed = now.duration_since(started);
        let audio_available = || {
            if split_audio.is_some() {
                external_audio_selected(mpv)
            } else {
                mpv.get_property::<i64>("aid").is_ok_and(|track| track >= 1)
            }
        };
        let audio_fallback = match &mut open {
            OpenPhase::AttachingAudioFallback { add, .. } => match add.poll() {
                Some(attached) => Some(attached),
                None if elapsed < START_TIMEOUT => continue,
                None => None,
            },
            OpenPhase::AwaitingStartFile { .. } | OpenPhase::Preparing { .. } | OpenPhase::Running => {
                None
            }
        };
        if let Some(attached) = audio_fallback {
            open.finish_audio_fallback(attached);
            if let Some(trace) = playback.startup_trace {
                trace.mark(if attached {
                    StartupStage::AudioFallbackAttached
                } else {
                    StartupStage::AudioFallbackFailed
                });
            }
        }
        let prepared = if !active {
            Ok(false)
        } else {
            match &mut open {
                OpenPhase::Running => Ok(false),
                OpenPhase::AttachingAudioFallback { .. } => Err(StreamError::Timeout),
                OpenPhase::AwaitingStartFile { .. } => stream.prepare(elapsed, false, audio_available),
                OpenPhase::Preparing { check_audio, pending_frame, .. } => {
                    if stream.waiting_for_playback() && std::mem::take(check_audio) && !audio_available()
                    {
                        Err(StreamError::MissingAudio)
                    } else {
                        stream.prepare(elapsed, pending_frame.is_some(), audio_available)
                    }
                }
            }
        };
        let (became_ready, trace_to_release) = match prepared {
            Ok(true) => {
                if playback.subtitle.file.is_some() {
                    playback.subtitle.apply(mpv);
                }
                playback.pause.set_startup_hold(mpv, false).map_err(stream_error)?;
                frame = open.mark_running();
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
                    drop(open);
                    let _ = mpv.command("stop", &[]);
                    return Err(StreamError::Timeout.to_string().into());
                }
                let add = AudioAdd::start(mpv, wake, url)
                    .ok_or_else(|| PlayFailure::Stream(StreamError::MissingAudio.to_string()))?;
                open.begin_audio_fallback(add);
                if let Some(trace) = playback.startup_trace {
                    trace.mark(StartupStage::AudioFallbackStarted);
                }
                continue;
            }
            Err(error) => {
                if error == StreamError::Timeout {
                    drop(open);
                    let _ = mpv.command("stop", &[]);
                }
                return Err(error.to_string().into());
            }
        };
        if stream.ready() && (reconfigured || became_ready || info.is_none()) {
            let mut updated = playback_info(mpv, online.then_some(candidate));
            if video_decoding_disabled && let Some(previous) = &info {
                updated.video = previous.video.clone();
                updated.video_cdn = previous.video_cdn.clone();
            }
            info = Some(Arc::new(updated));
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
                    && !playback.pause.is_paused()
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
                    let ok = playback.subtitle.file.is_some() && playback.subtitle.error.is_none();
                    current.subtitle_text = ok
                        .then(|| mpv.get_property::<String>("sub-text").ok())
                        .flatten()
                        .filter(|text| !text.trim().is_empty());
                    current.secondary_subtitle_text = (ok && playback.subtitle.secondary.is_some())
                        .then(|| mpv.get_property::<String>("secondary-sub-text").ok())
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
            (status != current || visibility_changed && video_visible).then(|| {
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

fn has_audio_track(mpv: &Mpv) -> bool {
    mpv.get_property::<i64>("aid").is_ok_and(|track| track >= 1)
}

fn set_video_track(
    mpv: &Mpv,
    enabled: bool,
    pause: &PlaybackPause,
    status: &Status,
    stream: &StreamState,
) -> libmpv2::Result<()> {
    let paused_position = if pause.is_paused() && stream.ready() && !stream.awaiting_seek() {
        if status.phase == Phase::Paused {
            playback_position(mpv).or(status.confirmed_position)
        } else {
            status.confirmed_position
        }
    } else {
        None
    };
    mpv.set_property("vid", if enabled { "auto" } else { "no" })?;
    if let Some(position) = paused_position {
        mpv.command("seek", &[&position.as_secs_f64().to_string(), "absolute+exact"])?;
    }
    Ok(())
}

fn external_audio_selected(mpv: &Mpv) -> bool {
    read_flag(mpv, "current-tracks/audio/external").unwrap_or(false)
}
