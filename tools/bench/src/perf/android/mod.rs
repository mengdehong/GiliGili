mod adb;
mod frames;
mod parse;
mod private;
mod sample;
#[cfg(test)]
mod tests;

pub(super) use adb::{ACTIVITY, Device, PACKAGE, Target, valid_serial};
pub(super) use parse::{
    Logs, distribution, parse_log_line, parse_memory, parse_proc, parse_refresh, parse_thermal,
};
pub(super) use private::{allocate, private_file};

use super::{Round, Scene, journey, mobile, trace};
use crate::metrics;
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) const PLAYBACK_PROMPT: &str = "请在测试设备上开始播放 ";

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
#[group(skip)]
pub(super) struct Options {
    #[command(subcommand)]
    action: Option<Action>,
    #[command(flatten)]
    target: Target,
    #[command(flatten)]
    perf: mobile::Options,
    #[arg(long,value_parser=["exo","mpv"],default_value="exo")]
    engine: String,
    #[arg(long)]
    apk: Option<PathBuf>,
    #[arg(long,value_parser=clap::value_parser!(u8).range(0..=6),default_value_t=0)]
    max_thermal: u8,
    #[arg(long,value_parser=mobile::nonnegative,default_value_t=60.0)]
    thermal_wait: f64,
    #[arg(long,value_parser=mobile::nonnegative,default_value_t=5.0)]
    cooldown: f64,
    #[arg(long,value_parser=mobile::nonnegative,default_value_t=3.0)]
    settle: f64,
    #[arg(long,value_parser=mobile::positive,default_value_t=1.0)]
    interval: f64,
    #[arg(long,value_parser=mobile::nonnegative,default_value_t=60.0)]
    wait_playback: f64,
    #[arg(long, help = "指定哔哩哔哩 HTTPS 地址，否则提示手动启动播放")]
    playback_url: Option<String>,
}

#[derive(Subcommand)]
enum Action {
    #[command(about = "单独测量冷启动或热启动")]
    Startup(private::Startup),
    #[command(about = "采样当前应用状态")]
    Sample(private::Sampling),
    #[command(about = "持续采样并保留中间记录")]
    Monitor(private::Sampling),
    #[command(about = "回放指定历史记录并采样")]
    Journey(journey::Options),
    #[command(about = "采集或分析 Perfetto 跟踪")]
    Trace(trace::Options),
}

struct Info {
    label: String,
    sdk: Option<u32>,
    cores: Option<u32>,
    version: Option<String>,
    code: Option<u64>,
}

impl Info {
    fn read(device: &Device) -> Result<Self> {
        let label = device.verify()?;
        let sdk = device
            .read(&["shell", "getprop", "ro.build.version.sdk"])
            .trim()
            .parse()
            .ok();
        let cores = device
            .read(&["shell", "getconf", "_NPROCESSORS_ONLN"])
            .trim()
            .parse()
            .ok();
        let (version, code) = parse::version(&device.read(&["shell", "dumpsys", "package", PACKAGE]));
        Ok(Self { label, sdk, cores, version, code })
    }

    fn profile(&self, engine: &str) -> String {
        let target = match self.label.as_str() {
            "GiliGiliPhone" => "avd-phone",
            "GiliGiliTablet" => "avd-tablet",
            "GiliGiliTV" => "avd-tv",
            _ => "ace3",
        };
        format!("android-{target}-{engine}")
    }
}

fn resolve_apk(apk: Option<PathBuf>) -> Result<Option<PathBuf>> {
    let available = |path: &PathBuf| path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
    if let Some(path) = apk {
        ensure!(available(&path), "APK 不存在或为空");
        return Ok(Some(path));
    }
    Ok([
        "release-arm64-v8a",
        "release-universal",
        "debug-arm64-v8a",
        "debug-x86_64",
    ]
    .into_iter()
    .map(|suffix| PathBuf::from(format!("dist/GiliGili-{suffix}.apk")))
    .find(available))
}

fn aggregate(rows: &[Value]) -> Result<Round> {
    let measured = rows.iter().filter(|row| row["baseline"] != true);
    let fallback = measured.clone().all(|row| row["state_changed"] == true);
    let cpu = |only_proc: bool| {
        metrics::median(
            measured
                .clone()
                .filter(|row| fallback || row["state_changed"] != true)
                .filter(|row| !only_proc || row["cpu"]["source"] == "proc")
                .filter_map(|row| row["cpu"]["single_core_percent"].as_f64()),
        )
    };
    let cpu = cpu(true).or_else(|| cpu(false)).context("缺少 CPU 样本")?;
    let memory_mb = metrics::median(measured.filter_map(|row| {
        let kib = row["memory"]["pss_kib"].as_f64()?;
        Some(kib * 1024.0 / 1_000_000.0)
    }))
    .context("缺少内存样本")?;
    let mut round = Round::default();
    round.add("CPU %", (cpu * 1e4).round_ties_even() / 1e4);
    round.add("Memory MB", (memory_mb * 1e4).round_ties_even() / 1e4);
    Ok(round)
}

fn cool_down(device: &Device, limit: u8, timeout: f64) -> Result<()> {
    let start = Instant::now();
    while device.thermal()["status"]
        .as_u64()
        .is_some_and(|status| status > u64::from(limit))
    {
        let remaining = timeout - start.elapsed().as_secs_f64();
        ensure!(remaining > 0.0, "设备热状态仍超过允许值");
        mobile::sleep(remaining.min(2.0))?;
    }
    Ok(())
}

fn playback(d: &Device, args: &Options, url: &str, opening: bool) -> Result<Option<f64>> {
    let mut logs = Logs::default();
    if let Some(link) = &args.playback_url {
        if opening {
            d.stop()?;
        }
        d.start_url(link)?;
    } else {
        if d.pid().is_none() {
            d.start(false)?;
        }
        if let Some(pid) = d.pid() {
            logs.consume(&d.logs(pid), true);
        }
        let prompt = format!("{PLAYBACK_PROMPT}{url}");
        if args.perf.out.as_deref() == Some(Path::new("-")) {
            eprintln!("{prompt}");
        } else {
            let mut out = io::stdout().lock();
            writeln!(out, "{prompt}")?;
            out.flush()?;
        }
    }
    let start = Instant::now();
    loop {
        if let Some(pid) = d.pid() {
            let events = logs.consume(&d.logs(pid), false);
            if opening {
                if let Some(latency) = events.iter().find_map(|event| {
                    event["latency_ms"]
                        .as_f64()
                        .or_else(|| event["first_frame_ms"].as_f64())
                }) {
                    return Ok(Some(latency));
                }
            } else if (logs.state["phase"] == "ready" && logs.state["playing"] == true)
                || (logs.state["playing"] != false
                    && events.iter().any(|event| event["kind"] == "first_frame"))
            {
                return Ok(None);
            }
        }
        let remaining = args.wait_playback - start.elapsed().as_secs_f64();
        ensure!(remaining > 0.0, "等待播放超时");
        mobile::sleep(remaining.min(0.5))?;
    }
}

fn measure(d: &Device, args: &Options, plan: &mobile::Plan) -> Result<Round> {
    let mut round = Round::default();
    let mut rows = Vec::new();
    match plan.scene {
        Scene::Startup => {
            sample::startup(d, "cold", "recreate", 1, args.settle, &mut rows)?;
            let row = rows
                .first()
                .filter(|row| row["valid_for_requested_kind"] == true)
                .context("冷启动条件不符")?;
            let latency = row["home"]["submitted_ms"]
                .as_f64()
                .or_else(|| row["total_ms"].as_f64())
                .context("缺少冷启动耗时")?;
            round.add("Window ms", latency);
            return Ok(round);
        }
        Scene::Idle => {
            d.stop()?;
            d.start(false)?;
        }
        Scene::Hd | Scene::Uhd | Scene::Opening => {
            let url = &plan.video.as_ref().context("缺少测试视频")?.url;
            if let Some(latency) = playback(d, args, url, plan.scene == Scene::Opening)? {
                round.add("Media to frame ms", latency);
                return Ok(round);
            }
        }
        Scene::Package => bail!("安装包无需设备采样"),
        Scene::Switch | Scene::Hidden | Scene::DetailUi | Scene::IdleAnim => {
            bail!("移动端暂不支持扩展场景：{}", plan.scene.spec().name)
        }
    }
    mobile::sleep(plan.warmup)?;
    sample::collect(d, "passive", plan.sample_seconds, args.interval, &mut rows, |_| Ok(()))?;
    aggregate(&rows)
}

pub(super) fn run(args: Options) -> Result<()> {
    if let Some(action) = args.action {
        return match action {
            Action::Journey(opts) => journey::run(opts),
            Action::Trace(opts) => trace::run(opts),
            Action::Startup(opts) => private::startup(opts),
            Action::Sample(opts) => private::sample(opts, false),
            Action::Monitor(opts) => private::sample(opts, true),
        };
    }
    ensure!(
        args.playback_url.as_deref().is_none_or(adb::allowed_url),
        "拒绝非许可播放地址"
    );
    let package = resolve_apk(args.apk.clone())?;
    let d = Device::new(&args.target)?;
    let info = Info::read(&d)?;
    let profile = info.profile(&args.engine);
    let refresh = d.refresh()["hz"].as_f64().map(|hz| (hz * 10.0).round() / 10.0);
    let conditions = json!({"target":info.label,"sdk":info.sdk,"cpu_count":info.cores,
        "engine":args.engine,"refresh_hz":refresh,"memory_metric":"pss_mb","thermal_gate":args.max_thermal});
    let version = info.version.as_deref().unwrap_or(env!("CARGO_PKG_VERSION"));
    mobile::run(&args.perf, &profile, version, conditions, package, |plan, _| {
        let rounds = || {
            (0..plan.runs)
                .map(|index| {
                    if index > 0 {
                        mobile::sleep(args.cooldown)?;
                    }
                    cool_down(&d, args.max_thermal, args.thermal_wait)?;
                    measure(&d, &args, plan)
                })
                .collect()
        };
        match &plan.video {
            Some(server) => d.reverse(server.port, rounds),
            None => rounds(),
        }
    })
}
