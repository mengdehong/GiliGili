use super::{Round, Scene, mobile};
#[cfg(any(test, target_os = "macos"))]
use crate::metrics;
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Args)]
pub(super) struct Options {
    #[command(flatten)]
    perf: mobile::Options,
    #[arg(long, default_value = "release", value_parser = ["debug", "release"])]
    variant: String,
    #[arg(long, help = "测量指定的 .app 目录或压缩包")]
    app: Option<PathBuf>,
    #[arg(long)]
    udid: Option<String>,
    #[arg(long, default_value = "1", value_parser = mobile::positive)]
    interval: f64,
    #[arg(long, default_value = "30", value_parser = mobile::positive)]
    timeout: f64,
}

#[derive(Clone, Copy)]
pub(super) enum Platform {
    Ios,
    Tvos,
}

struct Simulator {
    set: PathBuf,
    tmp: PathBuf,
    udid: String,
    bundle: &'static str,
}

fn output(cmd: &mut Command, seconds: u64) -> Result<String> {
    let bytes = mobile::capture(cmd, Duration::from_secs(seconds), 1024 * 1024)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}

impl Simulator {
    fn command(&self, operation: &str) -> Command {
        let mut cmd = Command::new("xcrun");
        cmd.args(["simctl", "--set"]).arg(&self.set).arg(operation);
        cmd
    }

    fn boot(platform: Platform, name: &str, udid: Option<&str>) -> Result<Self> {
        let (bundle, id_file) = match platform {
            Platform::Ios => ("io.github.giligili.ios", "ios-id"),
            Platform::Tvos => ("io.github.giligili.tv", "tv-id"),
        };
        let root = env::var_os("GILIGILI_APPLE_ROOT")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".mobile"));
        let runtime = root.join("runtime");
        let id = runtime.join(id_file);
        let udid = if let Some(id) = udid {
            id.trim().to_owned()
        } else {
            if !id.is_file() || fs::read_to_string(&id)?.trim().is_empty() {
                output(
                    Command::new("scripts/mobile/tvos")
                        .arg("boot")
                        .env("GILIGILI_APPLE_PLATFORM", name),
                    120,
                )
                .context("无法创建模拟器")?;
            }
            fs::read_to_string(id)?.trim().to_owned()
        };
        ensure!(uuid::Uuid::try_parse(&udid).is_ok(), "无效的模拟器 UDID");
        let tmp = root.join("tmp");
        fs::create_dir_all(&tmp)?;
        let sim = Self {
            tmp: tmp.canonicalize()?,
            set: std::path::absolute(runtime.join("Devices"))?,
            udid,
            bundle,
        };
        output(sim.command("bootstatus").args([&sim.udid, "-b"]), 120).context("模拟器启动失败")?;
        Ok(sim)
    }

    fn log_directory(&self) -> Result<tempfile::TempDir> {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let dir = builder.prefix("perf-").tempdir_in(&self.tmp)?;
        for name in ["stdout", "stderr"] {
            fs::File::create_new(dir.path().join(name))?;
        }
        Ok(dir)
    }

    fn launch(&self, plan: &mobile::Plan, dir: &Path) -> Result<Command> {
        let mut cmd = self.command("launch");
        for key in env::vars_os()
            .map(|(k, _)| k)
            .filter(|k| k.to_string_lossy().starts_with("SIMCTL_CHILD_GILIGILI_"))
        {
            cmd.env_remove(key);
        }
        cmd.arg("--terminate-running-process")
            .arg(format!("--stdout={}", dir.join("stdout").display()))
            .arg(format!("--stderr={}", dir.join("stderr").display()))
            .args([&self.udid, self.bundle])
            .env("SIMCTL_CHILD_GILIGILI_PERF_WORKER", "1")
            .env("SIMCTL_CHILD_GILIGILI_TRACE_STARTUP", "1")
            .env(
                "SIMCTL_CHILD_GILIGILI_PERF_SCENE",
                plan.scene.to_possible_value().context("无效场景")?.get_name(),
            )
            .env("SIMCTL_CHILD_no_proxy", "127.0.0.1")
            .env("SIMCTL_CHILD_NO_PROXY", "127.0.0.1");
        if let Some(video) = &plan.video {
            cmd.env("SIMCTL_CHILD_GILIGILI_PERF_VIDEO", &video.url);
        }
        Ok(cmd)
    }

    fn measure(
        &self,
        plan: &mobile::Plan,
        args: &Options,
        conditions: &mut Value,
    ) -> Result<Vec<Round>> {
        let mut rounds = Vec::new();
        let mut memory_metric = None;
        for _ in 0..plan.runs {
            super::check_interrupted()?;
            let dir = self.log_directory()?;
            let launched = output(&mut self.launch(plan, dir.path())?, 60);
            let result = launched
                .context("模拟器启动应用失败，请先安装对应的模拟器构建")
                .and_then(|out| {
                    let pid = out
                        .lines()
                        .find_map(|line| {
                            line.trim()
                                .strip_prefix(self.bundle)?
                                .strip_prefix(':')?
                                .trim()
                                .parse::<i32>()
                                .ok()
                        })
                        .filter(|pid| *pid > 0)
                        .context("未找到模拟器应用 PID")?;
                    let ready = wait_ready(dir.path(), plan.scene, args.timeout)?;
                    if let Some(round) = ready {
                        return Ok(round);
                    }
                    mobile::sleep(plan.warmup)?;
                    let (round, metric) = sample(pid, plan.sample_seconds, args.interval)?;
                    ensure!(
                        memory_metric.get_or_insert(metric) == &metric,
                        "内存指标在不同轮次间发生变化"
                    );
                    conditions["memory_metric"] = json!(metric);
                    check_playback(&log(dir.path(), "stderr")?)?;
                    Ok(round)
                });
            let stopped = mobile::capture_cleanup(
                self.command("terminate").args([&self.udid, self.bundle]),
                Duration::from_secs(30),
                65536,
            );
            rounds.push(result?);
            stopped.context("模拟器未能结束采样进程")?;
        }
        Ok(rounds)
    }
}

fn log(dir: &Path, key: &str) -> Result<String> {
    let path = dir.join(key);
    if !path.exists() {
        return Ok(String::new());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(4 * 1024 * 1024).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn check_playback(log: &str) -> Result<()> {
    ensure!(!log.lines().any(|line| line == "playback stopped"), "播放未能持续到采样结束");
    Ok(())
}

fn wait_ready(dir: &Path, scene: Scene, timeout: f64) -> Result<Option<Round>> {
    let started = Instant::now();
    loop {
        let stderr = log(dir, "stderr")?;
        let stdout = log(dir, "stdout")?;
        check_playback(&stderr)?;
        match scene {
            Scene::Startup => {
                if let Some(us) = super::window_presented_us(&stderr) {
                    let mut round = Round::default();
                    round.add("Window ms", us as f64 / 1000.);
                    return Ok(Some(round));
                }
            }
            Scene::Opening => {
                if let Some(round) = opening(&stdout, &stderr)? {
                    return Ok(Some(round));
                }
            }
            _ => {
                if stdout.lines().chain(stderr.lines()).any(|line| {
                    if scene == Scene::Idle {
                        line.trim() == "home"
                    } else {
                        line.starts_with("playing ")
                    }
                }) {
                    return Ok(None);
                }
            }
        }
        ensure!(
            started.elapsed().as_secs_f64() < timeout,
            "模拟器未报告场景就绪，请检查已安装的构建"
        );
        mobile::sleep(0.05)?;
    }
}

fn opening(events: &str, trace: &str) -> Result<Option<Round>> {
    if events.lines().any(|l| l.starts_with("opening "))
        && let Ok(round) = super::opening(events, trace)
    {
        return Ok(Some(round));
    }
    let latency = super::first_frame_us(trace)?.map(|us| us as f64 / 1000.).or_else(|| {
        trace.lines().chain(events.lines()).find_map(|line| {
            let digits = line
                .split_once("[mpv-test] firstFrameMs=")
                .map(|(_, s)| s)
                .or_else(|| line.split_once("first frame ")?.1.split_once("ms=").map(|(_, s)| s))?;
            digits
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
                .filter(|ms| ms.is_finite() && *ms >= 0.)
        })
    });
    Ok(latency.map(|ms| {
        let mut round = Round::default();
        round.add("Media to frame ms", ms);
        round
    }))
}

#[cfg(target_os = "macos")]
fn sample(pid: i32, seconds: f64, interval: f64) -> Result<(Round, &'static str)> {
    use crate::platform::macos;
    let identity = macos::identity(pid).context("模拟器进程已退出")?;
    let mut samples = Vec::new();
    let start = Instant::now();
    let duration = Duration::try_from_secs_f64(seconds)?;
    let interval = Duration::try_from_secs_f64(interval)?;
    ensure!(duration.as_secs_f64() / interval.as_secs_f64() <= 100000., "采样次数过多");
    loop {
        let process = macos::read_usage(identity);
        ensure!(
            process.rss_bytes.is_some() || process.footprint_bytes.is_some(),
            "模拟器进程已变化"
        );
        let elapsed = start.elapsed();
        samples.push(metrics::sample(
            elapsed,
            metrics::unix_micros(),
            metrics::Phase::Steady,
            vec![process],
            samples.last(),
        ));
        if elapsed >= duration && samples.len() >= 2 {
            break;
        }
        super::wait_until(start + duration.min(elapsed.saturating_add(interval)))?;
    }
    usage(&samples)
}

#[cfg(not(target_os = "macos"))]
fn sample(_: i32, _: f64, _: f64) -> Result<(Round, &'static str)> {
    bail!("需要 macOS")
}

#[cfg(any(test, target_os = "macos"))]
fn usage(samples: &[metrics::Sample]) -> Result<(Round, &'static str)> {
    let cpu = metrics::median(samples.iter().filter_map(|s| s.cpu_percent)).context("缺少 CPU 采样")?;
    let (bytes, metric) = if let Some(fp) = metrics::median(
        samples
            .iter()
            .filter_map(|s| s.tree_footprint_bytes.map(metrics::megabytes)),
    ) {
        (fp, "phys_footprint_mb")
    } else {
        (
            metrics::median(samples.iter().filter_map(|s| s.tree_rss_bytes.map(metrics::megabytes)))
                .context("缺少内存采样")?,
            "rss_mb",
        )
    };
    let mut round = Round::default();
    round.add("CPU %", (cpu * 10000.).round() / 10000.);
    round.add("Memory MB", (bytes * 10000.).round() / 10000.);
    Ok((round, metric))
}

pub(super) fn run(platform: Platform, args: Options) -> Result<()> {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        bail!("Apple 模拟器需要 Apple Silicon Mac");
    }
    let name = match platform {
        Platform::Ios => "ios",
        Platform::Tvos => "tvos",
    };
    let base = format!("dist/GiliGili-{name}-{}-simulator.app", args.variant);
    let package = args.app.clone().or_else(|| {
        [format!("{base}.zip"), base]
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.exists())
    });
    let os = output(Command::new("sw_vers").arg("-productVersion"), 10)
        .map(|v| format!("macOS {v}"))
        .unwrap_or_else(|_| "macOS".into());
    let chip = output(Command::new("sysctl").args(["-n", "machdep.cpu.brand_string"]), 10)
        .unwrap_or_else(|_| "Apple Silicon".into());
    let conditions = json!({"runtime":format!("{name}-simulator"),"os":os,"chip":chip,"variant":args.variant,"memory_metric":"phys_footprint_mb"});
    let mut sim = None;
    mobile::run(
        &args.perf,
        &format!("{name}-sim"),
        env!("CARGO_PKG_VERSION"),
        conditions,
        package,
        |plan, conditions| {
            if sim.is_none() {
                sim = Some(Simulator::boot(platform, name, args.udid.as_deref())?);
            }
            sim.as_ref().context("缺少模拟器")?.measure(plan, &args, conditions)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_redirects_to_existing_files_in_the_isolated_runtime() -> Result<()> {
        let root = tempfile::tempdir()?;
        let sim = Simulator {
            set: root.path().join("runtime/Devices"),
            tmp: root.path().to_owned(),
            udid: "simulator".into(),
            bundle: "io.github.giligili.tv",
        };
        let dir = sim.log_directory()?;
        let plan = mobile::Plan {
            scene: Scene::Startup,
            runs: 1,
            video: None,
            warmup: 0.,
            sample_seconds: 1.,
        };
        let cmd = sim.launch(&plan, dir.path())?;
        for name in ["stdout", "stderr"] {
            let file = dir.path().join(name);
            assert!(file.is_file());
            assert!(
                cmd.get_args()
                    .any(|a| a.to_string_lossy() == format!("--{name}={}", file.display()))
            );
        }
        Ok(())
    }

    #[test]
    fn readiness_uses_matching_frames_and_rejects_stopped_playback() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let trace = "giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000\ngiligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=75000";
        assert_eq!(opening("", trace)?.unwrap().values["Media to frame ms"], 65.);
        assert_eq!(
            opening("", "[mpv-test] firstFrameMs=92.5")?.unwrap().values["Media to frame ms"],
            92.5
        );
        fs::write(
            dir.path().join("stderr"),
            "giligili.startup stage=WindowPresented elapsed_us=142500\nhome\n",
        )?;
        assert_eq!(
            wait_ready(dir.path(), Scene::Startup, 0.)?.unwrap().values["Window ms"],
            142.5
        );
        assert!(wait_ready(dir.path(), Scene::Idle, 0.)?.is_none());
        assert!(wait_ready(dir.path(), Scene::Hd, 0.).is_err());
        fs::write(dir.path().join("stderr"), "playing 1.0\nplayback stopped\n")?;
        assert!(wait_ready(dir.path(), Scene::Hd, 0.).is_err());
        Ok(())
    }

    #[test]
    fn footprint_and_rss_are_distinct_metrics() -> Result<()> {
        let mut samples = Vec::new();
        for i in 0..3 {
            let process = metrics::ProcessSample {
                identity: metrics::ProcessIdentity { pid: 1, started_at_unix_micros: 1 },
                footprint_bytes: Some((100 + i * 10) * 1_000_000),
                rss_bytes: Some(150_000_000),
                user_cpu_ns: Some(i * 200_000_000),
                system_cpu_ns: Some(0),
                thread_count: None,
            };
            samples.push(metrics::sample(
                Duration::from_secs(i),
                0,
                metrics::Phase::Steady,
                vec![process],
                samples.last(),
            ));
        }
        let (round, metric) = usage(&samples)?;
        assert_eq!(round.values["CPU %"], 20.);
        assert_eq!(round.values["Memory MB"], 110.);
        assert_eq!(metric, "phys_footprint_mb");
        for sample in &mut samples {
            sample.tree_footprint_bytes = None;
        }
        assert_eq!(usage(&samples)?.1, "rss_mb");
        Ok(())
    }
}
