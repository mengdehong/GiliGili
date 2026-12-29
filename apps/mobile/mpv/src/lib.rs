#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

#[cfg(any(target_os = "ios", target_os = "tvos"))]
mod apple;
#[cfg(any(target_os = "ios", target_os = "tvos"))]
use apple as platform;
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
mod android;
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
use android as platform;

use std::{
    collections::HashMap,
    convert::Infallible,
    future::Future,
    path::PathBuf,
    pin::pin,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    task::{Context, Poll, Waker},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use libmpv2::{Error as MpvError, Mpv, MpvInitializer, events::Event, mpv_error};
use media_core::{
    playback::{
        AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS, Buffer, Command, DynamicRange, Enhancement,
        EnhancementPipeline, EnhancementState, HardwareDecode, HardwareDecoder, HdrOutput,
        MobileDecodePath, MobileEnhancementProfile, MobilePerformanceGuard, MobilePlatform,
        MobileVideoContext, Mode, Options, OutputOptions, OverloadSeverity, Phase, Start, Status,
        SuperResolution, VideoCommand, VideoOptions, Volume, clamp_audio_delay_ms,
        session::Updates,
    },
    source::{AudioCandidates, LocalMedia, LocalTracks, Media, MediaCandidate, Source},
};
use media_mpv::{
    Changes, Job, Render, Session, VideoOutput,
    diagnostics::{self, Measurements},
    shaders,
};
use serde::{Deserialize, Deserializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DecodeMode {
    #[default]
    Auto,
    #[serde(alias = "auto_copy")]
    Compatible,
    #[serde(alias = "off")]
    Software,
}

impl From<DecodeMode> for HardwareDecode {
    fn from(mode: DecodeMode) -> Self {
        match mode {
            DecodeMode::Auto => Self::Auto,
            DecodeMode::Compatible => Self::AutoCopy,
            DecodeMode::Software => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ShaderPreset {
    #[default]
    Off,
    #[serde(alias = "anime4kS")]
    Anime4kS,
    #[serde(alias = "anime4kM")]
    Anime4kM,
    Fsrcnnx,
    #[serde(
        rename = "art_cnn_c4f16",
        alias = "artCnnC4F16",
        alias = "art_cnn_c4_f16"
    )]
    ArtCnnC4F16,
    Fsr,
}

impl From<ShaderPreset> for SuperResolution {
    fn from(preset: ShaderPreset) -> Self {
        match preset {
            ShaderPreset::Off => Self::Off,
            ShaderPreset::Anime4kS => Self::Anime4kS,
            ShaderPreset::Anime4kM => Self::Anime4kM,
            ShaderPreset::Fsrcnnx => Self::Fsrcnnx,
            ShaderPreset::ArtCnnC4F16 => Self::ArtCnnC4F16,
            ShaderPreset::Fsr => Self::Fsr,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum HdrMode {
    #[default]
    Off,
    Auto,
    Expand,
}

impl HdrMode {
    fn enabled(self) -> bool {
        self != Self::Off
    }
}

impl From<HdrMode> for HdrOutput {
    fn from(mode: HdrMode) -> Self {
        match mode {
            HdrMode::Off => Self::Off,
            HdrMode::Auto => Self::Auto,
            HdrMode::Expand => Self::Expand,
        }
    }
}

impl<'de> Deserialize<'de> for HdrMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(false) => Ok(Self::Off),
            Raw::Bool(true) => Ok(Self::Auto),
            Raw::Text(value) => match value.to_ascii_lowercase().as_str() {
                "off" | "false" | "no" => Ok(Self::Off),
                "auto" | "on" | "true" | "yes" => Ok(Self::Auto),
                "expand" => Ok(Self::Expand),
                _ => Ok(Self::Off),
            },
        }
    }
}

fn set_optional(init: &MpvInitializer, name: &str, value: &str) -> libmpv2::Result<()> {
    match init.set_option(name, value) {
        Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    primary: String,
    audio: Option<String>,
    #[serde(default)]
    segments: Vec<(PathBuf, u64)>,
    root: Option<PathBuf>,
    audio_only: bool,
    live: bool,
    agent: String,
    referer: String,
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    ca: Option<String>,
    position: u64,
    paused: bool,
    rate: u16,
    volume: u16,
    #[serde(default)]
    volume_gain_db: f64,
    #[serde(default)]
    audio_delay_ms: i32,
    buffer: Option<Buffer>,
    #[serde(default, alias = "hardwareDecode")]
    hardware: DecodeMode,
    #[serde(default)]
    super_resolution: ShaderPreset,
    #[serde(default)]
    hdr: HdrMode,
    #[serde(default)]
    hdr_content: bool,
    #[serde(default)]
    source_height: Option<u32>,
    #[serde(default)]
    source_fps: Option<f64>,
    #[serde(default)]
    shader_dir: Option<PathBuf>,
    #[serde(default)]
    surface_size: Option<[u32; 2]>,
}

impl Request {
    fn output(&self) -> (OutputOptions, f64) {
        let mut buffer = self
            .buffer
            .unwrap_or(if self.live { Buffer::LIVE } else { Buffer::VOD });
        buffer.normalize();
        let gain = if self.live || !self.volume_gain_db.is_finite() {
            0.
        } else {
            self.volume_gain_db.clamp(-96., 12.)
        };
        let output = OutputOptions {
            hardware: self.hardware.into(),
            hardware_frames: Default::default(),
            render_precision: Default::default(),
            super_resolution: if self.audio_only {
                SuperResolution::Off
            } else {
                self.super_resolution.into()
            },
            hdr: if self.audio_only {
                HdrOutput::Off
            } else {
                self.hdr.into()
            },
            interpolation: Default::default(),
            buffer,
            volume: Volume {
                level: self.volume,
                ..Volume::default()
            },
            audio_delay_ms: clamp_audio_delay_ms(self.audio_delay_ms),
        };
        (output, gain)
    }

    fn source(self) -> Result<Source, String> {
        if let Some(root) = self.root {
            let file = |path: PathBuf| {
                let relative = path.strip_prefix(&root).map_err(|_| "local path")?;
                let mut checked = root.clone();
                if !checked.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                    return Err("local root".to_owned());
                }
                for component in relative.components() {
                    let std::path::Component::Normal(name) = component else {
                        return Err("local path".to_owned());
                    };
                    checked.push(name);
                    if !checked
                        .symlink_metadata()
                        .is_ok_and(|meta| !meta.is_symlink())
                    {
                        return Err("local file".to_owned());
                    }
                }
                if !checked.is_file() {
                    return Err("local file".to_owned());
                }
                Ok(checked)
            };
            let tracks = if self.audio_only {
                LocalTracks::Audio(file(self.primary.into())?)
            } else {
                let parts = if self.segments.is_empty() {
                    vec![(file(self.primary.into())?, 0)]
                } else {
                    self.segments
                        .into_iter()
                        .map(|(path, ms)| Ok((file(path)?, ms)))
                        .collect::<Result<_, String>>()?
                };
                LocalTracks::Video {
                    parts,
                    audio: self.audio.map(PathBuf::from).map(file).transpose()?,
                }
            };
            return Ok(Source::Local(LocalMedia {
                tracks,
                volume: None,
            }));
        }
        let audio = self.audio.map(|primary| {
            Arc::new(AudioCandidates {
                primary,
                backups: vec![],
            })
        });
        Ok(Source::Online(Media {
            audio_key: None,
            volume: None,
            candidates: vec![MediaCandidate {
                url: self.primary,
                audio,
            }],
            referer: self.referer,
        }))
    }
}

fn configure_shader_cache(
    init: &MpvInitializer,
    shader_dir: Option<&std::path::Path>,
) -> libmpv2::Result<()> {
    let Some(dir) = shader_dir else {
        return Ok(());
    };
    let cache = dir.join("cache");
    if std::fs::create_dir_all(&cache).is_ok()
        && let Some(path) = cache.to_str()
    {
        set_optional(init, "gpu-shader-cache", "yes")?;
        set_optional(init, "gpu-shader-cache-dir", path)?;
    }
    Ok(())
}

struct MobileEnhancement {
    requested: SuperResolution,
    platform: MobilePlatform,
    decode: MobileDecodePath,
    gpu_enabled: bool,
    shader_dir: PathBuf,
    logs: Option<Mpv>,
    context: MobileVideoContext,
    demotions: u8,
    state: EnhancementState,
    installed: Option<EnhancementPipeline>,
    guard: MobilePerformanceGuard,
    last_logged: Option<(EnhancementState, Option<EnhancementPipeline>, u8)>,
}

impl MobileEnhancement {
    fn new(
        mpv: &Mpv,
        requested: SuperResolution,
        platform: MobilePlatform,
        default_decode: MobileDecodePath,
        gpu_enabled: bool,
        shader_dir: Option<PathBuf>,
        output_size: Option<[u32; 2]>,
    ) -> Self {
        let logs = if gpu_enabled && requested != SuperResolution::Off {
            mpv.create_client(None).ok().and_then(|client| {
                let status = unsafe {
                    libmpv2_sys::mpv_request_log_messages(client.ctx.as_ptr(), c"warn".as_ptr())
                };
                (status >= 0).then_some(client)
            })
        } else {
            None
        };
        let state = if requested == SuperResolution::Off {
            EnhancementState::Off
        } else if gpu_enabled {
            EnhancementState::Pending
        } else {
            EnhancementState::Direct
        };
        Self {
            requested,
            platform,
            decode: default_decode,
            gpu_enabled,
            shader_dir: shader_dir.unwrap_or_else(|| std::env::temp_dir().join("giligili-shaders")),
            logs,
            context: MobileVideoContext {
                output: output_size.filter(|[w, h]| *w > 0 && *h > 0),
                ..MobileVideoContext::default()
            },
            demotions: 0,
            state,
            installed: None,
            guard: MobilePerformanceGuard::default(),
            last_logged: None,
        }
    }

    fn status(&self) -> Enhancement {
        Enhancement {
            requested: self.requested,
            selected: self.requested,
            state: self.state,
            pipeline: self.installed,
        }
    }

    fn set_output_size(&mut self, size: [u32; 2]) {
        if size[0] > 0 && size[1] > 0 {
            self.context.output = Some(size);
        }
    }

    fn interrupt(&mut self, now: Instant) {
        self.guard
            .arm_grace(now, MobilePerformanceGuard::DEFAULT_GRACE);
    }

    fn drain_shader_errors(&self) -> bool {
        let Some(logs) = &self.logs else {
            return false;
        };
        let mut failed = false;
        while let Some(event) = logs.wait_event(0.) {
            match event {
                Ok(Event::LogMessage {
                    prefix,
                    level,
                    text,
                    ..
                }) => {
                    if shaders::is_shader_error(prefix, text) {
                        platform::log_info(&format!(
                            "sr shader_error level={level} prefix={prefix}"
                        ));
                        failed = true;
                    }
                }
                Ok(Event::QueueOverflow) => {
                    platform::log_info("sr shader_error queue_overflow");
                    failed = true;
                }
                _ => {}
            }
        }
        failed
    }

    fn update_decode_from_hwdec(&mut self, hwdec: Option<&str>) {
        match hwdec {
            Some("no" | "") => self.decode = MobileDecodePath::Software,
            Some("mediacodec-copy" | "videotoolbox-copy") => {
                self.decode = MobileDecodePath::CopyBack;
            }
            Some("videotoolbox" | "mediacodec") => self.decode = MobileDecodePath::ZeroCopy,
            _ => {}
        }
    }

    fn refresh_output_from_mpv(&mut self, mpv: &Mpv) {
        if self.context.output.is_none()
            && let Some(size) = media_mpv::dimensions(mpv, "osd-width", "osd-height")
        {
            self.context.output = Some(size);
        }
    }

    fn oriented(size: [u32; 2], rotation: i64) -> [u32; 2] {
        if matches!(rotation.rem_euclid(360), 90 | 270) {
            [size[1], size[0]]
        } else {
            size
        }
    }

    fn refresh_from_mpv(
        &mut self,
        mpv: &Mpv,
        display_size: Option<[u32; 2]>,
        rotation: i64,
        speed: f64,
    ) {
        if self.requested == SuperResolution::Off {
            return;
        }
        let info = diagnostics::video_info(mpv);
        let source = media_mpv::dimensions(mpv, "video-out-params/w", "video-out-params/h")
            .or(info.resolution)
            .or(display_size)
            .map(|size| Self::oriented(size, rotation));
        if source.is_some() {
            self.context.source = source;
        }
        self.refresh_output_from_mpv(mpv);
        let speed = if speed.is_finite() && speed > 0. {
            speed
        } else {
            1.
        };
        self.context.effective_fps = info.source_fps.or(Some(30.)).map(|fps| fps * speed);
        self.context.range = info.color.dynamic_range;
        self.context.bit_depth = info.color.bit_depth;
        self.context.rgb = info.color.matrix.as_deref() == Some("rgb")
            || info.color.pixel_format.as_deref().is_some_and(|fmt| {
                fmt.starts_with("rgb")
                    || fmt.starts_with("bgr")
                    || fmt.starts_with("rgba")
                    || fmt.starts_with("bgra")
            });
        match info.hardware_decoder.as_ref() {
            Some(HardwareDecoder::Software) => self.decode = MobileDecodePath::Software,
            Some(HardwareDecoder::Hardware(name)) => {
                self.update_decode_from_hwdec(Some(name.as_str()));
            }
            None => {}
        }
    }

    fn refresh_from_status(&mut self, mpv: &Mpv, status: &Status) {
        if self.requested == SuperResolution::Off {
            return;
        }
        self.refresh_output_from_mpv(mpv);
        let speed = if status.speed.is_finite() && status.speed > 0. {
            status.speed
        } else {
            1.
        };
        if let Some(video) = status.info.as_ref().and_then(|info| info.video.as_ref()) {
            if let Some(size) = status.display_size.or(video.resolution) {
                self.context.source = Some(size);
            }
            self.context.effective_fps = video.source_fps.or(Some(30.)).map(|fps| fps * speed);
            self.context.range = video.color.dynamic_range;
            self.context.bit_depth = video.color.bit_depth;
            self.context.rgb = video.color.matrix.as_deref() == Some("rgb")
                || video.color.pixel_format.as_deref().is_some_and(|fmt| {
                    fmt.starts_with("rgb")
                        || fmt.starts_with("bgr")
                        || fmt.starts_with("rgba")
                        || fmt.starts_with("bgra")
                });
            match video.hardware_decoder.as_ref() {
                Some(HardwareDecoder::Software) => self.decode = MobileDecodePath::Software,
                Some(HardwareDecoder::Hardware(name)) => {
                    self.update_decode_from_hwdec(Some(name.as_str()));
                }
                None => {}
            }
        }
    }

    fn profile(&self) -> MobileEnhancementProfile {
        MobileEnhancementProfile {
            platform: self.platform,
            decode: self.decode,
        }
    }

    fn log_state(&mut self, reason: &str) {
        let key = (self.state, self.installed, self.demotions);
        if self.last_logged == Some(key) {
            return;
        }
        self.last_logged = Some(key);
        let src = self
            .context
            .source
            .map_or_else(|| "none".to_owned(), |[w, h]| format!("{w}x{h}"));
        let out = self
            .context
            .output
            .map_or_else(|| "none".to_owned(), |[w, h]| format!("{w}x{h}"));
        let fps = self
            .context
            .effective_fps
            .map_or_else(|| "none".to_owned(), |v| format!("{v:.1}"));
        let pipeline = self.installed.map_or("none", EnhancementPipeline::label);
        platform::log_info(&format!(
            "sr reason={reason} state={:?} pipeline={pipeline} src={src} out={out} fps={fps} decode={:?} demotions={}",
            self.state, self.decode, self.demotions
        ));
    }

    fn apply_pipeline(
        &mut self,
        mpv: &Mpv,
        target: Option<EnhancementPipeline>,
        now: Instant,
    ) -> Result<(), String> {
        if target == self.installed {
            return Ok(());
        }
        match target {
            None => {
                shaders::apply_glsl_shaders(mpv, &[])?;
                self.installed = None;
                self.guard.reset();
                Ok(())
            }
            Some(pipeline) => {
                let _ = self.drain_shader_errors();
                let staged = if self.platform == MobilePlatform::AndroidGles {
                    shaders::stage_pipeline_gles(&self.shader_dir, pipeline)?
                } else {
                    shaders::stage_pipeline(&self.shader_dir, pipeline, false)?
                };
                let cpaths = staged
                    .iter()
                    .map(|path| shaders::shader_cpath(path))
                    .collect::<Result<Vec<_>, _>>()?;
                shaders::apply_glsl_shaders(mpv, &cpaths)?;
                self.installed = Some(pipeline);
                self.guard
                    .arm_grace(now, MobilePerformanceGuard::DEFAULT_GRACE);
                Ok(())
            }
        }
    }

    fn sync(&mut self, mpv: &Mpv, now: Instant, reason: &str) {
        if self.requested == SuperResolution::Off {
            self.state = EnhancementState::Off;
            return;
        }
        if !self.gpu_enabled {
            self.state = EnhancementState::Direct;
            self.log_state("preopen_bypass");
            return;
        }
        let (state, target) = self
            .profile()
            .select(self.requested, self.context, self.demotions);
        match self.apply_pipeline(mpv, target, now) {
            Ok(()) => {
                self.state = state;
                self.log_state(reason);
            }
            Err(error) => {
                platform::log_info(&format!("sr apply_error={error}"));
                self.demote(mpv, 1, "apply_error", now);
            }
        }
    }

    fn demote(&mut self, mpv: &Mpv, steps: u8, reason: &str, now: Instant) {
        if !self.gpu_enabled || self.requested == SuperResolution::Off {
            return;
        }
        self.demotions = self.demotions.saturating_add(steps);
        let (state, target) = self
            .profile()
            .select(self.requested, self.context, self.demotions);
        if target.is_none() {
            self.demotions = u8::MAX;
        }
        if self.apply_pipeline(mpv, target, now).is_err() {
            self.demotions = u8::MAX;
            let _ = shaders::apply_glsl_shaders(mpv, &[]);
            self.installed = None;
            self.guard.reset();
            self.state = EnhancementState::Failed;
            self.log_state(reason);
            return;
        }
        self.state = state;
        self.log_state(reason);
    }

    fn on_statistics(
        &mut self,
        mpv: &Mpv,
        current: &mut Status,
        previous: &Status,
        playing: bool,
        now: Instant,
    ) {
        if self.requested == SuperResolution::Off {
            return;
        }
        if !self.gpu_enabled {
            current.super_resolution = self.status();
            return;
        }
        if self.installed.is_some() && self.drain_shader_errors() {
            self.demote(mpv, 1, "shader_error", now);
        }
        self.refresh_from_status(mpv, current);
        self.sync(mpv, now, "stats");
        let speed_changed = (current.speed - previous.speed).abs() > f64::EPSILON;
        if !playing || self.installed.is_none() || speed_changed {
            if self.installed.is_some() {
                self.guard
                    .arm_grace(now, MobilePerformanceGuard::DEFAULT_GRACE);
            }
        } else {
            let total_dropped = current
                .stats
                .output_dropped_frames
                .unwrap_or(0)
                .saturating_add(current.stats.decoder_dropped_frames.unwrap_or(0));
            let actual_fps = mpv
                .get_property::<f64>("estimated-vf-fps")
                .ok()
                .filter(|v| v.is_finite() && *v > 0.);
            let severity =
                self.guard
                    .observe(now, total_dropped, actual_fps, self.context.effective_fps);
            if severity != OverloadSeverity::None {
                let reason = match severity {
                    OverloadSeverity::Severe => "severe_overload",
                    OverloadSeverity::Mild => "mild_overload",
                    OverloadSeverity::None => "ok",
                };
                self.demote(mpv, severity.demotion_steps(), reason, now);
            }
        }
        current.super_resolution = self.status();
    }
}

struct Direct<'a> {
    mpv: &'a Mpv,
    runtime: platform::Runtime,
    enhancement: MobileEnhancement,
}

impl VideoOutput for Direct<'_> {
    type Frame = ();
    type Capture = Infallible;

    fn command(&mut self, command: VideoCommand, _: &Phase, _: &mut Measurements) -> Changes {
        if let VideoCommand::Resize([width, height]) = command {
            platform::resize(self.mpv, &self.runtime, width, height);
            self.enhancement.set_output_size([width, height]);
            self.enhancement.sync(self.mpv, Instant::now(), "resize");
            return Changes {
                status: self.enhancement.requested != SuperResolution::Off,
                redraw: false,
            };
        }
        Changes::default()
    }
    fn capture(&self, request: Infallible) {
        match request {}
    }
    fn reset(&mut self) {
        self.enhancement.interrupt(Instant::now());
    }
    fn seek(&mut self) {
        self.enhancement.interrupt(Instant::now());
    }
    fn reconfigure(&mut self) {
        let speed = self
            .mpv
            .get_property::<f64>("speed")
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or(1.);
        let display = media_mpv::dimensions(self.mpv, "dwidth", "dheight");
        let rotation = self
            .mpv
            .get_property::<i64>("video-out-params/rotate")
            .unwrap_or_default();
        self.enhancement
            .refresh_from_mpv(self.mpv, display, rotation, speed);
        self.enhancement
            .sync(self.mpv, Instant::now(), "reconfigure");
    }
    fn can_fallback(&self) -> bool {
        false
    }
    fn fallback(&mut self) -> Result<(), String> {
        Err("native output".into())
    }

    fn render(&mut self, pass: &mut Render<()>) -> Result<Option<()>, String> {
        if !pass.due || pass.ready || !pass.visible || pass.display_size.is_none() {
            return Ok(None);
        }
        platform::validate(self.mpv, &self.runtime)?;
        self.enhancement.refresh_from_mpv(
            self.mpv,
            pass.display_size,
            pass.rotation,
            pass.status.speed,
        );
        self.enhancement.sync(self.mpv, pass.now, "first_frame");
        Ok(Some(()))
    }

    fn capabilities(&self, current: &mut Status) {
        current.super_resolution = self.enhancement.status();
        current.supports_super_resolution = self.enhancement.gpu_enabled;
    }

    fn statistics(
        &mut self,
        current: &mut Status,
        previous: &Status,
        playing: bool,
        observed_at: Instant,
    ) {
        self.enhancement
            .on_statistics(self.mpv, current, previous, playing, observed_at);
    }
}

fn play(
    target: platform::Target,
    request: Request,
    commands: mpsc::Receiver<Command>,
    reporter: Arc<media_core::playback::session::Reporter<()>>,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    let _guard = target.initialize()?;
    let (output, gain) = request.output();
    let runtime = target.runtime(&request);
    let mode = if request.live {
        Mode::Live {
            audio_only: request.audio_only,
        }
    } else {
        Mode::vod(request.audio_only)
    };
    let options = Options {
        window_id: 0,
        target: None::<()>,
        mode,
        output,
        mode_switch: false,
        startup_trace: None,
        start: Start {
            position: (request.position > 0).then(|| Duration::from_millis(request.position)),
            paused: request.paused,
        },
        video: VideoOptions {
            rate: request.rate,
            ..VideoOptions::default()
        },
    };
    let online = request.root.is_none();
    let mut configured = Ok(());
    let mpv = Mpv::with_initializer(|init| {
        configured = (|| {
            media_mpv::configure(&init, &output, &request.agent, online, request.live, gain)?;
            target.configure(&init, &request)
        })();
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    configured.map_err(|e| e.to_string())?;
    let shader_dir = request.shader_dir.clone();
    let surface_size = request.surface_size;
    if reporter.is_closed() {
        return Ok(());
    }
    let job = Job {
        media: request.source()?,
        commands,
        options,
        reporter,
        title: "GiliGili".into(),
        initial_read_ahead: None,
        relay: None,
        gate: Default::default(),
    };
    let shutdown = unsafe { libmpv2_sys::mpv_create_client(mpv.ctx.as_ptr(), std::ptr::null()) };
    if shutdown.is_null() {
        return Err("mpv client".into());
    }
    let enhancement = MobileEnhancement::new(
        &mpv,
        output.super_resolution,
        platform::platform(),
        platform::default_decode(&runtime),
        platform::gpu_enabled(&runtime),
        shader_dir,
        surface_size,
    );
    let result = Session::new(&mpv, gain).and_then(|mut session| {
        session.play(job, |_, _| {
            Ok(Direct {
                mpv: &mpv,
                runtime,
                enhancement,
            })
        })
    });
    drop(mpv);
    unsafe { libmpv2_sys::mpv_terminate_destroy(shutdown) };
    result
}

struct Player {
    commands: mpsc::Sender<Command>,
    worker: JoinHandle<()>,
    updates: Updates<()>,
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    metadata: android::MetadataCache,
    revision: u64,
}

static PLAYERS: LazyLock<Mutex<HashMap<i64, Player>>> = LazyLock::new(Default::default);
static NEXT: AtomicI64 = AtomicI64::new(1);

fn open(target: platform::Target, request: Request) -> i64 {
    let (commands, receiver) = mpsc::channel();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    reporter.begin_attempt();
    let Ok(handle) = thread::Builder::new()
        .name("gili-mpv".into())
        .spawn(move || {
            if let Err(reason) = play(target, request, receiver, reporter.clone()) {
                reporter.publish(
                    Some(Status {
                        phase: Phase::Failed(reason),
                        ..Default::default()
                    }),
                    None,
                );
                reporter.close();
            }
        })
    else {
        return 0;
    };
    updates.wake_worker_on_close(handle.thread().clone());
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        id,
        Player {
            commands,
            worker: handle,
            updates,
            #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
            metadata: Default::default(),
            revision: 0,
        },
    );
    id
}

fn control(id: i64, op: i32, value: i64) {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    if op == 0 {
        let player = players.remove(&id);
        drop(players);
        if let Some(player) = player {
            drop(player.updates);
            let _ = player.worker.join();
        }
        return;
    }
    let Some(player) = players.get_mut(&id) else {
        return;
    };
    let command = match op {
        1 => Command::SetPaused(value != 0),
        2 => {
            player.revision = player.revision.wrapping_add(1);
            Command::SeekTo {
                position: value.max(0) as f64 / 1000.,
                revision: player.revision,
            }
        }
        3 => Command::SetSpeed(value as f64 / 100.),
        4 => Command::SetVolume(value.clamp(0, 100) as u16),
        5 => Command::SetAudioDelay(
            value.clamp(i64::from(AUDIO_DELAY_MIN_MS), i64::from(AUDIO_DELAY_MAX_MS)) as i32,
        ),
        6 => {
            let packed = value as u64;
            let width = (packed >> 32) as u32;
            let height = (packed & 0xffff_ffff) as u32;
            Command::Video(VideoCommand::Resize([width, height]))
        }
        _ => return,
    };
    let _ = player.commands.send(command);
    player.worker.thread().unpark();
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot<'a> {
    phase: &'a str,
    frame: bool,
    position: u64,
    duration: u64,
    revision: u64,
    size: Option<[u32; 2]>,
    seekable: bool,
    #[serde(flatten)]
    metadata: Metadata<'a>,
    video_bitrate: Option<u64>,
    audio_bitrate: Option<u64>,
    buffer_ms: Option<u64>,
    buffer_end: Option<u64>,
    dropped_frames: u64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata<'a> {
    decoder: Option<&'a str>,
    decoder_kind: Option<&'a str>,
    video_codec: Option<&'a str>,
    range: Option<&'a str>,
    source_fps: Option<f64>,
    primaries: Option<&'a str>,
    bit_depth: Option<u8>,
    audio_codec: Option<&'a str>,
    channels: Option<u32>,
    sample_rate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    enhancement: Option<&'static str>,
}

fn enhancement_summary(enhancement: Enhancement) -> Option<&'static str> {
    if enhancement.requested == SuperResolution::Off {
        return None;
    }
    match enhancement.pipeline {
        Some(pipeline) => Some(pipeline.label()),
        None => match enhancement.state {
            EnhancementState::Bypassed => Some("bypassed"),
            EnhancementState::Direct => Some("direct"),
            EnhancementState::Failed => Some("failed"),
            EnhancementState::Unavailable => Some("unavailable"),
            EnhancementState::Pending | EnhancementState::Off => None,
            EnhancementState::Submitted | EnhancementState::Recovered => None,
        },
    }
}

fn snapshot(status: &Status, frame: bool) -> Snapshot<'_> {
    let phase = match status.phase {
        Phase::Failed(_) => "failed",
        Phase::Playing => "playing",
        Phase::Paused => "paused",
        Phase::Ended => "ended",
        Phase::Loading | Phase::Buffering => "buffering",
    };
    let video = status.info.as_ref().and_then(|info| info.video.as_ref());
    let audio = status.info.as_ref().and_then(|info| info.audio.as_ref());
    let range = video.and_then(|v| v.color.dynamic_range).map(|v| match v {
        DynamicRange::Sdr => "sdr",
        DynamicRange::Hlg => "hlg",
        DynamicRange::Hdr10 | DynamicRange::Pq => "pq",
        DynamicRange::DolbyVision { .. } => "dv",
    });
    let (decoder, decoder_kind) = match video.and_then(|v| v.hardware_decoder.as_ref()) {
        Some(HardwareDecoder::Hardware(name)) => (Some(name.as_str()), Some("hardware")),
        Some(HardwareDecoder::Software) => (
            video.and_then(|v| v.decoder.as_deref()).or(Some("lavc")),
            Some("software"),
        ),
        None => (video.and_then(|v| v.decoder.as_deref()), None),
    };
    let stats = &status.stats;
    let millis = |seconds: f64| (seconds * 1000.).round() as u64;
    Snapshot {
        phase,
        frame,
        position: millis(status.position),
        duration: millis(status.duration),
        revision: status.seek_revision,
        size: status.display_size,
        seekable: status.seekable,
        metadata: Metadata {
            decoder,
            decoder_kind,
            video_codec: video.and_then(|v| v.codec.as_deref()),
            range,
            source_fps: video.and_then(|v| v.source_fps),
            primaries: video.and_then(|v| v.color.primaries.as_deref()),
            bit_depth: video.and_then(|v| v.color.bit_depth),
            audio_codec: audio.and_then(|a| a.codec.as_deref()),
            channels: audio.and_then(|a| a.channel_count),
            sample_rate: audio.and_then(|a| a.sample_rate),
            enhancement: enhancement_summary(status.super_resolution),
        },
        video_bitrate: stats.video_bitrate,
        audio_bitrate: stats.audio_bitrate,
        buffer_ms: stats.buffer_seconds.map(millis),
        buffer_end: stats.buffer_end_seconds.map(millis),
        dropped_frames: stats
            .decoder_dropped_frames
            .unwrap_or(0)
            .saturating_add(stats.output_dropped_frames.unwrap_or(0)),
    }
}

struct Update {
    status: Status,
    frame: bool,
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    metadata_changed: bool,
}

fn poll(id: i64) -> Option<Update> {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    let player = players.get_mut(&id)?;
    let update = {
        let mut cx = Context::from_waker(Waker::noop());
        let mut next = pin!(player.updates.next());
        match next.as_mut().poll(&mut cx) {
            Poll::Ready(Some(update)) => update,
            _ => return None,
        }
    };

    let status = update.status?;
    Some(Update {
        #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
        metadata_changed: player.metadata.update(&status),
        status,
        frame: update.frame.is_some(),
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> Result<Request, serde_json::Error> {
        serde_json::from_value(json!({
            "primary": "https://example.invalid/video", "audioOnly": false, "live": false,
            "agent": "GiliGili", "referer": "", "position": 0, "paused": true,
            "rate": 100, "volume": 60
        }))
    }

    #[test]
    fn older_sources_keep_default_buffers_and_no_gain() -> Result<(), serde_json::Error> {
        let mut request = request()?;
        let (output, gain) = request.output();
        assert_eq!(output.buffer, Buffer::VOD);
        assert_eq!(output.hardware, HardwareDecode::Auto);
        assert_eq!(output.super_resolution, SuperResolution::Off);
        assert_eq!(output.hdr, HdrOutput::Off);
        assert_eq!(gain, 0.);
        assert_eq!(output.audio_delay_ms, 0);
        request.live = true;
        request.volume_gain_db = 3.;
        request.audio_delay_ms = -250;
        let (output, gain) = request.output();
        assert_eq!(output.buffer, Buffer::LIVE);
        assert_eq!(gain, 0.);
        assert_eq!(output.audio_delay_ms, -250);
        request.audio_delay_ms = 9000;
        assert_eq!(request.output().0.audio_delay_ms, AUDIO_DELAY_MAX_MS);
        request.audio_delay_ms = -9000;
        assert_eq!(request.output().0.audio_delay_ms, AUDIO_DELAY_MIN_MS);
        Ok(())
    }

    #[test]
    fn request_parses_decode_super_resolution_hdr_and_shader_dir() -> Result<(), serde_json::Error>
    {
        let req: Request = serde_json::from_value(json!({
            "primary": "https://example.invalid/video",
            "audioOnly": false,
            "live": false,
            "agent": "GiliGili",
            "referer": "",
            "position": 0,
            "paused": true,
            "rate": 100,
            "volume": 80,
            "hardware": "software",
            "superResolution": "anime4k_m",
            "hdr": true,
            "hdrContent": true,
            "sourceHeight": 2160,
            "sourceFps": 60.0,
            "shaderDir": "/tmp/shaders",
            "surfaceSize": [1920, 1080]
        }))?;
        let (output, _) = req.output();
        assert_eq!(output.hardware, HardwareDecode::Off);
        assert_eq!(output.super_resolution, SuperResolution::Anime4kM);
        assert_eq!(output.hdr, HdrOutput::Auto);
        assert!(req.hdr_content);
        assert_eq!(req.source_height, Some(2160));
        assert_eq!(req.source_fps, Some(60.0));
        assert_eq!(
            req.shader_dir.as_deref(),
            Some(std::path::Path::new("/tmp/shaders"))
        );
        assert_eq!(req.surface_size, Some([1920, 1080]));

        let compat: Request = serde_json::from_value(json!({
            "primary": "https://example.invalid/video",
            "audioOnly": false,
            "live": false,
            "agent": "GiliGili",
            "referer": "",
            "position": 0,
            "paused": true,
            "rate": 100,
            "volume": 80,
            "hardware": "compatible",
            "superResolution": "art_cnn_c4f16",
            "hdr": "auto"
        }))?;
        let (output, _) = compat.output();
        assert_eq!(output.hardware, HardwareDecode::AutoCopy);
        assert_eq!(output.super_resolution, SuperResolution::ArtCnnC4F16);
        assert_eq!(output.hdr, HdrOutput::Auto);

        let audio: Request = serde_json::from_value(json!({
            "primary": "https://example.invalid/audio",
            "audioOnly": true,
            "live": false,
            "agent": "GiliGili",
            "referer": "",
            "position": 0,
            "paused": true,
            "rate": 100,
            "volume": 80,
            "superResolution": "anime4k_s",
            "hdr": true
        }))?;
        let (output, _) = audio.output();
        assert_eq!(output.super_resolution, SuperResolution::Off);
        assert_eq!(output.hdr, HdrOutput::Off);
        Ok(())
    }

    #[test]
    fn host_options_and_shaders_reach_mpv() -> Result<(), Box<dyn std::error::Error>> {
        let mut request = request()?;
        request.buffer = Some(Buffer {
            mib: 64,
            seconds: 30,
        });
        request.volume_gain_db = -4.;
        request.audio_delay_ms = -175;
        request.hardware = DecodeMode::Auto;
        request.super_resolution = ShaderPreset::ArtCnnC4F16;
        let shader_dir = tempfile::tempdir()?;
        request.shader_dir = Some(shader_dir.path().to_path_buf());
        unsafe { libmpv2_sys::load(std::path::Path::new("libmpv.so.2"))? };
        let (output, gain) = request.output();
        assert_eq!(output.volume.level, 60);
        assert_eq!(output.audio_delay_ms, -175);
        let mpv = Mpv::with_initializer(|init| {
            media_mpv::configure(&init, &output, &request.agent, true, request.live, gain)?;
            init.set_option("vo", "null")?;
            init.set_option("ao", "null")?;
            init.set_option("hwdec", "no")
        })?;
        let mut controller = MobileEnhancement::new(
            &mpv,
            output.super_resolution,
            MobilePlatform::AndroidGles,
            MobileDecodePath::CopyBack,
            true,
            request.shader_dir.clone(),
            Some([2247, 1264]),
        );
        let now = Instant::now();
        controller.context.source = Some([1920, 1080]);
        controller.context.effective_fps = Some(30.);
        controller.context.range = Some(DynamicRange::Sdr);
        controller.context.bit_depth = Some(8);
        controller.sync(&mpv, now, "test_landscape_30");
        assert_eq!(
            controller.installed,
            Some(EnhancementPipeline::MobileFsr(
                media_core::playback::EnhancementTier::Quality
            ))
        );
        let shaders_prop = mpv.get_property::<String>("glsl-shaders")?;
        assert!(
            shaders_prop.contains("FSR_EASU.glsl") && shaders_prop.contains("FSR_RCAS_sharp.glsl"),
            "unexpected glsl-shaders: {shaders_prop}"
        );
        assert!(!shaders_prop.contains("ArtCNN"));

        controller.set_output_size([1264, 711]);
        controller.sync(&mpv, now + Duration::from_secs(1), "test_portrait_bypass");
        assert_eq!(controller.installed, None);
        assert_eq!(controller.state, EnhancementState::Bypassed);
        assert!(mpv.get_property::<String>("glsl-shaders")?.is_empty());

        controller.set_output_size([2247, 1264]);
        controller.context.effective_fps = Some(60.);
        controller.sync(&mpv, now + Duration::from_secs(2), "test_landscape_60");
        assert_eq!(
            controller.installed,
            Some(EnhancementPipeline::MobileFsr(
                media_core::playback::EnhancementTier::Performance
            ))
        );
        let shaders_60 = mpv.get_property::<String>("glsl-shaders")?;
        assert!(
            shaders_60.contains("FSR_EASU.glsl") && shaders_60.contains("FSR_RCAS_balanced.glsl"),
            "unexpected 60fps glsl-shaders: {shaders_60}"
        );

        let mut status = Status {
            phase: Phase::Playing,
            speed: 1.,
            display_size: Some([1920, 1080]),
            info: Some(Arc::new(media_core::playback::PlaybackInfo {
                video: Some(media_core::playback::VideoStreamInfo {
                    resolution: Some([1920, 1080]),
                    source_fps: Some(60.),
                    hardware_decoder: Some(HardwareDecoder::Hardware("mediacodec-copy".into())),
                    color: media_core::playback::VideoColor {
                        bit_depth: Some(8),
                        dynamic_range: Some(DynamicRange::Sdr),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        };
        let previous = status.clone();
        controller.on_statistics(
            &mpv,
            &mut status,
            &previous,
            true,
            now + Duration::from_secs(4),
        );
        assert_eq!(
            controller.installed,
            Some(EnhancementPipeline::MobileFsr(
                media_core::playback::EnhancementTier::Performance
            ))
        );
        status.stats.output_dropped_frames = Some(20);
        controller.on_statistics(
            &mpv,
            &mut status,
            &previous,
            true,
            now + Duration::from_secs(5),
        );
        assert_eq!(controller.installed, None);
        assert_eq!(controller.state, EnhancementState::Bypassed);
        assert!(mpv.get_property::<String>("glsl-shaders")?.is_empty());
        assert_eq!(
            mpv.get_property::<i64>("options/demuxer-max-bytes")?,
            64 * 1024 * 1024
        );
        assert_eq!(mpv.get_property::<f64>("options/cache-secs")?, 30.);
        assert!((mpv.get_property::<f64>("options/audio-delay")? - (-0.175)).abs() < 1e-6);
        assert_eq!(mpv.get_property::<String>("options/hwdec")?, "no");
        if let Ok(db) = mpv.get_property::<f64>("options/volume-gain") {
            assert_eq!(db, -4.);
        } else {
            assert!(mpv.get_property::<String>("options/af")?.contains("-4dB"));
        }
        drop(shader_dir);

        let mut live_request = self::request()?;
        live_request.live = true;
        let (live_output, live_gain) = live_request.output();
        let live_mpv = Mpv::with_initializer(|init| {
            media_mpv::configure(
                &init,
                &live_output,
                &live_request.agent,
                true,
                true,
                live_gain,
            )?;
            init.set_option("vo", "null")?;
            init.set_option("ao", "null")?;
            init.set_option("hwdec", "no")
        })?;
        assert_eq!(
            live_mpv.get_property::<i64>("options/demuxer-lavf-probesize")?,
            262_144
        );
        assert!(
            (live_mpv.get_property::<f64>("options/demuxer-lavf-analyzeduration")? - 0.5).abs()
                < 1e-6
        );
        assert!((live_mpv.get_property::<f64>("options/cache-pause-wait")? - 0.2).abs() < 1e-6);
        assert!((live_mpv.get_property::<f64>("options/network-timeout")? - 4.0).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn snapshot_reports_hardware_and_software_decoder_kinds() {
        let hw_status = Status {
            info: Some(Arc::new(media_core::playback::PlaybackInfo {
                video: Some(media_core::playback::VideoStreamInfo {
                    decoder: Some("h264".into()),
                    hardware_decoder: Some(HardwareDecoder::Hardware("mediacodec".into())),
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        };
        let hw: serde_json::Value = serde_json::to_value(snapshot(&hw_status, true)).unwrap();
        assert_eq!(hw["decoder"], "mediacodec");
        assert_eq!(hw["decoderKind"], "hardware");

        let sw_status = Status {
            info: Some(Arc::new(media_core::playback::PlaybackInfo {
                video: Some(media_core::playback::VideoStreamInfo {
                    decoder: Some("hevc".into()),
                    hardware_decoder: Some(HardwareDecoder::Software),
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        };
        let sw: serde_json::Value = serde_json::to_value(snapshot(&sw_status, true)).unwrap();
        assert_eq!(sw["decoder"], "hevc");
        assert_eq!(sw["decoderKind"], "software");
    }
}
