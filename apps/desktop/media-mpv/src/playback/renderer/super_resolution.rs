#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::{
    ffi::CString,
    fs,
    path::Path,
    ptr, thread,
    time::{Duration, Instant},
};

use libmpv2::{Mpv, events::Event};
use libmpv2_sys as sys;
use media_core::playback::{
    Enhancement, EnhancementPipeline as Pipeline, EnhancementState, EnhancementTier, PerformanceMonitor,
    SuperResolution, VideoCapabilities as Capabilities, FrameBackend, HdrOutput,
};
use tempfile::TempDir;

#[cfg(target_os = "macos")]
use super::macos::{Anime4k, Mode, Prepared};
use super::check;
use crate::playback::dimensions;

type Shader = (&'static str, &'static [u8]);

macro_rules! shader {
    ($path:literal) => {
        ($path, include_bytes!(concat!("shaders/", $path)) as &[u8])
    };
}

pub(super) const SMALL: Shader = shader!("Anime4K_Upscale_CNN_x2_S.glsl");
pub(super) const MEDIUM: Shader = shader!("Anime4K_Upscale_CNN_x2_M.glsl");
pub(super) const RESTORE_S: Shader = shader!("Anime4K_Restore_CNN_Soft_S.glsl");
pub(super) const RESTORE_M: Shader = shader!("Anime4K_Restore_CNN_M.glsl");
const FSRCNNX: Shader = shader!("fsrcnnx/FSRCNNX_x2_8-0-4-1.glsl");
const CAS: Shader = shader!("CAS.glsl");
const DEBAND: Shader = shader!("Deband.glsl");
const CFL: Shader = shader!("CfL_Prediction.glsl");
const ART: Shader = shader!("ArtCNN_C4F16.glsl");

const ART_FRAGMENT: Shader = shader!("ArtCNN_C4F16_Fragment.glsl");

fn stages(pipeline: Pipeline, compute: bool) -> &'static [Shader] {
    use SuperResolution::*;

    match pipeline {
        Pipeline::Anime4kRestore(plan) => match (plan.tier, plan.upscale) {
            (EnhancementTier::Performance, false) => &[RESTORE_S],
            (EnhancementTier::Quality, false) => &[RESTORE_M],
            (EnhancementTier::Performance, true) => &[RESTORE_S, SMALL],
            (EnhancementTier::Quality, true) => &[RESTORE_M, MEDIUM],
        },
        Pipeline::Cas => &[CAS],
        Pipeline::CasDeband => &[DEBAND, CAS],
        Pipeline::CasCflDeband => &[DEBAND, CAS, CFL],
        Pipeline::Anime4kSCfl => &[CFL, SMALL],
        Pipeline::Anime4kMCfl => &[CFL, MEDIUM],
        Pipeline::FsrcnnxCfl => &[CFL, FSRCNNX],
        Pipeline::ArtCnnCfl if compute => &[CFL, ART],
        Pipeline::ArtCnnCfl => &[CFL, ART_FRAGMENT],
        Pipeline::Preset(ArtCnnC4F16) if compute => &[ART],
        Pipeline::Preset(ArtCnnC4F16) => &[ART_FRAGMENT],
        Pipeline::Preset(Fsr) => &[shader!("fsr/FSR_EASU.glsl"), shader!("fsr/FSR_RCAS.glsl")],
        Pipeline::Preset(Fsrcnnx) => &[FSRCNNX],
        Pipeline::Preset(Anime4kS) => &[SMALL],
        Pipeline::Preset(Anime4kM) => &[MEDIUM],
        Pipeline::Preset(Off | Apple | Automatic | Eco | ClassicAnime(_))
        | Pipeline::Bilinear
        | Pipeline::D3d11
        | Pipeline::Spatial(_)
        | Pipeline::MetalFsr
        | Pipeline::MetalCas(_)
        | Pipeline::MetalFsrcnnx
        | Pipeline::MetalArtCnn
        | Pipeline::MetalAnime4kRestore(_)
        | Pipeline::MetalAnime4kS
        | Pipeline::MetalAnime4kM => &[],
    }
}

struct Shaders {
    directory: TempDir,
    logs: Mpv,
}

impl Shaders {
    fn new(mpv: &Mpv) -> Result<Self, String> {
        Self::with_directory(mpv, tempfile::tempdir().map_err(|e| e.to_string())?)
    }

    fn with_directory(mpv: &Mpv, directory: TempDir) -> Result<Self, String> {
        let logs = mpv.create_client(None).map_err(|e| e.to_string())?;
        check(unsafe { sys::mpv_request_log_messages(logs.ctx.as_ptr(), c"warn".as_ptr()) })?;
        Ok(Self { directory, logs })
    }

    fn paths(&self, pipeline: Pipeline, compute: bool) -> Result<Vec<CString>, String> {
        Self::write_paths(&self.directory, pipeline, compute)
    }

    fn write_paths(
        directory: &TempDir,
        pipeline: Pipeline,
        compute: bool,
    ) -> Result<Vec<CString>, String> {
        let write = |name: &str, bytes: &[u8]| -> std::io::Result<_> {
            let path = directory.path().join(name);
            if !path.exists() {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, bytes)?;
            }
            Ok(path)
        };
        let notices: &[Shader] = match pipeline {
            Pipeline::FsrcnnxCfl | Pipeline::Preset(SuperResolution::Fsrcnnx) => {
                &[shader!("fsrcnnx/COPYING"), shader!("fsrcnnx/COPYING.LESSER")]
            }
            Pipeline::Preset(SuperResolution::Fsr) => &[shader!("fsr/LICENSE.AMD")],
            Pipeline::Cas | Pipeline::CasDeband | Pipeline::CasCflDeband => &[shader!("LICENSE.CAS")],
            _ => &[],
        };
        for &(name, bytes) in notices {
            write(name, bytes).map_err(|e| e.to_string())?;
        }
        let mut paths = Vec::new();
        if let Pipeline::Anime4kRestore(plan) = pipeline
            && let Some([w, h]) = plan.downscale
        {
            let name = format!("resize-{w}x{h}.glsl");
            let shader = format!(
                "//!HOOK MAIN\n//!BIND HOOKED\n//!WIDTH {w}\n//!HEIGHT {h}\nvec4 hook() {{ return HOOKED_tex(HOOKED_pos); }}\n"
            );
            let path = write(&name, shader.as_bytes()).map_err(|e| e.to_string())?;
            paths.push(shader_path(&path)?);
        }
        for &(name, bytes) in stages(pipeline, compute) {
            let path = write(name, bytes).map_err(|e| e.to_string())?;
            paths.push(shader_path(&path)?);
        }
        Ok(paths)
    }

    fn drain_errors(&self) -> bool {
        let mut failed = false;
        while let Some(event) = self.logs.wait_event(0.) {
            match event {
                Ok(Event::LogMessage { prefix, text, .. }) => failed |= shader_error(prefix, text),
                Ok(Event::QueueOverflow) => failed = true,
                _ => {}
            }
        }
        failed
    }
}

fn shader_error(prefix: &str, text: &str) -> bool {
    let message = text.to_ascii_lowercase();
    if message.contains(".glsl") && (message.contains("failed") || message.contains("cannot open")) {
        return true;
    }
    (prefix.starts_with("libmpv") || prefix.starts_with("vo/") || prefix.starts_with("gpu"))
        && [
            "shader",
            "glsl",
            "compilation",
            "linking",
            "unrecognized command",
            "unrecognized param",
            "hook tried to overwrite",
            "error while parsing",
            "rpn expression",
            "dumb mode",
            "failed to create render pass",
            "unknown hook",
            "no hooks",
            "failed to compile",
            "too many passes",
        ]
        .iter()
        .any(|s| message.contains(s))
}

#[cfg(not(target_os = "macos"))]
struct Prepared {
    directory: TempDir,
    paths: Vec<CString>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PrepTarget {
    pipeline: Pipeline,
    size: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeliveryWindow {
    first: Option<Instant>,
    last: Option<Instant>,
}

impl DeliveryWindow {
    fn delivered(&mut self, now: Instant, fps: Option<f64>) {
        let max_gap = fps
            .filter(|fps| fps.is_finite() && *fps > 0.)
            .map_or(1., |fps| (2.5 / fps).max(0.25));
        if self
            .last
            .is_none_or(|last| now.duration_since(last).as_secs_f64() > max_gap)
        {
            self.first = Some(now);
        }
        self.last = Some(now);
    }

    fn is_stable(&self) -> bool {
        self.first
            .zip(self.last)
            .is_some_and(|(first, last)| last.duration_since(first) >= Duration::from_millis(500))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrepOutcome {
    Pending,
    Immediate,
    Ready,
}

#[derive(Default)]
enum PreparationState {
    #[default]
    Idle,
    Stabilizing {
        target: PrepTarget,
        window: DeliveryWindow,
    },
    Running {
        target: PrepTarget,
        job: thread::JoinHandle<Result<Prepared, String>>,
    },
    Cancelling {
        job: thread::JoinHandle<Result<Prepared, String>>,
        next: Option<(PrepTarget, DeliveryWindow)>,
    },
    Ready {
        target: PrepTarget,
        prepared: Prepared,
    },
}

impl PreparationState {
    fn reset(&mut self) {
        *self = match std::mem::take(self) {
            Self::Idle | Self::Stabilizing { .. } | Self::Ready { .. } => Self::Idle,
            Self::Running { job, .. } | Self::Cancelling { job, .. } => {
                if job.is_finished() {
                    Self::Idle
                } else {
                    Self::Cancelling { job, next: None }
                }
            }
        };
    }

    fn delivered(&mut self, now: Instant, fps: Option<f64>) {
        match self {
            Self::Stabilizing { window, .. } => window.delivered(now, fps),
            Self::Cancelling { next: Some((_, window)), .. } => window.delivered(now, fps),
            Self::Idle
            | Self::Running { .. }
            | Self::Cancelling { next: None, .. }
            | Self::Ready { .. } => {}
        }
    }

    fn take_ready(&mut self) -> Option<Prepared> {
        match std::mem::take(self) {
            Self::Ready { prepared, .. } => Some(prepared),
            other => {
                *self = other;
                None
            }
        }
    }

    fn poll_or_spawn(
        &mut self,
        target: PrepTarget,
        spawn: impl FnOnce() -> Result<Option<thread::JoinHandle<Result<Prepared, String>>>, String>,
    ) -> Result<PrepOutcome, String> {
        match std::mem::take(self) {
            Self::Ready { target: ready_target, prepared } => {
                if ready_target == target {
                    *self = Self::Ready { target: ready_target, prepared };
                    Ok(PrepOutcome::Ready)
                } else {
                    *self = Self::Stabilizing { target, window: DeliveryWindow::default() };
                    Ok(PrepOutcome::Pending)
                }
            }
            Self::Running { target: running_target, job } => {
                if running_target == target {
                    if !job.is_finished() {
                        *self = Self::Running { target: running_target, job };
                        return Ok(PrepOutcome::Pending);
                    }
                    let prepared = job.join().map_err(|_| "超分准备线程异常退出".to_owned())??;
                    *self = Self::Ready { target, prepared };
                    Ok(PrepOutcome::Ready)
                } else if job.is_finished() {
                    *self = Self::Stabilizing { target, window: DeliveryWindow::default() };
                    Ok(PrepOutcome::Pending)
                } else {
                    *self = Self::Cancelling {
                        job,
                        next: Some((target, DeliveryWindow::default())),
                    };
                    Ok(PrepOutcome::Pending)
                }
            }
            Self::Cancelling { job, next } => {
                let window = match next {
                    Some((next_target, window)) if next_target == target => window,
                    _ => DeliveryWindow::default(),
                };
                if !job.is_finished() {
                    *self = Self::Cancelling { job, next: Some((target, window)) };
                    return Ok(PrepOutcome::Pending);
                }
                if !window.is_stable() {
                    *self = Self::Stabilizing { target, window };
                    return Ok(PrepOutcome::Pending);
                }
                match spawn()? {
                    Some(new_job) => {
                        *self = Self::Running { target, job: new_job };
                        Ok(PrepOutcome::Pending)
                    }
                    None => Ok(PrepOutcome::Immediate),
                }
            }
            Self::Stabilizing { target: cur_target, window } => {
                if cur_target != target {
                    *self = Self::Stabilizing { target, window: DeliveryWindow::default() };
                    return Ok(PrepOutcome::Pending);
                }
                if !window.is_stable() {
                    *self = Self::Stabilizing { target: cur_target, window };
                    return Ok(PrepOutcome::Pending);
                }
                match spawn()? {
                    Some(job) => {
                        *self = Self::Running { target, job };
                        Ok(PrepOutcome::Pending)
                    }
                    None => Ok(PrepOutcome::Immediate),
                }
            }
            Self::Idle => {
                *self = Self::Stabilizing { target, window: DeliveryWindow::default() };
                Ok(PrepOutcome::Pending)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveMode {
    Submitted {
        pipeline: Pipeline,
        resource_size: Option<[u32; 2]>,
    },
    Recovered {
        pipeline: Pipeline,
        resource_size: Option<[u32; 2]>,
    },
    Bypassed,
    Direct,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnhancementPhase {
    Off {
        dirty: bool,
    },
    Unavailable {
        selected: SuperResolution,
        basic_only: bool,
        dirty: bool,
    },
    Pending {
        selected: SuperResolution,
        basic_only: bool,
        dirty: bool,
    },
    Active {
        selected: SuperResolution,
        mode: ActiveMode,
        basic_only: bool,
    },
    Failed {
        selected: SuperResolution,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ColorTarget {
    #[default]
    Auto,
    Pq,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OutputColorState {
    presentation: video_frame::Presentation,
    target: ColorTarget,
}

impl OutputColorState {
    pub(super) fn presentation(&self) -> video_frame::Presentation {
        self.presentation
    }

    #[cfg(target_os = "linux")]
    pub(super) fn pq(&self) -> bool {
        self.target == ColorTarget::Pq
    }

    pub(super) fn apply(
        &mut self,
        mpv: &Mpv,
        next: video_frame::Presentation,
        backend: FrameBackend,
    ) -> Result<bool, String> {
        self.apply_with(next, backend, |pq| configure_color(mpv, pq))
    }

    fn apply_with(
        &mut self,
        next: video_frame::Presentation,
        backend: FrameBackend,
        set_color: impl FnOnce(bool) -> Result<(), String>,
    ) -> Result<bool, String> {
        let desired = if next.range == video_frame::VideoRange::Pq
            && backend != FrameBackend::CoreVideo
        {
            ColorTarget::Pq
        } else {
            ColorTarget::Auto
        };
        let changed = next != self.presentation || desired != self.target;
        if desired != self.target {
            if let Err(error) = set_color(desired == ColorTarget::Pq) {
                self.target = ColorTarget::Unknown;
                return Err(error);
            }
            self.target = desired;
        }
        self.presentation = next;
        Ok(changed)
    }
}

#[derive(Default)]
struct MpvShaders {
    shaders: Option<Shaders>,
    installed: Option<Pipeline>,
}

impl MpvShaders {
    fn sync(
        &mut self,
        mpv: &Mpv,
        target: Option<Pipeline>,
        compute: bool,
        #[cfg(not(target_os = "macos"))] prepared: Option<Prepared>,
    ) -> Result<(), String> {
        let target = target.filter(|pipeline| pipeline.uses_mpv());
        if target == self.installed {
            return Ok(());
        }
        match target {
            None => {
                submit(mpv, &[])?;
                self.installed = None;
                Ok(())
            }
            Some(pipeline) => {
                #[cfg(not(target_os = "macos"))]
                if let Some(prepared) = prepared {
                    if let Some(shaders) = &mut self.shaders {
                        shaders.drain_errors();
                        shaders.directory = prepared.directory;
                    } else {
                        self.shaders = Some(Shaders::with_directory(mpv, prepared.directory)?);
                    }
                    submit(mpv, &prepared.paths)?;
                    self.installed = Some(pipeline);
                    return Ok(());
                }
                let shaders = match &mut self.shaders {
                    Some(shaders) => {
                        shaders.drain_errors();
                        shaders
                    }
                    None => self.shaders.insert(Shaders::new(mpv)?),
                };
                let paths = shaders.paths(pipeline, compute)?;
                submit(mpv, &paths)?;
                self.installed = Some(pipeline);
                Ok(())
            }
        }
    }

    fn drain_errors(&self) -> bool {
        self.shaders.as_ref().is_some_and(Shaders::drain_errors)
    }
}

pub(in crate::playback) struct SuperResolutionState {
    preparation: PreparationState,
    pub progressive: bool,
    pub fps: Option<f64>,
    pub available: bool,
    requested: SuperResolution,
    phase: EnhancementPhase,
    pub monitor: PerformanceMonitor,
    mpv_shaders: MpvShaders,
    source: Option<[u32; 2]>,
    caps: Capabilities,
    compute: bool,
    pub(in crate::playback) hdr: HdrOutput,
    color: OutputColorState,
}

impl SuperResolutionState {
    pub fn new(mode: SuperResolution, available: bool, compute: bool) -> Self {
        let mut this = Self {
            preparation: PreparationState::Idle,
            progressive: false,
            fps: None,
            available,
            requested: SuperResolution::Off,
            phase: EnhancementPhase::Off { dirty: false },
            monitor: PerformanceMonitor::default(),
            mpv_shaders: MpvShaders::default(),
            source: None,
            caps: Capabilities::default(),
            compute,
            hdr: HdrOutput::default(),
            color: OutputColorState::default(),
        };
        this.request(mode);
        this
    }

    pub fn requested(&self) -> SuperResolution {
        self.requested
    }

    pub(super) fn presentation(&self) -> video_frame::Presentation {
        self.color.presentation()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn pq(&self) -> bool {
        self.color.pq()
    }

    pub fn status(&self) -> Enhancement {
        let (selected, state, pipeline) = match self.phase {
            EnhancementPhase::Off { .. } => (SuperResolution::Off, EnhancementState::Off, None),
            EnhancementPhase::Unavailable { selected, .. } => {
                (selected, EnhancementState::Unavailable, None)
            }
            EnhancementPhase::Pending { selected, .. } => {
                (selected, EnhancementState::Pending, None)
            }
            EnhancementPhase::Active { selected, mode, .. } => match mode {
                ActiveMode::Submitted { pipeline, .. } => {
                    (selected, EnhancementState::Submitted, Some(pipeline))
                }
                ActiveMode::Recovered { pipeline, .. } => {
                    (selected, EnhancementState::Recovered, Some(pipeline))
                }
                ActiveMode::Bypassed => (selected, EnhancementState::Bypassed, None),
                ActiveMode::Direct => (selected, EnhancementState::Direct, None),
            },
            EnhancementPhase::Failed { selected } => (selected, EnhancementState::Failed, None),
        };
        Enhancement {
            requested: self.requested,
            selected,
            state,
            pipeline,
        }
    }

    fn selected(&self) -> SuperResolution {
        match self.phase {
            EnhancementPhase::Off { .. } => SuperResolution::Off,
            EnhancementPhase::Unavailable { selected, .. }
            | EnhancementPhase::Pending { selected, .. }
            | EnhancementPhase::Active { selected, .. }
            | EnhancementPhase::Failed { selected } => selected,
        }
    }

    #[cfg(target_os = "macos")]
    fn basic_only(&self) -> bool {
        match self.phase {
            EnhancementPhase::Unavailable { basic_only, .. }
            | EnhancementPhase::Pending { basic_only, .. }
            | EnhancementPhase::Active { basic_only, .. } => basic_only,
            EnhancementPhase::Off { .. } | EnhancementPhase::Failed { .. } => false,
        }
    }

    fn has_unapplied_change(&self) -> bool {
        match self.phase {
            EnhancementPhase::Off { dirty }
            | EnhancementPhase::Unavailable { dirty, .. }
            | EnhancementPhase::Pending { dirty, .. } => dirty,
            EnhancementPhase::Active {
                mode: ActiveMode::Submitted { .. } | ActiveMode::Recovered { .. },
                ..
            } => true,
            EnhancementPhase::Active {
                mode: ActiveMode::Bypassed | ActiveMode::Direct,
                ..
            }
            | EnhancementPhase::Failed { .. } => false,
        }
    }

    fn active_pipeline(&self) -> Option<Pipeline> {
        match self.phase {
            EnhancementPhase::Active {
                mode: ActiveMode::Submitted { pipeline, .. } | ActiveMode::Recovered { pipeline, .. },
                ..
            } => Some(pipeline),
            EnhancementPhase::Off { .. }
            | EnhancementPhase::Unavailable { .. }
            | EnhancementPhase::Pending { .. }
            | EnhancementPhase::Active {
                mode: ActiveMode::Bypassed | ActiveMode::Direct,
                ..
            }
            | EnhancementPhase::Failed { .. } => None,
        }
    }

    pub fn has_active_pipeline(&self) -> bool {
        self.active_pipeline().is_some()
    }

    fn resource_size(&self, pipeline: Option<Pipeline>, size: [u32; 2]) -> Option<[u32; 2]> {
        match pipeline {
            Some(Pipeline::MetalFsr) => Some(size),
            Some(_) => self.source,
            None => None,
        }
    }

    fn phase_from_selection(
        selected: SuperResolution,
        state: EnhancementState,
        pipeline: Option<Pipeline>,
        resource_size: Option<[u32; 2]>,
        basic_only: bool,
    ) -> EnhancementPhase {
        match (state, pipeline) {
            (EnhancementState::Off, _) => EnhancementPhase::Off { dirty: false },
            (EnhancementState::Unavailable, _) => EnhancementPhase::Unavailable {
                selected,
                basic_only,
                dirty: false,
            },
            (EnhancementState::Pending, _) => EnhancementPhase::Pending {
                selected,
                basic_only,
                dirty: false,
            },
            (EnhancementState::Submitted, Some(pipeline)) => EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Submitted { pipeline, resource_size },
                basic_only,
            },
            (EnhancementState::Recovered, Some(pipeline)) => EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Recovered { pipeline, resource_size },
                basic_only,
            },
            (EnhancementState::Bypassed, _) => EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Bypassed,
                basic_only,
            },
            (EnhancementState::Direct, _) => EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Direct,
                basic_only,
            },
            (EnhancementState::Failed, _) => EnhancementPhase::Failed { selected },
            (EnhancementState::Submitted | EnhancementState::Recovered, None) => {
                EnhancementPhase::Pending {
                    selected,
                    basic_only,
                    dirty: false,
                }
            }
        }
    }

    pub fn request(&mut self, mode: SuperResolution) {
        let dirty = self.has_unapplied_change();
        self.requested = mode;
        self.phase = if mode == SuperResolution::Off {
            EnhancementPhase::Off { dirty }
        } else if self.available {
            EnhancementPhase::Pending {
                selected: mode,
                basic_only: false,
                dirty,
            }
        } else {
            EnhancementPhase::Unavailable {
                selected: mode,
                basic_only: false,
                dirty,
            }
        };
        self.invalidate();
    }

    pub fn interrupt(&mut self) {
        self.preparation.reset();
        self.monitor = PerformanceMonitor::default();
    }

    pub fn delivered(&mut self, now: Instant) -> bool {
        if matches!(self.phase, EnhancementPhase::Pending { .. }) {
            self.preparation.delivered(now, self.fps);
        }
        self.has_active_pipeline() && self.monitor.frame_overloaded(now, self.fps)
    }

    pub fn invalidate(&mut self) {
        self.interrupt();
        if !self.active()
            && let EnhancementPhase::Active {
                mode:
                    ActiveMode::Submitted { resource_size, .. }
                    | ActiveMode::Recovered { resource_size, .. },
                ..
            } = &mut self.phase
        {
            *resource_size = None;
        }
        self.source = None;
        self.caps.range = None;
        self.caps.apple_unavailable = false;
    }

    pub fn downgrade(&mut self) {
        let dirty = self.has_unapplied_change();
        let (selected, basic_only) = match self.phase {
            EnhancementPhase::Off { .. } => return,
            EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Submitted { pipeline, .. } | ActiveMode::Recovered { pipeline, .. },
                basic_only,
            } => {
                let next = match pipeline {
                    Pipeline::Preset(SuperResolution::Fsrcnnx) | Pipeline::Cas => {
                        SuperResolution::Off
                    }
                    _ => selected.lighter(),
                };
                (next, basic_only)
            }
            EnhancementPhase::Unavailable { selected, basic_only, .. }
            | EnhancementPhase::Pending { selected, basic_only, .. }
            | EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Bypassed | ActiveMode::Direct,
                basic_only,
            } => (selected.lighter(), basic_only),
            EnhancementPhase::Failed { selected } => (selected.lighter(), false),
        };
        #[cfg(target_os = "macos")]
        let selected = if self.caps.native_filters && selected == SuperResolution::Eco {
            SuperResolution::Off
        } else {
            selected
        };
        self.phase = if selected == SuperResolution::Off {
            EnhancementPhase::Off { dirty }
        } else {
            EnhancementPhase::Pending {
                selected,
                basic_only,
                dirty,
            }
        };
    }

    pub fn active(&self) -> bool {
        self.active_pipeline().is_some_and(Pipeline::uses_mpv)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn native_mode(&self) -> Option<Mode> {
        Self::mode(self.active_pipeline())
    }

    #[cfg(target_os = "macos")]
    fn mode(pipeline: Option<Pipeline>) -> Option<Mode> {
        match pipeline {
            None | Some(Pipeline::Bilinear) => Some(Mode::Direct),
            Some(Pipeline::Preset(SuperResolution::Apple)) => Some(Mode::Apple),
            Some(Pipeline::Spatial(target)) => Some(Mode::Spatial(target)),
            Some(Pipeline::MetalFsr) => Some(Mode::Fsr),
            Some(Pipeline::MetalCas(tier)) => Some(Mode::Cas(tier)),
            Some(Pipeline::MetalFsrcnnx) => Some(Mode::General { quality: false }),
            Some(Pipeline::MetalArtCnn) => Some(Mode::General { quality: true }),
            Some(Pipeline::MetalAnime4kRestore(plan)) => Some(Mode::Anime4k(Anime4k::Restore(plan))),
            Some(Pipeline::MetalAnime4kS) => {
                Some(Mode::Anime4k(Anime4k::Upscale(EnhancementTier::Performance)))
            }
            Some(Pipeline::MetalAnime4kM) => {
                Some(Mode::Anime4k(Anime4k::Upscale(EnhancementTier::Quality)))
            }
            _ => None,
        }
    }

    pub fn failed(&self) -> bool {
        self.active() && self.mpv_shaders.drain_errors()
    }

    pub fn fallback(&mut self, mpv: &Mpv, size: [u32; 2], _limit: u32) -> Result<(), String> {
        self.monitor = PerformanceMonitor::default();
        let selected = self.selected();
        let active = self.active_pipeline();
        #[cfg(target_os = "macos")]
        if selected == SuperResolution::Automatic {
            match active {
                Some(Pipeline::Preset(SuperResolution::Apple)) => {
                    self.caps.apple_unavailable = true;
                    let (state, pipeline) = self.caps.select(selected, self.source, size, _limit);
                    let resource_size = self.resource_size(pipeline, size);
                    self.phase = Self::phase_from_selection(
                        selected,
                        state,
                        pipeline,
                        resource_size,
                        self.basic_only(),
                    );
                    return Ok(());
                }
                Some(Pipeline::Spatial(_)) => {
                    self.phase = EnhancementPhase::Failed { selected };
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(basic) = active
            .filter(|pipeline| pipeline.uses_mpv())
            .and_then(Pipeline::basic)
            && self
                .mpv_shaders
                .sync(
                    mpv,
                    Some(basic),
                    self.compute,
                    #[cfg(not(target_os = "macos"))]
                    None,
                )
                .is_ok()
        {
            eprintln!("扩展超分着色器加载失败，已切换到 {}", basic.label());
            let resource_size = self.resource_size(Some(basic), size);
            self.phase = EnhancementPhase::Active {
                selected,
                mode: ActiveMode::Recovered { pipeline: basic, resource_size },
                basic_only: true,
            };
            return Ok(());
        }
        eprintln!("超分着色器加载失败（{}），已回退到原画", selected.label());
        self.phase = EnhancementPhase::Failed { selected };
        self.mpv_shaders.sync(
            mpv,
            None,
            self.compute,
            #[cfg(not(target_os = "macos"))]
            None,
        )?;
        Ok(())
    }

    fn prepare(
        &mut self,
        renderer: &mut super::NativeRenderer<'_>,
        pipeline: Pipeline,
        size: [u32; 2],
    ) -> Result<PrepOutcome, String> {
        let target = PrepTarget { pipeline, size };
        let compute = self.compute;
        self.preparation.poll_or_spawn(target, || {
            #[cfg(target_os = "macos")]
            let Some(task) = Self::mode(Some(pipeline)).and_then(|mode| renderer.preparation(mode, size))
            else {
                let _ = compute;
                return Ok(None);
            };
            #[cfg(not(target_os = "macos"))]
            let task = {
                let _ = renderer;
                move || {
                    let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
                    let paths = Shaders::write_paths(&directory, pipeline, compute)?;
                    Ok(Prepared { directory, paths })
                }
            };
            let handle = thread::Builder::new()
                .name("video-enhancement".into())
                .spawn(task)
                .map_err(|e| e.to_string())?;
            Ok(Some(handle))
        })
    }

    pub(super) fn update(
        &mut self,
        mpv: &Mpv,
        size: [u32; 2],
        renderer: &mut super::NativeRenderer<'_>,
        backend: FrameBackend,
        #[cfg(target_os = "macos")] native: bool,
    ) -> Result<bool, String> {
        let limit = renderer.max_size;
        self.caps.backend = backend;
        if self.source.is_none() {
            self.source = dimensions(mpv, "video-out-params/w", "video-out-params/h");
            if self.source.is_some() {
                let info = crate::playback::diagnostics::video_info(mpv);
                self.caps.range = info.color.dynamic_range;
                self.caps.bit_depth = info.color.bit_depth;
                self.caps.rgb = info.color.matrix.as_deref() == Some("rgb");
                self.caps.chroma = info.color.pixel_format.as_deref().is_some_and(|format| {
                    format.starts_with("yuv420p")
                        || format.starts_with("p010")
                        || matches!(format, "yuvj420p" | "nv12" | "nv21")
                });
            }
        }
        #[cfg(target_os = "macos")]
        {
            self.caps.native_filters = native;
        }

        let (selected, basic_only, prev_pipeline, prev_resource_size, was_dirty) = match self.phase
        {
            EnhancementPhase::Failed { .. } => return Ok(false),
            EnhancementPhase::Off { dirty } => {
                self.preparation.reset();
                self.phase = EnhancementPhase::Off { dirty: false };
                let mpv_changed = self.mpv_shaders.installed.is_some();
                if mpv_changed {
                    self.mpv_shaders.sync(
                        mpv,
                        None,
                        self.compute,
                        #[cfg(not(target_os = "macos"))]
                        None,
                    )?;
                }
                if dirty || mpv_changed {
                    self.monitor = PerformanceMonitor::default();
                    return Ok(true);
                }
                return Ok(false);
            }
            EnhancementPhase::Unavailable { selected, basic_only, dirty } => {
                if !self.available {
                    self.preparation.reset();
                    self.phase = EnhancementPhase::Unavailable {
                        selected,
                        basic_only,
                        dirty: false,
                    };
                    return Ok(dirty);
                }
                (selected, basic_only, None, None, dirty)
            }
            EnhancementPhase::Pending { selected, basic_only, dirty } => {
                (selected, basic_only, None, None, dirty)
            }
            EnhancementPhase::Active { selected, mode, basic_only } => match mode {
                ActiveMode::Submitted { pipeline, resource_size }
                | ActiveMode::Recovered { pipeline, resource_size } => {
                    (selected, basic_only, Some(pipeline), resource_size, false)
                }
                ActiveMode::Bypassed | ActiveMode::Direct => {
                    (selected, basic_only, None, None, false)
                }
            },
        };

        let (mut state, mut next) = self.caps.select(selected, self.source, size, limit);
        if basic_only
            && let Some(basic) = next.and_then(Pipeline::basic)
        {
            state = EnhancementState::Recovered;
            next = Some(basic);
        }
        let resource_size = self.resource_size(next, size);
        #[cfg(not(target_os = "macos"))]
        let mut prepared = None;
        let mut downgraded = false;

        if let Some(pipeline) = next
            && self.progressive
            && (next != prev_pipeline || prev_resource_size != resource_size)
            && !matches!(pipeline, Pipeline::Bilinear | Pipeline::D3d11)
        {
            match self.prepare(renderer, pipeline, size) {
                Ok(PrepOutcome::Ready) => {
                    let ready = self.preparation.take_ready();
                    #[cfg(target_os = "macos")]
                    if let Some(ready) = ready {
                        if PerformanceMonitor::probe_overloaded(ready.samples, self.fps) {
                            self.downgrade();
                            downgraded = true;
                            next = None;
                        } else {
                            renderer.activate(ready);
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        prepared = ready;
                    }
                }
                Ok(PrepOutcome::Immediate) => {}
                Ok(PrepOutcome::Pending) => {
                    state = EnhancementState::Pending;
                    next = None;
                }
                Err(error) => {
                    eprintln!("超分准备失败（{error}）");
                    self.downgrade();
                    self.preparation.reset();
                    downgraded = true;
                    next = None;
                }
            }
        } else {
            self.preparation.reset();
        }

        if !downgraded {
            self.phase = Self::phase_from_selection(selected, state, next, resource_size, basic_only);
        }

        let target_pipeline = self.active_pipeline();
        let pipeline_changed = target_pipeline != prev_pipeline || was_dirty;
        let mpv_needs_sync = target_pipeline.filter(|p| p.uses_mpv()) != self.mpv_shaders.installed;
        if !pipeline_changed && !mpv_needs_sync {
            return Ok(false);
        }
        self.monitor = PerformanceMonitor::default();
        if mpv_needs_sync
            && let Err(error) = self.mpv_shaders.sync(
                mpv,
                target_pipeline,
                self.compute,
                #[cfg(not(target_os = "macos"))]
                prepared,
            )
        {
            eprintln!("无法设置超分着色器（{error}）");
            self.fallback(mpv, size, limit)?;
        }
        Ok(true)
    }

    pub(super) fn prepare_output(
        &mut self,
        mpv: &Mpv,
        size: [u32; 2],
        hdr_supported: bool,
    ) -> Result<([u32; 2], bool), String> {
        let hdr = if hdr_supported { self.hdr } else { HdrOutput::Off };
        let pipeline = self.active_pipeline();
        let next = media_output::presentation(self.caps, hdr, pipeline);
        let changed = self.color.apply(mpv, next, self.caps.backend)?;
        let size = self.caps.render_size(pipeline, self.source, size);
        Ok((size, changed))
    }
}

pub(super) fn configure_color(mpv: &Mpv, pq: bool) -> Result<(), String> {
    let entries = [
        ("target-prim", "bt.2020"),
        ("target-trc", "pq"),
        ("target-peak", "1000"),
    ];
    for (index, (key, value)) in entries.into_iter().enumerate() {
        if let Err(error) = mpv.set_property(key, if pq { value } else { "auto" }) {
            if pq {
                for (rollback_key, _) in &entries[..index] {
                    let _ = mpv.set_property(rollback_key, "auto");
                }
            }
            return Err(format!("{key}: {error}"));
        }
    }
    Ok(())
}

fn shader_path(path: &Path) -> Result<CString, String> {
    #[cfg(unix)]
    let bytes = path.as_os_str().as_bytes();
    #[cfg(windows)]
    let bytes = path.to_str().ok_or("播放器无法识别 shader 路径")?.as_bytes();
    CString::new(bytes).map_err(|error| error.to_string())
}

fn submit(mpv: &Mpv, paths: &[CString]) -> Result<(), String> {
    let mut values: Vec<_> = paths
        .iter()
        .map(|path| sys::mpv_node {
            u: sys::mpv_node__bindgen_ty_1 { string: path.as_ptr().cast_mut() },
            format: sys::mpv_format_MPV_FORMAT_STRING,
        })
        .collect();
    let mut list = sys::mpv_node_list {
        num: values.len() as i32,
        values: values.as_mut_ptr(),
        keys: ptr::null_mut(),
    };
    let mut node = sys::mpv_node {
        u: sys::mpv_node__bindgen_ty_1 { list: &mut list },
        format: sys::mpv_format_MPV_FORMAT_NODE_ARRAY,
    };
    check(unsafe {
        sys::mpv_set_property(
            mpv.ctx.as_ptr(),
            c"glsl-shaders".as_ptr(),
            sys::mpv_format_MPV_FORMAT_NODE,
            ptr::from_mut(&mut node).cast(),
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests;
