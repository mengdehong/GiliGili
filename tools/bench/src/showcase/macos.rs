use super::{
    danmaku,
    playback::{Load, Playback, validate_options},
    settle,
};
use crate::{
    core::{
        TargetName, Video,
        metrics::{ProcessIdentity, sample_usage},
        package_mb, path_override,
    },
    platform::{
        self, ProcessTreeSampler, check_interrupted,
        macos::{self, Macos, Session, chrome, observation::confirm, presets::resolve_targets},
        wait_until,
    },
    report::showcase::{
        Benchmark, CLIENTS, Client, HOME_SAMPLE_SECS, HOME_SETTLE_SECS, PLAY_SAMPLE_SECS,
        PLAY_SETTLE_SECS, PlaybackTiming, Usage,
    },
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use std::{
    fs,
    io::{self, IsTerminal},
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

const POLL_MS: u64 = 10;
const TIMEOUT_SECS: u64 = 45;

#[derive(Subcommand)]
pub enum Scenario {
    #[command(about = "默认只测 GiliGili，复用其余三端数据并导出四端报告与截图")]
    Run(SuiteOptions),
    #[command(about = "GiliGili 1080P 高密度弹幕开关对照测试")]
    Danmaku(danmaku::Options),
    #[command(about = "应用主窗口可见耗时。Chrome 分别测浏览器未启动和已启动时打开首页的耗时")]
    ColdStart(Targets),
    #[command(about = "首页静置或轻度浏览的稳态内存和 CPU")]
    Home(Observation),
    #[command(name = "online-1080p", about = "1080p 在线播放的稳态内存和 CPU")]
    Daily(VideoArgs),
    #[command(about = "4K 或密集弹幕下的稳态内存和 CPU")]
    Stress {
        #[command(flatten)]
        video: VideoArgs,
        #[arg(long, help = "改测密集弹幕片段，由操作者确认弹幕已开启且密集")]
        dense_danmaku: bool,
    },
}

#[derive(Args)]
pub struct SuiteOptions {
    #[arg(long, help = "重新测试全部四端，不复用已有数据")]
    all: bool,
    #[arg(
        long,
        conflicts_with = "all",
        help = "从指定的四端 JSON 复用其余三端，默认使用仓库基准数据"
    )]
    baseline: Option<PathBuf>,
    #[arg(long, value_name = "NAME=PATH", value_parser = path_override, help = "指定被测应用路径，例如 giligili=build/GiliGili.app")]
    target_override: Vec<(TargetName, PathBuf)>,
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=1000))]
    runs: u32,
    #[arg(long, help = format!("覆盖首页和播放采样时长（默认首页 {HOME_SAMPLE_SECS} 秒，播放 {PLAY_SAMPLE_SECS} 秒）"), value_parser = clap::value_parser!(u64).range(1..=600))]
    seconds: Option<u64>,
    #[arg(long, default_value = "BV1GJ411x7h7", help = "1080p 片源 BV 号")]
    daily: String,
    #[arg(long, default_value = "BV1R1e4zKEh1", help = "4K 片源 BV 号")]
    four_k: String,
    #[arg(long, help = "手动选择画质和 H.264 编码后确认播放")]
    guided: bool,
    #[arg(long, value_name = "NAME=PATH", value_parser = path_override, help = "可重复指定各桌面端安装包")]
    package: Vec<(TargetName, PathBuf)>,
    #[arg(
        long,
        default_value = "outputs/bench",
        help = "保存逐轮数据、Markdown 报告和 PNG 截图"
    )]
    out: PathBuf,
}

impl SuiteOptions {
    pub(crate) fn targets(&self) -> Vec<TargetName> {
        if self.all {
            CLIENTS.iter().map(|c| c.0).collect()
        } else {
            vec![TargetName::Giligili]
        }
    }
}

#[derive(Args)]
pub struct Targets {
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        default_value = "giligili",
        help = "Chrome 复用 outputs/bench/chrome-test-profile 的登录状态"
    )]
    pub(super) targets: Vec<TargetName>,
    #[arg(long, value_name = "NAME=PATH", value_parser = path_override)]
    pub(super) target_override: Vec<(TargetName, PathBuf)>,
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub(super) runs: u32,
}

#[derive(Args)]
pub struct Observation {
    #[command(flatten)]
    apps: Targets,
    #[arg(long, default_value_t = HOME_SAMPLE_SECS, value_parser = clap::value_parser!(u64).range(1..=600), help = "稳态采样时长")]
    seconds: u64,
}

#[derive(Args)]
pub struct VideoArgs {
    #[command(flatten)]
    apps: Targets,
    #[arg(long, default_value_t = PLAY_SAMPLE_SECS, value_parser = clap::value_parser!(u64).range(1..=600), help = "播放采样时长")]
    seconds: u64,
    #[arg(long)]
    bvid: String,
    #[arg(long, help = "手动选择画质后确认播放")]
    guided: bool,
}

pub fn run(scenario: Scenario) -> Result<()> {
    platform::install_interrupt_handler()?;
    Macos.verify_window_session()?;
    match scenario {
        Scenario::Run(options) => run_suite(options),
        Scenario::Danmaku(options) => danmaku::run(options),
        Scenario::ColdStart(apps) => apps.run(None, |session| {
            let (cold, tab) = startup(session)?;
            Ok(match tab {
                Some(tab) => {
                    format!("浏览器未启动 · 首页 {cold:.3} s\n浏览器已启动 · 新标签页 {tab:.3} s")
                }
                None => format!("冷启动 {cold:.3} s"),
            })
        }),
        Scenario::Home(obs) => obs
            .apps
            .run(None, |session| home(session, obs.seconds, false).map(|(_, summary)| summary)),
        Scenario::Daily(video) => video.run(Load::Daily),
        Scenario::Stress { video, dense_danmaku } => {
            video.run(if dense_danmaku { Load::Dense } else { Load::FourK })
        }
    }
}

fn run_suite(options: SuiteOptions) -> Result<()> {
    ensure!(!options.guided || io::stdin().is_terminal(), "手动播放测试需要交互式终端");
    let daily = Video::from_bvid(&options.daily)?;
    let four_k = Video::from_bvid(&options.four_k)?;
    let apps = Targets {
        targets: options.targets(),
        target_override: options.target_override,
        runs: options.runs,
    };
    let home_seconds = options.seconds.unwrap_or(HOME_SAMPLE_SECS);
    let play_seconds = options.seconds.unwrap_or(PLAY_SAMPLE_SECS);
    let mut clients = Vec::new();
    for target in resolve_targets(&Macos, &apps.targets, &apps.target_override)? {
        clients.push(Client {
            name: target.name,
            version: target.version.unwrap_or_else(|| "—".into()),
            package_id: None,
            package_mb: None,
            cold_s: Vec::new(),
            tab_s: Vec::new(),
            home: Vec::new(),
            playback_timing: Some(PlaybackTiming { warmup: PLAY_SETTLE_SECS, seconds: play_seconds }),
            danmaku_off_verified: false,
            danmaku: None,
            daily: Vec::new(),
            four_k: Vec::new(),
            scroll: None,
        });
    }
    for (name, path) in options.package {
        let c = find_client(&mut clients, name)?;
        ensure!(
            name != TargetName::Chrome && c.package_mb.is_none(),
            "安装包参数有误或重复 {name}"
        );
        c.package_mb = Some(package_mb(&path)?);
    }
    let env = Macos.snapshot();
    let mut meta = Vec::new();
    if let Some(chip) = env.chip {
        meta.push(chip);
    }
    if let Some(bytes) = env.memory_bytes {
        meta.push(format!("{} GB", bytes >> 30));
    }
    meta.push(format!("macOS {}", env.os_version.unwrap_or_default()));
    let date = Command::new("/bin/date").arg("+%F").output()?;
    ensure!(date.status.success(), "读取测试日期失败");
    let mut result = Benchmark {
        platform: Some("macos".into()),
        commit: None,
        window_size: None,
        memory_metric: Some("phys_footprint_mb".into()),
        environment: meta.join(" · "),
        date: String::from_utf8(date.stdout)?.trim().to_owned(),
        daily: options.daily,
        four_k: options.four_k,
        codec: "H.264（AVC）".into(),
        chrome_extensions: None,
        seconds: home_seconds,
        clients,
    };
    if !options.all {
        let baseline = match options.baseline {
            Some(path) => Benchmark::read(&path)?,
            None => Benchmark::published()?,
        };
        result.reuse_comparisons(baseline, options.runs as usize)?;
        macos::verify_baseline_display()?;
    }
    fs::create_dir_all(&options.out)?;
    apps.run(None, |session| {
        let c = find_client(&mut result.clients, session.target.name)?;
        let (cold, tab) = startup(session)?;
        c.cold_s.push(cold);
        c.tab_s.extend(tab);
        Ok(format!("冷启动 {cold:.3} s"))
    })?;
    apps.run(None, |session| {
        let (stats, summary) = home(session, home_seconds, !options.all)?;
        find_client(&mut result.clients, session.target.name)?.home.push(stats);
        Ok(summary)
    })?;
    for (load, video) in [(Load::Daily, daily), (Load::FourK, four_k)] {
        let play = Playback {
            video,
            load,
            guided: options.guided,
            require_avc: true,
        };
        apps.run(Some(&play), |session| {
            let stats = measure_playback(session, &play, play_seconds)?;
            let c = find_client(&mut result.clients, session.target.name)?;
            if load == Load::Daily {
                c.daily.push(stats)
            } else {
                c.four_k.push(stats)
            }
            Ok(format!("{} {stats}", load.label()))
        })?;
    }
    for name in apps.targets {
        find_client(&mut result.clients, name)?.danmaku_off_verified = true;
    }
    result.validate()?;
    let path = options.out.join("benchmark.json");
    fs::write(&path, serde_json::to_vec_pretty(&result)?)?;
    println!("{}", path.display());
    result.write(&options.out)
}

fn find_client(clients: &mut [Client], name: TargetName) -> Result<&mut Client> {
    clients.iter_mut().find(|c| c.name == name).context("未识别的测试对象")
}

impl Targets {
    pub(super) fn run(
        &self,
        playback: Option<&Playback>,
        mut measure: impl FnMut(&mut Session) -> Result<String>,
    ) -> Result<()> {
        let targets = resolve_targets(&Macos, &self.targets, &self.target_override)?;
        let chrome_profile =
            if let Some(target) = targets.iter().find(|target| target.name == TargetName::Chrome) {
                chrome::verify_login_browser(target)?;
                Some(chrome::Profile::benchmark_profile()?)
            } else {
                None
            };
        for round in 1..=self.runs {
            for target in &targets {
                check_interrupted()?;
                let mut session = Macos.session(
                    target,
                    chrome_profile
                        .as_ref()
                        .filter(|_| target.name == TargetName::Chrome)
                        .map(|profile| {
                            let url = playback
                                .map_or_else(|| chrome::HOME_PAGE.into(), |play| play.video.web_url());
                            chrome::Launch::new(profile, url)
                        }),
                );
                ensure!(session.observe()?.members.is_empty(), "请先退出正在运行的 {}", target.name);
                let result =
                    measure(&mut session).with_context(|| format!("{} 第 {round} 轮", target.name));
                if session.launcher.is_some() {
                    Macos.ensure_stopped(&mut session)?;
                }
                for line in result?.lines() {
                    println!("{} · {round}/{}    {line}", target.name, self.runs);
                }
            }
        }
        Ok(())
    }
}

impl VideoArgs {
    fn run(self, load: Load) -> Result<()> {
        let Self { apps, seconds, .. } = self;
        validate_options(&apps.targets)?;
        let guided = self.guided || load == Load::Dense;
        ensure!(!guided || io::stdin().is_terminal(), "手动播放测试需要交互式终端");
        let play = Playback {
            video: Video::from_bvid(&self.bvid)?,
            load,
            guided,
            require_avc: false,
        };

        apps.run(Some(&play), |session| {
            let stats = measure_playback(session, &play, seconds)?;
            Ok(format!("{}    {stats}", load.label()))
        })
    }
}

fn startup(session: &mut Session) -> Result<(f64, Option<f64>)> {
    let started = Macos.launch(session)?;
    wait_for_window(session, started)?;
    if let Some(browser) = session.devtools.as_mut() {
        let (cold, tab) = browser.home_timings(started)?;
        Ok((cold, Some(tab)))
    } else {
        Ok((started.elapsed().as_secs_f64(), None))
    }
}

fn home(session: &mut Session, seconds: u64, verify_baseline: bool) -> Result<(Usage, String)> {
    let started = Macos.launch(session)?;
    let root = ready(session, started)?;
    let (environment, _cursor) =
        macos::prepare_home(session.observe().map(|tree| tree.members), verify_baseline)?;
    settle(HOME_SETTLE_SECS, seconds)?;
    let stats = sample(session, root, seconds, |_| Ok(()))?;
    Ok((stats, format!("首页 {stats} · {environment}")))
}

fn measure_playback(session: &mut Session, play: &Playback, seconds: u64) -> Result<Usage> {
    eprintln!("{} · {} · {}", session.target.name, play.video.bvid(), play.load.label());
    let started = match session.target.name {
        TargetName::Giligili => Macos.launch_giligili_link(session, &play.video.native_url())?,
        TargetName::Bilibili => Macos.launch_bilibili_player(session)?,
        _ => Macos.launch(session)?,
    };
    let root = ready(session, started)?;
    let player = play.prepare(session, root.pid)?;
    player.measure(session, |session| {
        settle(PLAY_SETTLE_SECS, seconds)?;
        let before = match player.progress(session) {
            Err(error) if play.require_avc && io::stdin().is_terminal() => {
                check_interrupted()?;
                eprintln!(
                    "{error:#}。请在 {} 选择 {} 和 H.264（AVC），播放后按回车重试本轮。",
                    session.target.name,
                    play.load.label()
                );
                confirm()?;
                settle(PLAY_SETTLE_SECS, seconds)?;
                player.progress(session)?
            }
            result => result?,
        };
        let stats = sample(session, root, seconds, |session| player.check(session))?;
        before.verify(player.progress(session)?)?;
        Ok(stats)
    })
}

fn ready(session: &mut Session, started: Instant) -> Result<ProcessIdentity> {
    let root = wait_for_window(session, started)?;
    if let Some((launch, browser)) = session.chrome_launch.as_ref().zip(session.devtools.as_mut()) {
        launch.verify_login(browser)?;
    }
    Ok(root)
}

fn wait_for_window(session: &mut Session, started: Instant) -> Result<ProcessIdentity> {
    wait_for_window_matching(session, started, |members| Macos.has_main_window(members))
}

pub(super) fn wait_for_window_matching(
    session: &mut Session,
    started: Instant,
    matches: impl Fn(&[ProcessIdentity]) -> Result<bool>,
) -> Result<ProcessIdentity> {
    loop {
        check_interrupted()?;
        let tree = session.observe()?;
        if let Some(root) = tree.roots.first()
            && matches(&tree.members)?
        {
            return Ok(*root);
        }
        ensure!(started.elapsed() < Duration::from_secs(TIMEOUT_SECS), "等待主窗口超时");
        wait_until(Instant::now() + Duration::from_millis(POLL_MS))?;
    }
}

pub(super) fn sample(
    session: &mut Session,
    root: ProcessIdentity,
    seconds: u64,
    check: impl FnMut(&mut Session) -> Result<()>,
) -> Result<Usage> {
    let (cpu, memory_mb, _) = sample_usage(session, root, seconds, check)?;
    Ok(Usage { memory_mb, cpu })
}
