use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ProcessIdentity {
    pub pid: i32,
    pub started_at_unix_micros: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProcessSample {
    pub identity: ProcessIdentity,
    pub footprint_bytes: Option<u64>,
    pub rss_bytes: Option<u64>,
    pub user_cpu_ns: Option<u64>,
    pub system_cpu_ns: Option<u64>,
    pub thread_count: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Startup,
    Steady,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Sample {
    pub elapsed_ms: f64,
    pub unix_micros: u64,
    pub phase: Phase,
    pub process_count: usize,
    pub thread_count: Option<u64>,
    pub tree_footprint_bytes: Option<u64>,
    pub tree_rss_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub processes: Vec<ProcessSample>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FootprintReading {
    pub dedup_bytes: u64,
    pub auxiliary_phys_footprint_bytes: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FootprintCheck {
    pub sample_elapsed_ms: f64,
    pub measured_elapsed_ms: f64,
    pub processes: Vec<ProcessIdentity>,
    pub sampled_footprint_bytes: Option<u64>,
    pub difference_percent: Option<f64>,
    pub reading: Option<FootprintReading>,
    pub unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Summary {
    pub time_to_process_ms: Option<f64>,
    pub time_to_window_ms: Option<f64>,
    pub peak_footprint_mb: Option<f64>,
    pub idle_steady_footprint_mb: Option<f64>,
    pub footprint_dedup_mb: Option<f64>,
    pub peak_rss_mb: Option<f64>,
    pub idle_steady_rss_mb: Option<f64>,
    pub idle_cpu_median_percent: Option<f64>,
    pub idle_cpu_peak_percent: Option<f64>,
    pub peak_process_count: usize,
    pub peak_thread_count: Option<u64>,
    pub complete_footprint_samples: usize,
    pub steady_cpu_samples: usize,
}

#[cfg(any(target_os = "macos", test))]
mod sampling;

#[cfg(target_os = "macos")]
pub use sampling::{sample, unix_micros};

pub fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}

pub fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values = values.collect::<Vec<_>>();
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    let upper = *values.get(mid)?;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + upper) / 2.0
    } else {
        upper
    })
}
