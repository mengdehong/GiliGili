mod qga;
#[cfg(test)]
mod tests;

use super::{
    PerfStore, Report, Scene, metrics, mobile, ordered_scenes, run_baseline, run_import, import_report,
    android,
};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use std::{
    env,
    io::{self, Write},
    process::Command,
    time::Duration,
};

const MAX_REPORT: usize = 64 * 1024 * 1024;

#[derive(Args)]
pub(super) struct Options {
    #[arg(
        long,
        help = "用逗号分隔 linux-local、linux-weston、macos-ssh、windows-vm、android、tvos-sim、ios-sim，或用 all 采样全部目标"
    )]
    targets: Option<String>,
    #[arg(long, value_enum, value_delimiter = ',')]
    only: Vec<Scene>,
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1000))]
    runs: Option<u32>,
    #[arg(long, help = "用成功的采样更新各自的基线")]
    baseline: bool,
    #[arg(long, help = "只展示执行计划")]
    dry_run: bool,
    #[arg(long, value_parser = mobile::profile)]
    profile: Option<String>,
    #[arg(long, value_parser = ["exo", "mpv"], default_value = "exo")]
    engine: String,
    #[arg(long)]
    apk: Option<String>,
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u8).range(0..=6))]
    max_thermal: u8,
    #[arg(long, env = "GILIGILI_PERF_ANDROID_SERIAL", hide_env_values = true)]
    android_serial: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_ANDROID_DEVICE", hide_env_values = true)]
    android_device: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_ANDROID_PROFILE", hide_env_values = true, value_parser = mobile::profile)]
    android_profile: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_MAC_HOST", hide_env_values = true)]
    ssh_host: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_MAC_REPO", hide_env_values = true)]
    ssh_repo: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_LINUX_HOST", hide_env_values = true)]
    linux_host: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_LINUX_REPO", hide_env_values = true)]
    linux_repo: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_WIN_VM", hide_env_values = true)]
    win_vm: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_WIN_REPO", hide_env_values = true)]
    win_repo: Option<String>,
    #[arg(long, env = "GILIGILI_PERF_WIN_USER", hide_env_values = true)]
    win_user: Option<String>,
    #[arg(
        long,
        env = "GILIGILI_PERF_LIBVIRT_URI",
        hide_env_values = true,
        default_value = "qemu:///system"
    )]
    libvirt_uri: String,
    #[arg(long, value_name = "KEY=VAL")]
    remote_env: Vec<String>,
    #[arg(long, value_parser = ["linux", "macos"])]
    host_os: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
enum Target {
    LinuxLocal,
    LinuxWeston,
    MacosSsh,
    WindowsVm,
    Android,
    TvosSim,
    IosSim,
}

enum Transport<'a> {
    Local,
    Ssh { host: &'a str, repo: &'a str },
    Vm(qga::Guest<'a>),
}

struct Plan<'a> {
    name: String,
    profile: String,
    transport: Transport<'a>,
    args: Vec<String>,
    mobile: bool,
}

fn checked<'a>(value: Option<&'a str>, flag: &str) -> Result<&'a str> {
    let s = value.unwrap_or_default();
    ensure!(!s.trim().is_empty() && !s.contains(['\r', '\n', '\0']), "需要有效的 --{flag}");
    Ok(s.trim())
}

fn host<'a>(value: Option<&'a str>, flag: &str) -> Result<&'a str> {
    let s = checked(value, flag)?;
    ensure!(!s.starts_with('-') && !s.contains(char::is_whitespace), "无效的 --{flag}");
    Ok(s)
}

impl Options {
    fn scenes(&self) -> String {
        self.only
            .iter()
            .filter_map(Scene::to_possible_value)
            .map(|v| v.get_name().to_owned())
            .collect::<Vec<_>>()
            .join(",")
    }

    fn plans(&self) -> Result<Vec<Plan<'_>>> {
        let os = self.host_os.as_deref().unwrap_or(env::consts::OS);
        let targets = match self.targets.as_deref().map(str::trim) {
            None if os == "macos" => vec![Target::MacosSsh],
            None => vec![Target::LinuxWeston],
            Some("all") => Target::value_variants().to_vec(),
            Some(list) => {
                let mut targets = Vec::new();
                for raw in list.split(',') {
                    let target = Target::from_str(raw.trim(), false).map_err(anyhow::Error::msg)?;
                    if !targets.contains(&target) {
                        targets.push(target);
                    }
                }
                targets
            }
        };
        ensure!(self.profile.is_none() || targets.len() == 1, "--profile 仅支持单个目标");
        if let Some(user) = self.win_user.as_deref() {
            checked(Some(user), "win-user")?;
        }
        checked(Some(&self.libvirt_uri), "libvirt-uri")?;
        for item in &self.remote_env {
            let (key, value) = item.split_once('=').context("--remote-env 需要 KEY=VAL")?;
            ensure!(
                !key.is_empty()
                    && key.bytes().enumerate().all(|(i, b)| b == b'_'
                        || b.is_ascii_alphabetic()
                        || (i > 0 && b.is_ascii_digit()))
                    && !value.contains(['\r', '\n', '\0']),
                "无效的 --remote-env"
            );
        }
        targets.into_iter().map(|target| self.plan(target, os)).collect()
    }

    fn plan(&self, target: Target, os: &str) -> Result<Plan<'_>> {
        let name = target.to_possible_value().context("未知目标")?.get_name().to_owned();
        let mut args = Vec::new();
        let mobile = matches!(target, Target::Android | Target::TvosSim | Target::IosSim);
        let default = match target {
            Target::LinuxLocal => {
                args.extend(["--display".into(), "native".into()]);
                let present = |var| env::var_os(var).is_some_and(|s| !s.is_empty());
                let display = if present("WAYLAND_DISPLAY") {
                    "wayland"
                } else if present("DISPLAY") {
                    "x11"
                } else {
                    "native"
                };
                format!("linux-x86_64-{display}")
            }
            Target::LinuxWeston => {
                args.extend(["--display".into(), "weston".into()]);
                "linux-x86_64-weston".into()
            }
            Target::MacosSsh => "macos-aarch64-native".into(),
            Target::WindowsVm => "windows-x86_64-vm".into(),
            Target::TvosSim | Target::IosSim => {
                args.push(name.trim_end_matches("-sim").into());
                name.clone()
            }
            Target::Android => {
                args.push("android".into());
                let id = match (self.android_serial.as_deref(), self.android_device.as_deref()) {
                    (Some(serial), None) => {
                        let serial = serial.trim();
                        ensure!(android::valid_serial(serial), "请指定 --android-serial emulator-数字");
                        args.extend(["--serial".into(), serial.into()]);
                        serial
                    }
                    (None, Some(device)) => {
                        let device = device.trim();
                        let id = device.strip_prefix("--").unwrap_or(device);
                        ensure!(
                            id == "ace3",
                            "请指定 --android-device ace3 或 --android-serial emulator-数字"
                        );
                        args.push(format!("--{id}"));
                        id
                    }
                    _ => bail!("请指定 --android-serial 或 --android-device 中的一项"),
                };
                args.extend([
                    "--engine".into(),
                    self.engine.clone(),
                    "--max-thermal".into(),
                    self.max_thermal.to_string(),
                ]);
                if let Some(apk) = &self.apk {
                    args.extend(["--apk".into(), apk.clone()]);
                }
                self.android_profile
                    .clone()
                    .unwrap_or_else(|| format!("android-{id}-{}", self.engine))
            }
        };
        let profile =
            mobile::profile(self.profile.as_deref().unwrap_or(&default)).map_err(anyhow::Error::msg)?;
        args.extend(["--profile".into(), profile.clone()]);
        if mobile {
            args.extend(["--out".into(), format!("outputs/perf/latest/{profile}.json")]);
        }
        if !self.only.is_empty() {
            args.extend(["--only".into(), self.scenes()]);
        }
        if let Some(runs) = self.runs {
            ensure!(mobile || runs <= 100, "桌面采样最多支持 100 轮");
            args.extend(["--runs".into(), runs.to_string()]);
        }
        let linux_host = || host(self.linux_host.as_deref(), "linux-host");
        let transport = match target {
            Target::WindowsVm => Transport::Vm(qga::Guest {
                domain: host(self.win_vm.as_deref(), "win-vm")?,
                repo: checked(self.win_repo.as_deref(), "win-repo")?,
                via: (os != "linux").then(linux_host).transpose()?,
                uri: self.libvirt_uri.trim(),
                user: self.win_user.as_deref().map(str::trim),
            }),
            Target::MacosSsh | Target::TvosSim | Target::IosSim if os != "macos" => Transport::Ssh {
                host: host(self.ssh_host.as_deref(), "ssh-host")?,
                repo: checked(self.ssh_repo.as_deref(), "ssh-repo")?,
            },
            Target::LinuxLocal | Target::LinuxWeston | Target::Android if os != "linux" => {
                Transport::Ssh {
                    host: linux_host()?,
                    repo: checked(self.linux_repo.as_deref(), "linux-repo")?,
                }
            }
            _ => Transport::Local,
        };
        Ok(Plan { name, profile, transport, args, mobile })
    }
}

fn ssh(host: &str, command: &str) -> Command {
    let mut cmd = Command::new("ssh");
    cmd.args(["--", host, command]);
    cmd
}

fn remote_path(repo: &str) -> Result<String> {
    if repo == "~" {
        Ok(r#""$HOME""#.into())
    } else if let Some(path) = repo.strip_prefix("~/") {
        Ok(format!(r#""$HOME"/{}"#, shlex::try_quote(path)?))
    } else {
        ensure!(!repo.starts_with('-'), "远程仓库路径不能以 - 开头");
        Ok(shlex::try_quote(repo)?.into_owned())
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Measure,
    Android,
    Fetch,
    Guest,
    Close,
}

type Runner<'a> = dyn FnMut(&mut Command, Operation) -> Result<Vec<u8>> + 'a;

struct PlaybackPrompts<W> {
    line: Vec<u8>,
    output: W,
}

impl<W: Write> Write for PlaybackPrompts<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for part in bytes.split_inclusive(|&b| b == b'\n') {
            self.line.extend(part.iter().take(256 - self.line.len()));
            if part.ends_with(b"\n") {
                if self.line.ends_with(b"\n")
                    && let Ok(line) = std::str::from_utf8(&self.line)
                    && let Some(url) = line.strip_prefix(android::PLAYBACK_PROMPT)
                    && let Some(port) = url
                        .strip_prefix("http://127.0.0.1:")
                        .and_then(|s| s.trim_end().strip_suffix("/video.mp4"))
                        .and_then(|s| s.parse::<std::num::NonZeroU16>().ok())
                {
                    writeln!(
                        self.output,
                        "{}http://127.0.0.1:{port}/video.mp4",
                        android::PLAYBACK_PROMPT
                    )?;
                    self.output.flush()?;
                }
                self.line.clear();
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn execute(command: &mut Command, operation: Operation) -> Result<Vec<u8>> {
    match operation {
        Operation::Measure | Operation::Android => {
            let mut prompts = PlaybackPrompts { line: Vec::new(), output: io::stderr() };
            let mut sink = io::sink();
            let mut output: &mut dyn Write = if matches!(operation, Operation::Android) {
                &mut prompts
            } else {
                &mut sink
            };
            mobile::stream(command, Duration::from_secs(3600), MAX_REPORT, &[], &mut output, true)?;
            Ok(vec![])
        }
        Operation::Fetch => mobile::capture(command, Duration::from_secs(120), MAX_REPORT),
        Operation::Guest => mobile::capture(command, Duration::from_secs(60), 8 * 1024 * 1024),
        Operation::Close => mobile::capture_cleanup(command, Duration::from_secs(60), 65536),
    }
}

impl Plan<'_> {
    fn label(&self) -> String {
        match &self.transport {
            Transport::Local => "local".into(),
            Transport::Ssh { host, .. } => format!("ssh:{host}"),
            Transport::Vm(vm) => match vm.via {
                None => format!("qga:{}", vm.domain),
                Some(host) => format!("ssh:{host}+qga:{}", vm.domain),
            },
        }
    }

    fn command(&self, vars: &[String]) -> Result<String> {
        let prefix = (!vars.is_empty()).then_some("env");
        let argv = prefix
            .into_iter()
            .chain(vars.iter().map(String::as_str))
            .chain(["cargo", "xtask", "perf"])
            .chain(self.args.iter().map(String::as_str));
        Ok(shlex::try_join(argv)?)
    }

    fn preview(&self, baseline: bool) -> Result<()> {
        println!("[{}] profile={} transport={}", self.name, self.profile, self.label());
        println!("  run: {}", self.command(&[])?);
        match &self.transport {
            Transport::Vm(vm) => {
                println!("  fetch: qga-file-read {}:{}", vm.domain, vm.latest(&self.profile))
            }
            Transport::Ssh { host, repo } => println!(
                "  fetch: ssh {host} cat {}/outputs/perf/latest/{}.json",
                remote_path(repo)?,
                self.profile
            ),
            Transport::Local => {}
        }
        if self.mobile || !matches!(self.transport, Transport::Local) {
            println!("  import: {}", self.profile);
        }
        if baseline {
            println!("  baseline: {}", self.profile);
        }
        Ok(())
    }

    fn collect(&self, store: &PerfStore, options: &Options, run: &mut Runner<'_>) -> Result<Report> {
        let operation = if self.name == "android" {
            Operation::Android
        } else {
            Operation::Measure
        };
        let bytes = match &self.transport {
            Transport::Local => {
                let mut cmd = Command::new(env::current_exe()?);
                cmd.arg("perf").args(&self.args);
                run(&mut cmd, operation).context("本地采样失败")?;
                if self.mobile {
                    run_import(
                        store,
                        &store.latest_path(&self.profile),
                        &self.profile,
                        options.baseline,
                    )?;
                } else if options.baseline {
                    run_baseline(store, &self.profile)?;
                }
                return store.load_latest(&self.profile);
            }
            Transport::Ssh { host, repo } => {
                let repo = remote_path(repo)?;
                let command = format!("cd {repo} && {}", self.command(&options.remote_env)?);
                run(&mut ssh(host, &command), operation).context("SSH 采样失败")?;
                let fetch = format!("cat {repo}/outputs/perf/latest/{}.json", self.profile);
                run(&mut ssh(host, &fetch), Operation::Fetch).context("SSH 报告读取失败")?
            }
            Transport::Vm(vm) => vm.collect(run, &self.args, &options.remote_env, &self.profile)?,
        };
        let report = serde_json::from_slice(&bytes).context("解析远程报告失败")?;
        import_report(store, report, &self.profile, options.baseline).context("导入远程报告失败")?;
        store.load_latest(&self.profile)
    }
}

fn summary(report: &Report) -> (String, String) {
    let mut scenes = Vec::new();
    let mut highlights = Vec::new();
    for (scene, record) in ordered_scenes(report) {
        scenes.push(scene);
        let median = |metric: &str| {
            metrics::median(record.rounds.iter().filter_map(|r| r.values.get(metric).copied()))
        };
        let highlight = match scene {
            "package" => median("Installer MB").map(|mb| format!("pkg={mb:.1}MB")),
            "startup" => median("Window ms").map(|ms| format!("start={ms:.1}ms")),
            "opening" => median("Media to frame ms").map(|ms| format!("open={ms:.1}ms")),
            "idle" | "1080p" | "4k" => median("CPU %")
                .zip(median("Memory MB"))
                .map(|(cpu, mb)| format!("{scene}={cpu:.1}%/{mb:.1}MB")),
            _ => None,
        };
        highlights.extend(highlight);
    }
    (
        scenes.join(","),
        if highlights.is_empty() {
            "-".into()
        } else {
            highlights.join(", ")
        },
    )
}

fn table(rows: &[[String; 6]]) -> String {
    let header = ["Target", "Profile", "Transport", "Status", "Scenes", "Highlights"].map(String::from);
    let mut widths = header.each_ref().map(|s| s.len());
    for row in rows {
        for (width, text) in widths.iter_mut().zip(row) {
            *width = (*width).max(text.chars().count());
        }
    }
    let line = |row: &[String; 6]| {
        row.iter()
            .zip(widths)
            .map(|(v, w)| format!("{v:<w$}"))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    let mut lines = vec![line(&header), line(&widths.map(|w| "-".repeat(w)))];
    lines.extend(rows.iter().map(line));
    lines.join("\n")
}

pub(super) fn run(args: Options) -> Result<()> {
    let store = PerfStore::default_root();
    let plans = args.plans()?;
    let mut rows = vec![];
    let mut failed = false;
    for plan in plans {
        super::check_interrupted()?;
        let (status, scenes, info) = if args.dry_run {
            plan.preview(args.baseline)?;
            let only = if args.only.is_empty() {
                "all".into()
            } else {
                args.scenes()
            };
            ("dry-run", only, "planned".into())
        } else {
            match plan.collect(&store, &args, &mut execute) {
                Ok(report) => {
                    let (scenes, info) = summary(&report);
                    ("ok", scenes, info)
                }
                Err(error) => {
                    failed = true;
                    ("error", "-".into(), error.to_string())
                }
            }
        };
        rows.push([
            plan.name.clone(),
            plan.profile.clone(),
            plan.label(),
            status.into(),
            scenes,
            info,
        ]);
    }
    println!("\n{}", table(&rows));
    ensure!(!failed, "部分性能采样失败");
    Ok(())
}
