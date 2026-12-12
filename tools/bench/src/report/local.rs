use super::table::Row;
use crate::local::GpuOwner;
use crate::local::Playback;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMetric {
    SteadyFootprint,
    PeakFootprint,
    DedupFootprint,
    SteadyRss,
    PeakRss,
    SteadyCpu,
    PeakCpu,
    PeakProcesses,
    PeakThreads,
    FirstFrame,
    MotionLock,
    SourceFps,
    RenderedFps,
    FirstFrameId,
    SteadyFirstFrameId,
    SteadyLastFrameId,
    WindowPixelArea,
    UniqueFrames,
    FrameIntervalP50,
    FrameIntervalP95,
    FrameIntervalMax,
    MissedFrames,
    MissedPct,
    MissedInCaptureGaps,
    IdleCombinedPower,
    CombinedPower,
    DeltaCombinedPower,
    PackagePower,
    IdleCpuPower,
    CpuPower,
    DeltaCpuPower,
    IdleGpuPower,
    GpuPower,
    DeltaGpuPower,
    IdleAnePower,
    AnePower,
    IdleDramPower,
    DramPower,
    IdleGpuUtil,
    GpuUtil,
    AgxGpuUtil,
    GpuFrequency,
    MpvLoaded,
    FirstProduced,
    FirstPaint,
    Callbacks,
    CompleteFrames,
    ValidBarcode,
    CaptureGaps,
    MaxCallbackGap,
    MaxPtsGap,
    CallbackDelay,
    CaptureCpu,
    VisionCpu,
    CaptureCoverage,
    MetalExecution(GpuOwner, ExecutionMetric),
    MetalCommandCount,
    MetalFragment(GpuOwner),
    MetalCommandP50,
    MetalCommandP95,
    MetalCommandMax,
    Presentation(PresentationScope, PresentationMetric),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMetric {
    Count,
    Time,
    Share,
    P50,
    P95,
    Max,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationScope {
    Target,
    Display,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationMetric {
    Frames,
    P50,
    P95,
    Max,
    Hitches,
    TotalHitch,
    HitchRatio,
    MaxHitch,
}

impl PlaybackMetric {
    pub fn value(self, p: &Playback) -> Option<f64> {
        if p.failure.is_some() {
            return None;
        }
        match self {
            Self::SteadyFootprint => p.resources.steady_footprint_mb,
            Self::PeakFootprint => p.resources.peak_footprint_mb,
            Self::DedupFootprint => p.resources.dedup_footprint_mb,
            Self::SteadyRss => p.resources.steady_rss_mb,
            Self::PeakRss => p.resources.peak_rss_mb,
            Self::SteadyCpu => p.resources.steady_cpu_pct,
            Self::PeakCpu => p.resources.peak_cpu_pct,
            Self::PeakProcesses => p.resources.peak_processes.map(|n| n as f64),
            Self::PeakThreads => p.resources.peak_threads.map(|n| n as f64),
            Self::FirstFrame | Self::MotionLock => {
                use crate::local::vision::OnsetMethod;
                let visual = p.visual.as_ref()?;
                match (self, &visual.onset_method) {
                    (Self::FirstFrame, OnsetMethod::CrcBarcodePts)
                    | (Self::MotionLock, OnsetMethod::SustainedWindowMotionPts) => {
                        visual.time_to_first_frame_ms
                    }
                    _ => None,
                }
            }
            Self::SourceFps => Some(p.visual.as_ref()?.source_fps),
            Self::RenderedFps => p.visual.as_ref()?.rendered_fps,
            Self::FirstFrameId => p.visual.as_ref()?.first_observed_frame.map(f64::from),
            Self::SteadyFirstFrameId => p.visual.as_ref()?.steady_first_frame.map(f64::from),
            Self::SteadyLastFrameId => p.visual.as_ref()?.steady_last_frame.map(f64::from),
            Self::WindowPixelArea => p.window.map(|w| f64::from(w.width_px) * f64::from(w.height_px)),
            Self::UniqueFrames => p.visual.as_ref()?.unique_frames.map(|n| n as f64),
            Self::FrameIntervalP50 => p.visual.as_ref()?.frame_interval_p50_ms,
            Self::FrameIntervalP95 => p.visual.as_ref()?.frame_interval_p95_ms,
            Self::FrameIntervalMax => p.visual.as_ref()?.frame_interval_max_ms,
            Self::MissedFrames => p.visual.as_ref()?.missed_frames.map(f64::from),
            Self::MissedPct => p.visual.as_ref()?.missed_frames_pct,
            Self::MissedInCaptureGaps => p.visual.as_ref()?.observed_in_gap_frames.map(f64::from),
            Self::IdleCombinedPower => p.power.baseline.soc_power_w,
            Self::CombinedPower => p.power.steady.soc_power_w,
            Self::DeltaCombinedPower => p.power.delta_soc_power_w,
            Self::PackagePower => p.power.steady.package_power_w,
            Self::IdleCpuPower => p.power.baseline.cpu_power_w,
            Self::CpuPower => p.power.steady.cpu_power_w,
            Self::DeltaCpuPower => p.power.delta_cpu_power_w,
            Self::IdleGpuPower => p.power.baseline.gpu_power_w,
            Self::GpuPower => p.power.steady.gpu_power_w,
            Self::DeltaGpuPower => p.power.delta_gpu_power_w,
            Self::IdleAnePower => p.power.baseline.ane_power_w,
            Self::AnePower => p.power.steady.ane_power_w,
            Self::IdleDramPower => p.power.baseline.dram_power_w,
            Self::DramPower => p.power.steady.dram_power_w,
            Self::IdleGpuUtil => p.power.baseline.gpu_util_pct,
            Self::GpuUtil => p.power.steady.gpu_util_pct,
            Self::AgxGpuUtil => p.power.steady.agx_util_pct,
            Self::GpuFrequency => p.power.steady.gpu_active_mhz,
            Self::MpvLoaded => p.greybox.as_ref()?.mpv_file_loaded_ms,
            Self::FirstProduced => p.greybox.as_ref()?.first_frame_produced_ms,
            Self::FirstPaint => p.greybox.as_ref()?.first_frame_paint_pass_ms,
            Self::Callbacks => Some(p.capture.as_ref()?.callbacks as f64),
            Self::CompleteFrames => Some(p.capture.as_ref()?.complete_frames as f64),
            Self::ValidBarcode => p.capture.as_ref()?.valid_barcode_frames.map(|n| n as f64),
            Self::CaptureGaps => Some(p.capture.as_ref()?.capture_gaps as f64),
            Self::MaxCallbackGap => p.capture.as_ref()?.max_callback_gap_ms,
            Self::MaxPtsGap => p.capture.as_ref()?.max_pts_gap_ms,
            Self::CallbackDelay => p.capture.as_ref()?.callback_delay_p95_ms,
            Self::CaptureCpu => p.capture.as_ref()?.capture_cpu_pct,
            Self::VisionCpu => p.capture.as_ref()?.vision_cpu_pct,
            Self::CaptureCoverage => Some(p.capture.as_ref()?.capture_window_coverage_pct),
            _ => self.trace_value(p.xctrace.as_ref()?),
        }
    }

    pub fn trace_value(self, trace: &crate::local::Trace) -> Option<f64> {
        match self {
            Self::MetalFragment(owner) => {
                let workload = trace.metal.as_ref()?.execution.get(&owner)?;
                let mut fragment =
                    workload
                        .engine_time_ms_by_channel
                        .iter()
                        .filter_map(|(channel, &time)| {
                            channel.to_ascii_lowercase().contains("fragment").then_some(time)
                        });
                Some(fragment.next()? + fragment.sum::<f64>())
            }
            Self::MetalExecution(owner, metric) => {
                let workload = trace.metal.as_ref()?.execution.get(&owner)?;
                match metric {
                    ExecutionMetric::Count => Some(workload.intervals as f64),
                    ExecutionMetric::Time => Some(workload.engine_time_ms),
                    ExecutionMetric::Share => workload.share_pct,
                    ExecutionMetric::P50 => workload.interval_ms.p50_ms,
                    ExecutionMetric::P95 => workload.interval_ms.p95_ms,
                    ExecutionMetric::Max => workload.interval_ms.max_ms,
                }
            }
            Self::MetalCommandCount => Some(trace.metal.as_ref()?.target_command_submissions as f64),
            Self::MetalCommandP50 => trace.metal.as_ref()?.target_command_interval_ms.p50_ms,
            Self::MetalCommandP95 => trace.metal.as_ref()?.target_command_interval_ms.p95_ms,
            Self::MetalCommandMax => trace.metal.as_ref()?.target_command_interval_ms.max_ms,
            Self::Presentation(scope, metric) => {
                let signal = trace.hitches.as_ref()?;
                let (frames, lifetime, hitches, total, ratio, max) = match scope {
                    PresentationScope::Target => (
                        signal.target_presented_frame_count,
                        &signal.target_frame_lifetime_ms,
                        signal.target_hitch_count,
                        signal.target_hitch_total_ms,
                        signal.target_hitch_ratio_ms_per_sec,
                        signal.target_max_hitch_ms,
                    ),
                    PresentationScope::Display => (
                        signal.display_presented_frame_count,
                        &signal.display_frame_lifetime_ms,
                        signal.display_hitch_count,
                        signal.display_hitch_total_ms,
                        signal.display_hitch_ratio_ms_per_sec,
                        signal.display_max_hitch_ms,
                    ),
                };
                match metric {
                    PresentationMetric::Frames => Some(frames as f64),
                    PresentationMetric::P50 => lifetime.p50_ms,
                    PresentationMetric::P95 => lifetime.p95_ms,
                    PresentationMetric::Max => lifetime.max_ms,
                    PresentationMetric::Hitches => Some(hitches as f64),
                    PresentationMetric::TotalHitch => Some(total),
                    PresentationMetric::HitchRatio => (frames > 0).then_some(ratio),
                    PresentationMetric::MaxHitch => max,
                }
            }
            _ => None,
        }
    }
}

macro_rules! execution_rows {
    ($owner:ident) => {
        &[
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::Count),
                "Execution intervals",
                false,
                0,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::Time),
                "GPU engine time (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::Share),
                "Share of recorded engine time (%)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::P50),
                "Execution interval P50 (ms)",
                false,
                3,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::P95),
                "Execution interval P95 (ms)",
                false,
                3,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::$owner, ExecutionMetric::Max),
                "Execution interval max (ms)",
                true,
                3,
            ),
        ]
    };
}

macro_rules! presentation_rows {
    ($scope:ident) => {
        &[
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::Frames),
                "Matched presented swaps",
                false,
                0,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::P50),
                "Frame lifecycle P50 (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::P95),
                "Frame lifecycle P95 (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::Max),
                "Frame lifecycle max (ms)",
                true,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::Hitches),
                "Hitches",
                false,
                0,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::TotalHitch),
                "Hitch total (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::HitchRatio),
                "Hitch time ratio (ms/s)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::$scope, PresentationMetric::MaxHitch),
                "Max hitch (ms)",
                true,
                2,
            ),
        ]
    };
}

pub const GROUPS: &[(&str, &[Row])] = &[
    (
        "进程树",
        &[
            Row::playback(PlaybackMetric::SteadyFootprint, "Steady footprint (MiB)", false, 2),
            Row::playback(PlaybackMetric::PeakFootprint, "Peak footprint (MiB)", true, 2),
            Row::playback(PlaybackMetric::DedupFootprint, "Dedup footprint (MiB)", false, 2),
            Row::playback(PlaybackMetric::SteadyRss, "Steady RSS (MiB)", false, 2),
            Row::playback(PlaybackMetric::PeakRss, "Peak RSS (MiB)", true, 2),
            Row::playback(PlaybackMetric::SteadyCpu, "Steady CPU (%)", false, 2),
            Row::playback(PlaybackMetric::PeakCpu, "Peak CPU (%)", true, 2),
            Row::playback(PlaybackMetric::PeakProcesses, "Peak processes", true, 0),
            Row::playback(PlaybackMetric::PeakThreads, "Peak threads", true, 0),
        ],
    ),
    (
        "窗口呈现",
        &[
            Row::playback(PlaybackMetric::FirstFrame, "Time to first visual (ms)", false, 2),
            Row::playback(PlaybackMetric::MotionLock, "稳态窗口锁定点 (ms)", false, 1),
            Row::playback(PlaybackMetric::SourceFps, "Source FPS", false, 3),
            Row::playback(PlaybackMetric::RenderedFps, "Captured unique video FPS", false, 2),
            Row::playback(PlaybackMetric::FirstFrameId, "First observed frame ID", false, 0),
            Row::playback(PlaybackMetric::SteadyFirstFrameId, "Steady first frame ID", false, 0),
            Row::playback(PlaybackMetric::SteadyLastFrameId, "Steady last frame ID", false, 0),
            Row::playback(PlaybackMetric::WindowPixelArea, "Window backing area (px²)", false, 0),
            Row::playback(PlaybackMetric::UniqueFrames, "Unique frames", false, 0),
            Row::playback(PlaybackMetric::FrameIntervalP50, "Frame interval P50 (ms)", false, 2),
            Row::playback(PlaybackMetric::FrameIntervalP95, "Frame interval P95 (ms)", false, 2),
            Row::playback(PlaybackMetric::FrameIntervalMax, "Max frame interval (ms)", true, 2),
            Row::playback(PlaybackMetric::MissedFrames, "Sequence gaps (frames)", false, 1),
            Row::playback(PlaybackMetric::MissedPct, "Sequence gaps (%)", false, 2),
            Row::playback(
                PlaybackMetric::MissedInCaptureGaps,
                "Sequence gaps overlapping capture gaps",
                false,
                1,
            ),
        ],
    ),
    ("Metal GPU · 目标进程树", execution_rows!(Target)),
    ("Metal GPU · WindowServer", execution_rows!(WindowServer)),
    ("Metal GPU · 其他已识别进程", execution_rows!(Other)),
    ("Metal GPU · 未归因", execution_rows!(Unattributed)),
    (
        "Metal 命令缓冲区提交 · 目标进程树",
        &[
            Row::playback(PlaybackMetric::MetalCommandCount, "Submissions", false, 0),
            Row::playback(PlaybackMetric::MetalCommandP50, "Submission interval P50 (ms)", false, 3),
            Row::playback(PlaybackMetric::MetalCommandP95, "Submission interval P95 (ms)", false, 3),
            Row::playback(PlaybackMetric::MetalCommandMax, "Submission interval max (ms)", true, 3),
        ],
    ),
    ("动画卡顿 · 可归因至目标进程的部分", presentation_rows!(Target)),
    ("动画卡顿 · 整个显示器", presentation_rows!(Display)),
    (
        "整机功耗与 GPU",
        &[
            Row::playback(PlaybackMetric::IdleCombinedPower, "Idle CPU+GPU+ANE (W)", false, 3),
            Row::playback(PlaybackMetric::CombinedPower, "Playback CPU+GPU+ANE (W)", false, 3),
            Row::playback(PlaybackMetric::DeltaCombinedPower, "Δ CPU+GPU+ANE (W)", false, 3),
            Row::playback(PlaybackMetric::PackagePower, "Reported package (W)", false, 3),
            Row::playback(PlaybackMetric::IdleCpuPower, "Idle CPU (W)", false, 3),
            Row::playback(PlaybackMetric::CpuPower, "Playback CPU (W)", false, 3),
            Row::playback(PlaybackMetric::DeltaCpuPower, "Δ CPU (W)", false, 3),
            Row::playback(PlaybackMetric::IdleGpuPower, "Idle GPU (W)", false, 3),
            Row::playback(PlaybackMetric::GpuPower, "Playback GPU (W)", false, 3),
            Row::playback(PlaybackMetric::DeltaGpuPower, "Δ GPU (W)", false, 3),
            Row::playback(PlaybackMetric::IdleAnePower, "Idle ANE (W)", false, 3),
            Row::playback(PlaybackMetric::AnePower, "Playback ANE (W)", false, 3),
            Row::playback(PlaybackMetric::IdleDramPower, "Idle DRAM (W)", false, 3),
            Row::playback(PlaybackMetric::DramPower, "Playback DRAM (W)", false, 3),
            Row::playback(PlaybackMetric::IdleGpuUtil, "Idle GPU residency (%)", false, 2),
            Row::playback(PlaybackMetric::GpuUtil, "Playback GPU residency (%)", false, 2),
            Row::playback(PlaybackMetric::AgxGpuUtil, "Playback AGX device util (%)", false, 2),
            Row::playback(PlaybackMetric::GpuFrequency, "Playback GPU active (MHz)", false, 1),
        ],
    ),
    (
        "GiliGili 灰盒分阶段计时（自起播开始）",
        &[
            Row::playback(PlaybackMetric::MpvLoaded, "MpvFileLoaded (ms)", false, 2),
            Row::playback(PlaybackMetric::FirstProduced, "FirstFrameProduced (ms)", false, 2),
            Row::playback(PlaybackMetric::FirstPaint, "FirstFramePaintPass (ms)", false, 2),
        ],
    ),
    (
        "采集质量与开销",
        &[
            Row::playback(PlaybackMetric::Callbacks, "Capture callbacks", false, 1),
            Row::playback(PlaybackMetric::CompleteFrames, "Capture complete frames", false, 1),
            Row::playback(PlaybackMetric::ValidBarcode, "Capture CRC-valid frames", false, 1),
            Row::playback(PlaybackMetric::CaptureGaps, "Callback gaps", false, 1),
            Row::playback(PlaybackMetric::MaxCallbackGap, "Max callback gap (ms)", true, 2),
            Row::playback(PlaybackMetric::MaxPtsGap, "Max capture PTS gap (ms)", true, 2),
            Row::playback(PlaybackMetric::CallbackDelay, "Callback−PTS P95 (ms)", false, 2),
            Row::playback(PlaybackMetric::CaptureCpu, "Swift capture CPU (%)", false, 2),
            Row::playback(PlaybackMetric::VisionCpu, "Rust vision reader CPU (%)", false, 2),
            Row::playback(PlaybackMetric::CaptureCoverage, "Capture temporal coverage (%)", false, 2),
        ],
    ),
];
