mod android;
mod apple;
mod journey;
mod media;
mod mobile;
mod remote;
mod trace;
mod report;
mod scenes;

#[cfg(any(target_os = "macos", windows))]
use crate::platform::EnvironmentProbe;
use crate::{
    adapters::TargetName,
    install,
    metrics::{self, Phase, ProcessIdentity},
    platform::{AppController, Environment, ProcessTreeSampler},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::Local;
use clap::{Args, Subcommand, ValueEnum};
use scenes::{Scene, SceneSpec, Suite, is_registered_scene, scene_names, selected_scenes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const PLAY_SETTLE_SECS: u64 = 5;
const PLAY_SAMPLE_SECS: u64 = 15;
const SAMPLE_MS: u64 = 200;
#[cfg(any(target_os = "linux", windows))]
const WINDOW_TIMEOUT_SECS: u64 = 30;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
const PROBE_SAMPLE_START_TIMEOUT_SECS: u64 = 30;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
const PROBE_RESULT_LAUNCH_TIMEOUT_SECS: u64 = 45;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
const PROBE_RESULT_AFTER_SAMPLE_TIMEOUT_SECS: u64 = 20;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Options {
    #[command(subcommand)]
    action: Option<Action>,
    #[arg(
        long,
        value_enum,
        default_value_t = Suite::Core,
        conflicts_with = "only",
        help = "测试套件（core: 默认发版主链，extended: 扩展专项守卫，all: 全部）"
    )]
    suite: Suite,
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        help = "只运行指定场景（逗号分隔），可跨套件混选"
    )]
    only: Vec<Scene>,
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100), help = "覆盖每项测试轮数")]
    runs: Option<u32>,
    #[arg(long, help = "配置档名称，默认按当前平台与运行环境生成")]
    profile: Option<String>,
    #[arg(long, value_name = "PATH", help = "直接测量现有安装包体积")]
    package: Option<PathBuf>,
    #[arg(long, value_enum, help = "Linux 显示会话模式（默认 auto）")]
    display: Option<DisplayMode>,
}

#[derive(Subcommand)]
enum Action {
    #[command(about = "Android 性能采样与播放诊断")]
    Android(Box<android::Options>),
    #[command(about = "iOS 模拟器性能采样")]
    Ios(Box<apple::Options>),
    #[command(about = "tvOS 模拟器性能采样")]
    Tvos(Box<apple::Options>),
    #[command(about = "跨平台采样、导入与基线对比")]
    Remote(Box<remote::Options>),
    #[command(about = "用最近一次成功采样更新对应配置档的本地基线")]
    Baseline {
        #[arg(long, help = "配置档名称")]
        profile: Option<String>,
    },
    #[command(about = "导入外部采样报告并与基线对比")]
    Import {
        path: PathBuf,
        #[arg(long, help = "目标配置档名称")]
        profile: String,
        #[arg(long, help = "同时用本次导入结果更新基线")]
        update_baseline: bool,
    },
    #[command(about = "对比指定配置档的基线与候选结果")]
    Compare {
        #[arg(long, help = "目标配置档名称")]
        profile: String,
        candidate: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum DisplayMode {
    #[default]
    Auto,
    Native,
    Weston,
}

#[derive(Default, Serialize, Deserialize)]
struct Round {
    values: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    samples: Vec<metrics::Sample>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    delays_us: Vec<u64>,
}

impl Round {
    fn add(&mut self, key: &str, value: f64) {
        self.values.insert(key.into(), value);
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: String,
    commit: String,
    time: String,
    conditions: Value,
    rounds: Vec<Round>,
}

type Report = BTreeMap<String, Record>;

struct PerfStore {
    root: PathBuf,
    legacy_macos_fallback: bool,
}

impl PerfStore {
    fn new(root: impl Into<PathBuf>, legacy_macos_fallback: bool) -> Self {
        Self { root: root.into(), legacy_macos_fallback }
    }

    fn default_root() -> Self {
        Self::new("outputs/perf", cfg!(target_os = "macos"))
    }

    fn baseline_path(&self, profile: &str) -> PathBuf {
        self.root.join("baselines").join(format!("{profile}.json"))
    }

    fn latest_path(&self, profile: &str) -> PathBuf {
        self.root.join("latest").join(format!("{profile}.json"))
    }

    fn history_dir(&self, profile: &str) -> PathBuf {
        self.root.join("history").join(profile)
    }

    fn history_path(&self, profile: &str, time: &str, micros: u64) -> PathBuf {
        self.history_dir(profile)
            .join(format!("{time}-{}.json", micros % 1_000_000))
    }

    fn load_baseline(&self, profile: &str) -> Result<Report> {
        let primary = self.baseline_path(profile);
        if primary.try_exists()? {
            return read_report(&primary);
        }
        if self.legacy_macos_fallback {
            let legacy = self.root.join("baseline.json");
            if legacy.try_exists()? {
                return read_report(&legacy);
            }
        }
        Ok(Report::new())
    }

    fn load_latest(&self, profile: &str) -> Result<Report> {
        let primary = self.latest_path(profile);
        if primary.try_exists()? {
            return read_report(&primary);
        }
        if self.legacy_macos_fallback {
            let legacy = self.root.join("latest.json");
            if legacy.try_exists()? {
                return read_report(&legacy);
            }
        }
        bail!(
            "缺少最新采样结果 {}，请先运行 cargo xtask perf 或 cargo xtask perf import",
            primary.display()
        )
    }
}

fn validate_profile(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    ensure!(!trimmed.is_empty(), "配置档名称不能为空");
    ensure!(
        !trimmed.starts_with('.')
            && !trimmed.contains("..")
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')),
        "无效的配置档名称：{name}"
    );
    Ok(trimmed)
}

fn read_report(path: &Path) -> Result<Report> {
    let bytes = fs::read(path).with_context(|| format!("读取 {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("解析 {}", path.display()))
}

fn validate_report(report: &Report) -> Result<()> {
    ensure!(!report.is_empty(), "采样报告为空");
    for (scene, record) in report {
        ensure!(is_registered_scene(scene), "不支持的场景：{scene}");
        ensure!(!record.rounds.is_empty(), "场景 {scene} 缺少采样轮次");
        let keys: Vec<&String> = record.rounds[0].values.keys().collect();
        ensure!(!keys.is_empty(), "场景 {scene} 缺少指标值");
        for round in &record.rounds {
            ensure!(
                round.values.len() == keys.len() && keys.iter().all(|k| round.values.contains_key(*k)),
                "场景 {scene} 各轮指标字段不一致"
            );
            ensure!(round.values.values().all(|v| v.is_finite()), "场景 {scene} 包含非有限数值");
        }
    }
    Ok(())
}

fn ordered_scenes(report: &Report) -> Vec<(&str, &Record)> {
    scene_names()
        .filter_map(|name| report.get(name).map(|record| (name, record)))
        .collect()
}

fn git_commit() -> Result<String> {
    let mut commit = read(Command::new("git").args(["rev-parse", "HEAD"]))?;
    if !read(Command::new("git").args(["status", "--porcelain"]))?.is_empty() {
        commit.push_str("-dirty");
    }
    Ok(commit)
}

fn now_timestamp() -> String {
    Local::now().format("%Y-%m-%d-%H%M%S").to_string()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("打开 {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn read(cmd: &mut Command) -> Result<String> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "{cmd:?} 执行失败，{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

fn build(args: &[&str], name: &str) -> Result<(PathBuf, PathBuf)> {
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["build", "-p", "giligili", "--message-format=json-render-diagnostics"])
        .args(args);
    let output = cmd.stderr(std::process::Stdio::inherit()).output()?;
    ensure!(output.status.success(), "构建 {name} 失败");
    let mut dirs = BTreeMap::new();
    for line in std::str::from_utf8(&output.stdout)?.lines() {
        let msg: Value = serde_json::from_str(line)?;
        if let Some(dir) = msg["out_dir"].as_str() {
            dirs.insert(msg["package_id"].to_string(), PathBuf::from(dir));
        }
        if msg["target"]["name"] == name
            && let Some(bin) = msg["executable"].as_str()
        {
            return Ok((
                bin.into(),
                dirs.remove(&msg["package_id"].to_string()).context("缺少构建资源")?,
            ));
        }
    }
    bail!("未找到 {name}")
}

pub(crate) fn build_worker() -> Result<(PathBuf, PathBuf)> {
    build(
        &["--release", "--features", "memory-soak", "--example", "perf-worker"],
        "perf-worker",
    )
}

#[cfg(target_os = "macos")]
pub(crate) fn check_background(pid: i32) -> Result<()> {
    ensure!(
        !objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .is_some_and(|app| app.isActive()),
        "测试进程意外成为前台应用，已停止采样"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn check_desktop() -> Result<()> {
    let session = read(Command::new("/usr/sbin/ioreg").args(["-n", "Root", "-d1"]))?;
    ensure!(
        !session.contains(r#""CGSSessionScreenIsLocked"=Yes"#),
        "屏幕已锁定，请在桌面可见时运行体检"
    );
    Ok(())
}

fn default_profile_for_host(display: DisplayMode, env: &Environment) -> String {
    let arch = std::env::consts::ARCH;
    #[cfg(target_os = "macos")]
    {
        let _ = (display, env);
        format!("macos-{arch}-native")
    }
    #[cfg(target_os = "linux")]
    {
        let suffix = match env.display_server.as_deref() {
            Some("weston-headless") => "weston",
            Some("wayland") => "wayland",
            Some("x11") => "x11",
            _ => match display {
                DisplayMode::Weston => "weston",
                DisplayMode::Auto | DisplayMode::Native => {
                    crate::platform::linux::detect_native_display().unwrap_or("weston")
                }
            },
        };
        format!("linux-{arch}-{suffix}")
    }
    #[cfg(windows)]
    {
        let _ = display;
        let suffix = if env.virtualized == Some(true) {
            "vm"
        } else {
            "native"
        };
        format!("windows-{arch}-{suffix}")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (display, env);
        format!("{}-{arch}-native", std::env::consts::OS)
    }
}

fn host_environment_preview(display: DisplayMode) -> Environment {
    #[cfg(target_os = "macos")]
    {
        let _ = display;
        crate::platform::macos::Macos.snapshot()
    }
    #[cfg(target_os = "linux")]
    {
        let server = match display {
            DisplayMode::Weston => Some("weston-headless"),
            DisplayMode::Native => crate::platform::linux::detect_native_display(),
            DisplayMode::Auto => {
                Some(crate::platform::linux::detect_native_display().unwrap_or("weston-headless"))
            }
        };
        crate::platform::linux::snapshot_with_runtime(server, None, None)
    }
    #[cfg(windows)]
    {
        let _ = display;
        crate::platform::windows::Windows.snapshot()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = display;
        Environment {
            os: std::env::consts::OS.into(),
            os_version: None,
            os_build: None,
            machine: None,
            chip: None,
            cpu_physical_cores: None,
            cpu_logical_cores: None,
            gpus: Vec::new(),
            memory_bytes: None,
            primary_display: None,
            display_server: None,
            window_mode: None,
            virtualized: None,
            memory_metric: None,
        }
    }
}

fn run_baseline(store: &PerfStore, profile: &str) -> Result<()> {
    let profile = validate_profile(profile)?;
    let mut prior = store.load_baseline(profile)?;
    let current = store.load_latest(profile)?;
    validate_report(&current)?;
    let names = ordered_scenes(&current)
        .into_iter()
        .map(|(name, _)| name)
        .collect::<Vec<_>>()
        .join(", ");
    prior.extend(current);
    let baseline = store.baseline_path(profile);
    report::save(&baseline, &prior)?;
    println!("已更新 {} · {names}", baseline.display());
    Ok(())
}

fn run_import(store: &PerfStore, path: &Path, profile: &str, update_baseline: bool) -> Result<()> {
    import_report(store, read_report(path)?, profile, update_baseline)
}

fn import_report(
    store: &PerfStore,
    current: Report,
    profile: &str,
    update_baseline: bool,
) -> Result<()> {
    let profile = validate_profile(profile)?;
    validate_report(&current)?;
    let mut prior = store.load_baseline(profile)?;
    let first = ordered_scenes(&current).into_iter().next().context("采样报告为空")?.1;
    println!("GiliGili {} · {} · {}", first.version, profile, first.time);
    for (name, record) in ordered_scenes(&current) {
        report::show(name, record, prior.get(name))?;
    }
    let stamp = now_timestamp();
    let history = store.history_path(profile, &stamp, metrics::unix_micros());
    let latest = store.latest_path(profile);
    report::save(&history, &current)?;
    report::save(&latest, &current)?;
    println!("已导入 {}", latest.display());
    if update_baseline {
        let names = ordered_scenes(&current)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join(", ");
        prior.extend(current);
        let baseline = store.baseline_path(profile);
        report::save(&baseline, &prior)?;
        println!("已更新 {} · {names}", baseline.display());
    }
    Ok(())
}

fn run_compare(store: &PerfStore, profile: &str, candidate: Option<&Path>) -> Result<()> {
    let profile = validate_profile(profile)?;
    let prior = store.load_baseline(profile)?;
    let current = match candidate {
        Some(path) => read_report(path)?,
        None => store.load_latest(profile)?,
    };
    validate_report(&current)?;
    let first = ordered_scenes(&current).into_iter().next().context("采样报告为空")?.1;
    println!("GiliGili {} · {} · {}", first.version, profile, first.time);
    for (name, record) in ordered_scenes(&current) {
        report::show(name, record, prior.get(name))?;
    }
    Ok(())
}

pub fn run(options: Options) -> Result<()> {
    let store = PerfStore::default_root();
    if let Some(action) = options.action {
        if matches!(
            &action,
            Action::Android(_) | Action::Ios(_) | Action::Tvos(_) | Action::Remote(_)
        ) {
            install_interrupt_handler()?;
        }
        return match action {
            Action::Android(args) => android::run(*args),
            Action::Ios(args) => apple::run(apple::Platform::Ios, *args),
            Action::Tvos(args) => apple::run(apple::Platform::Tvos, *args),
            Action::Remote(args) => remote::run(*args),
            Action::Baseline { profile } => {
                let profile = match profile {
                    Some(p) => p,
                    None => {
                        let env = host_environment_preview(DisplayMode::Auto);
                        default_profile_for_host(DisplayMode::Auto, &env)
                    }
                };
                run_baseline(&store, &profile)
            }
            Action::Import { path, profile, update_baseline } => {
                run_import(&store, &path, &profile, update_baseline)
            }
            Action::Compare { profile, candidate } => {
                run_compare(&store, &profile, candidate.as_deref())
            }
        };
    }
    run_local(&store, options)
}

fn measure_package_file(path: &Path) -> Result<Round> {
    let mut round = Round::default();
    round.add("Installer MB", install::package_mb(path)?);
    Ok(round)
}

#[cfg(target_os = "macos")]
fn bundle_package(bin: &Path, resources: &Path) -> Result<Round> {
    let temp = tempfile::tempdir()?;
    let dmg = temp.path().join("GiliGili.dmg");
    eprintln!("构建本地 DMG…");
    read(
        Command::new(env!("CARGO"))
            .args(["xtask", "bundle", "macos"])
            .arg(bin)
            .arg(&dmg)
            .arg(resources),
    )
    .context("DMG 打包失败")?;
    measure_package_file(&dmg)
}

#[cfg(target_os = "linux")]
fn bundle_package(bin: &Path, resources: &Path) -> Result<Round> {
    let temp = tempfile::tempdir()?;
    let appimage = temp.path().join("GiliGili.AppImage");
    eprintln!("构建本地 AppImage…");
    read(
        Command::new(env!("CARGO"))
            .args(["xtask", "bundle", "linux"])
            .arg(bin)
            .arg(&appimage)
            .arg(resources),
    )
    .context("Linux AppImage 打包失败；请确认已安装 meson/tar 且已准备 MPV_DIR 或缓存 libmpv，或使用 --package <path> 直接测量现有安装包")?;
    measure_package_file(&appimage)
}

#[cfg(windows)]
fn bundle_package(bin: &Path, resources: &Path) -> Result<Round> {
    let mpv = std::env::var_os("GILIGILI_MPV_DIR").filter(|v| !v.is_empty());
    let mingw = std::env::var_os("GILIGILI_MINGW_DIR").filter(|v| !v.is_empty());
    let (Some(mpv), Some(mingw)) = (mpv, mingw) else {
        bail!(
            "Windows 本地打包需要设置 GILIGILI_MPV_DIR 和 GILIGILI_MINGW_DIR 环境变量，或使用 --package <path> 直接测量现有安装包"
        );
    };
    let temp = tempfile::tempdir()?;
    let installer = temp.path().join("GiliGili-Setup.exe");
    eprintln!("构建本地 Windows 安装包…");
    read(
        Command::new(env!("CARGO"))
            .args(["xtask", "bundle", "windows"])
            .arg(bin)
            .arg(&installer)
            .arg(resources)
            .arg(mpv)
            .arg(mingw),
    )
    .context("Windows 安装包打包失败；请确认 Inno Setup 6、GILIGILI_MPV_DIR 和 GILIGILI_MINGW_DIR 可用，或使用 --package <path>")?;
    measure_package_file(&installer)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn bundle_package(_bin: &Path, _resources: &Path) -> Result<Round> {
    bail!("当前平台不支持本地打包，请使用 --package <path> 直接测量现有安装包")
}

fn check_interrupted() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::observation::check_interrupted()
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::check_interrupted()
    }
    #[cfg(windows)]
    {
        crate::platform::windows::check_interrupted()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Ok(())
    }
}

fn wait_until(deadline: Instant) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::observation::wait_until(deadline)
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::wait_until(deadline)
    }
    #[cfg(windows)]
    {
        crate::platform::windows::wait_until(deadline)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        while Instant::now() < deadline {
            std::thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(50)),
            );
        }
        Ok(())
    }
}

fn install_interrupt_handler() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::install_interrupt_handler()
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::install_interrupt_handler()
    }
    #[cfg(windows)]
    {
        crate::platform::windows::install_interrupt_handler()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Ok(())
    }
}

fn sample_usage(
    session: &mut impl ProcessTreeSampler,
    root: ProcessIdentity,
    seconds: u64,
    mut check: impl FnMut() -> Result<()>,
) -> Result<(f64, f64, Vec<metrics::Sample>)> {
    let mut next_check = Instant::now() + Duration::from_secs(1);
    let mut samples = Vec::new();
    let start = Instant::now();
    let end = start + Duration::from_secs(seconds);
    while Instant::now() < end {
        let next = Instant::now() + Duration::from_millis(SAMPLE_MS);
        let tree = session.observe()?;
        ensure!(!tree.members.is_empty(), "target exited during sampling");
        ensure!(tree.roots.contains(&root), "采样进程已改变");
        samples.push(metrics::sample(
            start.elapsed(),
            metrics::unix_micros(),
            Phase::Steady,
            session.sample(&tree),
            samples.last(),
        ));
        if Instant::now() >= next_check {
            check()?;
            next_check += Duration::from_secs(1);
        }
        wait_until(next.min(end))?;
    }
    let memory = metrics::median(
        samples
            .iter()
            .filter_map(|s| s.tree_footprint_bytes.map(metrics::megabytes)),
    )
    .context("缺少完整的进程树内存样本")?;
    let cpu = metrics::median(samples.iter().filter_map(|s| s.cpu_percent)).context("缺少 CPU 样本")?;
    Ok((cpu, memory, samples))
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn window_presented_us(trace: &str) -> Option<u64> {
    trace.lines().find_map(|line| {
        let rest = line.strip_prefix("giligili.startup ")?;
        let mut presented = false;
        let mut elapsed = None;
        for token in rest.split_ascii_whitespace() {
            if token == "stage=WindowPresented" {
                presented = true;
            } else if let Some(us) = token.strip_prefix("elapsed_us=") {
                elapsed = us.parse::<u64>().ok();
            }
        }
        presented.then_some(elapsed).flatten()
    })
}

fn stderr_tail(trace_path: &Path) -> String {
    fs::read_to_string(trace_path)
        .ok()
        .map(|text| {
            text.lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

fn run_local(store: &PerfStore, options: Options) -> Result<()> {
    let display_mode = options.display.unwrap_or_default();
    let scenes = selected_scenes(options.suite, &options.only);
    let need_window = scenes.iter().any(|&s| s != Scene::Package);
    fs::create_dir_all(&store.root)?;

    #[cfg(target_os = "macos")]
    let (env, window_label) = {
        use crate::platform::WindowObserver;
        if need_window {
            check_desktop()?;
            crate::platform::macos::Macos.verify_window_session()?;
        }
        (crate::platform::macos::Macos.snapshot(), "passive-floating")
    };

    #[cfg(target_os = "linux")]
    let (mut weston, env, window_label) = {
        use crate::platform::linux::{WestonSession, detect_native_display, snapshot_with_runtime};
        let native = detect_native_display();
        let use_weston = match display_mode {
            DisplayMode::Weston => true,
            DisplayMode::Native => {
                if need_window {
                    ensure!(
                        native.is_some(),
                        "未检测到可用的 Wayland/X11 图形会话，请改用 --display weston"
                    );
                }
                false
            }
            DisplayMode::Auto => native.is_none(),
        };
        let weston = if need_window && use_weston {
            Some(WestonSession::start(1280, 800)?)
        } else {
            None
        };
        let display_server = if use_weston {
            Some("weston-headless")
        } else {
            native
        };
        let window_label = if use_weston { "wayland-headless" } else { "native" };
        let display = weston.as_ref().map(WestonSession::display);
        let env = snapshot_with_runtime(display_server, Some(window_label), display);
        (weston, env, window_label)
    };

    #[cfg(windows)]
    let (env, window_label) = {
        let _ = need_window;
        let mut env = crate::platform::windows::Windows.snapshot();
        env.window_mode = Some("passive".into());
        (env, "passive")
    };

    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    let (env, window_label) = {
        let _ = need_window;
        (host_environment_preview(display_mode), "native")
    };

    let profile = match options.profile.as_deref() {
        Some(custom) => validate_profile(custom)?.to_owned(),
        None => default_profile_for_host(display_mode, &env),
    };
    let prior = store.load_baseline(&profile)?;

    let commit = git_commit()?;
    let time = now_timestamp();
    let mut current = Report::new();
    let need_dist = scenes.contains(&Scene::Startup)
        || (scenes.contains(&Scene::Package) && options.package.is_none());
    let dist = need_dist
        .then(|| build(&["--profile", "dist", "--bin", "giligili"], "giligili"))
        .transpose()?;
    let need_worker = scenes.iter().any(|s| !matches!(s, Scene::Package | Scene::Startup));
    let worker = need_worker.then(build_worker).transpose()?;
    let started = Instant::now();
    let mut sources = BTreeMap::new();
    install_interrupt_handler()?;
    println!(
        "GiliGili {} · {} · {} · {}",
        env!("CARGO_PKG_VERSION"),
        profile,
        env.chip.as_deref().unwrap_or(&env.os),
        time
    );
    for scene in scenes {
        let spec = scene.spec();
        let name = spec.name.to_owned();
        let mut record = Record {
            version: env!("CARGO_PKG_VERSION").into(),
            commit: commit.clone(),
            time: time.clone(),
            conditions: json!({"environment": env, "profile": "release", "fixture": 1}),
            rounds: Vec::new(),
        };
        if scene == Scene::Package {
            record.conditions = json!({"profile": "dist", "arch": std::env::consts::ARCH});
            let round = if let Some(pkg) = options.package.as_deref() {
                measure_package_file(pkg)?
            } else {
                let (bin, resources) = dist.as_ref().context("缺少发版产物")?;
                bundle_package(bin, resources)?
            };
            record.rounds.push(round);
        } else {
            let (binary, _) = if scene == Scene::Startup {
                record.conditions = json!({"environment": env, "profile": "dist"});
                dist.as_ref()
            } else {
                worker.as_ref()
            }
            .context("缺少测试程序")?;
            record.conditions["window"] = json!(window_label);
            if let Some(scenario) = spec.worker_scenario {
                record.conditions["scenario"] = json!(scenario);
            }
            if let Some(secs) = spec.sample_secs {
                record.conditions["sample_s"] = json!(secs);
            }
            let size = spec.fixture_size;
            let mut url = None;
            if let Some(size) = size {
                #[cfg(windows)]
                stage_windows_playback_dlls(binary)?;
                if !sources.contains_key(size) {
                    sources.insert(size, media::serve(&store.root, size)?);
                }
                url = sources.get(size).map(|video| video.url.as_str());
                let hash = sha256_file(&store.root.join(format!("{size}.mp4")))?;
                record.conditions["sha256"] = json!(hash);
                record.conditions["video"] = json!(format!("{size} 30fps AVC"));
            }
            let count = options.runs.unwrap_or(spec.default_runs);
            for n in 1..=count {
                check_interrupted()?;
                eprintln!("{name} · {n}/{count}");
                let home = tempfile::tempdir()?;
                #[cfg(target_os = "macos")]
                let result = measure_macos(binary, home.path(), spec, url, &mut record.conditions);
                #[cfg(target_os = "linux")]
                let result = measure_linux(
                    binary,
                    home.path(),
                    weston.as_mut(),
                    spec,
                    url,
                    &mut record.conditions,
                );
                #[cfg(windows)]
                let result =
                    measure_windows(binary, home.path(), spec, url, &mut record.conditions);
                #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
                let result: Result<Round> = {
                    let _ = (binary, home, url, size);
                    bail!("当前平台暂不支持本地采样")
                };
                record.rounds.push(result.with_context(|| format!("{name} 第 {n} 轮"))?);
            }
        }
        report::show(&name, &record, prior.get(&name))?;
        current.insert(name, record);
    }
    let file = store.history_path(&profile, &time, metrics::unix_micros());
    let latest = store.latest_path(&profile);
    report::save(&file, &current)?;
    report::save(&latest, &current)?;
    println!("完成 · {:.1}s · {}", started.elapsed().as_secs_f64(), file.display());
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux", windows, test))]
fn configure_perf_env(cmd: &mut Command, spec: &SceneSpec, url: Option<&str>) {
    cmd.env("GILIGILI_PERF_WORKER", "1")
        .env_remove("GILIGILI_PERF_VIDEO")
        .env_remove("GILIGILI_PERF_SCENARIO")
        .env("GILIGILI_TRACE_STARTUP", "1")
        .env("no_proxy", "127.0.0.1")
        .env("NO_PROXY", "127.0.0.1");
    if let Some(url) = url {
        cmd.env("GILIGILI_PERF_VIDEO", url);
    }
    if let Some(scenario) = spec.worker_scenario {
        cmd.env("GILIGILI_PERF_SCENARIO", scenario);
    }
}

#[cfg(target_os = "macos")]
fn measure_macos(
    binary: &Path,
    home: &Path,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use crate::platform::macos::Macos;
    check_desktop()?;
    let target = Macos.inspect_target(TargetName::Giligili, binary, None)?;
    let mut session = Macos.session(&target, None);
    let result = measure_macos_session(&mut session, home, spec, url, conditions);
    if let Some(mut child) = session.launcher.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    check_desktop()?;
    result
}

#[cfg(target_os = "macos")]
fn measure_macos_session(
    session: &mut <crate::platform::macos::Macos as AppController>::Session,
    home: &Path,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use crate::platform::macos::Macos;
    let log = home.join("events");
    let trace = home.join("trace");
    ensure!(session.observe()?.members.is_empty(), "请先退出同一构建的运行实例");
    let mut cmd = Command::new(&session.target.executable);
    cmd.env("HOME", home)
        .stdout(fs::File::create(&log)?)
        .stderr(fs::File::create(&trace)?);
    configure_perf_env(&mut cmd, spec, url);
    let start = Instant::now();
    session.launcher = Some(cmd.spawn()?);
    if spec.worker_scenario.is_some() {
        return finish_probe(session, spec, &log, &trace, start, |root| {
            check_background(root.pid)
        });
    }
    let root = loop {
        check_interrupted()?;
        let tree = session.observe()?;
        if let Some(root) = tree.roots.first()
            && Macos.has_perf_window(&tree.members)?
        {
            break *root;
        }
        ensure!(start.elapsed() < Duration::from_secs(45), "等待主窗口超时");
        wait_until(Instant::now() + Duration::from_millis(10))?;
    };
    let visible_ms = metrics::millis(start.elapsed());
    let check_focus = || check_background(root.pid);
    check_focus()?;
    let mut round = Round::default();
    ensure!(
        Some(root.pid as u32) == session.launcher.as_ref().map(|child| child.id()),
        "另一个测试窗口正在运行"
    );
    if spec.scene == Scene::Startup {
        round.add("Window ms", visible_ms);
        return Ok(round);
    }
    let events = wait_for_events(
        session.launcher.as_mut().context("测试进程未启动")?,
        &log,
        &trace,
        url.is_some(),
        start,
        20,
    )?;
    check_focus()?;
    finish_measure(session, root, spec, url, &events, &log, &trace, conditions, || {
        ensure!(Macos.has_perf_window(&[root])?, "采样期间主窗口不可见");
        check_focus()
    })
}

#[cfg(target_os = "linux")]
fn measure_linux(
    binary: &Path,
    home: &Path,
    mut weston: Option<&mut crate::platform::linux::WestonSession>,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use crate::platform::linux::Linux;
    let target = Linux.inspect_target(TargetName::Giligili, binary, None)?;
    let mut session = Linux.session(&target);
    let result = measure_linux_session(&mut session, home, &mut weston, spec, url, conditions);
    let _ = Linux.ensure_stopped(&mut session);
    result
}

#[cfg(target_os = "linux")]
fn measure_linux_session(
    session: &mut crate::platform::linux::Session,
    home: &Path,
    weston: &mut Option<&mut crate::platform::linux::WestonSession>,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use std::os::unix::process::CommandExt;
    let log = home.join("events");
    let trace = home.join("trace");
    let xdg_config = home.join("config");
    let xdg_data = home.join("data");
    let xdg_cache = home.join("cache");
    let xdg_state = home.join("state");
    for dir in [&xdg_config, &xdg_data, &xdg_cache, &xdg_state] {
        fs::create_dir_all(dir)?;
    }
    ensure!(session.observe()?.members.is_empty(), "请先退出同一构建的运行实例");
    let host_xauthority = std::env::var_os("XAUTHORITY")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".Xauthority"))
                .filter(|p| p.is_file())
        });
    let mut cmd = Command::new(&session.target.executable);
    cmd.process_group(0)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", &xdg_config)
        .env("XDG_DATA_HOME", &xdg_data)
        .env("XDG_CACHE_HOME", &xdg_cache)
        .env("XDG_STATE_HOME", &xdg_state)
        .stdout(fs::File::create(&log)?)
        .stderr(fs::File::create(&trace)?);
    configure_perf_env(&mut cmd, spec, url);
    if let Some(compositor) = weston.as_deref_mut() {
        compositor.ensure_alive()?;
        cmd.env("XDG_RUNTIME_DIR", compositor.runtime_dir())
            .env("WAYLAND_DISPLAY", compositor.socket())
            .env_remove("DISPLAY")
            .env_remove("XAUTHORITY");
    } else if let Some(xauth) = host_xauthority {
        cmd.env("XAUTHORITY", xauth);
    }
    let start = Instant::now();
    let child = cmd.spawn()?;
    let pid = i32::try_from(child.id())?;
    session.group = Some(pid);
    session.launcher = Some(child);
    if spec.worker_scenario.is_some() {
        return finish_probe(session, spec, &log, &trace, start, |_| {
            if let Some(compositor) = weston.as_deref_mut() {
                compositor.ensure_alive()?;
            }
            Ok(())
        });
    }
    let (root, visible_ms) = wait_for_window_presented(session, &trace, start)?;
    if spec.scene == Scene::Startup {
        let mut round = Round::default();
        round.add("Window ms", visible_ms);
        return Ok(round);
    }
    let events = wait_for_events(
        session.launcher.as_mut().context("测试进程未启动")?,
        &log,
        &trace,
        url.is_some(),
        start,
        WINDOW_TIMEOUT_SECS,
    )?;
    finish_measure(session, root, spec, url, &events, &log, &trace, conditions, || {
        if let Some(compositor) = weston.as_deref_mut() {
            compositor.ensure_alive()?;
        }
        Ok(())
    })
}

#[cfg(windows)]
fn stage_windows_playback_dlls(binary: &Path) -> Result<()> {
    let mpv_dir = std::env::var_os("GILIGILI_MPV_DIR")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("MPV_DIR").filter(|v| !v.is_empty()))
        .map(PathBuf::from);
    let mingw_dir = std::env::var_os("GILIGILI_MINGW_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    stage_windows_playback_dlls_from(binary, mpv_dir.as_deref(), mingw_dir.as_deref())
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn find_dll(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let nested = dir.join("bin").join(name);
    if nested.is_file() {
        return Some(nested);
    }
    None
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn stage_windows_playback_dlls_from(
    binary: &Path,
    mpv_dir: Option<&Path>,
    mingw_dir: Option<&Path>,
) -> Result<()> {
    let Some(mpv_dir) = mpv_dir else {
        return Ok(());
    };
    let Some(target_dir) = binary.parent() else {
        return Ok(());
    };
    let libmpv_dest = target_dir.join("libmpv-2.dll");
    if !libmpv_dest.exists()
        && let Some(src) = find_dll(mpv_dir, "libmpv-2.dll")
    {
        fs::copy(&src, &libmpv_dest)
            .with_context(|| format!("复制 {} 到 {}", src.display(), libmpv_dest.display()))?;
    }
    if let Some(mingw_dir) = mingw_dir {
        let vulkan_dest = target_dir.join("vulkan-1.dll");
        if !vulkan_dest.exists()
            && let Some(src) = find_dll(mingw_dir, "vulkan-1.dll")
        {
            fs::copy(&src, &vulkan_dest)
                .with_context(|| format!("复制 {} 到 {}", src.display(), vulkan_dest.display()))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn measure_windows(
    binary: &Path,
    home: &Path,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use crate::platform::windows::Windows;
    let target = Windows.inspect_target(TargetName::Giligili, binary, None)?;
    let mut session = Windows.session(&target);
    let result = measure_windows_session(&mut session, home, spec, url, conditions);
    let _ = Windows.ensure_stopped(&mut session);
    result
}

#[cfg(windows)]
fn measure_windows_session(
    session: &mut crate::platform::windows::Session,
    home: &Path,
    spec: &SceneSpec,
    url: Option<&str>,
    conditions: &mut Value,
) -> Result<Round> {
    use crate::platform::{WindowObserver, windows::Windows};
    let log = home.join("events");
    let trace = home.join("trace");
    let appdata = home.join("AppData").join("Roaming");
    let local_appdata = home.join("AppData").join("Local");
    fs::create_dir_all(&appdata)?;
    fs::create_dir_all(&local_appdata)?;
    ensure!(session.observe()?.members.is_empty(), "请先退出同一构建的运行实例");
    let mut cmd = Command::new(&session.target.executable);
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", &appdata)
        .env("LOCALAPPDATA", &local_appdata)
        .stdout(fs::File::create(&log)?)
        .stderr(fs::File::create(&trace)?);
    configure_perf_env(&mut cmd, spec, url);
    let start = Instant::now();
    session.launcher = Some(cmd.spawn()?);
    if spec.worker_scenario.is_some() {
        return finish_probe(session, spec, &log, &trace, start, |_| Ok(()));
    }
    let (root, visible_ms) = wait_for_window_presented(session, &trace, start)?;
    if spec.scene == Scene::Startup {
        let mut round = Round::default();
        round.add("Window ms", visible_ms);
        return Ok(round);
    }
    let events = wait_for_events(
        session.launcher.as_mut().context("测试进程未启动")?,
        &log,
        &trace,
        url.is_some(),
        start,
        WINDOW_TIMEOUT_SECS,
    )?;
    finish_measure(session, root, spec, url, &events, &log, &trace, conditions, || {
        ensure!(Windows.has_main_window(&[root])?, "采样期间主窗口不可见");
        Ok(())
    })
}

#[cfg(any(target_os = "linux", windows))]
fn wait_for_window_presented<S>(
    session: &mut S,
    trace: &Path,
    start: Instant,
) -> Result<(ProcessIdentity, f64)>
where
    S: ProcessTreeSampler + LauncherAccess,
{
    loop {
        check_interrupted()?;
        let trace_text = fs::read_to_string(trace)?;
        if window_presented_us(&trace_text).is_some() {
            let visible_ms = metrics::millis(start.elapsed());
            let tree = session.observe()?;
            if let Some(root) = tree.roots.first().copied() {
                return Ok((root, visible_ms));
            }
        }
        if let Some(status) = session.launcher_mut().context("测试进程未启动")?.try_wait()? {
            let detail = stderr_tail(trace);
            bail!("测试窗口提前退出（{status}）：{detail}");
        }
        ensure!(
            start.elapsed() < Duration::from_secs(WINDOW_TIMEOUT_SECS),
            "等待 WindowPresented 超时：{}",
            stderr_tail(trace)
        );
        wait_until(Instant::now() + Duration::from_millis(10))?;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
trait LauncherAccess {
    fn launcher_mut(&mut self) -> Option<&mut std::process::Child>;
}

#[cfg(target_os = "macos")]
impl LauncherAccess for <crate::platform::macos::Macos as AppController>::Session {
    fn launcher_mut(&mut self) -> Option<&mut std::process::Child> {
        self.launcher.as_mut()
    }
}

#[cfg(target_os = "linux")]
impl LauncherAccess for crate::platform::linux::Session {
    fn launcher_mut(&mut self) -> Option<&mut std::process::Child> {
        self.launcher.as_mut()
    }
}

#[cfg(windows)]
impl LauncherAccess for crate::platform::windows::Session {
    fn launcher_mut(&mut self) -> Option<&mut std::process::Child> {
        self.launcher.as_mut()
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn has_playback_failed(trace: &Path) -> Result<bool> {
    Ok(fs::read_to_string(trace)?.lines().any(|line| {
        line.starts_with("giligili.startup ") && line.contains(" stage=PlaybackFailed ")
    }))
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn wait_for_events(
    child: &mut std::process::Child,
    log: &Path,
    trace: &Path,
    expect_video: bool,
    start: Instant,
    timeout_secs: u64,
) -> Result<String> {
    loop {
        check_interrupted()?;
        let events = fs::read_to_string(log)?;
        if events.lines().any(|line| {
            if expect_video {
                line.starts_with("playing ")
            } else {
                line == "home"
            }
        }) {
            return Ok(events);
        }
        if let Some(status) = child.try_wait()? {
            let detail = stderr_tail(trace);
            bail!("测试窗口提前退出（{status}）：{detail}");
        }
        if expect_video && has_playback_failed(trace)? {
            bail!("本地视频起播失败：{}", stderr_tail(trace));
        }
        ensure!(
            start.elapsed() < Duration::from_secs(timeout_secs),
            "等待首页或播放超时，请确保测试窗口已正常绘制：{}",
            stderr_tail(trace)
        );
        wait_until(Instant::now() + Duration::from_millis(50))?;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn wait_for_probe_sample_start(
    child: &mut std::process::Child,
    log: &Path,
    trace: &Path,
    expect_video: bool,
    start: Instant,
    timeout_secs: u64,
) -> Result<()> {
    loop {
        check_interrupted()?;
        let events = fs::read_to_string(log)?;
        if events.lines().any(|line| line.trim() == "probe-sample-start") {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            let detail = stderr_tail(trace);
            bail!("测试窗口提前退出（{status}）：{detail}");
        }
        if expect_video && has_playback_failed(trace)? {
            bail!("本地视频起播失败：{}", stderr_tail(trace));
        }
        ensure!(
            start.elapsed() < Duration::from_secs(timeout_secs),
            "等待 probe-sample-start 超时：{}",
            stderr_tail(trace)
        );
        wait_until(Instant::now() + Duration::from_millis(50))?;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn wait_for_probe_result(
    child: &mut std::process::Child,
    log: &Path,
    trace: &Path,
    expect_video: bool,
    start: Instant,
    timeout_secs: u64,
) -> Result<BTreeMap<String, f64>> {
    loop {
        check_interrupted()?;
        let events = fs::read_to_string(log)?;
        let complete = match events.rfind('\n') {
            Some(idx) => &events[..idx],
            None => "",
        };
        if let Some(metrics) = find_probe_metrics(complete)? {
            return Ok(metrics);
        }
        if let Some(status) = child.try_wait()? {
            let final_events = fs::read_to_string(log)?;
            if let Some(metrics) = find_probe_metrics(&final_events)? {
                return Ok(metrics);
            }
            let detail = stderr_tail(trace);
            bail!("测试窗口提前退出（{status}）：{detail}");
        }
        if expect_video && has_playback_failed(trace)? {
            bail!("本地视频起播失败：{}", stderr_tail(trace));
        }
        ensure!(
            start.elapsed() < Duration::from_secs(timeout_secs),
            "等待 probe 结果超时：{}",
            stderr_tail(trace)
        );
        wait_until(Instant::now() + Duration::from_millis(50))?;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn finish_probe<S>(
    session: &mut S,
    spec: &SceneSpec,
    log: &Path,
    trace: &Path,
    start: Instant,
    mut check: impl FnMut(ProcessIdentity) -> Result<()>,
) -> Result<Round>
where
    S: ProcessTreeSampler + LauncherAccess,
{
    let mut round = Round::default();
    let expect_video = spec.fixture_size.is_some();
    if let Some(secs) = spec.sample_secs {
        wait_for_probe_sample_start(
            session.launcher_mut().context("测试进程未启动")?,
            log,
            trace,
            expect_video,
            start,
            PROBE_SAMPLE_START_TIMEOUT_SECS,
        )?;
        let child_id = session.launcher_mut().context("测试进程未启动")?.id();
        let tree = session.observe()?;
        let root = tree
            .roots
            .iter()
            .copied()
            .find(|root| u32::try_from(root.pid).ok() == Some(child_id))
            .or_else(|| tree.roots.first().copied())
            .context("未找到采样目标进程")?;
        check(root)?;
        let (cpu, memory_mb, samples) = sample_usage(session, root, secs, || check(root))?;
        if let Some(metric) = spec.cpu_metric {
            round.add(metric, cpu);
        }
        if let Some(metric) = spec.memory_metric {
            round.add(metric, memory_mb);
        }
        round.samples = samples;
    }
    let (wait_start, timeout_secs) = if spec.sample_secs.is_some() {
        (Instant::now(), PROBE_RESULT_AFTER_SAMPLE_TIMEOUT_SECS)
    } else {
        (start, PROBE_RESULT_LAUNCH_TIMEOUT_SECS)
    };
    let probe_metrics = wait_for_probe_result(
        session.launcher_mut().context("测试进程未启动")?,
        log,
        trace,
        expect_video,
        wait_start,
        timeout_secs,
    )?;
    for (key, value) in probe_metrics {
        round.add(&key, value);
    }
    if spec.parse_switch_trace {
        let switch = parse_switch_trace(&fs::read_to_string(trace)?)?;
        round.add("Worker cold starts", switch.worker_cold_starts as f64);
        round.add("Switch to frame ms", switch.switch_to_frame_ms);
    }
    ensure!(!round.values.is_empty(), "场景 {} 缺少指标值", spec.name);
    Ok(round)
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[allow(clippy::too_many_arguments)]
fn finish_measure(
    session: &mut impl ProcessTreeSampler,
    root: ProcessIdentity,
    spec: &SceneSpec,
    url: Option<&str>,
    events: &str,
    log: &Path,
    trace: &Path,
    conditions: &mut Value,
    check: impl FnMut() -> Result<()>,
) -> Result<Round> {
    if let Some(size) = spec.fixture_size {
        let (_, stream) = progress(events)?;
        ensure!(
            stream.starts_with(&format!("{size} h264 ")),
            "播放分辨率或编码不匹配，{stream}"
        );
        ensure!(conditions.get("stream").is_none_or(|v| v == stream), "播放解码条件发生变化");
        conditions["stream"] = json!(stream);
    }
    if spec.scene == Scene::Opening {
        return opening(events, &fs::read_to_string(trace)?);
    }
    let (warmup, seconds) = if spec.scene == Scene::Idle {
        (10, 20)
    } else {
        (PLAY_SETTLE_SECS, PLAY_SAMPLE_SECS)
    };
    conditions["warmup_s"] = json!(warmup);
    conditions["sample_s"] = json!(seconds);
    wait_until(Instant::now() + Duration::from_secs(warmup))?;
    let before = fs::read_to_string(log)?;
    let (cpu, memory_mb, samples) = sample_usage(session, root, seconds, check)?;
    if url.is_some() {
        let (position, stream) = progress(&before)?;
        let after = fs::read_to_string(log)?;
        let (end, last) = progress(&after)?;
        ensure!(
            conditions["stream"] == stream
                && last == stream
                && (end - position - seconds as f64).abs() <= 1.0,
            "采样期间播放中断或解码条件改变"
        );
    }
    let mut round = Round::default();
    round.add("CPU %", cpu);
    round.add("Memory MB", memory_mb);
    round.samples = samples;
    Ok(round)
}

fn parse_probe_line(line: &str) -> Result<Option<BTreeMap<String, f64>>> {
    let Some(payload) = line.strip_prefix("probe ") else {
        return Ok(None);
    };
    let parsed: BTreeMap<String, f64> =
        serde_json::from_str(payload.trim()).with_context(|| format!("解析 probe 指标失败：{payload}"))?;
    ensure!(
        parsed.values().all(|value| value.is_finite()),
        "probe 指标包含非有限数值"
    );
    Ok(Some(parsed))
}

#[cfg(any(target_os = "macos", target_os = "linux", windows, test))]
fn find_probe_metrics(events: &str) -> Result<Option<BTreeMap<String, f64>>> {
    for line in events.lines() {
        if let Some(metrics) = parse_probe_line(line)? {
            return Ok(Some(metrics));
        }
    }
    Ok(None)
}

#[derive(Debug, PartialEq)]
struct SwitchTrace {
    worker_cold_starts: usize,
    switch_to_frame_ms: f64,
}

#[derive(Default)]
struct AttemptTrace {
    media_received_us: Option<u64>,
    first_frame_paint_us: Option<u64>,
    worker_started: bool,
}

fn parse_switch_trace(trace: &str) -> Result<SwitchTrace> {
    let mut attempts = BTreeMap::<u64, AttemptTrace>::new();
    for line in trace.lines() {
        let Some(rest) = line.strip_prefix("giligili.startup attempt=") else {
            continue;
        };
        let Some((id, rest)) = rest.split_once(" stage=") else {
            continue;
        };
        let Some((stage, elapsed)) = rest.split_once(" elapsed_us=") else {
            continue;
        };
        let attempt = id.parse::<u64>()?;
        if attempt < 2 {
            continue;
        }
        let us = elapsed
            .split_ascii_whitespace()
            .next()
            .context("缺少 elapsed_us 数值")?
            .parse::<u64>()?;
        let entry = attempts.entry(attempt).or_default();
        match stage {
            "MediaReceived" => {
                entry.media_received_us.get_or_insert(us);
            }
            "FirstFramePaintPass" => {
                entry.first_frame_paint_us.get_or_insert(us);
            }
            "WorkerStarted" => {
                entry.worker_started = true;
            }
            _ => {}
        }
    }
    let mut switch_ms = Vec::new();
    let mut worker_cold_starts = 0usize;
    for (&attempt, data) in &attempts {
        if data.worker_started {
            worker_cold_starts += 1;
        }
        if let (Some(received), Some(paint)) = (data.media_received_us, data.first_frame_paint_us) {
            let delta = paint
                .checked_sub(received)
                .with_context(|| format!("attempt={attempt} 首帧绘制时间早于媒体接收时间"))?;
            switch_ms.push(delta as f64 / 1000.0);
        }
    }
    ensure!(
        switch_ms.len() >= 2,
        "缺少足够的热切视频播放轨迹（至少需要 2 次 attempt>=2 的完整起播，实际 {} 次）",
        switch_ms.len()
    );
    let switch_to_frame_ms =
        metrics::median(switch_ms.into_iter()).context("无法计算热切首帧耗时中位数")?;
    Ok(SwitchTrace {
        worker_cold_starts,
        switch_to_frame_ms,
    })
}

fn progress(events: &str) -> Result<(f64, &str)> {
    let (position, stream) = events
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("playing "))
        .and_then(|s| s.split_once(' '))
        .context("缺少播放进度")?;
    Ok((position.parse()?, stream))
}

fn first_frame_us(trace: &str) -> Result<Option<u64>> {
    let mut received = None;
    let mut frame = None;
    for line in trace.lines() {
        let Some(line) = line.strip_prefix("giligili.startup attempt=") else {
            continue;
        };
        let Some((id, rest)) = line.split_once(" stage=") else {
            continue;
        };
        let Some((stage, us)) = rest.split_once(" elapsed_us=") else {
            continue;
        };
        match stage {
            "MediaReceived" => received = Some((id, us.parse::<u64>()?)),
            "FirstFramePaintPass" => {
                if let Some((attempt, begin)) = received
                    && attempt == id
                {
                    frame = us.parse::<u64>()?.checked_sub(begin);
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(frame)
}

fn opening(events: &str, trace: &str) -> Result<Round> {
    let (paint, delays) = events
        .lines()
        .find_map(|line| line.strip_prefix("opening "))
        .and_then(|s| s.split_once(' '))
        .context("缺少详情页绘制时间")?;
    let mut round = Round {
        delays_us: serde_json::from_str(delays)?,
        ..Default::default()
    };
    let frame = first_frame_us(trace)?;
    round.add("Detail paint ms", paint.parse::<u64>()? as f64 / 1000.);
    round.add(
        "Media to frame ms",
        frame.context("缺少同一次播放的首帧绘制记录")? as f64 / 1000.,
    );
    round.add(
        "Max UI delay ms",
        *round.delays_us.iter().max().context("缺少首秒采样")? as f64 / 1000.,
    );
    round.add(
        "Delays >50ms",
        round.delays_us.iter().filter(|&&us| us > 50_000).count() as f64,
    );
    Ok(round)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(metric: &str, value: f64, scenario: Option<&str>) -> Record {
        let mut round = Round::default();
        round.add(metric, value);
        Record {
            version: "0.1.24".into(),
            commit: "abc".into(),
            time: "2026-12-26-120000".into(),
            conditions: match scenario {
                Some(name) => json!({"runtime": "linux", "scenario": name}),
                None => json!({"runtime": "linux"}),
            },
            rounds: vec![round],
        }
    }

    #[test]
    fn opening_matches_the_same_playback_attempt_and_counts_long_delays() -> Result<()> {
        let events = "home\nopening 18750 [1200,50000,51000]";
        let trace = "giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000\n\
                     giligili.startup attempt=2 stage=FirstFramePaintPass elapsed_us=12000";
        assert!(opening(events, trace).is_err());
        let trace =
            format!("{trace}\ngiligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=75000");
        let round = opening(events, &trace)?;
        assert_eq!(round.values["Detail paint ms"], 18.75);
        assert_eq!(round.values["Media to frame ms"], 65.);
        assert_eq!(round.values["Max UI delay ms"], 51.);
        assert_eq!(round.values["Delays >50ms"], 1.);
        Ok(())
    }

    #[test]
    fn parses_probe_lines_and_rejects_malformed_payloads() -> Result<()> {
        assert_eq!(parse_probe_line("home")?, None);
        assert_eq!(parse_probe_line("probe-sample-start")?, None);
        let parsed = parse_probe_line(
            r#"probe {"Max UI delay ms": 4.25, "Hover outer redraws": 0.0}"#,
        )?
        .context("expected probe metrics")?;
        assert_eq!(parsed["Max UI delay ms"], 4.25);
        assert_eq!(parsed["Hover outer redraws"], 0.0);
        assert!(parse_probe_line("probe not-json").is_err());
        assert!(parse_probe_line(r#"probe {"bad": "str"}"#).is_err());
        assert!(parse_probe_line("probe [1, 2]").is_err());

        let events = "home\nprobe-sample-start\nprobe {\"Visible wakes / s\": 5.0}\n";
        let found = find_probe_metrics(events)?.context("expected probe line")?;
        assert_eq!(found["Visible wakes / s"], 5.0);
        Ok(())
    }

    #[test]
    fn parses_switch_trace_for_reused_and_cold_started_workers() -> Result<()> {
        let reused_trace = "\
giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000
giligili.startup attempt=1 stage=WorkerStarted elapsed_us=30000
giligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=180000
giligili.startup attempt=2 stage=MediaReceived elapsed_us=5000
giligili.startup attempt=2 stage=WorkerReused elapsed_us=6000
giligili.startup attempt=2 stage=FirstFramePaintPass elapsed_us=45000
giligili.startup attempt=3 stage=MediaReceived elapsed_us=4000
giligili.startup attempt=3 stage=WorkerReused elapsed_us=5000
giligili.startup attempt=3 stage=FirstFramePaintPass elapsed_us=64000
";
        let reused = parse_switch_trace(reused_trace)?;
        assert_eq!(reused.worker_cold_starts, 0);
        assert_eq!(reused.switch_to_frame_ms, 50.0);

        let cold_trace = "\
giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000
giligili.startup attempt=1 stage=WorkerStarted elapsed_us=30000
giligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=180000
giligili.startup attempt=2 stage=MediaReceived elapsed_us=5000
giligili.startup attempt=2 stage=WorkerStarted elapsed_us=25000
giligili.startup attempt=2 stage=FirstFramePaintPass elapsed_us=85000
giligili.startup attempt=3 stage=MediaReceived elapsed_us=4000
giligili.startup attempt=3 stage=WorkerReused elapsed_us=5000
giligili.startup attempt=3 stage=FirstFramePaintPass elapsed_us=44000
giligili.startup attempt=4 stage=MediaReceived elapsed_us=6000
giligili.startup attempt=4 stage=WorkerStarted elapsed_us=20000
giligili.startup attempt=4 stage=FirstFramePaintPass elapsed_us=126000
";
        let cold = parse_switch_trace(cold_trace)?;
        assert_eq!(cold.worker_cold_starts, 2);
        assert_eq!(cold.switch_to_frame_ms, 80.0);

        let single_hot_switch = "\
giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000
giligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=50000
giligili.startup attempt=2 stage=MediaReceived elapsed_us=5000
giligili.startup attempt=2 stage=FirstFramePaintPass elapsed_us=35000
";
        assert!(parse_switch_trace(single_hot_switch).is_err());
        Ok(())
    }

    #[test]
    fn configure_perf_env_sets_and_clears_scenario_and_video() {
        let mut core_cmd = Command::new("perf-worker");
        configure_perf_env(&mut core_cmd, Scene::Idle.spec(), None);
        let core_envs: BTreeMap<_, _> = core_cmd
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|s| s.to_string_lossy().into_owned())))
            .collect();
        assert_eq!(core_envs.get("GILIGILI_PERF_WORKER"), Some(&Some("1".into())));
        assert_eq!(core_envs.get("GILIGILI_TRACE_STARTUP"), Some(&Some("1".into())));
        assert_eq!(core_envs.get("GILIGILI_PERF_SCENARIO"), Some(&None));
        assert_eq!(core_envs.get("GILIGILI_PERF_VIDEO"), Some(&None));

        let mut probe_cmd = Command::new("perf-worker");
        configure_perf_env(
            &mut probe_cmd,
            Scene::Hidden.spec(),
            Some("http://127.0.0.1:9999/video.mp4"),
        );
        let probe_envs: BTreeMap<_, _> = probe_cmd
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|s| s.to_string_lossy().into_owned())))
            .collect();
        assert_eq!(probe_envs.get("GILIGILI_PERF_SCENARIO"), Some(&Some("hidden".into())));
        assert_eq!(
            probe_envs.get("GILIGILI_PERF_VIDEO"),
            Some(&Some("http://127.0.0.1:9999/video.mp4".into()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn wait_for_probe_handles_sample_start_immediate_exit_and_playback_failed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let log = dir.path().join("events");
        let trace = dir.path().join("trace");
        fs::write(&trace, "")?;
        let mut child = Command::new("sh")
            .args([
                "-c",
                "printf 'probe-sample-start\\n'; sleep 0.1; printf 'probe {\"Max UI delay ms\": 3.5}\\n'",
            ])
            .stdout(fs::File::create(&log)?)
            .stderr(fs::File::create(&trace)?)
            .spawn()?;
        let start = Instant::now();
        wait_for_probe_sample_start(&mut child, &log, &trace, false, start, 5)?;
        let metrics = wait_for_probe_result(&mut child, &log, &trace, false, start, 5)?;
        assert_eq!(metrics["Max UI delay ms"], 3.5);
        let _ = child.wait();

        let fail_log = dir.path().join("fail_events");
        let fail_trace = dir.path().join("fail_trace");
        fs::write(
            &fail_trace,
            "giligili.startup attempt=1 stage=PlaybackFailed elapsed_us=12000\n",
        )?;
        let mut sleeping = Command::new("sh")
            .args(["-c", "sleep 2"])
            .stdout(fs::File::create(&fail_log)?)
            .spawn()?;
        let err = wait_for_probe_result(
            &mut sleeping,
            &fail_log,
            &fail_trace,
            true,
            Instant::now(),
            5,
        );
        let _ = sleeping.kill();
        let _ = sleeping.wait();
        assert!(err.is_err());
        Ok(())
    }

    #[test]
    fn parses_window_presented_trace_line() {
        assert_eq!(
            window_presented_us("other\ngiligili.startup stage=WindowPresented elapsed_us=142500\n"),
            Some(142_500)
        );
        assert_eq!(
            window_presented_us("giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000\n"),
            None
        );
    }

    #[test]
    fn computes_sha256_without_external_tools() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("sample.bin");
        fs::write(&file, b"abc")?;
        assert_eq!(
            sha256_file(&file)?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        Ok(())
    }

    #[test]
    fn validates_and_orders_core_and_extended_reports_with_store_roundtrip() -> Result<()> {
        let mut combined = Report::new();
        combined.insert("idle-anim".into(), sample_record("Idle anim CPU %", 0.3, Some("idle-anim")));
        combined.insert("switch".into(), sample_record("Worker cold starts", 0.0, Some("switch")));
        combined.insert("startup".into(), sample_record("Window ms", 180.0, None));
        combined.insert("hidden".into(), sample_record("Hidden video frames", 0.0, Some("hidden")));
        combined.insert("detail-ui".into(), sample_record("Hover outer redraws", 0.0, Some("detail-ui")));
        combined.insert("1080p".into(), sample_record("CPU %", 8.5, None));

        validate_report(&combined)?;
        let order: Vec<&str> = ordered_scenes(&combined).into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            order,
            vec!["startup", "1080p", "switch", "hidden", "detail-ui", "idle-anim"]
        );

        let mut invalid = Report::new();
        invalid.insert("unknown-scene".into(), sample_record("CPU %", 1.0, None));
        assert!(validate_report(&invalid).is_err());

        let dir = tempfile::tempdir()?;
        let store = PerfStore::new(dir.path(), false);
        let core_path = dir.path().join("core.json");
        let mut core = Report::new();
        core.insert("startup".into(), sample_record("Window ms", 190.0, None));
        report::save(&core_path, &core)?;
        run_import(&store, &core_path, "linux-x86_64-weston", true)?;

        let ext_path = dir.path().join("extended.json");
        let mut ext = Report::new();
        ext.insert("switch".into(), sample_record("Worker cold starts", 0.0, Some("switch")));
        ext.insert("idle-anim".into(), sample_record("Idle anim CPU %", 0.25, Some("idle-anim")));
        report::save(&ext_path, &ext)?;
        run_import(&store, &ext_path, "linux-x86_64-weston", true)?;

        let baseline = store.load_baseline("linux-x86_64-weston")?;
        validate_report(&baseline)?;
        let baseline_order: Vec<&str> =
            ordered_scenes(&baseline).into_iter().map(|(name, _)| name).collect();
        assert_eq!(baseline_order, vec!["startup", "switch", "idle-anim"]);
        run_compare(&store, "linux-x86_64-weston", Some(&ext_path))?;
        Ok(())
    }

    #[test]
    fn validates_profile_names_and_multi_profile_import_baseline_flow() -> Result<()> {
        assert!(validate_profile("linux-x86_64-weston").is_ok());
        assert!(validate_profile("android-device-exo").is_ok());
        assert!(validate_profile("../escape").is_err());
        assert!(validate_profile("a/b").is_err());
        assert!(validate_profile("").is_err());

        let dir = tempfile::tempdir()?;
        let store = PerfStore::new(dir.path(), true);
        let mut legacy = Report::new();
        let mut r = Round::default();
        r.add("Window ms", 200.0);
        legacy.insert(
            "startup".into(),
            Record {
                version: "0.1.24".into(),
                commit: "abc".into(),
                time: "2026-12-25-100000".into(),
                conditions: json!({"runtime": "android"}),
                rounds: vec![r],
            },
        );
        report::save(&dir.path().join("baseline.json"), &legacy)?;
        let loaded_legacy = store.load_baseline("macos-aarch64-native")?;
        assert!(loaded_legacy.contains_key("startup"));

        let incoming = dir.path().join("incoming.json");
        let mut mobile = Report::new();
        let mut mr = Round::default();
        mr.add("Window ms", 180.0);
        mobile.insert(
            "startup".into(),
            Record {
                version: "0.1.24".into(),
                commit: "def".into(),
                time: "2026-12-26-120000".into(),
                conditions: json!({"runtime": "android", "engine": "exo"}),
                rounds: vec![mr],
            },
        );
        report::save(&incoming, &mobile)?;

        run_import(&store, &incoming, "android-device-exo", false)?;
        assert!(store.latest_path("android-device-exo").is_file());
        assert!(!store.baseline_path("android-device-exo").exists());

        run_baseline(&store, "android-device-exo")?;
        assert!(store.baseline_path("android-device-exo").is_file());
        run_compare(&store, "android-device-exo", None)?;

        run_import(&store, &incoming, "tvos-sim", true)?;
        assert!(store.baseline_path("tvos-sim").is_file());
        Ok(())
    }

    #[test]
    fn selected_scenes_preserves_canonical_order_and_deduplicates() -> Result<()> {
        use clap::Parser;

        #[derive(Parser)]
        struct TestCli {
            #[command(flatten)]
            perf: Options,
        }

        let default = TestCli::try_parse_from(["perf"])?;
        assert_eq!(default.perf.suite, Suite::Core);
        assert!(default.perf.only.is_empty());
        assert_eq!(
            selected_scenes(default.perf.suite, &default.perf.only),
            vec![
                Scene::Package,
                Scene::Startup,
                Scene::Idle,
                Scene::Hd,
                Scene::Uhd,
                Scene::Opening,
            ]
        );

        let extended = TestCli::try_parse_from(["perf", "--suite", "extended"])?;
        assert_eq!(extended.perf.suite, Suite::Extended);
        assert_eq!(
            selected_scenes(extended.perf.suite, &extended.perf.only),
            vec![Scene::Switch, Scene::Hidden, Scene::DetailUi, Scene::IdleAnim]
        );

        let all = TestCli::try_parse_from(["perf", "--suite", "all"])?;
        assert_eq!(selected_scenes(all.perf.suite, &all.perf.only).len(), 10);

        let only =
            TestCli::try_parse_from(["perf", "--only", "idle-anim,startup,switch,startup"])?;
        assert_eq!(
            selected_scenes(only.perf.suite, &only.perf.only),
            vec![Scene::Startup, Scene::Switch, Scene::IdleAnim]
        );

        assert!(TestCli::try_parse_from(["perf", "--suite", "extended", "--only", "switch"]).is_err());
        Ok(())
    }

    #[test]
    fn stages_windows_playback_dlls_without_overwriting_existing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bin_dir = dir.path().join("examples");
        let mpv_dir = dir.path().join("mpv");
        let mingw_dir = dir.path().join("mingw");
        fs::create_dir_all(&bin_dir)?;
        fs::create_dir_all(mpv_dir.join("bin"))?;
        fs::create_dir_all(&mingw_dir)?;
        let binary = bin_dir.join("perf-worker.exe");
        fs::write(&binary, b"exe")?;
        fs::write(mpv_dir.join("bin").join("libmpv-2.dll"), b"mpv-new")?;
        fs::write(mingw_dir.join("vulkan-1.dll"), b"vk-new")?;

        stage_windows_playback_dlls_from(&binary, None, Some(&mingw_dir))?;
        assert!(!bin_dir.join("libmpv-2.dll").exists());
        assert!(!bin_dir.join("vulkan-1.dll").exists());

        stage_windows_playback_dlls_from(&binary, Some(&mpv_dir), Some(&mingw_dir))?;
        assert_eq!(fs::read(bin_dir.join("libmpv-2.dll"))?, b"mpv-new");
        assert_eq!(fs::read(bin_dir.join("vulkan-1.dll"))?, b"vk-new");

        fs::write(mpv_dir.join("bin").join("libmpv-2.dll"), b"mpv-updated")?;
        fs::write(mingw_dir.join("vulkan-1.dll"), b"vk-updated")?;
        stage_windows_playback_dlls_from(&binary, Some(&mpv_dir), Some(&mingw_dir))?;
        assert_eq!(fs::read(bin_dir.join("libmpv-2.dll"))?, b"mpv-new");
        assert_eq!(fs::read(bin_dir.join("vulkan-1.dll"))?, b"vk-new");
        Ok(())
    }
}
