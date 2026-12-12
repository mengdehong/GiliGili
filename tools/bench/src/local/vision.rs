use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnsetMethod {
    CrcBarcodePts,
    SustainedWindowMotionPts,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Visual {
    pub onset_method: OnsetMethod,
    pub first_presentation_host_ns: u64,
    pub time_to_first_frame_ms: Option<f64>,
    pub first_observed_frame: Option<u16>,
    #[serde(default)]
    pub steady_first_frame: Option<u16>,
    #[serde(default)]
    pub steady_last_frame: Option<u16>,
    #[serde(default)]
    pub steady_start_host_ns: Option<u64>,
    #[serde(default)]
    pub steady_end_host_ns: Option<u64>,
    pub source_fps: f64,
    pub rendered_fps: Option<f64>,
    pub unique_frames: Option<usize>,
    pub frame_interval_p50_ms: Option<f64>,
    pub frame_interval_p95_ms: Option<f64>,
    pub frame_interval_max_ms: Option<f64>,
    pub missed_frames: Option<u32>,
    pub missed_frames_pct: Option<f64>,
    pub backward_jumps: Option<usize>,
    pub observed_in_gap_frames: Option<u32>,
    pub steady_window_secs: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaptureQuality {
    pub callbacks: usize,
    pub complete_frames: usize,
    pub valid_barcode_frames: Option<usize>,
    pub capture_gaps: usize,
    pub gap_threshold_ms: f64,
    pub max_callback_gap_ms: Option<f64>,
    pub max_pts_gap_ms: Option<f64>,
    pub callback_delay_p95_ms: Option<f64>,
    pub capture_cpu_pct: Option<f64>,
    pub vision_cpu_pct: Option<f64>,
    pub capture_window_coverage_pct: f64,
}
