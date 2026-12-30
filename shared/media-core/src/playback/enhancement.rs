use std::time::Duration;

use crate::time::Instant;

use serde::{Deserialize, Serialize};

use super::PlaybackStats;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnhancementTier {
    Performance,
    Quality,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnhancementPreset {
    Original,
    Anime(EnhancementTier),
    General(EnhancementTier),
}

impl EnhancementPreset {
    pub fn mode(self) -> SuperResolution {
        use EnhancementTier::*;
        match self {
            Self::Original => SuperResolution::Off,
            Self::Anime(Quality) => SuperResolution::Anime4kM,
            Self::Anime(Performance) => SuperResolution::Anime4kS,
            Self::General(Performance) => SuperResolution::Fsrcnnx,
            Self::General(Quality) => SuperResolution::ArtCnnC4F16,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HdrOutput {
    Off,
    #[default]
    Auto,
    Expand,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SuperResolution {
    #[default]
    Off,
    Automatic,
    Apple,
    Fsr,
    Fsrcnnx,
    Eco,
    ArtCnnC4F16,
    Anime4kS,
    Anime4kM,
    ClassicAnime(EnhancementTier),
}

impl SuperResolution {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "原画",
            Self::Automatic => "自动",
            Self::Apple => "Apple 低延迟",
            Self::Fsr => "AMD FSR 1.0",
            Self::Fsrcnnx => "通用 · 性能",
            Self::Eco => "省电",
            Self::ArtCnnC4F16 => "通用 · 质量",
            Self::Anime4kS => "番剧 · 性能",
            Self::Anime4kM => "番剧 · 质量",
            Self::ClassicAnime(EnhancementTier::Performance) => "老番修复 · 性能",
            Self::ClassicAnime(EnhancementTier::Quality) => "老番修复 · 质量",
        }
    }

    pub fn lighter(self) -> Self {
        match self {
            Self::ClassicAnime(EnhancementTier::Quality) => {
                Self::ClassicAnime(EnhancementTier::Performance)
            }
            Self::ClassicAnime(EnhancementTier::Performance) => Self::Off,
            Self::Anime4kM => Self::Anime4kS,
            Self::ArtCnnC4F16 => Self::Fsrcnnx,
            Self::Fsrcnnx => Self::Off,
            Self::Automatic | Self::Fsr => Self::Eco,
            Self::Apple | Self::Anime4kS | Self::Eco | Self::Off => Self::Off,
        }
    }

    pub fn fits(self, source: [u32; 2], output: [u32; 2], limit: u32) -> bool {
        if output.into_iter().any(|axis| axis > limit) {
            return false;
        }
        let doubled =
            matches!(self, Self::Anime4kS | Self::Anime4kM | Self::Fsrcnnx | Self::ArtCnnC4F16);
        !doubled || source.into_iter().all(|axis| axis <= limit / 2)
    }

    pub fn needs_upscale(self, source: [u32; 2], output: [u32; 2]) -> bool {
        let mut axes = source.into_iter().zip(output);
        match self {
            Self::Off => false,
            Self::Automatic | Self::Apple | Self::Eco | Self::Fsr => {
                axes.all(|(input, target)| input > 0 && target > input)
            }
            _ => source != output && axes.all(|(input, target)| input > 0 && target >= input),
        }
    }
}

pub fn fit_video(size: [u32; 2], bounds: [u32; 2]) -> [u32; 2] {
    let [width, height] = size.map(|axis| u64::from(axis.max(1)));
    let [bound_w, bound_h] = bounds.map(u64::from);
    if bound_w == 0 || bound_h == 0 {
        return [width as u32, height as u32];
    }
    if width * bound_h > height * bound_w {
        [bound_w as u32, (height * bound_w / width).max(1) as u32]
    } else {
        [(width * bound_h / height).max(1) as u32, bound_h as u32]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnimeRestore {
    pub tier: EnhancementTier,
    pub downscale: Option<[u32; 2]>,
    pub upscale: bool,
}

impl AnimeRestore {
    pub fn native(tier: EnhancementTier) -> Self {
        Self { tier, downscale: None, upscale: false }
    }

    fn classic(tier: EnhancementTier, source: [u32; 2], target: [u32; 2]) -> Self {
        let bounds = if source[0] >= source[1] {
            [1280, 720]
        } else {
            [720, 1280]
        };
        let downscale = source
            .into_iter()
            .zip(bounds)
            .any(|(v, max)| v > max)
            .then(|| fit_video(source, bounds).map(|v| v.next_multiple_of(2)));
        let upscale =
            SuperResolution::ClassicAnime(tier).needs_upscale(downscale.unwrap_or(source), target);
        Self { tier, downscale, upscale }
    }

    pub fn output_size(self, source: [u32; 2]) -> [u32; 2] {
        let input = self.downscale.unwrap_or(source);
        if self.upscale {
            input.map(|v| v.saturating_mul(2))
        } else {
            input
        }
    }

    fn label(self) -> &'static str {
        match (self.tier, self.upscale) {
            (EnhancementTier::Performance, false) => "Anime4K Restore Soft S",
            (EnhancementTier::Quality, false) => "Anime4K Restore M",
            (EnhancementTier::Performance, true) => "Anime4K Restore Soft S + Upscale ×2 S",
            (EnhancementTier::Quality, true) => "Anime4K Restore M + Upscale ×2 M",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnhancementPipeline {
    D3d11,
    Bilinear,
    Preset(SuperResolution),
    FsrcnnxCfl,
    ArtCnnCfl,
    Anime4kSCfl,
    Anime4kMCfl,
    MetalFsrcnnx,
    MetalArtCnn,
    MetalFsr,
    Cas,
    CasDeband,
    CasCflDeband,
    MetalCas(EnhancementTier),
    Anime4kRestore(AnimeRestore),
    Anime4kRestoreS { upscale: bool },
    MetalAnime4kRestore(AnimeRestore),
    MobileFsr(EnhancementTier),
    MetalAnime4kS,
    MetalAnime4kM,
    Spatial([u32; 2]),
}

impl EnhancementPipeline {
    pub fn adaptive(source: [u32; 2], target: [u32; 2]) -> Option<Self> {
        if source.into_iter().zip(target).any(|(s, t)| s == 0 || t <= s) {
            return None;
        }
        let short = source[0].min(source[1]);
        let long = source[0].max(source[1]);
        if long > 1920 || short > 1080 {
            return None;
        }
        if short <= 540 && long <= 960 {
            return Some(Self::Preset(SuperResolution::Apple));
        }
        if short <= 720 {
            let [w, h] = source.map(|v| v * 3 / 2);
            return Some(Self::Spatial([target[0].min(w), target[1].min(h)]));
        }
        Some(Self::Spatial(target))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Preset(SuperResolution::Fsrcnnx) => "FSRCNNX 8",
            Self::D3d11 => "D3D11 自适应锐化",
            Self::Bilinear => "双线性缩放",
            Self::Preset(SuperResolution::Anime4kM) => "Anime4K ×2 M",
            Self::Preset(SuperResolution::Anime4kS) => "Anime4K ×2 S",
            Self::Preset(SuperResolution::ArtCnnC4F16) => "ArtCNN C4F16",
            Self::Preset(mode) => mode.label(),
            Self::MetalFsr => "Metal FSR 1.0",
            Self::Cas | Self::MetalCas(EnhancementTier::Performance) => "CAS",
            Self::CasDeband => "CAS + 弱去色带",
            Self::CasCflDeband | Self::MetalCas(EnhancementTier::Quality) => "CfL + CAS + 弱去色带",
            Self::MetalFsrcnnx | Self::FsrcnnxCfl => "FSRCNNX 8 + CfL",
            Self::MetalArtCnn | Self::ArtCnnCfl => "ArtCNN C4F16 + CfL",
            Self::Anime4kRestore(plan) | Self::MetalAnime4kRestore(plan) => plan.label(),
            Self::Anime4kRestoreS { upscale: false } => "Anime4K Restore S",
            Self::Anime4kRestoreS { upscale: true } => "Anime4K Restore S + Upscale ×2 S",
            Self::MobileFsr(EnhancementTier::Performance) => "AMD FSR 1.0 · 均衡",
            Self::MobileFsr(EnhancementTier::Quality) => "AMD FSR 1.0 · 锐利",
            Self::MetalAnime4kS | Self::Anime4kSCfl => "Anime4K ×2 S + CfL",
            Self::Spatial(_) => "Metal 空间缩放",
            Self::MetalAnime4kM | Self::Anime4kMCfl => "Anime4K ×2 M + CfL",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameBackend {
    #[default]
    Pixels,
    CoreVideo,
    D3d11,
    DmaBuf,
}

#[derive(Clone, Copy, Default)]
pub struct VideoCapabilities {
    pub backend: FrameBackend,
    pub native_filters: bool,
    pub apple_unavailable: bool,
    pub chroma: bool,
    pub rgb: bool,
    pub bit_depth: Option<u8>,
    pub range: Option<super::DynamicRange>,
}

impl VideoCapabilities {
    pub fn render_size(
        self,
        pipeline: Option<EnhancementPipeline>,
        source: Option<[u32; 2]>,
        size: [u32; 2],
    ) -> [u32; 2] {
        let Some([w, h]) = source else {
            return size;
        };
        if self.backend == FrameBackend::Pixels || w == 0 || h == 0 {
            return size;
        }
        let [width, height] = size;
        let aspect_error = (u64::from(w) * u64::from(height)).abs_diff(u64::from(h) * u64::from(width));
        if matches!(
            pipeline,
            None | Some(EnhancementPipeline::D3d11 | EnhancementPipeline::Bilinear)
        ) && w <= width
            && h <= height
            && aspect_error <= u64::from(w.max(h))
        {
            [w, h]
        } else {
            size
        }
    }

    pub fn pipeline(self, mode: SuperResolution) -> EnhancementPipeline {
        use EnhancementPipeline::*;
        use SuperResolution::*;
        match mode {
            Automatic => match self.backend {
                FrameBackend::D3d11 => D3d11,
                FrameBackend::CoreVideo | FrameBackend::DmaBuf | FrameBackend::Pixels => Preset(Fsr),
            },
            Eco => Bilinear,
            ArtCnnC4F16 if self.chroma => ArtCnnCfl,
            Fsrcnnx if self.chroma => FsrcnnxCfl,
            Anime4kS if self.chroma => Anime4kSCfl,
            Anime4kM if self.chroma => Anime4kMCfl,
            _ => Preset(mode),
        }
    }

    pub fn select(
        self,
        mode: SuperResolution,
        source: Option<[u32; 2]>,
        size: [u32; 2],
        limit: u32,
    ) -> (EnhancementState, Option<EnhancementPipeline>) {
        use EnhancementPipeline as Pipeline;
        use EnhancementState::*;
        use EnhancementTier::{Performance, Quality};
        use SuperResolution as Mode;
        if mode == Mode::Off {
            return (Off, None);
        }
        let Some(source) = source else {
            return (Pending, None);
        };
        let short = source[0].min(source[1]);
        let long = source[0].max(source[1]);
        let sdr = matches!(self.range, None | Some(super::DynamicRange::Sdr));
        let native = self.backend == FrameBackend::CoreVideo;
        let upscale = mode.needs_upscale(source, size);
        let restore = short >= 1080 || !upscale;
        let above_4k = long > 3840 || short > 2160;
        let anime = |plan: AnimeRestore| {
            let pipeline = if native {
                Pipeline::MetalAnime4kRestore(plan)
            } else {
                Pipeline::Anime4kRestore(plan)
            };
            (pipeline, plan.output_size(source))
        };
        let repair = match mode {
            Mode::Anime4kS | Mode::Anime4kM if above_4k => {
                return (Direct, None);
            }
            Mode::ClassicAnime(_) if !sdr => return (Direct, None),
            Mode::ClassicAnime(tier) => Some(anime(AnimeRestore::classic(tier, source, size))),
            Mode::Anime4kS if restore => Some(anime(AnimeRestore::native(Performance))),
            Mode::Anime4kM if restore => Some(anime(AnimeRestore::native(Quality))),
            Mode::Fsrcnnx | Mode::ArtCnnC4F16 if restore => {
                if !sdr || above_4k {
                    return (Direct, None);
                }
                if self.rgb {
                    return (Unavailable, None);
                }
                let tier = if mode == Mode::Fsrcnnx {
                    Performance
                } else {
                    Quality
                };
                let pipeline = match tier {
                    _ if native => Pipeline::MetalCas(tier),
                    Performance => Pipeline::Cas,
                    Quality if self.chroma => Pipeline::CasCflDeband,
                    Quality => Pipeline::CasDeband,
                };
                Some((pipeline, source))
            }
            _ => None,
        };
        if let Some((pipeline, output)) = repair {
            if !sdr
                || short == 0
                || long > limit
                || size.into_iter().chain(output).any(|v| v == 0 || v > limit)
                || native && (!self.native_filters || self.bit_depth.is_some_and(|depth| depth != 8))
            {
                return (Unavailable, None);
            }
            return (Submitted, Some(pipeline));
        }
        if !upscale {
            return (Bypassed, None);
        }
        if !mode.fits(source, size, limit)
            || self.rgb && matches!(mode, Mode::ArtCnnC4F16 | Mode::Fsrcnnx)
        {
            return (Unavailable, None);
        }
        if native {
            use super::DynamicRange::{DolbyVision, Hdr10, Pq};
            if mode == Mode::Eco {
                return (Submitted, Some(Pipeline::Bilinear));
            }
            if !self.native_filters {
                return (Unavailable, None);
            }
            if mode == Mode::Automatic && matches!(self.range, Some(Pq | Hdr10 | DolbyVision { .. })) {
                return (Direct, None);
            }
            if self.bit_depth.is_some_and(|depth| depth != 8) || !sdr {
                return (Unavailable, None);
            }
            let pipeline = match mode {
                Mode::Automatic => match Pipeline::adaptive(source, size) {
                    Some(Pipeline::Preset(Mode::Apple)) if self.apple_unavailable => {
                        Pipeline::Spatial(size)
                    }
                    Some(pipeline) => pipeline,
                    None => return (Bypassed, None),
                },
                Mode::Apple => Pipeline::Preset(Mode::Apple),
                Mode::Fsr => Pipeline::MetalFsr,
                _ if source[0].max(source[1]) > 4096
                    || u64::from(source[0]) * u64::from(source[1]) > 1920 * 1080 =>
                {
                    return (Recovered, Some(Pipeline::Spatial(size)));
                }
                Mode::Fsrcnnx => Pipeline::MetalFsrcnnx,
                Mode::ArtCnnC4F16 => Pipeline::MetalArtCnn,
                Mode::Anime4kS => Pipeline::MetalAnime4kS,
                Mode::Anime4kM => Pipeline::MetalAnime4kM,
                Mode::Off | Mode::Eco | Mode::ClassicAnime(_) => return (Bypassed, None),
            };
            return (Submitted, Some(pipeline));
        }
        let mode = match mode {
            Mode::Apple => return (Unavailable, None),
            Mode::Automatic
                if self.backend == FrameBackend::D3d11
                    && !self.rgb
                    && Mode::Fsrcnnx.fits(source, size, limit)
                    && source.into_iter().zip(size).all(|(n, out)| out >= n.saturating_mul(2)) =>
            {
                Mode::Fsrcnnx
            }
            other => other,
        };
        (Submitted, Some(self.pipeline(mode)))
    }
}

impl EnhancementPipeline {
    pub fn basic(self) -> Option<Self> {
        use SuperResolution::*;
        match self {
            Self::CasCflDeband | Self::CasDeband => Some(Self::Cas),
            Self::FsrcnnxCfl | Self::ArtCnnCfl | Self::Preset(ArtCnnC4F16) => {
                Some(Self::Preset(Fsrcnnx))
            }
            Self::MetalAnime4kS | Self::Anime4kSCfl => Some(Self::Preset(Anime4kS)),
            Self::MetalAnime4kM | Self::Anime4kMCfl => Some(Self::Preset(Anime4kM)),
            _ => None,
        }
    }

    pub fn uses_mpv(self) -> bool {
        !matches!(
            self,
            Self::D3d11
                | Self::Bilinear
                | Self::Spatial(_)
                | Self::MetalFsr
                | Self::MetalCas(_)
                | Self::MetalFsrcnnx
                | Self::MetalArtCnn
                | Self::MetalAnime4kRestore(_)
                | Self::MetalAnime4kM
                | Self::MetalAnime4kS
                | Self::Preset(SuperResolution::Apple)
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Enhancement {
    pub requested: SuperResolution,
    pub selected: SuperResolution,
    pub state: EnhancementState,
    pub pipeline: Option<EnhancementPipeline>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EnhancementState {
    #[default]
    Off,
    Pending,
    Submitted,
    Recovered,
    Bypassed,
    Direct,
    Unavailable,
    Failed,
}

#[derive(Default)]
pub struct PerformanceMonitor {
    previous: Option<(Instant, Option<u64>)>,
    slow: u8,
    last_frame: Option<Instant>,
    late: Duration,
    consecutive: u8,
}

impl PerformanceMonitor {
    pub fn probe_overloaded(samples: [Duration; 3], fps: Option<f64>) -> bool {
        let Some(fps) = fps.filter(|fps| fps.is_finite() && *fps > 0.) else {
            return false;
        };
        samples
            .into_iter()
            .filter(|time| time.as_secs_f64() * fps > 1.1)
            .count()
            >= 2
    }

    pub fn frame_overloaded(&mut self, now: Instant, fps: Option<f64>) -> bool {
        let elapsed = self
            .last_frame
            .replace(now)
            .map(|last| now.saturating_duration_since(last));
        if let Some((elapsed, fps)) = elapsed.zip(fps)
            && fps.is_finite()
            && elapsed.as_secs_f64() * fps > 1.5
        {
            self.late += elapsed.min(Duration::from_millis(150));
            self.consecutive = self.consecutive.saturating_add(1);
            if self.consecutive >= 3 && self.late >= Duration::from_millis(350) {
                *self = Self::default();
                return true;
            }
        } else {
            self.late = Duration::ZERO;
            self.consecutive = 0;
        }
        false
    }

    pub fn overloaded(&mut self, now: Instant, stats: &PlaybackStats, fps: Option<f64>) -> bool {
        let drops = stats.output_dropped_frames;
        let Some((last, previous)) = self.previous else {
            self.previous = Some((now, drops));
            return false;
        };
        let elapsed = now.saturating_duration_since(last);
        if elapsed < Duration::from_secs(1) {
            return false;
        }
        self.previous = Some((now, drops));
        if elapsed > Duration::from_secs(3) || drops < previous {
            self.slow = 0;
            return false;
        }
        let expected = fps.filter(|v| v.is_finite() && *v > 0.);
        let missed = drops.zip(previous).map_or(0, |(n, old)| n.saturating_sub(old));
        let dropping =
            missed >= 2 && missed as f64 >= expected.unwrap_or(30.) * elapsed.as_secs_f64() * 0.05;
        let slow = stats
            .render_fps
            .zip(expected)
            .is_some_and(|(actual, target)| actual > 0. && actual < target * 0.85);
        self.slow = if dropping || slow { self.slow + 1 } else { 0 };
        if self.slow < 3 {
            return false;
        }
        *self = Self::default();
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MobilePlatform {
    AndroidGles,
    AppleMetal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MobileDecodePath {
    ZeroCopy,
    CopyBack,
    Software,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MobileEnhancementProfile {
    pub platform: MobilePlatform,
    pub decode: MobileDecodePath,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MobileVideoContext {
    pub source: Option<[u32; 2]>,
    pub output: Option<[u32; 2]>,
    pub effective_fps: Option<f64>,
    pub range: Option<super::DynamicRange>,
    pub bit_depth: Option<u8>,
    pub rgb: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MobileBudget {
    Software,
    CopyBack,
    ZeroCopy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SourceTier {
    Low,
    Hd720,
    FullHd1080,
}

impl MobileEnhancementProfile {
    const REPAIR_MIN_SCALE: f64 = 0.90;
    const UPSCALE_THRESHOLD: f64 = 1.05;
    const STANDARD_FPS_CEILING: f64 = 36.0;
    const MAX_EFFECTIVE_FPS: f64 = 75.0;
    const PREOPEN_MAX_FPS: f64 = 65.0;

    pub fn prefers_gpu_output(
        mode: SuperResolution,
        source_height: Option<u32>,
        source_fps: Option<f64>,
        hdr_content: bool,
    ) -> bool {
        if mode == SuperResolution::Off || hdr_content {
            return false;
        }
        if source_height.is_some_and(|height| height > 1080) {
            return false;
        }
        if source_fps.is_some_and(|fps| fps.is_finite() && fps > Self::PREOPEN_MAX_FPS) {
            return false;
        }
        true
    }

    fn budget(self) -> MobileBudget {
        match (self.platform, self.decode) {
            (_, MobileDecodePath::Software) => MobileBudget::Software,
            (MobilePlatform::AppleMetal, MobileDecodePath::ZeroCopy) => MobileBudget::ZeroCopy,
            (MobilePlatform::AndroidGles, _)
            | (MobilePlatform::AppleMetal, MobileDecodePath::CopyBack) => MobileBudget::CopyBack,
        }
    }

    pub fn lighter(pipeline: EnhancementPipeline, rgb: bool) -> Option<EnhancementPipeline> {
        use EnhancementPipeline as P;
        use EnhancementTier::{Performance, Quality};
        use SuperResolution as M;
        let next = match pipeline {
            P::Anime4kRestore(plan) if plan.tier == Quality => {
                Some(P::Anime4kRestoreS { upscale: plan.upscale })
            }
            P::Anime4kRestoreS { upscale } => Some(P::Anime4kRestore(AnimeRestore {
                tier: Performance,
                downscale: None,
                upscale,
            })),
            P::Anime4kRestore(plan) if plan.upscale => Some(P::Preset(M::Anime4kS)),
            P::Anime4kMCfl => Some(P::Preset(M::Anime4kM)),
            P::Preset(M::Anime4kM) => Some(P::Preset(M::Anime4kS)),
            P::FsrcnnxCfl => Some(P::Preset(M::Fsrcnnx)),
            P::Preset(M::Fsrcnnx) => Some(P::MobileFsr(Quality)),
            P::Preset(M::Anime4kS) => Some(P::MobileFsr(Performance)),
            P::MobileFsr(Quality) => Some(P::MobileFsr(Performance)),
            P::CasCflDeband => Some(P::CasDeband),
            P::Anime4kRestore(_) | P::MobileFsr(Performance) | P::Preset(M::Fsr) | P::CasDeband => {
                if rgb { None } else { Some(P::Cas) }
            }
            P::Cas => None,
            _ => None,
        };
        if rgb && matches!(next, Some(P::Cas | P::CasDeband | P::CasCflDeband | P::Preset(M::Fsrcnnx))) {
            None
        } else {
            next
        }
    }

    pub fn select(
        self,
        mode: SuperResolution,
        ctx: MobileVideoContext,
        demotions: u8,
    ) -> (EnhancementState, Option<EnhancementPipeline>) {
        use EnhancementPipeline as P;
        use EnhancementState::*;
        use EnhancementTier::{Performance, Quality};
        use SuperResolution as M;

        if mode == M::Off {
            return (Off, None);
        }
        let Some(source) = ctx.source else {
            return (Pending, None);
        };
        let short = source[0].min(source[1]);
        let long = source[0].max(source[1]);
        if short == 0 || long == 0 {
            return (Unavailable, None);
        }
        let sdr = matches!(ctx.range, None | Some(super::DynamicRange::Sdr));
        if !sdr || ctx.bit_depth.is_some_and(|depth| depth > 8) {
            return (Direct, None);
        }
        if short > 1080 || long > 1920 {
            return (Direct, None);
        }
        let fps = ctx.effective_fps.filter(|v| v.is_finite() && *v > 0.).unwrap_or(30.);
        if fps > Self::MAX_EFFECTIVE_FPS {
            return (Bypassed, None);
        }
        let Some(output) = ctx.output.filter(|[w, h]| *w > 0 && *h > 0) else {
            return (Pending, None);
        };
        let fitted = fit_video(source, output);
        let scale = (f64::from(fitted[0]) / f64::from(source[0]))
            .min(f64::from(fitted[1]) / f64::from(source[1]));
        let source_tier = if short <= 540 && long <= 960 {
            SourceTier::Low
        } else if short <= 720 && long <= 1280 {
            SourceTier::Hd720
        } else {
            SourceTier::FullHd1080
        };
        let needs_upscale = scale > Self::UPSCALE_THRESHOLD;
        let allow_native_repair =
            source_tier == SourceTier::FullHd1080 && scale >= Self::REPAIR_MIN_SCALE;
        if !needs_upscale && !allow_native_repair {
            return (Bypassed, None);
        }

        let high_fps = fps > Self::STANDARD_FPS_CEILING;
        let restore_soft_s = P::Anime4kRestore(AnimeRestore::native(Performance));
        let restore_s = P::Anime4kRestoreS { upscale: false };
        let restore_m = P::Anime4kRestore(AnimeRestore::native(Quality));
        let restore_up_soft_s =
            P::Anime4kRestore(AnimeRestore { tier: Performance, downscale: None, upscale: true });
        let restore_up_s = P::Anime4kRestoreS { upscale: true };
        let restore_up_m =
            P::Anime4kRestore(AnimeRestore { tier: Quality, downscale: None, upscale: true });
        let fsr_perf = P::MobileFsr(Performance);
        let fsr_qual = P::MobileFsr(Quality);
        let mut pipeline = match (self.budget(), source_tier, high_fps, mode) {
            (MobileBudget::Software, SourceTier::FullHd1080, _, _) => None,
            (MobileBudget::Software, SourceTier::Hd720, true, M::Anime4kM | M::ArtCnnC4F16) => {
                Some(P::Cas)
            }
            (MobileBudget::Software, SourceTier::Hd720, true, _) => None,
            (
                MobileBudget::Software,
                SourceTier::Hd720,
                false,
                M::Anime4kM | M::ArtCnnC4F16 | M::Fsr,
            ) => Some(fsr_perf),
            (MobileBudget::Software, SourceTier::Hd720, false, M::Anime4kS | M::Fsrcnnx) => Some(P::Cas),
            (MobileBudget::Software, SourceTier::Low, true, M::Anime4kM) => Some(fsr_perf),
            (
                MobileBudget::Software,
                SourceTier::Low,
                true,
                M::Anime4kS | M::ArtCnnC4F16 | M::Fsrcnnx | M::Fsr,
            ) => Some(P::Cas),
            (MobileBudget::Software, SourceTier::Low, false, M::Anime4kM) => {
                Some(P::Preset(M::Anime4kS))
            }
            (MobileBudget::Software, SourceTier::Low, false, M::Anime4kS | M::ArtCnnC4F16 | M::Fsr) => {
                Some(fsr_perf)
            }
            (MobileBudget::Software, SourceTier::Low, false, M::Fsrcnnx) => Some(P::Cas),

            (
                MobileBudget::CopyBack,
                SourceTier::FullHd1080,
                true,
                M::Anime4kM | M::ArtCnnC4F16 | M::Fsr,
            ) => Some(fsr_perf),
            (MobileBudget::CopyBack, SourceTier::FullHd1080, true, M::Anime4kS | M::Fsrcnnx) => {
                Some(P::Cas)
            }
            (MobileBudget::CopyBack, SourceTier::FullHd1080, false, M::Anime4kM) => Some(restore_s),
            (MobileBudget::CopyBack, SourceTier::FullHd1080, false, M::Anime4kS) => Some(restore_soft_s),
            (MobileBudget::CopyBack, SourceTier::FullHd1080, false, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::CopyBack, SourceTier::FullHd1080, false, M::Fsrcnnx | M::Fsr) => {
                Some(fsr_perf)
            }

            (MobileBudget::CopyBack, SourceTier::Hd720, true, M::Anime4kM) => {
                Some(P::Preset(M::Anime4kS))
            }
            (MobileBudget::CopyBack, SourceTier::Hd720, true, M::Anime4kS | M::ArtCnnC4F16 | M::Fsr) => {
                Some(fsr_perf)
            }
            (MobileBudget::CopyBack, SourceTier::Hd720, true, M::Fsrcnnx) => Some(P::Cas),
            (MobileBudget::CopyBack, SourceTier::Hd720, false, M::Anime4kM) => Some(restore_up_s),
            (MobileBudget::CopyBack, SourceTier::Hd720, false, M::Anime4kS) => Some(restore_up_soft_s),
            (MobileBudget::CopyBack, SourceTier::Hd720, false, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::CopyBack, SourceTier::Hd720, false, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),

            (MobileBudget::CopyBack, SourceTier::Low, true, M::Anime4kM) => Some(restore_up_s),
            (MobileBudget::CopyBack, SourceTier::Low, true, M::Anime4kS) => Some(P::Preset(M::Anime4kS)),
            (MobileBudget::CopyBack, SourceTier::Low, true, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::CopyBack, SourceTier::Low, true, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),
            (MobileBudget::CopyBack, SourceTier::Low, false, M::Anime4kM) => Some(restore_up_m),
            (MobileBudget::CopyBack, SourceTier::Low, false, M::Anime4kS) => Some(restore_up_soft_s),
            (MobileBudget::CopyBack, SourceTier::Low, false, M::ArtCnnC4F16) => {
                Some(P::Preset(M::Fsrcnnx))
            }
            (MobileBudget::CopyBack, SourceTier::Low, false, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),

            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, true, M::Anime4kM) => Some(restore_soft_s),
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, true, M::ArtCnnC4F16 | M::Fsr) => {
                Some(fsr_perf)
            }
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, true, M::Anime4kS | M::Fsrcnnx) => {
                Some(P::Cas)
            }
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, false, M::Anime4kM) => Some(restore_m),
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, false, M::Anime4kS) => Some(restore_soft_s),
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, false, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::ZeroCopy, SourceTier::FullHd1080, false, M::Fsrcnnx | M::Fsr) => {
                Some(fsr_perf)
            }

            (MobileBudget::ZeroCopy, SourceTier::Hd720, true, M::Anime4kM) => Some(restore_up_s),
            (MobileBudget::ZeroCopy, SourceTier::Hd720, true, M::Anime4kS) => {
                Some(P::Preset(M::Anime4kS))
            }
            (MobileBudget::ZeroCopy, SourceTier::Hd720, true, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::ZeroCopy, SourceTier::Hd720, true, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),
            (MobileBudget::ZeroCopy, SourceTier::Hd720, false, M::Anime4kM) => Some(restore_up_s),
            (MobileBudget::ZeroCopy, SourceTier::Hd720, false, M::Anime4kS) => Some(restore_up_soft_s),
            (MobileBudget::ZeroCopy, SourceTier::Hd720, false, M::ArtCnnC4F16) => {
                Some(P::Preset(M::Fsrcnnx))
            }
            (MobileBudget::ZeroCopy, SourceTier::Hd720, false, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),

            (MobileBudget::ZeroCopy, SourceTier::Low, true, M::Anime4kM) => Some(restore_up_s),
            (MobileBudget::ZeroCopy, SourceTier::Low, true, M::Anime4kS) => Some(P::Preset(M::Anime4kS)),
            (MobileBudget::ZeroCopy, SourceTier::Low, true, M::ArtCnnC4F16) => Some(fsr_qual),
            (MobileBudget::ZeroCopy, SourceTier::Low, true, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),
            (MobileBudget::ZeroCopy, SourceTier::Low, false, M::Anime4kM) => Some(restore_up_m),
            (MobileBudget::ZeroCopy, SourceTier::Low, false, M::Anime4kS) => Some(restore_up_soft_s),
            (MobileBudget::ZeroCopy, SourceTier::Low, false, M::ArtCnnC4F16) => {
                Some(P::Preset(M::Fsrcnnx))
            }
            (MobileBudget::ZeroCopy, SourceTier::Low, false, M::Fsrcnnx | M::Fsr) => Some(fsr_perf),

            (_, _, _, M::Off | M::Automatic | M::Apple | M::Eco | M::ClassicAnime(_)) => None,
        };

        if ctx.rgb {
            pipeline = match pipeline {
                Some(P::Preset(M::Fsrcnnx) | P::FsrcnnxCfl) => Some(fsr_qual),
                Some(P::Cas | P::CasDeband | P::CasCflDeband) => None,
                other => other,
            };
        }

        for _ in 0..demotions {
            pipeline = pipeline.and_then(|current| Self::lighter(current, ctx.rgb));
        }

        match pipeline {
            Some(selected) if demotions > 0 => (Recovered, Some(selected)),
            Some(selected) => (Submitted, Some(selected)),
            None => (Bypassed, None),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverloadSeverity {
    None,
    Mild,
    Severe,
}

impl OverloadSeverity {
    pub fn demotion_steps(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Mild => 1,
            Self::Severe => 2,
        }
    }
}

#[derive(Default)]
pub struct MobilePerformanceGuard {
    previous: Option<(Instant, u64)>,
    grace_until: Option<Instant>,
    slow: u8,
}

impl MobilePerformanceGuard {
    pub const DEFAULT_GRACE: Duration = Duration::from_millis(1500);

    pub fn reset(&mut self) {
        self.previous = None;
        self.grace_until = None;
        self.slow = 0;
    }

    pub fn arm_grace(&mut self, now: Instant, duration: Duration) {
        self.previous = None;
        self.grace_until = Some(now + duration);
        self.slow = 0;
    }

    pub fn observe(
        &mut self,
        now: Instant,
        total_dropped: u64,
        actual_fps: Option<f64>,
        expected_fps: Option<f64>,
    ) -> OverloadSeverity {
        if self.grace_until.is_some_and(|until| now < until) {
            self.previous = Some((now, total_dropped));
            self.slow = 0;
            return OverloadSeverity::None;
        }
        self.grace_until = None;
        let Some((last, previous)) = self.previous else {
            self.previous = Some((now, total_dropped));
            return OverloadSeverity::None;
        };
        let elapsed = now.saturating_duration_since(last);
        if elapsed < Duration::from_millis(800) {
            return OverloadSeverity::None;
        }
        self.previous = Some((now, total_dropped));
        if elapsed > Duration::from_secs(4) || total_dropped < previous {
            self.slow = 0;
            return OverloadSeverity::None;
        }
        let expected = expected_fps.filter(|fps| fps.is_finite() && *fps > 0.).unwrap_or(30.);
        let dt = elapsed.as_secs_f64();
        let missed = total_dropped.saturating_sub(previous);
        let severe_drops = missed >= 5 && (missed as f64) >= expected * dt * 0.20;
        let severe_fps = missed >= 3
            && actual_fps.is_some_and(|fps| fps.is_finite() && fps > 0. && fps < expected * 0.65);
        if severe_drops || severe_fps {
            self.arm_grace(now, Self::DEFAULT_GRACE);
            return OverloadSeverity::Severe;
        }
        let mild_drops = missed >= 2 && (missed as f64) >= expected * dt * 0.05;
        let mild_fps = missed >= 1
            && actual_fps.is_some_and(|fps| fps.is_finite() && fps > 0. && fps < expected * 0.85);
        if mild_drops || mild_fps {
            self.slow = self.slow.saturating_add(1);
        } else {
            self.slow = 0;
        }
        if self.slow >= 2 {
            self.arm_grace(now, Self::DEFAULT_GRACE);
            return OverloadSeverity::Mild;
        }
        OverloadSeverity::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_probe_uses_a_majority_and_respects_the_playback_rate() {
        let samples = [18, 20, 80].map(Duration::from_millis);
        assert!(!PerformanceMonitor::probe_overloaded(samples, Some(30.)));
        assert!(PerformanceMonitor::probe_overloaded(samples, Some(60.)));
        assert!(!PerformanceMonitor::probe_overloaded(samples, None));
    }

    #[test]
    fn severe_overload_requires_repeated_late_frames() {
        let mut monitor = PerformanceMonitor::default();
        let mut now = Instant::now();
        for millis in [0, 900, 33, 70, 70, 33, 70, 70, 70, 70] {
            now += Duration::from_millis(millis);
            assert!(!monitor.frame_overloaded(now, Some(30.)));
        }
        assert!(monitor.frame_overloaded(now + Duration::from_millis(70), Some(30.)));
    }

    #[test]
    fn classic_anime_limits_processing_and_scales_from_the_working_size() {
        use EnhancementTier::*;
        use SuperResolution::ClassicAnime;
        for backend in [
            FrameBackend::CoreVideo,
            FrameBackend::D3d11,
            FrameBackend::DmaBuf,
            FrameBackend::Pixels,
        ] {
            let caps = VideoCapabilities {
                backend,
                native_filters: true,
                ..Default::default()
            };
            for tier in [Performance, Quality] {
                for (input, target, downscale, upscale) in [
                    ([854, 480], [1920, 1080], None, true),
                    ([1280, 720], [1280, 720], None, false),
                    ([1280, 720], [2560, 1440], None, true),
                    ([1920, 1080], [1344, 756], Some([1280, 720]), true),
                    ([1920, 1080], [1920, 1080], Some([1280, 720]), true),
                    ([3840, 2160], [960, 540], Some([1280, 720]), false),
                    ([3840, 2160], [3840, 2160], Some([1280, 720]), true),
                    ([1440, 1080], [1440, 1080], Some([960, 720]), true),
                    ([1080, 1920], [1080, 1920], Some([720, 1280]), true),
                    ([2560, 1080], [2560, 1080], Some([1280, 540]), true),
                ] {
                    let plan = AnimeRestore { tier, downscale, upscale };
                    let expected = if backend == FrameBackend::CoreVideo {
                        EnhancementPipeline::MetalAnime4kRestore(plan)
                    } else {
                        EnhancementPipeline::Anime4kRestore(plan)
                    };
                    assert_eq!(
                        caps.select(ClassicAnime(tier), Some(input), target, 4096),
                        (EnhancementState::Submitted, Some(expected))
                    );
                }
            }
            let select = |caps: VideoCapabilities| {
                caps.select(ClassicAnime(Quality), Some([1280, 720]), [1920, 1080], 2048)
            };
            assert_eq!(select(caps), (EnhancementState::Unavailable, None));
            use super::super::DynamicRange::*;
            for range in [Pq, Hdr10, Hlg, DolbyVision { profile: 8, level: None }] {
                assert_eq!(
                    select(VideoCapabilities { range: Some(range), ..caps }),
                    (EnhancementState::Direct, None)
                );
            }
        }
        assert_eq!(ClassicAnime(Quality).lighter(), ClassicAnime(Performance));
        assert_eq!(ClassicAnime(Performance).lighter(), SuperResolution::Off);
    }

    #[test]
    fn anime_restores_hd_sources_independently_of_viewport_size() {
        use EnhancementState::*;
        use SuperResolution::*;
        for backend in [
            FrameBackend::CoreVideo,
            FrameBackend::DmaBuf,
            FrameBackend::D3d11,
            FrameBackend::Pixels,
        ] {
            let caps = VideoCapabilities {
                backend,
                native_filters: true,
                chroma: true,
                ..Default::default()
            };
            let select = |mode, source, size| caps.select(mode, Some(source), size, 4096);
            for (mode, tier) in [
                (Anime4kM, EnhancementTier::Quality),
                (Anime4kS, EnhancementTier::Performance),
            ] {
                let expected = if backend == FrameBackend::CoreVideo {
                    EnhancementPipeline::MetalAnime4kRestore(AnimeRestore::native(tier))
                } else {
                    EnhancementPipeline::Anime4kRestore(AnimeRestore::native(tier))
                };
                assert_eq!(expected.uses_mpv(), backend != FrameBackend::CoreVideo);
                for input in [
                    [1920, 1080],
                    [1440, 1080],
                    [1440, 2560],
                    [3200, 1800],
                    [3840, 2160],
                    [2160, 3840],
                ] {
                    for size in [[960, 540], input, [3840, 2160]] {
                        assert_eq!(select(mode, input, size), (Submitted, Some(expected)));
                    }
                }
                for input in [[3842, 2160], [2162, 3840], [7680, 4320]] {
                    assert_eq!(select(mode, input, [3840, 2160]), (Direct, None));
                }
                for size in [[960, 540], [1280, 720]] {
                    assert_eq!(select(mode, [1280, 720], size), (Submitted, Some(expected)));
                }
                for size in [[1281, 720], [1344, 756], [1920, 1080]] {
                    assert!(select(mode, [1280, 720], size).1.unwrap().label().contains("×2"));
                }
            }
        }
    }

    #[test]
    fn general_hd_repairs_at_source_resolution_and_keeps_low_resolution_scalers() {
        use super::super::DynamicRange::*;
        use EnhancementState::*;
        use SuperResolution::{ArtCnnC4F16, Fsrcnnx};
        for backend in [
            FrameBackend::CoreVideo,
            FrameBackend::D3d11,
            FrameBackend::DmaBuf,
            FrameBackend::Pixels,
        ] {
            let caps = VideoCapabilities {
                backend,
                native_filters: true,
                chroma: true,
                ..Default::default()
            };
            for (mode, label, low) in [
                (Fsrcnnx, "CAS", "FSRCNNX 8 + CfL"),
                (ArtCnnC4F16, "CfL + CAS + 弱去色带", "ArtCNN C4F16 + CfL"),
            ] {
                let select = |input, output| caps.select(mode, Some(input), output, 4096);
                for source in [[1920, 1080], [1440, 1080], [1440, 2560], [3840, 2160], [2160, 3840]] {
                    for target in [[960, 540], source, [3840, 2160]] {
                        let (state, pipeline) = select(source, target);
                        assert_eq!(state, Submitted);
                        let pipeline = pipeline.unwrap();
                        assert_eq!(pipeline.label(), label);
                        assert_eq!(pipeline.uses_mpv(), backend != FrameBackend::CoreVideo);
                    }
                }
                let hd = [1920, 1080];
                for size in [[960, 540], [1280, 720]] {
                    assert_eq!(select([1280, 720], size).1.unwrap().label(), label);
                }
                for size in [[1281, 720], [1344, 756], hd] {
                    assert_eq!(select([1280, 720], size).1.unwrap().label(), low);
                }
                assert_eq!(select([7680, 4320], hd), (Direct, None));
                assert_eq!(caps.select(mode, Some(hd), hd, 1919), (Unavailable, None));
                for range in [Pq, Hdr10, Hlg, DolbyVision { profile: 8, level: None }] {
                    let hdr = VideoCapabilities { range: Some(range), ..caps };
                    assert_eq!(hdr.select(mode, Some(hd), hd, 4096), (Direct, None));
                }
            }
        }
    }

    #[test]
    fn restore_respects_native_format_and_texture_limits_without_doubling() {
        let caps = VideoCapabilities {
            backend: FrameBackend::CoreVideo,
            native_filters: true,
            ..Default::default()
        };
        let select = |caps: VideoCapabilities, limit| {
            caps.select(SuperResolution::Anime4kS, Some([3840, 2160]), [1280, 720], limit)
                .0
        };
        assert_eq!(select(caps, 3840), EnhancementState::Submitted);
        for unsupported in [
            VideoCapabilities { native_filters: false, ..caps },
            VideoCapabilities { bit_depth: Some(10), ..caps },
            VideoCapabilities {
                range: Some(super::super::DynamicRange::Pq),
                ..caps
            },
        ] {
            assert_eq!(select(unsupported, 3840), EnhancementState::Unavailable);
        }
        assert_eq!(select(caps, 2048), EnhancementState::Unavailable);
    }

    #[test]
    fn selection_matches_frame_transport_and_texture_limits() {
        use EnhancementPipeline::*;
        use FrameBackend::{CoreVideo, DmaBuf};
        use SuperResolution::*;
        for (backend, native_filters, expected) in [
            (CoreVideo, true, Preset(Apple)),
            (FrameBackend::D3d11, false, D3d11),
            (DmaBuf, false, Preset(Fsr)),
        ] {
            let caps = VideoCapabilities { backend, native_filters, ..Default::default() };
            let select = |mode, size| caps.select(mode, Some([640, 360]), size, 4096).1;
            assert_eq!(select(Automatic, [960, 540]), Some(expected));
            assert_eq!(select(Automatic, [640, 360]), None);
            assert_eq!(select(Off, [1280, 720]), None);
            assert_eq!(select(Eco, [1280, 720]), Some(Bilinear));
            assert_eq!(
                select(Fsrcnnx, [1280, 720]),
                Some(if native_filters {
                    MetalFsrcnnx
                } else {
                    Preset(Fsrcnnx)
                })
            );
            assert_eq!(
                select(Anime4kM, [1280, 720]),
                Some(if native_filters {
                    MetalAnime4kM
                } else {
                    Preset(Anime4kM)
                })
            );
        }
        let caps = VideoCapabilities {
            backend: FrameBackend::D3d11,
            chroma: true,
            ..Default::default()
        };
        assert_eq!(
            caps.select(Automatic, Some([640, 360]), [1280, 720], 4096).1,
            Some(FsrcnnxCfl)
        );
        assert_eq!(caps.select(Eco, Some([3000, 1500]), [4000, 2000], 4096).1, Some(Bilinear));
        assert_eq!(caps.select(Fsrcnnx, Some([3000, 1500]), [4000, 2000], 4096).1, Some(Cas));
    }

    #[test]
    fn automatic_keeps_pq_native_and_uses_metal_if_the_apple_scaler_is_unavailable() {
        use super::super::DynamicRange::Pq;
        let mut caps = VideoCapabilities {
            backend: FrameBackend::CoreVideo,
            native_filters: true,
            apple_unavailable: true,
            ..Default::default()
        };
        let input = Some([640, 360]);
        let output = [1280, 720];
        let select =
            |caps: VideoCapabilities| caps.select(SuperResolution::Automatic, input, output, 4096);
        assert_eq!(select(caps).1, Some(EnhancementPipeline::Spatial(output)));
        assert_eq!(
            select(VideoCapabilities { native_filters: false, ..caps }),
            (EnhancementState::Unavailable, None)
        );
        caps.range = Some(Pq);
        assert_eq!(select(caps), (EnhancementState::Direct, None));
        let anime =
            |caps: VideoCapabilities| caps.select(SuperResolution::Anime4kM, input, output, 4096).1;
        assert_eq!(anime(caps), None);
        caps.range = Some(super::super::DynamicRange::Sdr);
        caps.bit_depth = Some(10);
        assert_eq!(anime(caps), None);
        caps.bit_depth = Some(8);
        assert_eq!(anime(caps), Some(EnhancementPipeline::MetalAnime4kM));
        assert_eq!(
            caps.render_size(Some(EnhancementPipeline::Bilinear), input, output),
            [640, 360]
        );
        caps.backend = FrameBackend::Pixels;
        assert_eq!(caps.render_size(Some(EnhancementPipeline::Bilinear), input, output), output);
    }

    #[test]
    fn shared_frames_skip_redundant_upscaling_but_keep_filters_and_pixel_aspect() {
        let source = Some([1280, 720]);
        let full = [3840, 2160];
        for backend in [FrameBackend::D3d11, FrameBackend::DmaBuf, FrameBackend::CoreVideo] {
            let caps = VideoCapabilities { backend, ..Default::default() };
            assert_eq!(caps.render_size(None, source, full), [1280, 720]);
            assert_eq!(caps.render_size(None, source, [640, 360]), [640, 360]);
            assert_eq!(caps.render_size(None, Some([720, 576]), full), full);
            assert_eq!(
                caps.render_size(Some(EnhancementPipeline::Preset(SuperResolution::Fsr)), source, full),
                full
            );
        }
        assert_eq!(VideoCapabilities::default().render_size(None, source, full), full);
    }

    #[test]
    fn adaptive_scaling_uses_source_and_physical_target_dimensions() {
        use EnhancementPipeline::*;
        for (source, target, expected) in [
            ([640, 360], [1280, 720], Some(Preset(SuperResolution::Apple))),
            ([854, 480], [1708, 960], Some(Preset(SuperResolution::Apple))),
            ([960, 540], [1920, 1080], Some(Preset(SuperResolution::Apple))),
            ([1280, 720], [1920, 1080], Some(Spatial([1920, 1080]))),
            ([1280, 720], [3840, 2160], Some(Spatial([1920, 1080]))),
            ([1280, 720], [1600, 900], Some(Spatial([1600, 900]))),
            ([1920, 1080], [2560, 1440], Some(Spatial([2560, 1440]))),
            ([1920, 1080], [3840, 2160], Some(Spatial([3840, 2160]))),
            ([3840, 2160], [3840, 2160], None),
            ([3840, 2160], [7680, 4320], None),
            ([1920, 1080], [1280, 720], None),
        ] {
            assert_eq!(EnhancementPipeline::adaptive(source, target), expected);
            assert_eq!(
                EnhancementPipeline::adaptive([source[1], source[0]], [target[1], target[0]]),
                match expected {
                    Some(Spatial([w, h])) => Some(Spatial([h, w])),
                    other => other,
                }
            );
        }
    }

    #[test]
    fn only_consecutive_slow_windows_trigger_a_downgrade() {
        let mut monitor = PerformanceMonitor::default();
        let start = Instant::now();
        let mut sample = |second, fps, drops| {
            monitor.overloaded(
                start + Duration::from_secs(second),
                &PlaybackStats {
                    render_fps: Some(fps),
                    output_dropped_frames: Some(drops),
                    ..Default::default()
                },
                Some(60.),
            )
        };
        assert!(!sample(0, 60., 100));
        assert!(!sample(1, 60., 104));
        assert!(!sample(1, 60., 104));
        assert!(!sample(2, 60., 108));
        assert!(!sample(3, 60., 108));
        assert!(!sample(4, 60., 112));
        assert!(!sample(5, 60., 116));
        assert!(sample(6, 60., 120));
        assert!(!sample(7, 40., 120));
        assert!(!sample(8, 40., 120));
        assert!(!sample(9, 40., 120));
        assert!(!sample(13, 40., 120));
        assert!(!sample(14, 40., 120));
        assert!(!sample(15, 40., 120));
        assert!(sample(16, 40., 120));
    }

    #[test]
    fn mobile_policy_avoids_heavy_desktop_cnns_and_respects_scaling_and_pipeline() {
        use super::super::DynamicRange::*;
        use EnhancementPipeline as P;
        use EnhancementState::*;
        use MobileDecodePath::*;
        use MobilePlatform::*;
        use SuperResolution::*;

        let android = MobileEnhancementProfile { platform: AndroidGles, decode: CopyBack };
        let android_sw = MobileEnhancementProfile { platform: AndroidGles, decode: Software };
        let apple = MobileEnhancementProfile { platform: AppleMetal, decode: ZeroCopy };
        let apple_copy = MobileEnhancementProfile { platform: AppleMetal, decode: CopyBack };

        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            SuperResolution::Off,
            Some(720),
            Some(30.),
            false
        ));
        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            ArtCnnC4F16,
            Some(2160),
            Some(30.),
            false
        ));
        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            ArtCnnC4F16,
            Some(1080),
            Some(30.),
            true
        ));
        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            ArtCnnC4F16,
            Some(1080),
            Some(120.),
            false
        ));
        assert!(MobileEnhancementProfile::prefers_gpu_output(
            ArtCnnC4F16,
            Some(1080),
            Some(60.),
            false
        ));
        assert!(MobileEnhancementProfile::prefers_gpu_output(Anime4kM, None, None, false));

        let ctx = |source, output, fps| MobileVideoContext {
            source: Some(source),
            output: Some(output),
            effective_fps: Some(fps),
            range: Some(Sdr),
            bit_depth: Some(8),
            rgb: false,
        };

        let restore_soft_s = P::Anime4kRestore(AnimeRestore::native(EnhancementTier::Performance));
        let restore_s = P::Anime4kRestoreS { upscale: false };
        let restore_m = P::Anime4kRestore(AnimeRestore::native(EnhancementTier::Quality));
        let restore_up_soft_s = P::Anime4kRestore(AnimeRestore {
            tier: EnhancementTier::Performance,
            downscale: None,
            upscale: true,
        });
        let restore_up_s = P::Anime4kRestoreS { upscale: true };
        let restore_up_m = P::Anime4kRestore(AnimeRestore {
            tier: EnhancementTier::Quality,
            downscale: None,
            upscale: true,
        });
        let fsr_perf = P::MobileFsr(EnhancementTier::Performance);
        let fsr_qual = P::MobileFsr(EnhancementTier::Quality);

        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1920, 1080], [1264, 711], 30.), 0),
            (Bypassed, None)
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1920, 1080], [1920, 1080], 30.), 0),
            (Submitted, Some(fsr_qual))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1920, 1080], [1920, 1080], 24.), 0),
            (Submitted, Some(restore_s))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1920, 1080], [2247, 1264], 30.), 0),
            (Submitted, Some(fsr_qual))
        );
        assert_eq!(
            android.select(Fsrcnnx, ctx([1920, 1080], [2247, 1264], 30.), 0),
            (Submitted, Some(fsr_perf))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1920, 1080], [2247, 1264], 60.), 0),
            (Submitted, Some(fsr_perf))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1920, 1080], [2247, 1264], 90.), 0),
            (Bypassed, None)
        );
        assert_eq!(
            android.select(Anime4kS, ctx([1920, 1080], [2247, 1264], 30.), 0),
            (Submitted, Some(restore_soft_s))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1920, 1080], [2247, 1264], 30.), 0),
            (Submitted, Some(restore_s))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1920, 1080], [2247, 1264], 60.), 0),
            (Submitted, Some(fsr_perf))
        );
        assert_eq!(
            android.select(Anime4kS, ctx([1280, 720], [2247, 1264], 30.), 0),
            (Submitted, Some(restore_up_soft_s))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 0),
            (Submitted, Some(restore_up_s))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1280, 720], [2247, 1264], 30.), 0),
            (Submitted, Some(fsr_qual))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([1280, 720], [1264, 711], 30.), 0),
            (Bypassed, None)
        );
        assert_eq!(
            android.select(Anime4kM, ctx([854, 480], [2247, 1264], 24.), 0),
            (Submitted, Some(restore_up_m))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([854, 480], [2247, 1264], 24.), 0),
            (Submitted, Some(P::Preset(Fsrcnnx)))
        );
        assert_eq!(
            android.select(Anime4kS, ctx([854, 480], [1264, 711], 30.), 0),
            (Submitted, Some(restore_up_soft_s))
        );
        assert_eq!(
            android.select(ArtCnnC4F16, ctx([3840, 2160], [2247, 1264], 30.), 0),
            (Direct, None)
        );
        assert_eq!(
            android.select(
                ArtCnnC4F16,
                MobileVideoContext {
                    range: Some(Pq),
                    ..ctx([1920, 1080], [2247, 1264], 30.)
                },
                0
            ),
            (Direct, None)
        );
        assert_eq!(
            android.select(
                ArtCnnC4F16,
                MobileVideoContext {
                    bit_depth: Some(10),
                    ..ctx([1920, 1080], [2247, 1264], 30.)
                },
                0
            ),
            (Direct, None)
        );

        assert_eq!(
            android_sw.select(ArtCnnC4F16, ctx([1920, 1080], [2247, 1264], 30.), 0),
            (Bypassed, None)
        );
        assert_eq!(
            android_sw.select(ArtCnnC4F16, ctx([1280, 720], [2247, 1264], 30.), 0),
            (Submitted, Some(fsr_perf))
        );
        assert_eq!(
            android_sw.select(Fsrcnnx, ctx([1280, 720], [2247, 1264], 60.), 0),
            (Bypassed, None)
        );

        assert_eq!(
            apple.select(Anime4kM, ctx([1920, 1080], [2560, 1440], 24.), 0),
            (Submitted, Some(restore_m))
        );
        assert_eq!(
            apple.select(ArtCnnC4F16, ctx([1280, 720], [2560, 1440], 30.), 0),
            (Submitted, Some(P::Preset(Fsrcnnx)))
        );
        assert_eq!(
            apple_copy.select(ArtCnnC4F16, ctx([1920, 1080], [2560, 1440], 60.), 0),
            (Submitted, Some(fsr_perf))
        );

        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 1),
            (Recovered, Some(restore_up_soft_s))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 2),
            (Recovered, Some(P::Preset(Anime4kS)))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 3),
            (Recovered, Some(fsr_perf))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 4),
            (Recovered, Some(P::Cas))
        );
        assert_eq!(
            android.select(Anime4kM, ctx([1280, 720], [2247, 1264], 30.), 5),
            (Bypassed, None)
        );

        assert_eq!(
            android.select(
                ArtCnnC4F16,
                MobileVideoContext { rgb: true, ..ctx([1920, 1080], [2247, 1264], 60.) },
                0
            ),
            (Submitted, Some(fsr_perf))
        );
        assert_eq!(
            android.select(
                ArtCnnC4F16,
                MobileVideoContext { rgb: true, ..ctx([1920, 1080], [2247, 1264], 30.) },
                2
            ),
            (Bypassed, None)
        );
    }

    #[test]
    fn mobile_performance_guard_distinguishes_grace_vfr_mild_and_severe_overload() {
        let mut guard = MobilePerformanceGuard::default();
        let start = Instant::now();
        guard.arm_grace(start, Duration::from_millis(1500));
        assert_eq!(
            guard.observe(start + Duration::from_secs(1), 25, Some(15.), Some(60.)),
            OverloadSeverity::None
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(2), 25, Some(24.), Some(30.)),
            OverloadSeverity::None
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(3), 25, Some(22.), Some(30.)),
            OverloadSeverity::None
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(4), 28, Some(29.), Some(30.)),
            OverloadSeverity::None
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(5), 31, Some(29.), Some(30.)),
            OverloadSeverity::Mild
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(6), 60, Some(10.), Some(60.)),
            OverloadSeverity::None
        );
        assert_eq!(
            guard.observe(start + Duration::from_secs(7), 85, Some(20.), Some(60.)),
            OverloadSeverity::Severe
        );
    }
}
