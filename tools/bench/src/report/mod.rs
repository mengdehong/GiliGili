mod human;
mod local;
mod online;
mod table;

use crate::{
    adapters::{AppTarget, ChromeLoginSource, ChromeStartupMode, TargetName},
    metrics::{FootprintCheck, Sample, Summary},
    platform::{Environment, Shutdown},
    scenarios::{Parameters, Scenario},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::BufReader, path::Path};
pub use human::{Format, Input, render, render_comparison, render_suite, write};

#[cfg(target_os = "macos")]
mod output;

#[cfg(target_os = "macos")]
pub use output::*;

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Deserialize, Serialize)]
pub struct ResultFile {
    pub schema_version: u32,
    pub metadata: Metadata,
    #[serde(flatten)]
    pub measurements: RunSet,
    pub aggregates: Vec<TargetAggregate>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Metadata {
    pub created_at_utc: String,
    pub git_revision: Option<String>,
    pub scenario: Scenario,
    pub cache_semantics: String,
    pub parameters: Parameters,
    pub environment: Environment,
    pub targets: Vec<AppTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<crate::viewport::Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<crate::local::Config>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<crate::online::Config>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_startup: Option<ChromeStartup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_window_size: Option<crate::local::WindowSize>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct RunSet {
    pub warmups: Vec<RunRecord>,
    pub runs: Vec<RunRecord>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RunRecord {
    pub round: Option<u32>,
    pub target: TargetName,
    pub before_launch: Shutdown,
    pub after_run: Shutdown,
    pub samples: Vec<Sample>,
    pub footprint: Option<FootprintCheck>,
    pub summary: Summary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<crate::local::Playback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<crate::online::Playback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_web: Option<ChromeWeb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session: Option<NativeSession>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_window: Option<crate::local::WindowBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_navigation: Option<ChromeNavigation>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeSession {
    Guest,
    AccountSelected,
    SignedIn,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ChromeStartup {
    pub official_home: bool,
    #[serde(default)]
    pub mode: ChromeStartupMode,
    #[serde(default, alias = "login_clone_requested")]
    pub login_requested: bool,
    #[serde(default)]
    pub login_source: ChromeLoginSource,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ChromeNavigation {
    pub first_visible_home_link_ms: f64,
    pub resident_baseline: Option<ChromeBaseline>,
    pub delta_footprint_mib: Option<f64>,
    pub delta_dedup_footprint_mib: Option<f64>,
    pub delta_rss_mib: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ChromeBaseline {
    pub samples: Vec<Sample>,
    pub footprint: Option<FootprintCheck>,
    pub resources: crate::local::Resources,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct ChromeWeb {
    #[serde(default, alias = "login_clone_requested")]
    pub login_requested: bool,
    #[serde(default)]
    pub login_source: ChromeLoginSource,
    pub login_reused: bool,
    pub web_logged_in: Option<bool>,
    pub page_ready: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TargetAggregate {
    pub target: TargetName,
    pub run_count: usize,
    pub metrics: Vec<MetricAggregate>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    TimeToProcessMs,
    TimeToWindowMs,
    PeakFootprintMb,
    IdleSteadyFootprintMb,
    FootprintDedupMb,
    PeakRssMb,
    IdleSteadyRssMb,
    IdleCpuMedianPercent,
    IdleCpuPeakPercent,
    PeakProcessCount,
    PeakThreadCount,
    ChromeVisibleHomeMs,
    ChromeBlankFootprintMb,
    ChromeBlankDedupMb,
    ChromeBlankRssMb,
    ChromeBlankCpu,
    ChromeDeltaFootprintMb,
    ChromeDeltaDedupMb,
    ChromeDeltaRssMb,
    Playback(local::PlaybackMetric),
    Online(online::OnlineMetric),
}

impl Metric {
    pub fn read_run(self, run: &RunRecord) -> Option<f64> {
        let summary: &Summary = &run.summary;
        let baseline = || Some(&run.chrome_navigation.as_ref()?.resident_baseline.as_ref()?.resources);

        let resident = baseline().is_some();

        match self {
            Metric::TimeToProcessMs if !resident => summary.time_to_process_ms,
            Metric::TimeToWindowMs if !resident => summary.time_to_window_ms,
            Metric::PeakFootprintMb => summary.peak_footprint_mb,
            Metric::IdleSteadyFootprintMb => summary.idle_steady_footprint_mb,
            Metric::FootprintDedupMb => summary.footprint_dedup_mb,
            Metric::PeakRssMb => summary.peak_rss_mb,
            Metric::IdleSteadyRssMb => summary.idle_steady_rss_mb,
            Metric::IdleCpuMedianPercent => summary.idle_cpu_median_percent,
            Metric::IdleCpuPeakPercent => summary.idle_cpu_peak_percent,
            Metric::PeakProcessCount => Some(summary.peak_process_count as f64),
            Metric::PeakThreadCount => summary.peak_thread_count.map(|count| count as f64),
            Metric::ChromeVisibleHomeMs => {
                Some(run.chrome_navigation.as_ref()?.first_visible_home_link_ms)
            }
            Metric::ChromeBlankFootprintMb => baseline()?.steady_footprint_mb,
            Metric::ChromeBlankDedupMb => baseline()?.dedup_footprint_mb,
            Metric::ChromeBlankRssMb => baseline()?.steady_rss_mb,
            Metric::ChromeBlankCpu => baseline()?.steady_cpu_pct,
            Metric::ChromeDeltaFootprintMb => run.chrome_navigation.as_ref()?.delta_footprint_mib,
            Metric::ChromeDeltaDedupMb => run.chrome_navigation.as_ref()?.delta_dedup_footprint_mib,
            Metric::ChromeDeltaRssMb => run.chrome_navigation.as_ref()?.delta_rss_mib,
            Metric::TimeToProcessMs | Metric::TimeToWindowMs => None,
            Metric::Playback(metric) => {
                if let Some(playback) = &run.playback {
                    metric.value(playback)
                } else {
                    let playback = run.online.as_ref()?;
                    playback
                        .failure
                        .is_none()
                        .then(|| metric.trace_value(playback.xctrace.as_ref()?))
                        .flatten()
                }
            }
            Metric::Online(metric) => metric.value(run.online.as_ref()?),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MetricAggregate {
    pub metric: Metric,
    pub stats: Option<Statistics>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Statistics {
    pub sample_count: usize,
    pub median: f64,
    pub p95: f64,
    pub min: f64,
    pub max: f64,
}

pub fn read(path: &Path) -> Result<ResultFile> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let result: ResultFile = serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("read benchmark JSON {}", path.display()))?;
    ensure!(
        result.schema_version == SCHEMA_VERSION,
        "unsupported result schema version {} (expected {SCHEMA_VERSION})",
        result.schema_version
    );
    ensure!(!result.aggregates.is_empty(), "result has no target aggregates");
    Ok(result)
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    #[test]
    fn chrome_login_report_has_only_boolean_observations() -> Result<()> {
        let observed = ChromeWeb {
            login_requested: true,
            login_source: ChromeLoginSource::TestProfile,
            login_reused: true,
            web_logged_in: Some(true),
            page_ready: true,
        };
        assert_eq!(
            serde_json::to_value(observed)?,
            serde_json::json!({
                "login_requested": true, "login_source": "test_profile", "login_reused": true, "web_logged_in": true, "page_ready": true,
            })
        );
        Ok(())
    }
}
