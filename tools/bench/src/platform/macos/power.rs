use super::native::{Managed, PowerProbe};
use crate::local::{Power, PowerBackend, Rails};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct Sampler {
    child: Managed,
    path: PathBuf,
}

pub fn start(
    probe: &PowerProbe,
    backend: PowerBackend,
    cadence: u64,
    directory: &Path,
    result: &mut Power,
) -> Option<Sampler> {
    match backend {
        PowerBackend::Auto | PowerBackend::Ioreport => {
            if let Some(path) = &probe.path {
                match Sampler::start(path, cadence, directory) {
                    Ok(sampler) => return Some(sampler),
                    Err(error) => result.unavailable_reason = Some(format!("{error:#}")),
                }
            } else {
                result.unavailable_reason = probe.error.clone();
            }
        }
        PowerBackend::Powermetrics => result.unavailable_reason = Some(
            "powermetrics is not a verified backend on this host; privileged sampling was unavailable"
                .into(),
        ),
        PowerBackend::None => {}
    }
    None
}

impl Sampler {
    pub fn start(helper: &Path, cadence: u64, directory: &Path) -> Result<Self> {
        let path = directory.join("ioreport.jsonl");
        let child = Managed(
            Command::new(helper)
                .args([cadence.clamp(100, 1000).to_string(), "0".into()])
                .stdin(Stdio::null())
                .stdout(File::create_new(&path)?)
                .stderr(File::create_new(directory.join("ioreport.stderr"))?)
                .spawn()
                .context("start IOReport sampler")?,
        );
        Ok(Self { child, path })
    }

    pub fn finish(self, baseline: Option<(u64, u64)>, steady: Option<(u64, u64)>) -> Result<Power> {
        let Self { mut child, path } = self;
        let status = child.0.try_wait()?;
        drop(child);
        let file = File::open(&path)?;
        let mut samples = Vec::new();
        let mut lines = BufReader::new(file).split(b'\n').peekable();
        while let Some(line) = lines.next() {
            let line = line?;
            if line.is_empty() {
                continue;
            }
            match serde_json::from_slice::<Reading>(&line) {
                Ok(reading) => samples.push(reading),
                Err(error) if lines.peek().is_none() && error.is_eof() => break,
                Err(error) => return Err(error).context("invalid IOReport reading"),
            }
        }
        ensure!(!samples.is_empty(), "IOReport produced no live samples (exit: {status:?})");
        let summarize = |window: Option<(u64, u64)>| {
            let readings = samples
                .iter()
                .filter(|s| window.is_some_and(|(a, b)| s.start_ns >= a && s.end_ns <= b))
                .collect::<Vec<_>>();
            summarize(&readings)
        };
        let baseline = summarize(baseline);
        let steady = summarize(steady);
        Ok(Power {
            backend: Some(PowerBackend::Ioreport),
            unavailable_reason: status
                .filter(|s| !s.success())
                .map(|s| format!("IOReport exited early ({s})")),
            raw_path: Some(path),
            delta_soc_power_w: difference(steady.soc_power_w, baseline.soc_power_w),
            delta_cpu_power_w: difference(steady.cpu_power_w, baseline.cpu_power_w),
            delta_gpu_power_w: difference(steady.gpu_power_w, baseline.gpu_power_w),
            baseline,
            steady,
        })
    }
}

fn difference(steady: Option<f64>, baseline: Option<f64>) -> Option<f64> {
    Some(steady? - baseline?)
}

#[derive(Deserialize)]
struct Reading {
    start_ns: u64,
    end_ns: u64,
    energy: Vec<Energy>,
    gpu: Vec<Gpu>,
    agx_util_pct: Option<f64>,
}

#[derive(Deserialize)]
struct Energy {
    name: String,
    watts: f64,
}

#[derive(Deserialize)]
struct Gpu {
    name: String,
    util_pct: Option<f64>,
    active_mhz: Option<f64>,
}

impl Reading {
    fn rail(&self, rail: &str) -> Option<(f64, Vec<&str>)> {
        let normalized = |name: &str| name.to_ascii_lowercase().replace('_', " ");
        let canonical = format!("{rail} energy");
        let mut aggregate = Vec::new();
        let mut per_die = Vec::new();
        let mut direct = Vec::new();
        for ch in &self.energy {
            let name = normalized(&ch.name);
            if name == canonical {
                aggregate.push(ch);
            } else if name.starts_with("die ")
                && (name.ends_with(&format!(" {canonical}")) || name.ends_with(&format!(" {rail}")))
            {
                per_die.push(ch);
            } else if name == rail {
                direct.push(ch);
            }
        }
        let channels = [aggregate, per_die, direct].into_iter().find(|list| !list.is_empty())?;
        if channels.iter().map(|c| &c.name).collect::<BTreeSet<_>>().len() != channels.len() {
            return None;
        }
        Some((
            channels.iter().map(|c| c.watts).sum(),
            channels.iter().map(|c| c.name.as_str()).collect(),
        ))
    }

    fn residency(&self) -> Option<&Gpu> {
        self.gpu
            .iter()
            .find(|ch| ch.name.eq_ignore_ascii_case("gpuph"))
            .or_else(|| (self.gpu.len() == 1).then(|| &self.gpu[0]))
    }
}

fn summarize(samples: &[&Reading]) -> Rails {
    let weighted = |metric: &dyn Fn(&Reading) -> Option<f64>| {
        let (sum, total) = samples
            .iter()
            .filter_map(|s| Some((metric(s)?, s.end_ns.checked_sub(s.start_ns)? as f64)))
            .fold((0.0, 0.0), |(sum, total), (value, weight)| {
                (sum + value * weight, total + weight)
            });
        (total > 0.0).then(|| sum / total)
    };
    let watts = |rail| weighted(&|s| s.rail(rail).map(|(w, _)| w));
    let channels = |rail| {
        samples
            .iter()
            .filter_map(|s| s.rail(rail))
            .flat_map(|(_, n)| n)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    Rails {
        samples: samples.len(),
        soc_power_w: weighted(&|s| Some(s.rail("cpu")?.0 + s.rail("gpu")?.0 + s.rail("ane")?.0)),
        package_power_w: watts("package"),
        cpu_power_w: watts("cpu"),
        gpu_power_w: watts("gpu"),
        ane_power_w: watts("ane"),
        dram_power_w: watts("dram"),
        gpu_util_pct: weighted(&|s| s.residency()?.util_pct),
        agx_util_pct: weighted(&|s| s.agx_util_pct),
        gpu_active_mhz: weighted(&|s| s.residency()?.active_mhz),
        cpu_channels: channels("cpu"),
        gpu_channels: channels("gpu"),
        ane_channels: channels("ane"),
        dram_channels: channels("dram"),
        gpu_residency_channels: samples
            .iter()
            .filter_map(|s| Some(s.residency()?.name.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    }
}
