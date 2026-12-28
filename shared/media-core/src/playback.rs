mod enhancement;
pub mod interpolation;
mod picture;
mod presentation;
mod startup;
pub mod stream;
#[cfg(feature = "session")]
pub mod session;
mod wheel;
pub use wheel::{ScrollAction, VOLUME_STEP, VolumeSteps};

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};

pub use enhancement::{
    fit_video, AnimeRestore, Enhancement, EnhancementPipeline, EnhancementPreset, EnhancementState,
    EnhancementTier, FrameBackend, HdrOutput, PerformanceMonitor, SuperResolution, VideoCapabilities,
};
pub use interpolation::Interpolation;
pub use picture::{ASPECT_RATIO, FITS, Picture, PictureFit};
pub use presentation::{DisplayTiming, FramePacer};
pub use startup::{StartupStage, StartupTrace};

use crate::playlist::EndBehavior;

pub const SEEK_SECONDS: i32 = 5;
pub const NORMAL_RATE: u16 = 100;
pub const DEFAULT_RATES: &[u16] = &[50, 75, NORMAL_RATE, 125, 150, 175, 200, 250, 300];
pub const AUDIO_DELAY_MIN_MS: i32 = -2000;
pub const AUDIO_DELAY_MAX_MS: i32 = 2000;
pub const AUDIO_DELAY_STEP_MS: i32 = 25;
pub const AUDIO_DELAY_COARSE_STEP_MS: i32 = 100;

pub fn clamp_audio_delay_ms(ms: i32) -> i32 {
    ms.clamp(AUDIO_DELAY_MIN_MS, AUDIO_DELAY_MAX_MS)
}

pub fn normalize_audio_delay_ms(ms: i32) -> i32 {
    let clamped = clamp_audio_delay_ms(ms);
    let half = AUDIO_DELAY_STEP_MS / 2;
    let snapped = if clamped >= 0 {
        ((clamped + half) / AUDIO_DELAY_STEP_MS) * AUDIO_DELAY_STEP_MS
    } else {
        ((clamped - half) / AUDIO_DELAY_STEP_MS) * AUDIO_DELAY_STEP_MS
    };
    clamp_audio_delay_ms(snapped)
}

pub fn format_audio_delay_ms(ms: i32) -> String {
    let ms = clamp_audio_delay_ms(ms);
    if ms > 0 {
        format!("+{ms} ms")
    } else {
        format!("{ms} ms")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Backward,
    Forward,
}

/// Select the next configured step even if the current rate was set
/// explicitly and falls between entries.
pub fn step_rate(rates: &[u16], current: u16, direction: Direction) -> Option<u16> {
    match direction {
        Direction::Backward => rates.iter().rev().find(|&&rate| rate < current),
        Direction::Forward => rates.iter().find(|&&rate| rate > current),
    }
    .copied()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubtitleDelay(i16);

impl SubtitleDelay {
    pub const STEP: Self = Self(100);
    const LIMIT_MS: i16 = 10_000;

    pub fn step(self, direction: Direction) -> Self {
        let next = match direction {
            Direction::Backward => self.0 - Self::STEP.0,
            Direction::Forward => self.0 + Self::STEP.0,
        };
        Self(next.clamp(-Self::LIMIT_MS, Self::LIMIT_MS))
    }

    pub fn seconds(self) -> f64 {
        f64::from(self.0) / 1000.
    }

    fn magnitude(self) -> Duration {
        Duration::from_millis(u64::from(self.0.unsigned_abs()))
    }

    pub fn playback_time(self, cue: Duration) -> Duration {
        if self.0 < 0 {
            cue.saturating_sub(self.magnitude())
        } else {
            cue.saturating_add(self.magnitude())
        }
    }

    pub fn subtitle_time(self, playback: Duration) -> Option<Duration> {
        if self.0 < 0 {
            playback.checked_add(self.magnitude())
        } else {
            playback.checked_sub(self.magnitude())
        }
    }
}

#[derive(Clone)]
pub enum SubtitleFile {
    Local(PathBuf),
    Vtt(Arc<dyn AsRef<Path> + Send + Sync>),
}

impl SubtitleFile {
    pub fn path(&self) -> &Path {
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

impl Mode {
    pub fn vod(audio_only: bool) -> Self {
        if audio_only { Self::Audio } else { Self::Video }
    }

    pub fn audio_only(self) -> bool {
        matches!(self, Self::Audio | Self::Live { audio_only: true })
    }
}

pub enum Command<C = std::convert::Infallible> {
    SetAudioOnly(bool),
    TogglePause,
    SetPaused(bool),
    Suspend,
    Resume {
        paused: bool,
    },
    SetSpeed(f64),
    SetVolume(u16),
    SetAudioDelay(i32),
    SetSegmentMute(bool),
    Video(VideoCommand),
    CaptureFrame(C),
    Rotate(u16),
    SetSubtitle {
        file: Option<SubtitleFile>,
        secondary: Option<SubtitleFile>,
        delay: SubtitleDelay,
        revision: u64,
    },
    SetSubtitleDelay(SubtitleDelay),
    SeekTo {
        position: f64,
        revision: u64,
    },
    Replay {
        revision: u64,
    },
}

pub enum VideoCommand {
    SetSuperResolution(SuperResolution),
    SetHdrOutput(HdrOutput),
    SetInterpolation(Interpolation),
    Resize([u32; 2]),
    SetDisplay(Option<DisplayTiming>),
    SetMirror(bool),
}

pub struct Options<T = ()> {
    pub window_id: u64,
    pub start: Start,
    pub mode: Mode,
    pub video: VideoOptions,
    pub output: OutputOptions,
    pub target: Option<T>,
    pub mode_switch: bool,
    pub startup_trace: Option<StartupTrace>,
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Start {
    pub position: Option<Duration>,
    pub paused: bool,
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

#[derive(Default)]
pub struct AutoFullscreen {
    pending: bool,
}

impl AutoFullscreen {
    pub fn new(enabled: bool) -> Self {
        Self { pending: enabled }
    }

    pub fn cancel(&mut self) {
        self.pending = false;
    }

    pub fn take_on_start(&mut self, phase: &Phase) -> bool {
        matches!(phase, Phase::Playing | Phase::Paused | Phase::Buffering)
            && std::mem::take(&mut self.pending)
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Status {
    #[cfg(feature = "memory-soak")]
    pub video_track_enabled: Option<bool>,
    pub phase: Phase,
    pub exhausted_routes: Option<stream::ExhaustedRoutes>,
    pub position: f64,
    pub duration: f64,
    pub seekable: bool,
    pub seek_revision: u64,
    pub confirmed_position: Option<Duration>,
    pub danmaku_clock: crate::danmaku::Clock,
    pub display_size: Option<[u32; 2]>,
    pub info: Option<Arc<PlaybackInfo>>,
    pub stats: PlaybackStats,
    pub subtitle_revision: u64,
    pub subtitle_text: Option<String>,
    pub secondary_subtitle_text: Option<String>,
    pub subtitle_error: Option<String>,
    pub speed: f64,
    pub volume: Option<u16>,
    pub super_resolution: Enhancement,
    pub interpolation: interpolation::Report,
    pub supports_super_resolution: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaybackInfo {
    pub video: Option<VideoStreamInfo>,
    pub audio: Option<AudioStreamInfo>,
    pub video_cdn: Option<CdnEndpoint>,
    pub audio_cdn: Option<CdnEndpoint>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CdnEndpoint {
    pub host: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoStreamInfo {
    pub resolution: Option<[u32; 2]>,
    pub codec: Option<String>,
    pub source_fps: Option<f64>,
    pub color: VideoColor,
    pub decoder: Option<String>,
    pub hardware_decoder: Option<HardwareDecoder>,
    pub hardware_decoder_mode: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HardwareDecoder {
    Software,
    Hardware(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoColor {
    pub primaries: Option<String>,
    pub transfer: Option<String>,
    pub matrix: Option<String>,
    pub pixel_format: Option<String>,
    pub bit_depth: Option<u8>,
    pub dynamic_range: Option<DynamicRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicRange {
    Sdr,
    Pq,
    Hlg,
    Hdr10,
    DolbyVision { profile: u8, level: Option<u8> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioStreamInfo {
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<String>,
    pub channel_count: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTimings {
    pub samples: usize,
    pub p50: Duration,
    pub p95: Duration,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaybackStats {
    pub render_fps: Option<f64>,
    pub render_call: Option<FrameTimings>,
    pub delivery_interval: Option<FrameTimings>,
    pub decoder_dropped_frames: Option<u64>,
    pub output_dropped_frames: Option<u64>,
    pub video_bitrate: Option<u64>,
    pub audio_bitrate: Option<u64>,
    pub av_offset_seconds: Option<f64>,
    pub buffer_seconds: Option<f64>,
    pub buffer_end_seconds: Option<f64>,
    pub buffer_bytes: Option<u64>,
    pub input_bytes_per_second: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Buffer {
    pub mib: u16,
    pub seconds: u16,
}

impl Buffer {
    pub const VOD: Self = Self { mib: 32, seconds: 16 };
    pub const LIVE: Self = Self { mib: 32, seconds: 5 };
    pub const MIB_RANGE: (u16, u16, u16) = (8, 512, 8);
    pub const SECONDS_RANGE: (u16, u16, u16) = (1, 300, 1);

    pub fn normalize(&mut self) {
        self.mib = self.mib.clamp(Self::MIB_RANGE.0, Self::MIB_RANGE.1);
        self.seconds = self.seconds.clamp(Self::SECONDS_RANGE.0, Self::SECONDS_RANGE.1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Volume {
    pub balance: bool,
    pub level: u16,
    pub limit: u16,
}

impl Default for Volume {
    fn default() -> Self {
        Self { balance: true, level: 100, limit: 100 }
    }
}

impl Volume {
    pub const LIMIT_RANGE: (u16, u16, u16) = (100, 300, 10);

    pub fn effective(mut self, muted: bool) -> Self {
        if muted {
            self.level = 0;
        }
        self
    }

    /// Fraction of this output's configured range. Desktop may allow gain
    /// above unity. Native mobile players use a 100% limit.
    pub fn fraction(self) -> f32 {
        f32::from(self.level) / f32::from(self.limit.max(1))
    }

    pub fn set_fraction(&mut self, fraction: f32) -> u16 {
        self.level = (fraction.clamp(0., 1.) * f32::from(self.limit)).round() as u16;
        self.level
    }

    pub fn normalize(&mut self) {
        self.limit = self.limit.clamp(Self::LIMIT_RANGE.0, Self::LIMIT_RANGE.1);
        self.level = self.level.min(self.limit);
    }
}

pub struct VolumeChange {
    pub level: Option<u16>,
    pub mute_changed: bool,
    pub committed: Option<u16>,
}

impl VolumeChange {
    pub fn between(previous: u16, level: u16) -> Self {
        Self {
            level: (previous != level).then_some(level),
            mute_changed: (previous == 0) != (level == 0),
            committed: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct OutputOptions {
    pub hardware: HardwareDecode,
    pub hardware_frames: HardwareFrames,
    pub render_precision: RenderPrecision,
    pub super_resolution: SuperResolution,
    pub hdr: HdrOutput,
    pub interpolation: Interpolation,
    pub buffer: Buffer,
    pub volume: Volume,
    pub audio_delay_ms: i32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "u16", into = "u16")]
pub struct HardwareFrames(u16);

impl HardwareFrames {
    pub const DEFAULT: u16 = 0;
    pub const RANGE: (u16, u16, u16) = (0, 16, 1);
}

impl Default for HardwareFrames {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl From<u16> for HardwareFrames {
    fn from(frames: u16) -> Self {
        Self(frames.clamp(Self::RANGE.0, Self::RANGE.1))
    }
}

impl From<HardwareFrames> for u16 {
    fn from(frames: HardwareFrames) -> Self {
        frames.0
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderPrecision {
    #[default]
    Auto,
    TenBit,
    EightBit,
}

impl RenderPrecision {
    pub const ALL: [Self; 3] = [Self::Auto, Self::TenBit, Self::EightBit];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::TenBit => "10 位",
            Self::EightBit => "8 位",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareDecode {
    Off,
    #[default]
    Auto,
    AutoCopy,
}

impl HardwareDecode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Auto, Self::AutoCopy];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Auto => "自动",
            Self::AutoCopy => "兼容模式",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStyle {
    #[default]
    Standard,
    Thin,
    Hidden,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldRate {
    Fixed(u16),
    Double,
}

impl HoldRate {
    pub fn resolve(self, selected: u16) -> u16 {
        match self {
            Self::Fixed(rate) => rate,
            Self::Double => selected.saturating_mul(2),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct VideoOptions {
    pub rate: u16,
    #[serde(skip)]
    pub fit: PictureFit,
    #[serde(skip)]
    pub rotation: u16,
    #[serde(skip)]
    pub mirrored: bool,
}

impl Default for VideoOptions {
    fn default() -> Self {
        Self {
            rate: NORMAL_RATE,
            fit: PictureFit::Auto,
            rotation: 0,
            mirrored: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PlayerOptions {
    pub video: VideoOptions,
    pub subtitles: SubtitleOptions,
    pub rates: Vec<u16>,
    pub hold_rate: HoldRate,
    pub end_behavior: Option<EndBehavior>,
    pub autoplay: bool,
    pub enter_fullscreen: bool,
    pub exit_fullscreen: bool,
    pub show_interactions: bool,
    pub show_screenshot: bool,
    pub progress_style: ProgressStyle,
    pub pause_hidden: bool,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        Self {
            video: VideoOptions::default(),
            subtitles: SubtitleOptions::default(),
            rates: DEFAULT_RATES.to_vec(),
            hold_rate: HoldRate::Fixed(200),
            end_behavior: None,
            autoplay: true,
            enter_fullscreen: false,
            exit_fullscreen: true,
            show_interactions: true,
            show_screenshot: true,
            progress_style: ProgressStyle::Standard,
            pause_hidden: false,
        }
    }
}

pub fn normalize_rates(rates: &mut Vec<u16>) {
    rates.retain(|rate| (25..=400).contains(rate));
    rates.push(NORMAL_RATE);
    rates.sort_unstable();
    rates.dedup();
}

pub fn parse_rate(value: &str) -> Result<u16, &'static str> {
    value
        .trim()
        .trim_end_matches(['x', 'X', '×'])
        .parse::<f64>()
        .ok()
        .filter(|v| (0.25..=4.).contains(v))
        .map(|v| (v * 100.).round() as u16)
        .ok_or("请输入 0.25 到 4 之间的倍速")
}

pub fn parse_rates(value: &str) -> Result<Vec<u16>, &'static str> {
    if value.trim().is_empty() {
        return Ok(DEFAULT_RATES.to_vec());
    }
    let mut rates = Vec::new();
    for token in value
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、'))
        .filter(|v| !v.is_empty())
    {
        rates.push(parse_rate(token)?);
    }
    normalize_rates(&mut rates);
    if rates.len() < 2 {
        return Err("请至少保留一个 1× 以外的倍速");
    }
    Ok(rates)
}

impl PlayerOptions {
    pub fn normalize(&mut self) {
        self.subtitles.normalize();
        normalize_rates(&mut self.rates);
        if !self.rates.contains(&self.video.rate) {
            self.video.rate = NORMAL_RATE;
        }
        if let HoldRate::Fixed(rate) = self.hold_rate
            && !self.rates.contains(&rate)
        {
            self.hold_rate = HoldRate::Fixed(self.video.rate);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitlePolicy {
    #[default]
    Off,
    PreferManual,
    SkipAutomatic,
    WhenMuted,
}

impl SubtitlePolicy {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Off, "默认关闭"),
        (Self::PreferManual, "优先非 AI"),
        (Self::SkipAutomatic, "跳过 AI"),
        (Self::WhenMuted, "仅静音 AI"),
    ];

    pub fn select(self, automatic: impl IntoIterator<Item = bool>, muted: bool) -> Option<usize> {
        if self == Self::Off {
            return None;
        }
        let mut tracks = automatic.into_iter();
        let first = tracks.next()?;
        if !first {
            return Some(0);
        }
        tracks
            .position(|automatic| !automatic)
            .map(|index| index + 1)
            .or_else(|| (self == Self::PreferManual || self == Self::WhenMuted && muted).then_some(0))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SubtitleOptions {
    pub policy: SubtitlePolicy,
    pub window_size: u16,
    pub fullscreen_size: u16,
    pub weight: u16,
    pub outline: u16,
    pub opacity: u16,
    pub side_margin: u16,
    pub bottom_margin: u16,
    pub draggable: bool,
}

impl Default for SubtitleOptions {
    fn default() -> Self {
        Self {
            policy: SubtitlePolicy::Off,
            window_size: 20,
            fullscreen_size: 32,
            weight: 600,
            outline: 1,
            opacity: 35,
            side_margin: 30,
            bottom_margin: 24,
            draggable: false,
        }
    }
}

impl SubtitleOptions {
    pub const MAX_MARGIN: u16 = 200;
    pub const WINDOW_SIZE_RANGE: (u16, u16) = (10, 64);
    pub const FULLSCREEN_SIZE_RANGE: (u16, u16) = (10, 96);
    pub const WEIGHT_RANGE: (u16, u16) = (100, 900);
    pub const MAX_OUTLINE: u16 = 4;
    pub const MAX_OPACITY: u16 = 100;

    fn normalize(&mut self) {
        self.window_size = self
            .window_size
            .clamp(Self::WINDOW_SIZE_RANGE.0, Self::WINDOW_SIZE_RANGE.1);
        self.fullscreen_size = self
            .fullscreen_size
            .clamp(Self::FULLSCREEN_SIZE_RANGE.0, Self::FULLSCREEN_SIZE_RANGE.1);
        self.weight = self.weight.clamp(Self::WEIGHT_RANGE.0, Self::WEIGHT_RANGE.1);
        self.outline = self.outline.min(Self::MAX_OUTLINE);
        self.opacity = self.opacity.min(Self::MAX_OPACITY);
        self.side_margin = self.side_margin.min(Self::MAX_MARGIN);
        self.bottom_margin = self.bottom_margin.min(Self::MAX_MARGIN);
    }
}

#[cfg(test)]
mod volume_tests {
    use super::{Volume, VolumeChange};

    #[test]
    fn slider_range_and_mute_are_independent() {
        for limit in [100, 150, 300] {
            let mut volume = Volume { limit, ..Volume::default() };
            for level in 0..=limit {
                volume.level = level;
                assert_eq!(volume.set_fraction(volume.fraction()), level);
                assert_eq!(volume.effective(true).level, 0);
                assert_eq!(volume.effective(false).level, level);
            }
            assert_eq!(volume.set_fraction(1.01), limit);
            assert_eq!(volume.set_fraction(-0.02), 0);
        }
        assert!(VolumeChange::between(1, 0).mute_changed);
        assert!(!VolumeChange::between(1, 3).mute_changed);
        assert_eq!(VolumeChange::between(50, 50).level, None);
    }
}

#[cfg(test)]
mod fullscreen_tests {
    use super::{AutoFullscreen, Phase};

    #[test]
    fn fullscreen_waits_for_playback_and_never_reopens_on_the_next_status() {
        for phase in [Phase::Playing, Phase::Paused, Phase::Buffering] {
            let mut fullscreen = AutoFullscreen::new(true);
            assert!(!fullscreen.take_on_start(&Phase::Loading));
            assert!(fullscreen.take_on_start(&phase));
            assert!(!fullscreen.take_on_start(&Phase::Playing));
        }
    }

    #[test]
    fn disabled_or_cancelled_fullscreen_leaves_the_page_layout_in_place() {
        let mut fullscreen = AutoFullscreen::new(false);
        assert!(!fullscreen.take_on_start(&Phase::Playing));
        let mut fullscreen = AutoFullscreen::new(true);
        fullscreen.cancel();
        assert!(!fullscreen.take_on_start(&Phase::Playing));
    }
}

#[cfg(test)]
mod rate_tests {
    use super::{DEFAULT_RATES, Direction::*, parse_rates, step_rate};

    #[test]
    fn steps_through_configured_rates_without_wrapping() {
        assert_eq!(step_rate(DEFAULT_RATES, 100, Forward), Some(125));
        assert_eq!(step_rate(DEFAULT_RATES, 50, Backward), None);
        assert_eq!(step_rate(&[90, 110, 150], 100, Backward), Some(90));
        assert_eq!(step_rate(&[90, 110, 150], 100, Forward), Some(110));
        assert_eq!(step_rate(&[100], 100, Forward), None);
    }

    #[test]
    fn parses_rates_and_rejects_invalid_or_single_speed_lists() {
        assert_eq!(parse_rates("  "), Ok(DEFAULT_RATES.to_vec()));
        assert_eq!(parse_rates("4×， 1.35、0.25,1.35x"), Ok(vec![25, 100, 135, 400]));
        for invalid in ["4.01", "0.24", "NaN", "1.0", "1.5,broken"] {
            assert!(parse_rates(invalid).is_err());
        }
    }
}

#[cfg(test)]
mod audio_delay_tests {
    use super::{
        AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS, AUDIO_DELAY_STEP_MS, clamp_audio_delay_ms,
        format_audio_delay_ms, normalize_audio_delay_ms,
    };

    #[test]
    fn clamps_normalizes_and_formats_audio_delay() {
        assert_eq!(clamp_audio_delay_ms(0), 0);
        assert_eq!(clamp_audio_delay_ms(-2500), AUDIO_DELAY_MIN_MS);
        assert_eq!(clamp_audio_delay_ms(9999), AUDIO_DELAY_MAX_MS);
        assert_eq!(clamp_audio_delay_ms(i32::MIN), AUDIO_DELAY_MIN_MS);
        assert_eq!(clamp_audio_delay_ms(i32::MAX), AUDIO_DELAY_MAX_MS);

        assert_eq!(normalize_audio_delay_ms(0), 0);
        assert_eq!(normalize_audio_delay_ms(12), 0);
        assert_eq!(normalize_audio_delay_ms(13), AUDIO_DELAY_STEP_MS);
        assert_eq!(normalize_audio_delay_ms(-12), 0);
        assert_eq!(normalize_audio_delay_ms(-13), -AUDIO_DELAY_STEP_MS);
        assert_eq!(normalize_audio_delay_ms(-163), -175);
        assert_eq!(normalize_audio_delay_ms(163), 175);
        assert_eq!(normalize_audio_delay_ms(5000), AUDIO_DELAY_MAX_MS);
        assert_eq!(normalize_audio_delay_ms(-5000), AUDIO_DELAY_MIN_MS);

        assert_eq!(format_audio_delay_ms(0), "0 ms");
        assert_eq!(format_audio_delay_ms(-150), "-150 ms");
        assert_eq!(format_audio_delay_ms(200), "+200 ms");
        assert_eq!(format_audio_delay_ms(3000), "+2000 ms");
        assert_eq!(format_audio_delay_ms(-3000), "-2000 ms");
    }
}
