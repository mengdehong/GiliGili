use super::{Metric, table::Row};
use crate::online::Playback;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineMetric {
    SteadyFootprint,
    PeakFootprint,
    DedupFootprint,
    SteadyRss,
    PeakRss,
    PeakCpu,
    Cpu,
    PeakProcesses,
    PeakThreads,
    SocPower,
    CpuPower,
    GpuPower,
    AnePower,
    GpuFrequency,
    GpuResidency,
    AgxUtil,
    VideoAdvance,
}

impl OnlineMetric {
    pub fn value(self, playback: &Playback) -> Option<f64> {
        if playback.failure.is_some() {
            return None;
        }
        let resources = &playback.resources;
        let power = &playback.power.steady;
        match self {
            Self::SteadyFootprint => resources.steady_footprint_mb,
            Self::PeakFootprint => resources.peak_footprint_mb,
            Self::DedupFootprint => resources.dedup_footprint_mb,
            Self::SteadyRss => resources.steady_rss_mb,
            Self::PeakRss => resources.peak_rss_mb,
            Self::PeakCpu => resources.peak_cpu_pct,
            Self::Cpu => resources.steady_cpu_pct,
            Self::PeakProcesses => resources.peak_processes.map(|value| value as f64),
            Self::PeakThreads => resources.peak_threads.map(|value| value as f64),
            Self::SocPower => power.soc_power_w,
            Self::CpuPower => power.cpu_power_w,
            Self::GpuPower => power.gpu_power_w,
            Self::AnePower => power.ane_power_w,
            Self::GpuFrequency => power.gpu_active_mhz,
            Self::GpuResidency => power.gpu_util_pct,
            Self::AgxUtil => power.agx_util_pct,
            Self::VideoAdvance => playback.video_advanced_secs,
        }
    }
}

const fn row(metric: OnlineMetric, label: &'static str, max: bool, precision: usize) -> Row {
    Row::new(Metric::Online(metric), label, max, precision)
}

pub const GROUPS: &[(&str, &[Row])] = &[
    (
        "在线播放进程树",
        &[
            row(OnlineMetric::SteadyFootprint, "Steady footprint (MiB)", false, 2),
            row(OnlineMetric::PeakFootprint, "Peak footprint (MiB)", true, 2),
            row(OnlineMetric::DedupFootprint, "Dedup footprint (MiB)", false, 2),
            row(OnlineMetric::SteadyRss, "Steady RSS (MiB)", false, 2),
            row(OnlineMetric::PeakRss, "Peak RSS (MiB)", true, 2),
            row(OnlineMetric::Cpu, "Steady CPU (%)", false, 2),
            row(OnlineMetric::PeakCpu, "Peak CPU (%)", true, 2),
            row(OnlineMetric::PeakProcesses, "Peak processes", true, 0),
            row(OnlineMetric::PeakThreads, "Peak threads", true, 0),
            row(OnlineMetric::VideoAdvance, "Video time advanced (s)", false, 2),
        ],
    ),
    (
        "整机功耗与 GPU",
        &[
            row(OnlineMetric::SocPower, "CPU+GPU+ANE (W)", false, 3),
            row(OnlineMetric::CpuPower, "CPU power (W)", false, 3),
            row(OnlineMetric::GpuPower, "GPU power (W)", false, 3),
            row(OnlineMetric::AnePower, "ANE power (W)", false, 3),
            row(OnlineMetric::GpuFrequency, "GPU active frequency (MHz)", false, 1),
            row(OnlineMetric::GpuResidency, "GPU residency (%)", false, 2),
            row(OnlineMetric::AgxUtil, "AGX device util (%)", false, 2),
        ],
    ),
];

use super::local::{ExecutionMetric, PlaybackMetric, PresentationMetric, PresentationScope};
use crate::local::GpuOwner;

pub const DANMAKU_GROUPS: &[(&str, &[Row])] = &[
    GROUPS[0],
    GROUPS[1],
    (
        "Metal GPU 归因",
        &[
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::Target, ExecutionMetric::Time),
                "App Metal (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::MetalFragment(GpuOwner::Target),
                "App Fragment (ms)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::MetalExecution(GpuOwner::WindowServer, ExecutionMetric::Time),
                "WindowServer Metal (ms)",
                false,
                2,
            ),
            Row::playback(PlaybackMetric::MetalCommandCount, "App command submissions", false, 0),
        ],
    ),
    (
        "Animation Hitches 归因",
        &[
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::Target, PresentationMetric::Frames),
                "App matched swaps",
                false,
                0,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::Target, PresentationMetric::Hitches),
                "App hitches",
                false,
                0,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::Target, PresentationMetric::HitchRatio),
                "App hitch ratio (ms/s)",
                false,
                2,
            ),
            Row::playback(
                PlaybackMetric::Presentation(PresentationScope::Display, PresentationMetric::HitchRatio),
                "Display hitch ratio (ms/s)",
                false,
                2,
            ),
        ],
    ),
];
