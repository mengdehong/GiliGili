mod adapters;
mod danmaku_mask;
mod fixtures;
mod local;
mod metrics;
mod online;
mod platform;
mod report;
mod scenarios;
mod viewport;

use adapters::{ChromeStartupMode, TargetName};
use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use scenarios::Scenario;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Desktop app end-to-end performance benchmarks")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Check macOS instrumentation and installed targets")]
    Doctor,
    #[command(about = "List active macOS displays and their zero-based indices")]
    Displays,
    #[command(subcommand)]
    Fixtures(FixtureCommands),
    #[command(about = "Measure targets in round-robin order")]
    Run(Box<RunArgs>),
    #[command(about = "Compare two saved results for the same scenario")]
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
        #[arg(long, value_enum, default_value = "table")]
        format: report::Format,
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    #[command(about = "Render one saved result or a multi-scenario suite")]
    Report {
        #[arg(
            value_name = "RESULT",
            required_unless_present = "suite",
            conflicts_with = "suite"
        )]
        result: Option<PathBuf>,
        #[arg(long, value_name = "RESULT", num_args = 2..)]
        suite: Vec<PathBuf>,
        #[arg(long, requires = "suite", conflicts_with = "result", value_parser = nonempty_title)]
        title: Option<String>,
        #[arg(long, value_enum)]
        format: Option<report::Format>,
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum FixtureCommands {
    Prepare {
        #[arg(long)]
        source: PathBuf,
        #[arg(long, value_enum, value_delimiter = ',')]
        codecs: Vec<fixtures::Codec>,
        #[arg(long, default_value_t = 0.0, value_parser = fixtures::start_seconds)]
        start_secs: f64,
        #[arg(long)]
        hdr10: bool,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=3600))]
        duration: u32,
        #[arg(long, default_value = "outputs/bench/fixtures")]
        out: PathBuf,
    },
}

#[derive(clap::Args)]
struct RunArgs {
    #[arg(long, value_enum)]
    scenario: Scenario,
    #[arg(long)]
    media: Option<PathBuf>,
    #[arg(long, conflicts_with = "bvid")]
    url: Option<String>,
    #[arg(long)]
    bvid: Option<String>,
    #[arg(
        long,
        value_name = "DIR",
        conflicts_with_all = ["chrome_reuse_login", "chrome_cookies"],
        help = "Reuse a dedicated, closed Chrome test user-data directory"
    )]
    chrome_profile: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "chrome_cookies",
        help = "Reuse the persistent benchmark Chrome test profile"
    )]
    chrome_reuse_login: bool,
    #[arg(
        long,
        value_name = "FILE",
        help = "Import Bilibili cookies from a supplied local cookie file"
    )]
    chrome_cookies: Option<PathBuf>,
    #[arg(long, value_name = "NAME")]
    chrome_profile_name: Option<String>,
    #[arg(long, value_name = "URL", help = "Override the Chrome startup website")]
    chrome_url: Option<String>,
    #[arg(long, value_enum, default_value = "isolated")]
    chrome_startup_mode: ChromeStartupMode,
    #[arg(long, value_name = "ENTRY_DIR")]
    piliplus_offline_cache: Option<PathBuf>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=600))]
    play_secs: Option<u64>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(0..=86_399))]
    start_secs: Option<u64>,
    #[arg(long, value_name = "DIR")]
    danmaku_cache: Option<PathBuf>,
    #[arg(long, value_enum)]
    danmaku_mode: Option<danmaku_mask::Mode>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(0..=120))]
    play_warmup_secs: Option<u64>,
    #[arg(
        long,
        value_name = "WxH",
        help = "Window size in logical points (default: 1280x800)"
    )]
    window_size: Option<local::WindowSize>,
    #[arg(long, value_enum, default_value = "windowed")]
    viewport: viewport::Mode,
    #[arg(
        long,
        value_name = "MAIN|LARGEST|INDEX",
        help = "Select a zero-based display index, the main display, or the largest physical display"
    )]
    display: Option<viewport::Selection>,
    #[arg(long, help = "Allow a smaller backing size in native-4k mode")]
    allow_display_clamp: bool,
    #[arg(long, value_enum, conflicts_with = "guided")]
    open_method: Option<local::OpenPreference>,
    #[arg(long, value_enum, default_value = "auto")]
    power_backend: local::PowerBackend,
    #[arg(long, value_enum, default_value = "none")]
    xctrace: local::TraceMode,
    #[arg(long)]
    greybox: bool,
    #[arg(long)]
    guided: bool,
    #[arg(long, required = true, value_enum, value_delimiter = ',')]
    targets: Vec<TargetName>,
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=1000))]
    runs: u32,
    #[arg(long, value_parser = clap::value_parser!(u32).range(0..=1000))]
    warmup_runs: Option<u32>,
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..=3600))]
    settle_secs: u64,
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u64).range(0..=3600))]
    cooldown_secs: u64,
    #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u64).range(1..=1000))]
    sample_ms: u64,
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    #[arg(long, value_name = "NAME=PATH", value_parser = path_override)]
    target_override: Vec<(TargetName, PathBuf)>,
    #[arg(long, value_name = "NAME=BUNDLE_ID", value_parser = bundle_override)]
    target_bundle_id: Vec<(TargetName, String)>,
}

impl RunArgs {
    fn startup_warmups(&self) -> Result<u32> {
        if self.scenario == Scenario::ColdStart {
            return Ok(self.warmup_runs.unwrap_or(1));
        }
        anyhow::ensure!(self.warmup_runs.is_none(), "--warmup-runs requires cold-start");
        Ok(u32::from(self.scenario == Scenario::WarmStart))
    }

    fn playback_seconds(&self) -> u64 {
        self.play_secs.unwrap_or(if self.scenario == Scenario::DanmakuMask {
            danmaku_mask::DEFAULT_PLAY
        } else {
            15
        })
    }
}

fn override_pair(value: &str) -> Result<(TargetName, &str), String> {
    let (name, value) = value.split_once('=').ok_or("expected NAME=VALUE")?;
    if value.trim().is_empty() {
        return Err("override value cannot be empty".into());
    }
    Ok((TargetName::from_str(name, false)?, value))
}

fn path_override(value: &str) -> Result<(TargetName, PathBuf), String> {
    let (name, path) = override_pair(value)?;
    Ok((name, PathBuf::from(path)))
}

fn bundle_override(value: &str) -> Result<(TargetName, String), String> {
    let (name, id) = override_pair(value)?;
    if id.split('.').count() < 2
        || id
            .split('.')
            .any(|part| part.is_empty() || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    {
        return Err("expected a reverse DNS Bundle ID".into());
    }
    Ok((name, id.into()))
}

fn nonempty_title(title: &str) -> Result<String, &'static str> {
    let title = title.trim();
    if title.is_empty() {
        Err("title cannot be empty")
    } else {
        Ok(title.into())
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::Doctor => doctor(),
        Commands::Displays => displays(),
        Commands::Fixtures(FixtureCommands::Prepare {
            source,
            codecs,
            duration,
            start_secs,
            hdr10,
            out,
        }) => {
            let manifest = fixtures::prepare(&source, &codecs, duration, start_secs, hdr10, &out)?;
            println!("Manifest: {}", manifest.display());
            Ok(())
        }
        Commands::Run(args) => run(*args),
        Commands::Compare { baseline, candidate, format, out } => {
            let text = report::render_comparison(
                report::Input {
                    result: &report::read(&baseline)?,
                    path: &baseline,
                    output: out.as_deref(),
                },
                report::Input {
                    result: &report::read(&candidate)?,
                    path: &candidate,
                    output: out.as_deref(),
                },
                format,
            )?;
            report::write(&text, out.as_deref(), &[&baseline, &candidate])
        }
        Commands::Report { result, suite, title, format, out } => {
            if let Some(path) = result {
                let text = report::render(
                    report::Input {
                        result: &report::read(&path)?,
                        path: &path,
                        output: out.as_deref(),
                    },
                    format.unwrap_or(report::Format::Table),
                );
                return report::write(&text, out.as_deref(), &[&path]);
            }
            let format = format.unwrap_or(report::Format::Markdown);
            anyhow::ensure!(format != report::Format::Table, "--suite supports markdown or html");
            let results = suite
                .iter()
                .map(|path| report::read(path))
                .collect::<Result<Vec<_>>>()?;
            let inputs = suite
                .iter()
                .zip(&results)
                .map(|(path, result)| report::Input { result, path, output: out.as_deref() })
                .collect::<Vec<_>>();
            let text = report::render_suite(&inputs, title.as_deref(), format)?;
            let sources = suite.iter().map(PathBuf::as_path).collect::<Vec<_>>();
            report::write(&text, out.as_deref(), &sources)
        }
    }
}

#[cfg(target_os = "macos")]
fn doctor() -> Result<()> {
    platform::macos::doctor(&platform::macos::Macos);
    Ok(())
}

#[cfg(target_os = "macos")]
fn displays() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&platform::macos::active_displays()?)?);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn displays() -> Result<()> {
    anyhow::bail!("bench displays requires macOS")
}

#[cfg(target_os = "macos")]
fn run(args: RunArgs) -> Result<()> {
    use platform::{EnvironmentProbe, macos::Macos};
    let platform = Macos;
    use adapters::chrome;
    let warmup_runs = args.startup_warmups()?;
    let is_local = args.scenario == Scenario::Local4kPlay;
    let is_danmaku = args.scenario == Scenario::DanmakuMask;
    let is_online = args.scenario == Scenario::OnlinePlay || is_danmaku;
    let play_secs = args.playback_seconds();
    anyhow::ensure!(
        is_danmaku
            || (args.start_secs.is_none()
                && args.danmaku_cache.is_none()
                && args.danmaku_mode.is_none()),
        "--start-secs, --danmaku-cache and --danmaku-mode require danmaku-mask"
    );
    anyhow::ensure!(
        !is_danmaku
            || (args.open_method.is_none()
                && args.play_warmup_secs.is_none()
                && args.xctrace != local::TraceMode::Power),
        "danmaku-mask supports --xctrace none, metal or hitches"
    );
    let is_startup = !is_local && !is_online;
    let explicit_viewport = args.viewport != viewport::Mode::Windowed || args.display.is_some();
    anyhow::ensure!(
        !is_startup || !explicit_viewport,
        "--viewport and --display are for playback scenarios"
    );
    anyhow::ensure!(
        !args.allow_display_clamp || args.viewport == viewport::Mode::Native4k,
        "--allow-display-clamp requires --viewport native-4k"
    );
    anyhow::ensure!(
        args.viewport != viewport::Mode::Native4k || args.window_size.is_none(),
        "--window-size cannot be used with --viewport native-4k"
    );
    let viewport = explicit_viewport
        .then(|| {
            viewport::Plan::resolve(
                args.viewport,
                args.display.unwrap_or_default(),
                &platform::macos::active_displays()?,
                args.window_size.unwrap_or(local::WindowSize::DEFAULT),
                args.allow_display_clamp,
            )
        })
        .transpose()?;

    anyhow::ensure!(
        !is_local
            || !args.targets.contains(&TargetName::Piliplus)
            || args.piliplus_offline_cache.is_some(),
        "PiliPlus does not open standalone local MP4 files; pass --piliplus-offline-cache"
    );
    let has_chrome = args.targets.contains(&TargetName::Chrome);
    let test_profile_requested = args.chrome_reuse_login || args.chrome_profile.is_some();
    let source_requested = test_profile_requested || args.chrome_cookies.is_some();
    args.chrome_startup_mode.validate(
        args.scenario == Scenario::ColdStart,
        has_chrome,
        source_requested || args.chrome_profile_name.is_some() || args.chrome_url.is_some(),
    )?;
    anyhow::ensure!(
        args.piliplus_offline_cache.is_none()
            || (is_local && args.targets.contains(&TargetName::Piliplus)),
        "--piliplus-offline-cache requires local-4k-play with PiliPlus"
    );
    anyhow::ensure!(
        is_online || (args.url.is_none() && args.bvid.is_none()),
        "--url and --bvid require online-play or danmaku-mask"
    );
    anyhow::ensure!(
        args.chrome_profile_name.is_none() || test_profile_requested,
        "--chrome-profile-name requires a Chrome profile source"
    );
    anyhow::ensure!(
        (!source_requested || !is_local)
            && ((!source_requested && args.chrome_url.is_none()) || has_chrome),
        "Chrome profile and website options require Chrome in a startup or online scenario"
    );
    anyhow::ensure!(
        is_startup || args.chrome_url.is_none(),
        "--chrome-url is only used by cold-start and warm-start"
    );
    let source = chrome::Source::resolve(
        args.chrome_reuse_login,
        args.chrome_profile.as_deref(),
        args.chrome_profile_name.as_deref(),
        args.chrome_cookies.as_deref(),
    )?;
    let real_chrome = args.chrome_startup_mode != ChromeStartupMode::Isolated;
    let login_source = if real_chrome {
        adapters::ChromeLoginSource::RealProfile
    } else {
        source
            .as_ref()
            .map_or(adapters::ChromeLoginSource::Guest, chrome::Source::kind)
    };
    let chrome_url = chrome::startup_url(args.chrome_url.as_deref(), source.is_some())?;
    let online = if is_online {
        online::validate_options(&args.targets, args.chrome_profile.as_deref())?;
        let bvid = args
            .bvid
            .as_deref()
            .or_else(|| (is_danmaku && args.url.is_none()).then_some(danmaku_mask::DEFAULT_BVID));
        let video = online::Video::from_args(args.url.as_deref(), bvid)?;
        let danmaku_mask = is_danmaku
            .then(|| {
                danmaku_mask::Config::new(
                    video.bvid(),
                    args.start_secs,
                    play_secs,
                    args.danmaku_cache.as_deref(),
                    args.xctrace,
                    args.greybox,
                    args.danmaku_mode.unwrap_or_default(),
                )
            })
            .transpose()?;
        Some(online::Config {
            video,
            danmaku_mask,
            play_secs,
            guided: args.guided,
            chrome_login_source: login_source,
            window_size: args.window_size.unwrap_or(local::WindowSize::DEFAULT),
            power_backend: args.power_backend,
        })
    } else {
        None
    };
    let targets = adapters::presets::resolve_targets(
        &platform,
        &args.targets,
        &args.target_override,
        &args.target_bundle_id,
    )?;
    if (source.is_some() || real_chrome)
        && let Some(target) = targets.iter().find(|target| target.name == TargetName::Chrome)
    {
        chrome::verify_login_browser(target)?;
    }
    let parameters = scenarios::Parameters {
        runs: args.runs,
        warmup_runs,
        settle_secs: args.settle_secs,
        cooldown_secs: args.cooldown_secs,
        sample_ms: args.sample_ms,
        window_poll_ms: 10,
        startup_timeout_secs: 45,
        min_window_width_pt: platform::macos::MIN_WINDOW_WIDTH,
        min_window_height_pt: platform::macos::MIN_WINDOW_HEIGHT,
    };
    let config = if is_local {
        let media = fixtures::Media::open(
            args.media
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("local-4k-play requires --media"))?,
        )?;
        let piliplus_offline = args
            .piliplus_offline_cache
            .as_deref()
            .map(|entry| adapters::piliplus::offline_cache(entry, &media.path))
            .transpose()?;
        Some(local::Config {
            media,
            piliplus_offline,
            play_secs,
            play_warmup_secs: args.play_warmup_secs.unwrap_or(2),
            window_size: Some(args.window_size.unwrap_or(local::WindowSize::DEFAULT)),
            open_method: args.open_method.unwrap_or_default(),
            baseline_secs: platform::macos::power::BASELINE_SECS,
            power_backend: args.power_backend,
            xctrace: args.xctrace,
            guided: args.guided,
            greybox: args.greybox,
        })
    } else {
        anyhow::ensure!(
            args.media.is_none()
                && (is_danmaku || !args.greybox)
                && args.play_warmup_secs.is_none()
                && args.open_method.is_none()
                && (is_online
                    || (!args.guided
                        && play_secs == 15
                        && args.power_backend == local::PowerBackend::Auto))
                && (is_danmaku || args.xctrace == local::TraceMode::None),
            "local-only playback options require --scenario local-4k-play; sampling duration, guided and power also support online-play"
        );
        None
    };
    let destination = report::PreparedOutput::prepare(args.out, args.scenario)?;
    let mut metadata = destination.metadata(args.scenario, parameters, platform.snapshot(), targets);
    metadata.viewport = viewport;
    metadata.playback = config;
    metadata.online = online;
    if is_startup {
        metadata.startup_window_size = args.window_size;
        if real_chrome {
            metadata.cache_semantics = match args.chrome_startup_mode {
                ChromeStartupMode::RealProfileCold => "Process-cold with live Chrome profile; OS pages, web caches, extensions and preferences are preserved.",
                ChromeStartupMode::ResidentTabOpen => "Chrome stays resident on an empty tab during baseline and opens a new Bilibili tab; native targets, if requested, are process-cold.",
                ChromeStartupMode::Isolated => unreachable!(),
            }.into();
        }
        if has_chrome {
            metadata.chrome_startup = Some(report::ChromeStartup {
                official_home: chrome_url.as_str() == chrome::HOME_PAGE,
                mode: args.chrome_startup_mode,
                login_requested: source.is_some() || real_chrome,
                login_source,
            });
        }
    }
    platform::macos::install_interrupt_handler()?;
    let measurements = if metadata.playback.is_some() {
        local::run(&metadata, destination.directory())?
    } else if metadata.online.is_some() {
        online::run(&metadata, destination.directory(), source.as_ref())?
    } else {
        scenarios::BenchmarkRunner::new(
            &platform,
            args.scenario,
            &metadata.parameters,
            scenarios::Options {
                source: source.as_ref(),
                chrome_mode: args.chrome_startup_mode,
                url: chrome_url.as_str(),
                window_size: args.window_size,
            },
        )
        .run(&metadata.targets, destination.directory(), platform::macos::interrupted)?
    };
    let report = report::ResultFile::from_runs(metadata, measurements);
    let artifacts = destination.write(&report)?;
    println!("HTML     {}", artifacts.html.display());
    println!("Markdown {}", artifacts.markdown.display());
    println!("JSON     {}", artifacts.json.display());
    anyhow::ensure!(
        !report.measurements.runs.iter().any(|r| r
            .playback
            .as_ref()
            .is_some_and(|p| p.failure.is_some())
            || r.online.as_ref().is_some_and(|p| p.failure.is_some())),
        "one or more playback runs could not be measured; see the saved result"
    );
    anyhow::ensure!(
        !source_requested
            || report
                .measurements
                .runs
                .iter()
                .filter(|r| r.target == TargetName::Chrome)
                .all(|r| r.chrome_web.as_ref().is_some_and(|web| web.web_logged_in == Some(true))),
        "Chrome login was not verified; sign in to the dedicated profile or supply a current cookie file"
    );
    anyhow::ensure!(
        !matches!(args.xctrace, local::TraceMode::Metal | local::TraceMode::Hitches)
            || report.measurements.runs.iter().all(|run| {
                run.playback
                    .as_ref()
                    .and_then(|p| p.xctrace.as_ref())
                    .or_else(|| run.online.as_ref().and_then(|p| p.xctrace.as_ref()))
                    .is_some_and(|trace| trace.metal.is_some() || trace.hitches.is_some())
            }),
        "one or more requested traces could not be attributed; see the saved result"
    );
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn doctor() -> Result<()> {
    anyhow::bail!("bench doctor requires macOS; report is available on this platform")
}

#[cfg(not(target_os = "macos"))]
fn run(_args: RunArgs) -> Result<()> {
    anyhow::bail!("bench run requires macOS; report is available on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_start_excludes_one_warmup_by_default_and_accepts_zero() -> Result<()> {
        let parse = |scene: &str, extra: &[&str]| -> Result<u32> {
            let args = ["bench", "run", "--scenario", scene, "--targets", "giligili"];
            let Commands::Run(run) =
                Cli::try_parse_from(args.into_iter().chain(extra.iter().copied()))?.command
            else {
                anyhow::bail!("expected run")
            };
            run.startup_warmups()
        };
        assert_eq!(parse("cold-start", &[])?, 1);
        assert_eq!(parse("cold-start", &["--warmup-runs", "0"])?, 0);
        assert_eq!(parse("cold-start", &["--warmup-runs", "3"])?, 3);
        assert_eq!(parse("warm-start", &[])?, 1);
        assert!(parse("warm-start", &["--warmup-runs", "2"]).is_err());
        Ok(())
    }

    #[test]
    fn fixture_seek_accepts_fractional_offsets_only_when_finite_and_nonnegative() -> Result<()> {
        let base = [
            "bench",
            "fixtures",
            "prepare",
            "--source",
            "hdr.mp4",
            "--hdr10",
            "--start-secs",
        ];
        let parse = |value| Cli::try_parse_from(base.into_iter().chain([value]));
        assert!(matches!(
            parse("9.125")?.command,
            Commands::Fixtures(FixtureCommands::Prepare { start_secs: 9.125, hdr10: true, .. })
        ));
        for invalid in ["-1", "NaN", "inf"] {
            assert!(parse(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn parses_playback_viewport_and_display() -> Result<()> {
        let base = ["bench", "run", "--scenario", "online-play", "--targets", "giligili"];
        let parsed = |tail: &[&str]| -> Result<Box<RunArgs>> {
            let Commands::Run(args) =
                Cli::try_parse_from(base.into_iter().chain(tail.iter().copied()))?.command
            else {
                anyhow::bail!("expected run")
            };
            Ok(args)
        };
        let defaults = parsed(&[])?;
        assert_eq!(defaults.viewport, viewport::Mode::Windowed);
        assert!(defaults.display.is_none());
        let native = parsed(&["--viewport", "native-4k", "--display", "1", "--allow-display-clamp"])?;
        assert_eq!(native.viewport, viewport::Mode::Native4k);
        assert_eq!(native.display, Some(viewport::Selection::Index(1)));
        assert!(native.allow_display_clamp);
        assert!(parsed(&["--display", "invalid"]).is_err());
        Ok(())
    }

    #[test]
    fn parses_single_suite_and_comparison_output_options() -> Result<()> {
        assert!(matches!(
            Cli::try_parse_from([
                "bench",
                "report",
                "result.json",
                "--format",
                "html",
                "--out",
                "report.html"
            ])?
            .command,
            Commands::Report {
                result: Some(_),
                format: Some(report::Format::Html),
                out: Some(_),
                ..
            }
        ));
        let Commands::Report { result, suite, title, format, out } = Cli::try_parse_from([
            "bench",
            "report",
            "--suite",
            "cold.json",
            "play.json",
            "--title",
            "Suite",
            "--format",
            "markdown",
            "--out",
            "suite.md",
        ])?
        .command
        else {
            anyhow::bail!("expected suite report")
        };
        assert!(result.is_none());
        assert_eq!(suite, [PathBuf::from("cold.json"), PathBuf::from("play.json")]);
        assert_eq!(title.as_deref(), Some("Suite"));
        assert_eq!(format, Some(report::Format::Markdown));
        assert_eq!(out.as_deref(), Some(std::path::Path::new("suite.md")));
        assert!(matches!(
            Cli::try_parse_from([
                "bench",
                "compare",
                "base.json",
                "next.json",
                "--format",
                "html",
                "--out",
                "changes.html"
            ])?
            .command,
            Commands::Compare { format: report::Format::Html, out: Some(_), .. }
        ));
        for invalid in [
            vec!["report"],
            vec!["report", "--suite", "one.json"],
            vec!["report", "one.json", "--suite", "two.json", "three.json"],
            vec!["report", "one.json", "--title", "Single"],
            vec!["report", "--suite", "one.json", "two.json", "--title", " "],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(invalid.iter().copied())).is_err(),
                "{invalid:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn parses_interleaved_targets_and_custom_bundle_override() -> Result<()> {
        let cli = Cli::try_parse_from([
            "bench",
            "run",
            "--scenario",
            "cold-start",
            "--targets",
            "giligili,custom",
            "--target-override",
            "custom=/Applications/A=B.app",
            "--target-bundle-id",
            "custom=io.example.test",
        ])?;
        let Commands::Run(args) = cli.command else {
            anyhow::bail!("expected run")
        };
        assert_eq!(args.targets, [TargetName::Giligili, TargetName::Custom]);
        assert_eq!(args.target_override[0].1, PathBuf::from("/Applications/A=B.app"));
        assert_eq!(args.target_bundle_id[0].1, "io.example.test");
        assert_eq!(args.runs, 3);
        assert_eq!(args.sample_ms, 200);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rejects_piliplus_local_playback_before_opening_media_even_when_guided() -> Result<()> {
        let cli = Cli::try_parse_from([
            "bench",
            "run",
            "--scenario",
            "local-4k-play",
            "--targets",
            "giligili,piliplus",
            "--media",
            "/nonexistent/fixture.mp4",
            "--guided",
        ])?;
        let Commands::Run(args) = cli.command else {
            anyhow::bail!("expected run")
        };
        assert!(
            run(*args)
                .unwrap_err()
                .to_string()
                .contains("PiliPlus does not open standalone local MP4")
        );
        Ok(())
    }

    #[test]
    fn startup_accepts_login_reuse_and_rejects_concurrent_profile_sources() -> Result<()> {
        let args = [
            "bench",
            "run",
            "--scenario",
            "cold-start",
            "--targets",
            "chrome",
            "--chrome-reuse-login",
            "--chrome-profile-name",
            "Profile 2",
            "--window-size",
            "1280x800",
            "--chrome-url",
            "https://www.bilibili.com/",
        ];
        let Commands::Run(run) = Cli::try_parse_from(args)?.command else {
            anyhow::bail!("expected run")
        };
        assert!(run.chrome_reuse_login);
        assert_eq!(run.chrome_profile_name.as_deref(), Some("Profile 2"));
        assert_eq!(run.window_size, Some(local::WindowSize::DEFAULT));
        assert!(
            Cli::try_parse_from(args.into_iter().chain(["--chrome-profile", "/tmp/test-profile"]))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn cookie_file_is_an_explicit_source_not_a_profile_override() -> Result<()> {
        let args = [
            "bench",
            "run",
            "--scenario",
            "cold-start",
            "--targets",
            "chrome",
            "--chrome-cookies",
            "outputs/test-session.json",
        ];
        let Commands::Run(run) = Cli::try_parse_from(args)?.command else {
            anyhow::bail!("expected run")
        };
        assert_eq!(run.chrome_cookies, Some(PathBuf::from("outputs/test-session.json")));
        assert!(Cli::try_parse_from(args.into_iter().chain(["--chrome-reuse-login"])).is_err());
        assert!(
            Cli::try_parse_from(args.into_iter().chain(["--chrome-profile", "/tmp/bench-profile"]))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn parses_online_playback_and_rejects_duplicate_video_selectors() -> Result<()> {
        let args = [
            "bench",
            "run",
            "--scenario",
            "online-play",
            "--targets",
            "chrome,giligili,bilibili",
            "--bvid",
            "BV1GJ411x7h7",
            "--play-secs",
            "12",
            "--guided",
            "--chrome-profile",
            "/tmp/bench-seed",
        ];
        let Commands::Run(run) = Cli::try_parse_from(args)?.command else {
            anyhow::bail!("expected run")
        };
        assert_eq!(run.scenario, Scenario::OnlinePlay);
        assert_eq!(run.targets, [TargetName::Chrome, TargetName::Giligili, TargetName::Bilibili]);
        assert!(run.guided);
        assert_eq!(run.play_secs, Some(12));
        assert_eq!(run.bvid.as_deref(), Some("BV1GJ411x7h7"));
        assert_eq!(run.chrome_profile, Some(PathBuf::from("/tmp/bench-seed")));
        assert!(
            Cli::try_parse_from(
                args.into_iter()
                    .chain(["--url", "https://www.bilibili.com/video/BV1GJ411x7h7"])
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn parses_danmaku_mask_defaults_and_explicit_window() -> Result<()> {
        let base = [
            "bench",
            "run",
            "--scenario",
            "danmaku-mask",
            "--targets",
            "giligili,bilibili,chrome",
        ];
        let Commands::Run(default) = Cli::try_parse_from(base)?.command else {
            anyhow::bail!("expected run")
        };
        assert_eq!(default.scenario, Scenario::DanmakuMask);
        assert_eq!(default.playback_seconds(), 12);
        assert!(default.start_secs.is_none());
        let Commands::Run(run) = Cli::try_parse_from(base.into_iter().chain([
            "--start-secs",
            "133",
            "--play-secs",
            "11",
            "--window-size",
            "1280x800",
            "--viewport",
            "fullscreen",
            "--display",
            "largest",
            "--danmaku-cache",
            "/tmp/cache",
            "--danmaku-mode",
            "off",
            "--xctrace",
            "metal",
            "--chrome-cookies",
            "/tmp/cookies",
            "--guided",
            "--greybox",
        ]))?
        .command
        else {
            anyhow::bail!("expected run")
        };
        assert_eq!(run.playback_seconds(), 11);
        assert_eq!(run.start_secs, Some(133));
        assert_eq!(run.window_size, Some(local::WindowSize::DEFAULT));
        assert_eq!(run.viewport, viewport::Mode::Fullscreen);
        assert_eq!(run.display, Some(viewport::Selection::Largest));
        assert_eq!(run.xctrace, local::TraceMode::Metal);
        assert_eq!(run.danmaku_mode, Some(danmaku_mask::Mode::Off));
        assert!(run.guided && run.greybox);
        assert!(Cli::try_parse_from(base.into_iter().chain(["--start-secs", "-1"])).is_err());
        Ok(())
    }

    #[test]
    fn rejects_zero_sampling_interval() {
        assert!(
            Cli::try_parse_from([
                "bench",
                "run",
                "--scenario",
                "cold-start",
                "--targets",
                "giligili",
                "--sample-ms",
                "0"
            ])
            .is_err()
        );
    }

    #[test]
    fn validates_local_playback_controls() -> Result<()> {
        let cli = Cli::try_parse_from([
            "bench",
            "run",
            "--scenario",
            "local-4k-play",
            "--targets",
            "giligili",
            "--window-size",
            "1280x800",
            "--play-warmup-secs",
            "0",
            "--open-method",
            "ax",
            "--xctrace",
            "metal",
        ])?;
        let Commands::Run(args) = cli.command else {
            anyhow::bail!("expected run")
        };
        assert_eq!(args.window_size, Some(local::WindowSize::DEFAULT));
        assert_eq!(args.play_warmup_secs, Some(0));
        assert_eq!(args.open_method, Some(local::OpenPreference::Ax));
        assert_eq!(args.xctrace, local::TraceMode::Metal);
        for invalid in ["1280X800", "0x800", "1280x", "1280x65536"] {
            assert!(invalid.parse::<local::WindowSize>().is_err());
        }
        Ok(())
    }
}
