mod config;
mod renderer;
mod software;

use std::{
    cell::Cell,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, mpsc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use gpui_kit::RenderImage;
use libmpv2::{Error as MpvError, Mpv, events::Event, mpv_end_file_reason, mpv_error};

use giligili::{
    bilibili::{USER_AGENT, streams::{Media, MediaCandidate}},
    history::VideoOptions,
    offline::{LocalMedia, LocalTracks},
};
pub use config::{Buffer, OutputOptions, VideoSync, Volume};
use renderer::Renderer;
pub use renderer::{HardwareDecode, SuperResolution};

const FRAME_INTERVAL: Duration = Duration::from_millis(8);
const STATUS_INTERVAL: Duration = Duration::from_millis(100);
const START_TIMEOUT: Duration = Duration::from_secs(12);
pub(crate) const SEEK_SECONDS: i32 = 10;
static STOPPING_PLAYERS: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());

pub enum Command {
    TogglePause,
    SetPaused(bool),
    SetSpeed(f64),
    SetVolume(u16),
    SetSegmentMute(bool),
    SetSuperResolution(SuperResolution),
    Resize([u32; 2]),
    Rotate(u16),
    SetSubtitle {
        file: Option<SubtitleFile>,
        revision: u64,
    },
    SeekTo { position: f64, revision: u64 },
    Replay { revision: u64 },
}

pub enum Source {
    Online(Media),
    Local(LocalMedia),
    File(PathBuf),
}

#[derive(Clone)]
pub enum SubtitleFile {
    Local(PathBuf),
    Vtt(Arc<tempfile::TempPath>),
}

impl SubtitleFile {
    pub fn vtt(text: &str) -> io::Result<Self> {
        let mut file = tempfile::Builder::new().suffix(".vtt").tempfile()?;
        file.write_all(text.as_bytes())?;
        Ok(Self::Vtt(Arc::new(file.into_temp_path())))
    }

    fn path(&self) -> &Path {
        match self {
            Self::Local(path) => path,
            Self::Vtt(path) => path.as_ref().as_ref(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Video,
    Audio,
    Live { audio_only: bool },
}

#[derive(Clone, Copy, Default)]
pub struct Start {
    pub position: Option<Duration>,
    pub paused: bool,
}

pub struct Options {
    pub start: Start,
    pub mode: Mode,
    pub video: VideoOptions,
    pub output: OutputOptions,
}

#[derive(Clone, Default, PartialEq)]
pub enum Phase {
    #[default]
    Loading,
    Playing,
    Paused,
    Buffering,
    Ended,
    Failed(String),
}

#[derive(Clone, Default, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub position: f64,
    pub duration: f64,
    pub seekable: bool,
    pub seek_revision: u64,
    pub confirmed_position: Option<Duration>,
    pub display_size: Option<[u32; 2]>,
    pub info: Option<Arc<PlaybackInfo>>,
    pub subtitle_revision: u64,
    pub subtitle_text: Option<String>,
    pub subtitle_error: Option<String>,
    pub speed: f64,
    pub volume: Option<u16>,
    pub super_resolution: SuperResolution,
    pub supports_super_resolution: bool,
}

#[derive(PartialEq)]
pub struct PlaybackInfo {
    pub resolution: Option<[u32; 2]>,
    pub tracks: Vec<String>,
    pub hwdec: String,
    pub sync: Option<String>,
    pub buffer: Option<Buffer>,
    pub video_cdn: Option<String>,
    pub audio_cdn: Option<String>,
}

#[derive(Default)]
pub struct Update {
    pub status: Option<Status>,
    pub frame: Option<Arc<RenderImage>>,
}

pub struct Player {
    commands: mpsc::Sender<Command>,
    audio: AudioGate,
    viewport: Cell<[u32; 2]>,
    worker: Option<thread::JoinHandle<()>>,
}

#[derive(Clone, Default)]
pub(crate) struct AudioGate(Arc<AtomicBool>);

impl AudioGate {
    pub(crate) fn set_muted(&self, muted: bool) {
        self.0.store(muted, Ordering::Relaxed);
    }

    fn muted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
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

pub struct Updates {
    changed: async_channel::Receiver<()>,
    latest: Arc<Mutex<Update>>,
}

struct Reporter {
    changed: async_channel::Sender<()>,
    latest: Arc<Mutex<Update>>,
}

struct PendingSeek {
    position: f64,
    revision: u64,
    started: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamLoad {
    Opening,
    Loaded,
    Ready,
    Unavailable,
}

impl StreamLoad {
    fn loaded(self) -> bool {
        matches!(self, Self::Loaded | Self::Ready)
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

impl Player {
    pub fn start(
        media: Source,
        title: String,
        options: Options,
    ) -> io::Result<(Self, Updates)> {
        let (commands, receiver) = mpsc::channel();
        let (sender, changed) = async_channel::bounded(1);
        let latest = Arc::new(Mutex::new(Update::default()));
        let reporter = Reporter {
            changed: sender,
            latest: latest.clone(),
        };
        let audio = AudioGate::default();
        let background_audio = audio.clone();
        let worker = thread::Builder::new()
            .name("giligili-player".into())
            .spawn(move || {
                if let Err(message) = run(media, &title, options, &receiver, &reporter, background_audio) {
                    reporter.publish(
                        Some(Status {
                            phase: Phase::Failed(message),
                            ..Status::default()
                        }),
                        None,
                    );
                }
            })?;
        Ok((Self { commands, audio, viewport: Cell::default(), worker: Some(worker) }, Updates { changed, latest }))
    }

    pub(crate) fn audio_gate(&self) -> AudioGate {
        self.audio.clone()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn resize(&self, width: f32, height: f32, scale: f32) {
        let size = [width, height].map(|side| (side * scale).ceil().max(1.) as u32);
        if self.viewport.replace(size) != size {
            self.send(Command::Resize(size));
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let mut stopping = STOPPING_PLAYERS.lock().unwrap();
        stopping.retain(|worker| !worker.is_finished());
        if let Some(worker) = self.worker.take().filter(|worker| !worker.is_finished()) {
            stopping.push(worker);
        }
    }
}

pub fn wait_for_stopped_players() {
    let stopping = std::mem::take(&mut *STOPPING_PLAYERS.lock().unwrap());
    for worker in stopping {
        let _ = worker.join();
    }
}

impl Updates {
    pub async fn next(&self) -> Option<Update> {
        self.changed.recv().await.ok()?;
        Some(std::mem::take(&mut *self.latest.lock().unwrap()))
    }
}

impl Reporter {
    fn publish(&self, status: Option<Status>, frame: Option<Arc<RenderImage>>) {
        if status.is_none() && frame.is_none() {
            return;
        }
        {
            let mut latest = self.latest.lock().unwrap();
            if status.is_some() {
                latest.status = status;
            }
            if frame.is_some() {
                latest.frame = frame;
            }
        }
        let _ = self.changed.try_send(());
    }
}

fn run(
    media: Source,
    title: &str,
    options: Options,
    commands: &mpsc::Receiver<Command>,
    reporter: &Reporter,
    background_audio: AudioGate,
) -> Result<(), String> {
    let Options { start, mode, video, output } = options;
    let audio_only = matches!(mode, Mode::Audio | Mode::Live { audio_only: true });
    let live = matches!(mode, Mode::Live { .. });
    let (candidates, referer, gain) = match media {
        Source::Online(media) => (media.candidates, Some(media.referer), 0.),
        Source::Local(media) => {
            let gain = media.volume.as_ref().map_or(0., |volume| {
                (volume.target_i - volume.measured_i).min(volume.target_tp - volume.measured_tp).clamp(-96., 12.)
            });
            let (url, audio) = match media.tracks {
                LocalTracks::Video { parts, audio } => {
                    let audio = audio.as_deref().map(local_path).transpose()?.map(str::to_owned);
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
    let mpv = Mpv::with_initializer(|init| {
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
        init.set_property("user-agent", USER_AGENT)?;
        init.set_option("volume-max", f64::from(output.volume.limit))?;
        init.set_property("volume", f64::from(output.volume.level))?;
        init.set_property("video-sync", output.sync.option())?;
        let size = format!("{}MiB", output.buffer.mib);
        init.set_option("demuxer-max-bytes", size.as_str())?;
        init.set_option("demuxer-max-back-bytes", if live { "0" } else { size.as_str() })?;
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
    let mut renderer = (!audio_only)
        .then(|| Renderer::new(&mpv, output.hardware, output.super_resolution))
        .transpose()
        .map_err(|error| format!("无法初始化视频画面（{error}）。"))?;

    let mut last_error = "没有可用的播放地址。".to_string();
    let mut subtitle = SubtitlePlayback::default();
    let mut mute = PlayerMute { background: background_audio, segment: false, applied: false };
    let mut viewport = [0, 0];
    let mut candidates = candidates.into_iter().peekable();
    while let Some(candidate) = candidates.next() {
        if reporter.changed.is_closed() {
            return Ok(());
        }
        let mut load = StreamLoad::Opening;
        match play_url(
            &mpv, &mut renderer, commands, reporter, &candidate, &mut subtitle,
            start.position, &mut viewport, &mut load, &mut mute,
        ) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = error;
                match load {
                    StreamLoad::Ready => break,
                    StreamLoad::Unavailable => {
                        while candidates.next_if(|next| next.url == candidate.url).is_some() {}
                    }
                    StreamLoad::Opening | StreamLoad::Loaded => {}
                }
            }
        }
    }
    Err(last_error)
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

fn play_url(
    mpv: &Mpv,
    renderer: &mut Option<Renderer<'_>>,
    commands: &mpsc::Receiver<Command>,
    reporter: &Reporter,
    candidate: &MediaCandidate,
    subtitle: &mut SubtitlePlayback,
    start: Option<Duration>,
    viewport: &mut [u32; 2],
    load: &mut StreamLoad,
    mute: &mut PlayerMute,
) -> Result<(), String> {
    let stream_error = |error| format!("无法播放媒体流（{error}）。");
    let mut file_options = Vec::new();
    if let Some(audio) = &candidate.audio {
        file_options.push(format!("audio-files-append=%{}%{audio}", audio.len()));
    }
    if let Some(start) = start {
        file_options.push(format!("start={}", start.as_secs_f64()));
    }
    let file_options = file_options.join(",");
    mute.update(mpv).map_err(stream_error)?;
    mpv.command("loadfile", &[&candidate.url, "replace", "-1", &file_options])
        .map_err(stream_error)?;
    let mut status = Status::default();
    let mut next_status = Instant::now();
    let deadline = next_status + START_TIMEOUT;
    let mut pending_frame = None;
    let mut playback_ready = false;
    let mut display_size = None;
    let mut rotation = 0;
    let mut info = None;
    let mut seek: Option<PendingSeek> = None;
    let mut seek_revision = 0;
    loop {
        match commands.recv_timeout(FRAME_INTERVAL) {
            Ok(command) => {
                match command {
                    Command::Resize(size) => {
                        *viewport = size;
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
                        if load.loaded() {
                            subtitle.apply(mpv);
                        }
                        continue;
                    }
                    _ => {}
                }
                seek = match command {
                    Command::SeekTo { position, revision } => Some(PendingSeek {
                        position,
                        revision,
                        started: false,
                    }),
                    Command::Replay { revision } => Some(PendingSeek {
                        position: 0.,
                        revision,
                        started: false,
                    }),
                    Command::TogglePause
                    | Command::SetPaused(_)
                    | Command::SetSpeed(_)
                    | Command::SetVolume(_)
                    | Command::SetSegmentMute(_)
                    | Command::SetSuperResolution(_)
                    | Command::Resize(_)
                    | Command::SetSubtitle { .. }
                    | Command::Rotate(_) => seek,
                };
                control(mpv, command, mute).map_err(stream_error)?;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = mpv.command("stop", &[]);
                return Ok(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        mute.update(mpv).map_err(stream_error)?;

        let mut seek_restarted = false;
        let mut reconfigured = false;
        while let Some(event) = mpv.wait_event(0.0) {
            let event = event.map_err(|error| {
                if *load == StreamLoad::Opening && matches!(error, MpvError::Raw(mpv_error::LoadingFailed)) {
                    *load = StreamLoad::Unavailable;
                }
                stream_error(error)
            })?;
            match event {
                Event::FileLoaded => {
                    if subtitle.file.is_some() {
                        subtitle.apply(mpv);
                    }
                    *load = StreamLoad::Loaded;
                    reconfigured = true;
                }
                Event::AudioReconfig | Event::VideoReconfig => reconfigured = true,
                Event::Seek => {
                    playback_ready = false;
                    if let Some(seek) = &mut seek {
                        seek.started = true;
                        seek_restarted = false;
                    }
                }
                Event::PlaybackRestart => {
                    playback_ready = true;
                    seek_restarted = seek.as_ref().is_some_and(|seek| seek.started);
                }
                Event::EndFile(reason) if reason == mpv_end_file_reason::Stop && !load.loaded() => {}
                Event::EndFile(_) | Event::Shutdown => {
                    return Err("视频流已中断，请重试。".into());
                }
                _ => {}
            }
        }

        let now = Instant::now();
        if load.loaded() && (reconfigured || now >= next_status) {
            display_size = dimensions(mpv, "dwidth", "dheight");
            rotation = mpv
                .get_property::<i64>("video-out-params/rotate")
                .unwrap_or_default();
            if reconfigured || info.is_none() {
                info = Some(Arc::new(playback_info(mpv, candidate, renderer.is_none())));
            }
        }
        let mut frame = if let Some(renderer) = renderer {
            renderer.frame(display_size, rotation, *viewport)
                .map_err(|error| format!("无法显示视频画面（{error}）。"))?
        } else {
            None
        };
        if *load == StreamLoad::Loaded {
            if frame.is_some() {
                pending_frame = frame.take();
            }
            if playback_ready && (pending_frame.is_some() || renderer.is_none()) {
                if (candidate.audio.is_some() || renderer.is_none())
                    && mpv.get_property::<i64>("aid").ok().is_none_or(|track| track < 1)
                {
                    return Err("无法加载音频轨道。".into());
                }
                *load = StreamLoad::Ready;
                frame = pending_frame.take();
            }
        }
        if *load != StreamLoad::Ready && now >= deadline {
            let _ = mpv.command("stop", &[]);
            return Err("等待媒体加载超时，请重试。".into());
        }
        let status_update = if *load == StreamLoad::Ready && (seek_restarted || now >= next_status) {
            next_status = now + STATUS_INTERVAL;
            let mut current = read_status(mpv);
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
            let ready = playback_ready && mpv.get_property::<bool>("seeking").ok() == Some(false);
            if let Some(pending) = &seek
                && ready
                && current.confirmed_position.is_some()
                && (seek_restarted || (current.position - pending.position).abs() < 0.15)
            {
                seek_revision = pending.revision;
                seek = None;
            }
            current.seek_revision = seek_revision;
            if !ready || seek.is_some() {
                current.confirmed_position = None;
            }
            (status != current).then(|| {
                status = current;
                status.clone()
            })
        } else {
            None
        };
        reporter.publish(status_update, frame.filter(|_| *load == StreamLoad::Ready));
    }
}

fn read_status(mpv: &Mpv) -> Status {
    let flag = |name| mpv.get_property::<bool>(name).unwrap_or_default();
    let seconds = |name| {
        mpv.get_property::<f64>(name)
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or_default()
    };
    let phase = if flag("eof-reached") {
        Phase::Ended
    } else if flag("pause") {
        Phase::Paused
    } else if flag("paused-for-cache") {
        Phase::Buffering
    } else {
        Phase::Playing
    };
    let duration = seconds("duration");
    let position = if phase == Phase::Ended && duration > 0. {
        Some(duration)
    } else {
        mpv.get_property::<f64>("time-pos")
            .ok()
            .filter(|value| value.is_finite() && *value >= 0.)
    };
    Status {
        phase,
        position: position.unwrap_or_default(),
        duration,
        seekable: flag("seekable"),
        seek_revision: 0,
        confirmed_position: position
            .map(|position| Duration::from_millis((position * 1000.) as u64)),
        speed: seconds("speed").max(0.01),
        volume: mpv.get_property::<f64>("volume").ok().map(|volume| volume.round() as u16),
        ..Status::default()
    }
}

fn dimensions(mpv: &Mpv, width: &str, height: &str) -> Option<[u32; 2]> {
    let dimension = |name| u32::try_from(mpv.get_property::<i64>(name).ok()?).ok();
    let width = dimension(width)?;
    let height = dimension(height)?;
    (width > 0 && height > 0).then_some([width, height])
}

fn playback_info(mpv: &Mpv, media: &MediaCandidate, audio_only: bool) -> PlaybackInfo {
    let host = |url: &str| {
        let url = url::Url::parse(url).ok()?;
        (url.scheme() == "https").then(|| url.host_str().map(str::to_owned)).flatten()
    };
    let count = mpv
        .get_property::<i64>("track-list/count")
        .unwrap_or_default()
        .clamp(0, 64);
    let tracks = (0..count)
        .filter_map(|index| {
            let track = |name| {
                mpv.get_property::<String>(&format!("track-list/{index}/{name}"))
                    .ok()
                    .filter(|value| !value.is_empty())
            };
            let kind = match track("type")?.as_str() {
                "audio" => "音频",
                "video" => "视频",
                _ => return None,
            };
            let external = mpv
                .get_property::<bool>(&format!("track-list/{index}/external"))
                .unwrap_or_default();
            let fields = ["codec", "lang", "title"]
                .into_iter()
                .filter(|field| !external || *field != "title")
                .filter_map(track)
                .filter(|field| !field.contains("://"));
            let selected = mpv
                .get_property::<bool>(&format!("track-list/{index}/selected"))
                .unwrap_or_default();
            let name = fields.collect::<Vec<_>>().join(" · ");
            Some(format!(
                "{kind} #{}{}{}",
                index + 1,
                if selected { "（当前）" } else { "" },
                if name.is_empty() {
                    name
                } else {
                    format!(" · {name}")
                },
            ))
        })
        .collect();
    PlaybackInfo {
        resolution: dimensions(mpv, "video-params/w", "video-params/h"),
        tracks,
        hwdec: mpv
            .get_property::<String>("hwdec-current")
            .map(|mode| {
                if mode == "no" {
                    "软件解码".into()
                } else {
                    mode
                }
            })
            .unwrap_or_else(|_| "未报告".into()),
        sync: mpv.get_property("options/video-sync").ok(),
        buffer: mpv
            .get_property::<i64>("options/demuxer-max-bytes")
            .ok()
            .zip(mpv.get_property::<f64>("options/cache-secs").ok())
            .map(|(bytes, seconds)| Buffer {
                mib: (bytes / (1024 * 1024)) as u16,
                seconds: seconds as u16,
            }),
        video_cdn: (!audio_only).then(|| host(&media.url)).flatten(),
        audio_cdn: media.audio.as_deref().or_else(|| audio_only.then_some(media.url.as_str())).and_then(host),
    }
}

fn control(mpv: &Mpv, command: Command, mute: &mut PlayerMute) -> libmpv2::Result<()> {
    match command {
        Command::TogglePause => mpv.command("cycle", &["pause"]),
        Command::SetPaused(paused) => mpv.set_property("pause", paused),
        Command::SetSpeed(speed) => mpv.set_property("speed", speed),
        Command::SetVolume(volume) => mpv.set_property("volume", f64::from(volume)),
        Command::SetSegmentMute(muted) => {
            mute.segment = muted;
            Ok(())
        }
        Command::SetSuperResolution(_) | Command::Resize(_) | Command::SetSubtitle { .. } => Ok(()),
        Command::Rotate(degrees) => mpv.set_property("video-rotate", i64::from(degrees)),
        Command::SeekTo { position, .. } => {
            mpv.command("seek", &[&position.to_string(), "absolute+exact"])
        }
        Command::Replay { .. } => {
            mpv.command("seek", &["0", "absolute+exact"])?;
            mpv.set_property("pause", false)
        }
    }
}
