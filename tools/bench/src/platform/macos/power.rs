use super::{
    native::{Managed, PowerProbe, host_clock_ns},
    observation::wait_until,
};
use crate::local::{Power, PowerBackend, Rails};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const BASELINE_SECS: u64 = 4;
const COOLDOWN: Duration = Duration::from_secs(1);
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(8);
const QUIET_SAMPLES: usize = 4;
const MAX_IDLE_CPU_W: f64 = 1.5;
const MAX_IDLE_SWING_W: f64 = 0.5;

#[derive(Clone, Copy)]
pub struct Baseline {
    pub start: u64,
    pub end: u64,
    quiet: bool,
}

#[derive(Default)]
struct IdleGate {
    recent: std::collections::VecDeque<f64>,
    admitted: Option<u64>,
}

impl IdleGate {
    fn observe(&mut self, reading: &Reading) {
        let Some((watts, _)) = reading.rail("cpu").filter(|(w, _)| (0.0..=MAX_IDLE_CPU_W).contains(w))
        else {
            self.recent.clear();
            self.admitted = None;
            return;
        };
        self.recent.push_back(watts);
        if self.recent.len() > QUIET_SAMPLES {
            self.recent.pop_front();
        }
        if self.admitted.is_none() && self.recent.len() == QUIET_SAMPLES {
            let min = self.recent.iter().copied().fold(f64::INFINITY, f64::min);
            let max = self.recent.iter().copied().fold(0.0, f64::max);
            if max - min <= MAX_IDLE_SWING_W {
                self.admitted = Some(reading.end_ns);
            }
        }
    }

    fn window(&self, now: u64, deadline: u64, duration: u64) -> Option<Baseline> {
        let quiet = self.admitted.is_some_and(|start| start <= deadline);
        let start = self.admitted.unwrap_or(deadline).min(deadline);
        let end = start + duration;
        (now >= end).then_some(Baseline { start, end, quiet })
    }
}

pub fn baseline(
    sampler: Option<&Sampler>,
    seconds: u64,
    mut observe: impl FnMut() -> Result<()>,
) -> Result<Baseline> {
    let duration = Duration::from_secs(seconds).as_nanos() as u64;
    let mut gate = IdleGate::default();
    let mut reader = sampler.map(|s| File::open(&s.path).map(BufReader::new)).transpose()?;
    if reader.is_some() {
        wait_until(Instant::now() + COOLDOWN)?;
    }
    let start = host_clock_ns();
    let deadline = if reader.is_some() {
        start + ADMISSION_TIMEOUT.as_nanos() as u64
    } else {
        start
    };
    let mut line = Vec::new();
    loop {
        if let Some(reader) = &mut reader {
            while reader.read_until(b'\n', &mut line)? > 0 {
                if line.last() != Some(&b'\n') {
                    break;
                }
                if let Ok(reading) = serde_json::from_slice::<Reading>(&line)
                    && reading.start_ns >= start
                {
                    gate.observe(&reading);
                }
                line.clear();
            }
        }
        if let Some(window) = gate.window(host_clock_ns(), deadline, duration) {
            if sampler.is_some() && !window.quiet {
                eprintln!("  IOReport · 基线未完全静默，保留超时回退窗口");
            }
            return Ok(window);
        }
        observe()?;
        wait_until(Instant::now() + Duration::from_millis(10))?;
    }
}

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

    pub fn finish(self, window: Option<Baseline>, steady: Option<(u64, u64)>) -> Result<Power> {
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
        let baseline = rails_in(&samples, window.map(|b| (b.start, b.end)));
        let steady = rails_in(&samples, steady);
        Ok(Power {
            backend: Some(PowerBackend::Ioreport),
            unavailable_reason: status
                .filter(|s| !s.success())
                .map(|s| format!("IOReport exited early ({s})")),
            raw_path: Some(path),
            baseline_quiet: window.map(|b| b.quiet && baseline.cpu_power_w.is_some()),
            baseline_start_host_ns: window.map(|b| b.start),
            baseline_end_host_ns: window.map(|b| b.end),
            delta_soc_power_w: difference(steady.soc_power_w, baseline.soc_power_w),
            delta_cpu_power_w: difference(steady.cpu_power_w, baseline.cpu_power_w),
            delta_gpu_power_w: difference(steady.gpu_power_w, baseline.gpu_power_w),
            baseline,
            steady,
        })
    }
}

fn rails_in(samples: &[Reading], window: Option<(u64, u64)>) -> Rails {
    let Some((start, end)) = window else {
        return Rails::default();
    };
    let readings = samples
        .iter()
        .filter(|s| s.start_ns >= start && s.end_ns <= end)
        .collect::<Vec<_>>();
    summarize(&readings)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(t: u64, watts: f64) -> Reading {
        Reading {
            start_ns: t - 1,
            end_ns: t,
            energy: vec![Energy { name: "CPU Energy".into(), watts }],
            gpu: vec![],
            agx_util_pct: None,
        }
    }

    #[test]
    fn excludes_launch_trace_and_partial_intervals_from_idle_and_playback() {
        let mut samples = vec![
            reading(1, 7.0),
            reading(2, 0.5),
            reading(3, 0.25),
            reading(4, 9.0),
            reading(6, 1.0),
        ];
        samples.push(Reading { start_ns: 3, end_ns: 6, ..reading(6, 6.0) });
        let baseline = rails_in(&samples, Some((1, 3)));
        let steady = rails_in(&samples, Some((5, 6)));
        assert_eq!((baseline.samples, steady.samples), (2, 1));
        assert_eq!(baseline.cpu_power_w, Some(0.375));
        assert_eq!(difference(steady.cpu_power_w, baseline.cpu_power_w), Some(0.625));
        assert_eq!(difference(baseline.cpu_power_w, steady.cpu_power_w), Some(-0.625));
        assert_eq!(rails_in(&samples, None).samples, 0);
    }

    #[test]
    fn requires_consecutive_stable_readings_and_restarts_on_a_spike() -> Result<()> {
        let mut gate = IdleGate::default();
        for (i, w) in [7.0, 0.1, 1.2, 0.3, 0.2, 0.1].into_iter().enumerate() {
            gate.observe(&reading(i as u64 + 1, w));
        }
        assert!(gate.admitted.is_none());
        gate.observe(&reading(7, 0.2));
        assert_eq!(gate.admitted, Some(7));
        gate.observe(&reading(8, 5.0));
        assert!(gate.window(11, 20, 4).is_none());
        for t in 9..=12 {
            gate.observe(&reading(t, 0.25));
        }
        let window = gate.window(16, 20, 4).context("quiet window")?;
        assert_eq!((window.start, window.end, window.quiet), (12, 16, true));
        gate.observe(&reading(17, 6.0));
        let fallback = gate.window(24, 20, 4).context("bounded fallback")?;
        assert_eq!((fallback.start, fallback.end, fallback.quiet), (20, 24, false));
        Ok(())
    }
}
