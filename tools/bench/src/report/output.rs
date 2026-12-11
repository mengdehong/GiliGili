use super::{
    Metadata, Metric, MetricAggregate, ResultFile, RunSet, SCHEMA_VERSION, Statistics, TargetAggregate,
};
use crate::{
    adapters::AppTarget,
    metrics::Summary,
    platform::Environment,
    scenarios::{Parameters, Scenario},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, SecondsFormat, Utc};
use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub struct PreparedOutput {
    directory: PathBuf,
    created_at: DateTime<Utc>,
}

impl PreparedOutput {
    pub fn prepare(requested: Option<PathBuf>, scenario: Scenario) -> Result<Self> {
        let created_at = Utc::now();
        let directory = requested.unwrap_or_else(|| {
            Path::new("outputs/bench")
                .join(format!("{}_{scenario}", created_at.format("%Y%m%dT%H%M%S%.3fZ")))
        });
        let directory = if scenario == Scenario::Local4kPlay {
            crate::fixtures::output_dir(&directory)?
        } else {
            fs::create_dir_all(&directory).with_context(|| format!("create {}", directory.display()))?;
            directory.canonicalize()?
        };
        ensure!(
            !directory.join("result.json").exists(),
            "result.json already exists in {}",
            directory.display()
        );
        Ok(Self { directory, created_at })
    }

    pub fn metadata(
        &self,
        scenario: Scenario,
        parameters: Parameters,
        environment: Environment,
        targets: Vec<AppTarget>,
    ) -> Metadata {
        Metadata {
            created_at_utc: self.created_at.to_rfc3339_opts(SecondsFormat::Millis, true),
            git_revision: git_revision(),
            scenario,
            cache_semantics: scenario.cache_semantics().into(),
            parameters,
            environment,
            targets,
            playback: None,
            online: None,
            chrome_startup: None,
            startup_window_size: None,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn write(self, report: &ResultFile) -> Result<PathBuf> {
        let path = self.directory.join("result.json");
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
        {
            let mut buffer = BufWriter::new(file.as_file_mut());
            serde_json::to_writer_pretty(&mut buffer, report)?;
            writeln!(buffer)?;
            buffer.flush()?;
        }
        file.persist_noclobber(&path)
            .with_context(|| format!("write {}", path.display()))?;
        Ok(path)
    }
}

impl ResultFile {
    pub fn from_runs(metadata: Metadata, measurements: RunSet) -> Self {
        let aggregates = metadata
            .targets
            .iter()
            .map(|target| {
                let runs = measurements
                    .runs
                    .iter()
                    .filter(|run| run.target == target.name)
                    .collect::<Vec<_>>();
                let metrics = super::table::groups(metadata.scenario)
                    .iter()
                    .flat_map(|(_, rows)| rows.iter())
                    .map(|row| MetricAggregate {
                        metric: row.metric,
                        stats: statistics(runs.iter().filter_map(|run| match row.metric {
                            Metric::Playback(metric) => metric.value(run.playback.as_ref()?),
                            Metric::Online(metric) => metric.value(run.online.as_ref()?),
                            metric => value(metric, &run.summary),
                        })),
                    })
                    .collect();
                TargetAggregate {
                    target: target.name,
                    run_count: runs.len(),
                    metrics,
                }
            })
            .collect();
        Self {
            schema_version: SCHEMA_VERSION,
            metadata,
            measurements,
            aggregates,
        }
    }
}

fn statistics(values: impl Iterator<Item = f64>) -> Option<Statistics> {
    let mut values = values.collect::<Vec<_>>();
    values.sort_by(f64::total_cmp);
    let count = values.len();
    let min = *values.first()?;
    let max = *values.last()?;
    let mid = count / 2;
    let median = if count.is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    };
    let p95 = values[count - count / 20 - 1];
    Some(Statistics { sample_count: count, median, p95, min, max })
}

fn value(metric: Metric, summary: &Summary) -> Option<f64> {
    match metric {
        Metric::TimeToProcessMs => Some(summary.time_to_process_ms),
        Metric::TimeToWindowMs => Some(summary.time_to_window_ms),
        Metric::PeakFootprintMb => summary.peak_footprint_mb,
        Metric::IdleSteadyFootprintMb => summary.idle_steady_footprint_mb,
        Metric::FootprintDedupMb => summary.footprint_dedup_mb,
        Metric::PeakRssMb => summary.peak_rss_mb,
        Metric::IdleSteadyRssMb => summary.idle_steady_rss_mb,
        Metric::IdleCpuMedianPercent => summary.idle_cpu_median_percent,
        Metric::IdleCpuPeakPercent => summary.idle_cpu_peak_percent,
        Metric::PeakProcessCount => Some(summary.peak_process_count as f64),
        Metric::PeakThreadCount => summary.peak_thread_count.map(|count| count as f64),
        Metric::Playback(_) | Metric::Online(_) => None,
    }
}

fn git_revision() -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_even_median_and_nearest_rank_p95() {
        let stats = statistics((1..=20).map(f64::from));
        assert_eq!(
            stats,
            Some(Statistics {
                sample_count: 20,
                median: 10.5,
                p95: 19.0,
                min: 1.0,
                max: 20.0
            })
        );
        assert_eq!(statistics(std::iter::empty()), None);
    }
}
