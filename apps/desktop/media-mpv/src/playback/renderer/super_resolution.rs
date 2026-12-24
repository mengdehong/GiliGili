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

#[derive(Default)]
struct Startup {
    candidate: Option<(Pipeline, [u32; 2])>,
    first: Option<Instant>,
    last: Option<Instant>,
    job: Option<thread::JoinHandle<Result<Prepared, String>>>,
    stale: bool,
}

impl Startup {
    fn reset(&mut self) {
        self.candidate = None;
        self.first = None;
        self.last = None;
        if self.job.as_ref().is_some_and(thread::JoinHandle::is_finished) {
            self.job = None;
        }
        self.stale = self.job.is_some();
    }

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

    fn stable(&mut self, pipeline: Pipeline, size: [u32; 2]) -> bool {
        if self.candidate != Some((pipeline, size)) {
            self.reset();
            self.candidate = Some((pipeline, size));
        }
        self.first
            .zip(self.last)
            .is_some_and(|(first, last)| last.duration_since(first) >= Duration::from_millis(500))
    }
}

pub(in crate::playback) struct SuperResolutionState {
    startup: Startup,
    pub progressive: bool,
    pub fps: Option<f64>,
    pub available: bool,
    pub status: Enhancement,
    pub monitor: PerformanceMonitor,
    shaders: Option<Shaders>,
    #[cfg(not(target_os = "macos"))]
    prepared: Option<Prepared>,
    submitted: Option<Pipeline>,
    submitted_size: Option<[u32; 2]>,
    source: Option<[u32; 2]>,
    caps: Capabilities,
    compute: bool,
    basic_only: bool,
    pub(in crate::playback) hdr: HdrOutput,
    pub(super) presentation: video_frame::Presentation,
    pub(super) pq: bool,
}

impl SuperResolutionState {
    pub fn new(mode: SuperResolution, available: bool, compute: bool) -> Self {
        let mut this = Self {
            startup: Startup::default(),
            progressive: false,
            fps: None,
            available,
            status: Enhancement::default(),
            monitor: PerformanceMonitor::default(),
            shaders: None,
            #[cfg(not(target_os = "macos"))]
            prepared: None,
            submitted: None,
            submitted_size: None,
            source: None,
            caps: Capabilities::default(),
            compute,
            basic_only: false,
            hdr: HdrOutput::default(),
            presentation: Default::default(),
            pq: false,
        };
        this.request(mode);
        this
    }

    pub fn request(&mut self, mode: SuperResolution) {
        self.basic_only = false;
        self.status = Enhancement {
            pipeline: None,
            requested: mode,
            selected: mode,
            state: if mode == SuperResolution::Off {
                EnhancementState::Off
            } else if self.available {
                EnhancementState::Pending
            } else {
                EnhancementState::Unavailable
            },
        };
        self.invalidate();
    }

    pub fn interrupt(&mut self) {
        self.startup.reset();
        self.monitor = PerformanceMonitor::default();
    }

    pub fn delivered(&mut self, now: Instant) -> bool {
        if self.status.state == EnhancementState::Pending {
            self.startup.delivered(now, self.fps);
        }
        self.status.pipeline.is_some() && self.monitor.frame_overloaded(now, self.fps)
    }

    pub fn invalidate(&mut self) {
        self.interrupt();
        if !self.active() {
            self.submitted_size = None;
        }
        self.source = None;
        self.caps.range = None;
        self.caps.apple_unavailable = false;
    }

    pub fn downgrade(&mut self) {
        self.status.selected = match self.submitted {
            Some(Pipeline::Preset(SuperResolution::Fsrcnnx) | Pipeline::Cas) => SuperResolution::Off,
            _ => self.status.selected.lighter(),
        };
        #[cfg(target_os = "macos")]
        if self.caps.native_filters && self.status.selected == SuperResolution::Eco {
            self.status.selected = SuperResolution::Off;
        }
        self.status.pipeline = None;
        self.status.state = EnhancementState::Pending;
    }

    pub fn active(&self) -> bool {
        self.submitted.is_some_and(Pipeline::uses_mpv)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn native_mode(&self) -> Option<Mode> {
        Self::mode(self.submitted)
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
        self.active() && self.shaders.as_ref().is_some_and(Shaders::drain_errors)
    }

    pub fn fallback(&mut self, mpv: &Mpv, _size: [u32; 2], _limit: u32) -> Result<(), String> {
        self.monitor = PerformanceMonitor::default();
        #[cfg(target_os = "macos")]
        if self.status.selected == SuperResolution::Automatic {
            match self.submitted {
                Some(Pipeline::Preset(SuperResolution::Apple)) => {
                    self.caps.apple_unavailable = true;
                    let (state, pipeline) =
                        self.caps.select(self.status.selected, self.source, _size, _limit);
                    self.status.state = state;
                    self.status.pipeline = pipeline;
                    self.submitted = pipeline;
                    return Ok(());
                }
                Some(Pipeline::Spatial(_)) => {
                    self.submitted = None;
                    self.status.pipeline = None;
                    self.status.state = EnhancementState::Failed;
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(basic) = self
            .submitted
            .filter(|pipeline| pipeline.uses_mpv())
            .and_then(Pipeline::basic)
            && self.apply(mpv, Some(basic)).is_ok()
        {
            eprintln!("扩展超分着色器加载失败，已切换到 {}", basic.label());
            self.basic_only = true;
            self.submitted = Some(basic);
            self.status.pipeline = self.submitted;
            self.status.state = EnhancementState::Recovered;
            return Ok(());
        }
        eprintln!("超分着色器加载失败（{}），已回退到原画", self.status.selected.label());
        self.status.state = EnhancementState::Failed;
        self.status.pipeline = None;
        if self.active() {
            self.apply(mpv, None)?;
        }
        self.submitted = None;
        Ok(())
    }

    fn prepare(
        &mut self,
        renderer: &mut super::NativeRenderer<'_>,
        pipeline: Pipeline,
        size: [u32; 2],
    ) -> Result<bool, String> {
        if !self.startup.stable(pipeline, size) {
            return Ok(false);
        }
        if self.startup.job.as_ref().is_some_and(|job| !job.is_finished()) {
            return Ok(false);
        }
        if let Some(job) = self.startup.job.take()
            && !self.startup.stale
        {
            let prepared = job.join().map_err(|_| "超分准备线程异常退出")??;
            #[cfg(target_os = "macos")]
            {
                if PerformanceMonitor::probe_overloaded(prepared.samples, self.fps) {
                    self.downgrade();
                    self.startup.reset();
                    return Ok(false);
                }
                renderer.activate(prepared);
            }
            #[cfg(not(target_os = "macos"))]
            {
                self.prepared = Some(prepared);
            }
            return Ok(true);
        }
        #[cfg(target_os = "macos")]
        let Some(task) = Self::mode(Some(pipeline)).and_then(|mode| renderer.preparation(mode, size))
        else {
            return Ok(true);
        };
        #[cfg(not(target_os = "macos"))]
        let task = {
            let _ = renderer;
            let compute = self.compute;
            move || {
                let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
                let paths = Shaders::write_paths(&directory, pipeline, compute)?;
                Ok(Prepared { directory, paths })
            }
        };
        self.startup.stale = false;
        self.startup.job = Some(
            thread::Builder::new()
                .name("video-enhancement".into())
                .spawn(task)
                .map_err(|e| e.to_string())?,
        );
        Ok(false)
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
        if self.status.state == EnhancementState::Failed {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        {
            self.caps.native_filters = native;
        }
        let (state, mut next) = self.caps.select(self.status.selected, self.source, size, limit);
        self.status.state = state;
        if self.basic_only
            && let Some(basic) = next.and_then(Pipeline::basic)
        {
            self.status.state = EnhancementState::Recovered;
            next = Some(basic);
        }
        let resource_size = match next {
            Some(Pipeline::MetalFsr) => Some(size),
            Some(_) => self.source,
            None => None,
        };
        if let Some(pipeline) = next
            && self.progressive
            && (next != self.submitted || self.submitted_size != resource_size)
            && !matches!(pipeline, Pipeline::Bilinear | Pipeline::D3d11)
        {
            match self.prepare(renderer, pipeline, size) {
                Ok(true) => self.startup.reset(),
                Ok(false) => {
                    self.status.state = EnhancementState::Pending;
                    next = None;
                }
                Err(error) => {
                    eprintln!("超分准备失败（{error}）");
                    self.downgrade();
                    self.startup.reset();
                    next = None;
                }
            }
        } else {
            self.startup.reset();
        }
        self.submitted_size = next.and(resource_size);
        self.status.pipeline = next;
        if next == self.submitted {
            return Ok(false);
        }
        self.monitor = PerformanceMonitor::default();
        let previous = std::mem::replace(&mut self.submitted, next);
        if (self.active() || previous.is_some_and(Pipeline::uses_mpv))
            && let Err(error) = self.apply(mpv, next.filter(|p| p.uses_mpv()))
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
        let next = media_output::presentation(self.caps, hdr, self.submitted);
        let pq =
            next.range == video_frame::VideoRange::Pq && self.caps.backend != FrameBackend::CoreVideo;
        let changed = next != self.presentation || pq != self.pq;
        if pq != self.pq {
            configure_color(mpv, pq)?;
            self.pq = pq;
        }
        self.presentation = next;
        let size = self.caps.render_size(self.submitted, self.source, size);
        Ok((size, changed))
    }

    fn apply(&mut self, mpv: &Mpv, pipeline: Option<Pipeline>) -> Result<(), String> {
        let Some(pipeline) = pipeline else {
            return submit(mpv, &[]);
        };
        #[cfg(not(target_os = "macos"))]
        if let Some(prepared) = self.prepared.take() {
            if let Some(shaders) = &mut self.shaders {
                shaders.drain_errors();
                shaders.directory = prepared.directory;
            } else {
                self.shaders = Some(Shaders::with_directory(mpv, prepared.directory)?);
            }
            return submit(mpv, &prepared.paths);
        }
        let shaders = match &mut self.shaders {
            Some(shaders) => {
                shaders.drain_errors();
                shaders
            }
            None => self.shaders.insert(Shaders::new(mpv)?),
        };
        let paths = shaders.paths(pipeline, self.compute)?;
        submit(mpv, &paths)
    }
}

pub(super) fn configure_color(mpv: &Mpv, pq: bool) -> Result<(), String> {
    for (key, value) in [
        ("target-prim", "bt.2020"),
        ("target-trc", "pq"),
        ("target-peak", "1000"),
    ] {
        mpv.set_property(key, if pq { value } else { "auto" })
            .map_err(|e| format!("{key}: {e}"))?;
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
