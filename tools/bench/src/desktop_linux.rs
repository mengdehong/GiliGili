use crate::{
    adapters::TargetName,
    benchmark::{
        Benchmark, Client, HOME_SAMPLE_SECS, HOME_SETTLE_SECS, PLAY_SAMPLE_SECS, PLAY_SETTLE_SECS,
        PlaybackTiming, Usage, compare,
    },
    install,
    metrics::ProcessIdentity,
    online::Video,
    perf,
    platform::{
        self, ProcessTreeSampler, check_interrupted,
        linux::{
            Linux, Session,
            desktop::{
                DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, DesktopSession, IsolatedProfile, Progress,
                VideoQualityPreset, WindowInfo, detect_binary_version, resolve_accounts_dir,
            },
            snapshot_with_runtime,
        },
        wait_until,
    },
};
use anyhow::{Context, Result, bail, ensure};
use chrono::Local;
use clap::{Args, Subcommand};
use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const POLL_MS: u64 = 10;
const WINDOW_TIMEOUT_SECS: u64 = 45;
const PLAYBACK_TIMEOUT_SECS: u64 = 45;
const PLAYBACK_POLL_MS: u64 = 250;

#[derive(Subcommand)]
pub enum Scenario {
    #[command(about = "Linux 端 GiliGili 完整基准测试（对齐 macOS 主流程与统计口径）")]
    Run(RunOptions),
    #[command(about = "GiliGili 主窗口可见冷启动耗时")]
    ColdStart(TargetArgs),
    #[command(about = "GiliGili 首页静置稳态内存和 CPU")]
    Home(HomeArgs),
    #[command(name = "online-1080p", about = "GiliGili 1080p 在线播放稳态内存和 CPU")]
    Daily(VideoArgs),
    #[command(about = "GiliGili 4K 在线播放稳态内存和 CPU")]
    Stress(VideoArgs),
}

#[derive(Args)]
pub struct TargetArgs {
    #[arg(
        long,
        default_value = "/usr/bin/giligili",
        help = "被测 GiliGili 可执行文件路径"
    )]
    binary: PathBuf,
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=1000))]
    runs: u32,
    #[arg(long, help = "账号数据库所在目录（默认 ~/.local/share/giligili）")]
    accounts_from: Option<PathBuf>,
}

#[derive(Args)]
pub struct HomeArgs {
    #[command(flatten)]
    target: TargetArgs,
    #[arg(long, default_value_t = HOME_SAMPLE_SECS, value_parser = clap::value_parser!(u64).range(1..=600), help = "稳态采样时长（秒）")]
    seconds: u64,
}

#[derive(Args)]
pub struct VideoArgs {
    #[command(flatten)]
    target: TargetArgs,
    #[arg(long, default_value_t = PLAY_SAMPLE_SECS, value_parser = clap::value_parser!(u64).range(1..=600), help = "播放采样时长（秒）")]
    seconds: u64,
    #[arg(long)]
    bvid: String,
}

#[derive(Args)]
pub struct RunOptions {
    #[arg(
        long,
        default_value = "/usr/bin/giligili",
        help = "被测 GiliGili 可执行文件路径"
    )]
    binary: PathBuf,
    #[arg(long, help = "记录到报告中的版本号标签（例如 v0.1.24、v0.1.25-preview.3）")]
    version_label: Option<String>,
    #[arg(long, help = "可选记录到报告中的 Git commit")]
    commit: Option<String>,
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=1000))]
    runs: u32,
    #[arg(long, help = format!("覆盖首页和播放采样时长（默认首页 {HOME_SAMPLE_SECS} 秒，播放 {PLAY_SAMPLE_SECS} 秒）"), value_parser = clap::value_parser!(u64).range(1..=600))]
    seconds: Option<u64>,
    #[arg(long, default_value = "BV1GJ411x7h7", help = "1080p 片源 BV 号")]
    daily: String,
    #[arg(long, default_value = "BV1R1e4zKEh1", help = "4K 片源 BV 号")]
    four_k: String,
    #[arg(long, help = "可选：待测量的安装包路径（AppImage / 包文件）")]
    package: Option<PathBuf>,
    #[arg(long, help = "账号数据库所在目录（默认 ~/.local/share/giligili）")]
    accounts_from: Option<PathBuf>,
    #[arg(
        long,
        default_value = "outputs/bench",
        help = "输出 benchmark.json 和 BENCHMARK.md 的目录"
    )]
    out: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Daily,
    FourK,
}

impl Load {
    fn label(self) -> &'static str {
        match self {
            Self::Daily => "1080p",
            Self::FourK => "4K",
        }
    }

    fn quality(self) -> VideoQualityPreset {
        match self {
            Self::Daily => VideoQualityPreset::P1080,
            Self::FourK => VideoQualityPreset::P4k,
        }
    }

    fn matches(self, width: u32, height: u32) -> bool {
        let (long, short) = (width.max(height), width.min(height));
        match self {
            Self::Daily => short == 1080 && long <= 1920,
            Self::FourK => short == 2160 && long <= 4096,
        }
    }

    fn validate(self, width: u32, height: u32) -> Result<()> {
        ensure!(
            self.matches(width, height),
            "要求 {}，实际解码 {width}×{height}",
            self.label()
        );
        Ok(())
    }
}

pub fn run(scenario: Scenario) -> Result<()> {
    platform::install_interrupt_handler()?;
    let desktop = DesktopSession::discover()?;
    match scenario {
        Scenario::Run(options) => run_suite(&desktop, options),
        Scenario::ColdStart(args) => {
            let accounts = resolve_accounts_dir(args.accounts_from.as_deref())?;
            run_rounds(&desktop, &args.binary, args.runs, |session| {
                let cold = measure_cold_start(&desktop, session, accounts.as_deref())?;
                Ok(format!("冷启动 {cold:.3} s"))
            })
        }
        Scenario::Home(args) => {
            let accounts = resolve_accounts_dir(args.target.accounts_from.as_deref())?;
            run_rounds(&desktop, &args.target.binary, args.target.runs, |session| {
                let (stats, _) = measure_home(&desktop, session, args.seconds, accounts.as_deref())?;
                Ok(format!("首页 {stats}"))
            })
        }
        Scenario::Daily(args) => run_video(&desktop, args, Load::Daily),
        Scenario::Stress(args) => run_video(&desktop, args, Load::FourK),
    }
}

fn run_video(desktop: &DesktopSession, args: VideoArgs, load: Load) -> Result<()> {
    let video = Video::from_bvid(&args.bvid)?;
    let accounts = resolve_accounts_dir(args.target.accounts_from.as_deref())?.context(
        "在线播放测试需要已登录的账号数据库，请先在 GiliGili 登录或通过 --accounts-from 指定",
    )?;
    run_rounds(desktop, &args.target.binary, args.target.runs, |session| {
        let (stats, _) = measure_playback(desktop, session, &video, load, args.seconds, &accounts)?;
        Ok(format!("{}    {stats}", load.label()))
    })
}

fn run_suite(desktop: &DesktopSession, options: RunOptions) -> Result<()> {
    let daily = Video::from_bvid(&options.daily)?;
    let four_k = Video::from_bvid(&options.four_k)?;
    let target = Linux.inspect_target(TargetName::Giligili, &options.binary, None)?;
    let accounts = resolve_accounts_dir(options.accounts_from.as_deref())?.context(
        "在线播放测试需要已登录的账号数据库，请先在 GiliGili 登录或通过 --accounts-from 指定",
    )?;
    let version = match options.version_label {
        Some(v) => v,
        None => detect_binary_version(&target.executable)?,
    };
    let package_mb = options.package.as_deref().map(install::package_mb).transpose()?;
    let home_seconds = options.seconds.unwrap_or(HOME_SAMPLE_SECS);
    let play_seconds = options.seconds.unwrap_or(PLAY_SAMPLE_SECS);

    let env = snapshot_with_runtime(
        Some(desktop.display_server()),
        Some(desktop.window_mode()),
        desktop.primary_display(),
    );
    let mut meta = Vec::new();
    if let Some(chip) = &env.chip {
        meta.push(chip.clone());
    }
    if let Some(bytes) = env.memory_bytes {
        meta.push(format!("{} GB", bytes >> 30));
    }
    meta.push(env.os_version.clone().unwrap_or_else(|| "Linux".into()));
    meta.push(desktop.window_mode().to_owned());

    let mut client = Client {
        name: TargetName::Giligili,
        version,
        package_mb,
        cold_s: Vec::new(),
        tab_s: Vec::new(),
        home: Vec::new(),
        playback_timing: Some(PlaybackTiming { warmup: PLAY_SETTLE_SECS, seconds: play_seconds }),
        danmaku_off_verified: false,
        danmaku: None,
        daily: Vec::new(),
        four_k: Vec::new(),
    };

    fs::create_dir_all(&options.out)?;
    let mut verified_window: Option<[u32; 2]> = None;
    let mut record_window = |size: [u32; 2]| -> Result<()> {
        if let Some(prev) = verified_window {
            ensure!(prev == size, "各轮实测窗口尺寸不一致：{prev:?} vs {size:?}");
        } else {
            verified_window = Some(size);
        }
        Ok(())
    };

    run_rounds(desktop, &options.binary, options.runs, |session| {
        let cold = measure_cold_start(desktop, session, Some(&accounts))?;
        client.cold_s.push(cold);
        Ok(format!("冷启动 {cold:.3} s"))
    })?;

    run_rounds(desktop, &options.binary, options.runs, |session| {
        let (stats, size) = measure_home(desktop, session, home_seconds, Some(&accounts))?;
        record_window(size)?;
        client.home.push(stats);
        Ok(format!("首页 {stats}"))
    })?;

    for (load, video) in [(Load::Daily, &daily), (Load::FourK, &four_k)] {
        run_rounds(desktop, &options.binary, options.runs, |session| {
            let (stats, size) =
                measure_playback(desktop, session, video, load, play_seconds, &accounts)?;
            record_window(size)?;
            if load == Load::Daily {
                client.daily.push(stats);
            } else {
                client.four_k.push(stats);
            }
            Ok(format!("{} {stats}", load.label()))
        })?;
    }

    client.danmaku_off_verified = true;
    let verified_window = verified_window.context("未获取到实测窗口尺寸")?;
    let result = Benchmark {
        platform: Some("linux".into()),
        commit: options.commit,
        window_size: Some(verified_window),
        memory_metric: env.memory_metric.clone(),
        environment: meta.join(" · "),
        date: Local::now().format("%Y-%m-%d").to_string(),
        daily: options.daily,
        four_k: options.four_k,
        codec: "H.264（AVC）".into(),
        chrome_extensions: None,
        seconds: home_seconds,
        clients: vec![client],
    };
    result.validate_giligili()?;
    let json_path = options.out.join("benchmark.json");
    fs::write(&json_path, serde_json::to_vec_pretty(&result)?)?;
    let md_path = options.out.join("BENCHMARK.md");
    let markdown = compare::render_single_markdown(&result)?;
    fs::write(&md_path, markdown)?;
    println!("{}\n{}", json_path.display(), md_path.display());
    Ok(())
}

fn run_rounds(
    desktop: &DesktopSession,
    binary: &Path,
    runs: u32,
    mut measure: impl FnMut(&mut Session) -> Result<String>,
) -> Result<()> {
    let target = Linux.inspect_target(TargetName::Giligili, binary, None)?;
    for round in 1..=runs {
        check_interrupted()?;
        let mut session = Linux.session(&target);
        ensure!(session.observe()?.members.is_empty(), "请先退出正在运行的 {}", target.name);
        ensure!(
            desktop.mpris_owner_pid()?.is_none(),
            "检测到已有 GiliGili MPRIS 实例正在运行，请先退出后再测试"
        );
        let outcome = measure(&mut session).with_context(|| format!("{} 第 {round} 轮", target.name));
        let stop_result = if session.launcher.is_some() {
            Linux.ensure_stopped(&mut session).map(|_| ())
        } else {
            Ok(())
        };
        let line = outcome?;
        stop_result?;
        println!("{} · {round}/{runs}    {line}", target.name);
    }
    Ok(())
}

fn spawn_isolated(
    desktop: &DesktopSession,
    session: &mut Session,
    profile: &IsolatedProfile,
    arg: Option<&str>,
) -> Result<Instant> {
    let trace_file = fs::File::create(profile.trace_path())?;
    let mut cmd = Command::new(&session.target.executable);
    cmd.process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(trace_file);
    desktop.apply_env(&mut cmd);
    profile.apply_env(&mut cmd);
    if let Some(arg) = arg {
        cmd.arg(arg);
    }
    let started = Instant::now();
    let child = cmd
        .spawn()
        .with_context(|| format!("启动 {} 失败", session.target.executable.display()))?;
    let pid = i32::try_from(child.id())?;
    session.group = Some(pid);
    session.launcher = Some(child);
    Ok(started)
}

fn wait_for_window(
    desktop: &DesktopSession,
    session: &mut Session,
    started: Instant,
    trace_path: &Path,
) -> Result<(ProcessIdentity, WindowInfo)> {
    loop {
        check_interrupted()?;
        let tree = session.observe()?;
        if let Some(root) = tree.roots.first().copied()
            && let Some(window) = desktop.find_window(&tree.members)?
        {
            return Ok((root, window));
        }
        if let Some(child) = session.launcher.as_mut()
            && let Some(status) = child.try_wait()?
        {
            let detail = stderr_tail(trace_path);
            bail!("GiliGili 提前退出（{status}）：{detail}");
        }
        ensure!(
            started.elapsed() < Duration::from_secs(WINDOW_TIMEOUT_SECS),
            "等待主窗口超时：{}",
            stderr_tail(trace_path)
        );
        wait_until(Instant::now() + Duration::from_millis(POLL_MS))?;
    }
}

fn measure_cold_start(
    desktop: &DesktopSession,
    session: &mut Session,
    accounts_dir: Option<&Path>,
) -> Result<f64> {
    let profile = IsolatedProfile::create(
        VideoQualityPreset::Automatic,
        accounts_dir,
        [DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT],
    )?;
    let started = spawn_isolated(desktop, session, &profile, None)?;
    wait_for_window(desktop, session, started, &profile.trace_path())?;
    Ok(started.elapsed().as_secs_f64())
}

fn measure_home(
    desktop: &DesktopSession,
    session: &mut Session,
    seconds: u64,
    accounts_dir: Option<&Path>,
) -> Result<(Usage, [u32; 2])> {
    let profile = IsolatedProfile::create(
        VideoQualityPreset::Automatic,
        accounts_dir,
        [DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT],
    )?;
    let started = spawn_isolated(desktop, session, &profile, None)?;
    let (root, window) = wait_for_window(desktop, session, started, &profile.trace_path())?;
    let aligned = desktop.align_window(window, DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)?;
    let verified_size = [
        aligned.width.context("未确认窗口宽度")?,
        aligned.height.context("未确认窗口高度")?,
    ];
    settle(HOME_SETTLE_SECS, seconds)?;
    let (cpu, memory_mb, _) = perf::sample_usage(session, root, seconds, |session| {
        let tree = session.observe()?;
        ensure!(desktop.find_window(&tree.members)?.is_some(), "采样期间主窗口不可见");
        Ok(())
    })?;
    Ok((Usage { cpu, memory_mb }, verified_size))
}

fn measure_playback(
    desktop: &DesktopSession,
    session: &mut Session,
    video: &Video,
    load: Load,
    seconds: u64,
    accounts_dir: &Path,
) -> Result<(Usage, [u32; 2])> {
    eprintln!("giligili · {} · {}", video.bvid(), load.label());
    let profile = IsolatedProfile::create(
        load.quality(),
        Some(accounts_dir),
        [DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT],
    )?;
    let link = video.native_url();
    let started = spawn_isolated(desktop, session, &profile, Some(&link))?;
    let (root, window) = wait_for_window(desktop, session, started, &profile.trace_path())?;
    let aligned = desktop.align_window(window, DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)?;
    let verified_size = [
        aligned.width.context("未确认窗口宽度")?,
        aligned.height.context("未确认窗口高度")?,
    ];
    wait_for_playback(desktop, session, &profile.trace_path())?;
    let observed = desktop.verify_playback_stats(aligned, profile.root_path())?;
    load.validate(observed.width, observed.height)?;
    ensure!(
        observed.avc,
        "检测到 GiliGili 视频流为「{}」（{}×{}），不是 H.264（AVC）",
        observed.stream_text,
        observed.width,
        observed.height
    );
    ensure!(observed.danmaku_off, "播放统计显示弹幕仍在绘制，未处于关闭状态");
    settle(PLAY_SETTLE_SECS, seconds)?;
    let before = read_progress(desktop, session)?;
    let (cpu, memory_mb, _) = perf::sample_usage(session, root, seconds, |session| {
        let tree = session.observe()?;
        ensure!(desktop.find_window(&tree.members)?.is_some(), "采样期间主窗口不可见");
        let state = desktop
            .mpris_playback(&tree.members)?
            .context("采样期间 MPRIS 播放状态丢失")?;
        ensure!(state.status == "Playing", "采样期间播放状态变为 {}", state.status);
        Ok(())
    })?;
    let after = read_progress(desktop, session)?;
    before.verify(after)?;
    Ok((Usage { cpu, memory_mb }, verified_size))
}

fn wait_for_playback(desktop: &DesktopSession, session: &mut Session, trace_path: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(PLAYBACK_TIMEOUT_SECS);
    let mut previous: Option<f64> = None;
    while Instant::now() < deadline {
        check_interrupted()?;
        if let Some(child) = session.launcher.as_mut()
            && let Some(status) = child.try_wait()?
        {
            bail!("等待起播时进程提前退出（{status}）：{}", stderr_tail(trace_path));
        }
        let tree = session.observe()?;
        if let Some(state) = desktop.mpris_playback(&tree.members)? {
            if state.status == "Playing" {
                if previous.is_some_and(|before| state.position_s - before >= 0.45) {
                    return Ok(());
                }
                if previous.is_none_or(|before| state.position_s < before) {
                    previous = Some(state.position_s);
                }
            } else {
                previous = None;
            }
        }
        wait_until(Instant::now() + Duration::from_millis(PLAYBACK_POLL_MS))?;
    }
    bail!(
        "等待在线视频起播超时（{}s）：{}",
        PLAYBACK_TIMEOUT_SECS,
        stderr_tail(trace_path)
    )
}

fn read_progress(desktop: &DesktopSession, session: &mut Session) -> Result<Progress> {
    let tree = session.observe()?;
    let state = desktop
        .mpris_playback(&tree.members)?
        .context("无法读取 MPRIS 播放进度")?;
    ensure!(state.status == "Playing", "播放器未处于播放状态（{}）", state.status);
    Ok(Progress { position_s: state.position_s, at: Instant::now() })
}

fn settle(warmup: u64, seconds: u64) -> Result<()> {
    eprintln!("等待 {warmup} 秒后采样 {seconds} 秒…");
    wait_until(Instant::now() + Duration::from_secs(warmup))
}

fn stderr_tail(path: &Path) -> String {
    fs::read_to_string(path)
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
