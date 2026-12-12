pub mod vision;

#[cfg(target_os = "macos")]
mod greybox;
#[cfg(target_os = "macos")]
mod http;

#[cfg(target_os = "macos")]
mod runner;
#[cfg(target_os = "macos")]
pub use runner::run;

use crate::fixtures::Media;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, str::FromStr};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum PowerBackend {
    #[default]
    Auto,
    Ioreport,
    Powermetrics,
    None,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum TraceMode {
    #[default]
    None,
    Power,
    Metal,
    Hitches,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    pub media: Media,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piliplus_offline: Option<OfflineCache>,
    pub play_secs: u64,
    #[serde(default)]
    pub play_warmup_secs: u64,
    #[serde(default)]
    pub window_size: Option<WindowSize>,
    #[serde(default)]
    pub open_method: OpenPreference,
    pub baseline_secs: u64,
    pub power_backend: PowerBackend,
    pub xctrace: TraceMode,
    pub guided: bool,
    pub greybox: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum OpenPreference {
    #[default]
    Auto,
    Os,
    Ax,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct WindowSize {
    pub width_pt: u32,
    pub height_pt: u32,
}

impl WindowSize {
    pub const DEFAULT: Self = Self { width_pt: 1280, height_pt: 800 };

    #[cfg(target_os = "macos")]
    pub fn bounds(self) -> WindowBounds {
        WindowBounds {
            x_pt: 64.0,
            y_pt: 96.0,
            width_pt: f64::from(self.width_pt),
            height_pt: f64::from(self.height_pt),
        }
    }
}

impl std::fmt::Display for WindowSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width_pt, self.height_pt)
    }
}

impl FromStr for WindowSize {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let error = "expected WxH in logical points, each between 1 and 16384";
        let (width, height) = value.split_once('x').ok_or(error)?;
        let parse = |text: &str| {
            text.parse::<u32>()
                .ok()
                .filter(|v| (1..=16384).contains(v))
                .ok_or(error)
        };
        Ok(Self { width_pt: parse(width)?, height_pt: parse(height)? })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct WindowBounds {
    pub x_pt: f64,
    pub y_pt: f64,
    pub width_pt: f64,
    pub height_pt: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenMethod {
    OsOpenFile,
    AxFileDialog,
    ChromeLocalHttpVideo,
    PiliplusOfflineCache,
    Guided,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Window {
    pub id: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub capture_width_px: usize,
    pub capture_height_px: usize,
    #[serde(default)]
    pub bounds: Option<WindowBounds>,
    #[serde(default)]
    pub backing_scale: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Playback {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<crate::viewport::Evidence>,
    pub open_method: OpenMethod,
    #[serde(default)]
    pub open_method_reason: Option<String>,
    #[serde(default)]
    pub target_pid: Option<i32>,
    pub window: Option<Window>,
    #[serde(default)]
    pub requested_window_bounds: Option<WindowBounds>,
    #[serde(default)]
    pub final_window_bounds: Option<WindowBounds>,
    #[serde(default)]
    pub window_warnings: Vec<String>,
    pub t0_host_ns: Option<u64>,
    pub application_ready_host_ns: Option<u64>,
    pub baseline_start_host_ns: Option<u64>,
    pub baseline_end_host_ns: Option<u64>,
    pub failure: Option<String>,
    pub visual: Option<vision::Visual>,
    pub capture: Option<vision::CaptureQuality>,
    #[serde(default)]
    pub frame_observations: Option<PathBuf>,
    #[serde(default)]
    pub idle_samples: Vec<crate::metrics::Sample>,
    pub resources: Resources,
    pub idle_resources: Resources,
    pub power: Power,
    pub greybox: Option<Greybox>,
    pub xctrace: Option<Trace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline: Option<OfflineEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoder: Option<DecodeEvidence>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct OfflineCache {
    pub title: String,
    pub part_title: String,
    pub bvid: String,
    pub cid: u64,
    pub quality: u16,
    pub video_path: PathBuf,
    pub audio_path: Option<PathBuf>,
    pub video_packets_verified: usize,
    pub audio_packets_verified: Option<usize>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct OfflineEvidence {
    pub start_position_secs: Option<f64>,
    pub end_position_secs: Option<f64>,
    pub matched_file_handles: bool,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub network_intervals: usize,
    #[serde(default)]
    pub network_duration_secs: Option<u64>,
    #[serde(default)]
    pub network_unavailable_reason: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct DecodeEvidence {
    pub width: u32,
    pub height: u32,
    pub codec: Option<String>,
    pub hardware_decoder: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Resources {
    pub steady_footprint_mb: Option<f64>,
    pub peak_footprint_mb: Option<f64>,
    pub dedup_footprint_mb: Option<f64>,
    pub steady_rss_mb: Option<f64>,
    #[serde(default)]
    pub peak_rss_mb: Option<f64>,
    pub steady_cpu_pct: Option<f64>,
    pub peak_cpu_pct: Option<f64>,
    pub peak_processes: Option<usize>,
    pub peak_threads: Option<u64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Power {
    pub backend: Option<PowerBackend>,
    pub unavailable_reason: Option<String>,
    pub raw_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_quiet: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_start_host_ns: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_end_host_ns: Option<u64>,
    pub baseline: Rails,
    pub steady: Rails,
    pub delta_soc_power_w: Option<f64>,
    pub delta_cpu_power_w: Option<f64>,
    pub delta_gpu_power_w: Option<f64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Rails {
    pub samples: usize,
    pub soc_power_w: Option<f64>,
    pub package_power_w: Option<f64>,
    pub cpu_power_w: Option<f64>,
    pub gpu_power_w: Option<f64>,
    pub ane_power_w: Option<f64>,
    pub dram_power_w: Option<f64>,
    pub gpu_util_pct: Option<f64>,
    pub agx_util_pct: Option<f64>,
    pub gpu_active_mhz: Option<f64>,
    pub cpu_channels: Vec<String>,
    pub gpu_channels: Vec<String>,
    pub ane_channels: Vec<String>,
    pub dram_channels: Vec<String>,
    pub gpu_residency_channels: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Greybox {
    pub log: Option<PathBuf>,
    pub attempt: Option<u64>,
    pub mpv_file_loaded_ms: Option<f64>,
    pub first_frame_produced_ms: Option<f64>,
    pub first_frame_paint_pass_ms: Option<f64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Trace {
    pub template: String,
    pub recording: Option<PathBuf>,
    pub toc: Option<PathBuf>,
    pub exports: Vec<TraceExport>,
    pub unavailable_reason: Option<String>,
    #[serde(default)]
    pub steady_window: Option<TraceWindow>,
    #[serde(default)]
    pub target_pids: Vec<i32>,
    #[serde(default)]
    pub metal: Option<MetalTrace>,
    #[serde(default)]
    pub hitches: Option<HitchTrace>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TraceWindow {
    pub start_ns: u64,
    pub end_ns: u64,
    pub recording_duration_ns: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuOwner {
    Target,
    WindowServer,
    Other,
    Unattributed,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MetalTrace {
    pub window_server_pids: Vec<i32>,
    pub execution: std::collections::BTreeMap<GpuOwner, GpuExecution>,
    pub target_command_submissions: u64,
    pub target_command_interval_ms: IntervalStats,
    pub target_encoder_labels: std::collections::BTreeMap<String, u64>,
    pub target_surface_formats: std::collections::BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GpuExecution {
    pub intervals: usize,
    pub engine_time_ms: f64,
    pub share_pct: Option<f64>,
    pub interval_ms: IntervalStats,
    pub engine_time_ms_by_channel: std::collections::BTreeMap<String, f64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct IntervalStats {
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub max_ms: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct HitchTrace {
    pub target_presented_frame_count: usize,
    pub target_frame_lifetime_ms: IntervalStats,
    pub display_presented_frame_count: usize,
    pub display_frame_lifetime_ms: IntervalStats,
    pub target_hitch_count: usize,
    pub target_hitch_total_ms: f64,
    pub target_hitch_ratio_ms_per_sec: f64,
    pub target_max_hitch_ms: Option<f64>,
    pub display_hitch_count: usize,
    pub display_hitch_total_ms: f64,
    pub display_hitch_ratio_ms_per_sec: f64,
    pub display_max_hitch_ms: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TraceExport {
    pub schema: String,
    pub path: PathBuf,
    pub rows: u64,
}
