use super::{
    Format, Input, Metadata, MetricAggregate, ResultFile, RunSet, SCHEMA_VERSION, Statistics,
    TargetAggregate,
};
use crate::{
    adapters::AppTarget,
    platform::Environment,
    scenarios::{Parameters, Scenario},
};
use anyhow::{Context, Result};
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

pub struct Artifacts {
    pub json: PathBuf,
    pub markdown: PathBuf,
    pub html: PathBuf,
}

impl Artifacts {
    fn in_directory(directory: &Path) -> Self {
        Self {
            json: directory.join("result.json"),
            markdown: directory.join("summary.md"),
            html: directory.join("report.html"),
        }
    }

    fn ensure_available(&self) -> Result<()> {
        for path in [&self.json, &self.markdown, &self.html] {
            match fs::symlink_metadata(path) {
                Ok(_) => anyhow::bail!("{} already exists", path.display()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).with_context(|| format!("inspect {}", path.display())),
            }
        }
        Ok(())
    }
}

impl PreparedOutput {
    pub fn prepare(requested: Option<PathBuf>, scenario: Scenario) -> Result<Self> {
        let created_at = Utc::now();
        let directory = requested.unwrap_or_else(|| {
            let root = Path::new("outputs/bench");
            let root = if scenario == Scenario::DanmakuMask {
                root.join("danmaku-mask")
            } else {
                root.into()
            };
            root.join(format!("{}_{scenario}", created_at.format("%Y%m%dT%H%M%S%.3fZ")))
        });
        let directory = if scenario == Scenario::Local4kPlay {
            crate::fixtures::output_dir(&directory)?
        } else {
            fs::create_dir_all(&directory).with_context(|| format!("create {}", directory.display()))?;
            directory.canonicalize()?
        };
        Artifacts::in_directory(&directory).ensure_available()?;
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
            viewport: None,
            playback: None,
            online: None,
            chrome_startup: None,
            startup_window_size: None,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn write(self, report: &ResultFile) -> Result<Artifacts> {
        let artifacts = Artifacts::in_directory(&self.directory);
        persist_new(&artifacts.json, |buffer| {
            serde_json::to_writer_pretty(&mut *buffer, report)?;
            writeln!(buffer)?;
            Ok(())
        })?;
        let input = Input {
            result: report,
            path: &artifacts.json,
            output: Some(&artifacts.json),
        };
        for (path, format) in [(&artifacts.markdown, Format::Markdown), (&artifacts.html, Format::Html)]
        {
            persist_new(path, |buffer| {
                buffer.write_all(super::render(input, format).as_bytes())?;
                Ok(())
            })?;
        }
        Ok(artifacts)
    }
}

fn persist_new(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<&mut fs::File>) -> Result<()>,
) -> Result<()> {
    let directory = path.parent().context("report artifact has no parent directory")?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    {
        let mut buffer = BufWriter::new(file.as_file_mut());
        write(&mut buffer).with_context(|| format!("write {}", path.display()))?;
        buffer.flush().with_context(|| format!("flush {}", path.display()))?;
    }
    file.persist_noclobber(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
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
                        stats: statistics(runs.iter().filter_map(|run| row.metric.read_run(run))),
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
    fn saves_the_three_artifacts_without_changing_the_raw_result() -> Result<()> {
        let result = super::super::human::tests::fixture();
        let dir = tempfile::tempdir()?;
        let output = PreparedOutput::prepare(Some(dir.path().into()), Scenario::ColdStart)?;
        let artifacts = output.write(&result)?;
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&artifacts.json)?)?;
        assert_eq!(saved, serde_json::to_value(&result)?);
        assert!(fs::read_to_string(artifacts.markdown)?.contains("逐轮与采集明细"));
        assert!(fs::read_to_string(artifacts.html)?.contains("<!doctype html>"));
        assert!(PreparedOutput::prepare(Some(dir.path().into()), Scenario::ColdStart).is_err());
        Ok(())
    }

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
