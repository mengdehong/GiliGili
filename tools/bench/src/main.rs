mod android;
mod core;
mod perf;
mod platform;
mod report;
mod showcase;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "GiliGili 性能测试工具")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[cfg(target_os = "macos")]
    #[command(hide = true)]
    DisplayProbe,
    #[cfg(target_os = "macos")]
    #[command(hide = true)]
    WindowProbe { pid: i32, request: String },
    #[command(about = "在线真实片源基准测试（macOS 四端 / Linux 单端 / Android 官方对比）")]
    Showcase(showcase::Options),
    #[command(about = "离线可控回归套件与多配置档基线")]
    Perf(perf::Options),
    #[command(about = "Android 专项基准与诊断（首页滚动、页面流转、历史回放、Trace、私有采样）")]
    Android(android::Options),
    #[command(
        about = "统一对比性能报告（自动识别 benchmark / perf / home-scroll / flow，或按 --profile 对比基线）"
    )]
    Compare(report::CompareArgs),
    #[command(about = "从桌面四端或 Android 对比 JSON 导出 Markdown 和 PNG 图表")]
    Export {
        input: PathBuf,
        #[arg(long, default_value = "outputs/bench")]
        out: PathBuf,
    },
    #[command(about = "安装包体积（MB）")]
    Install { package: PathBuf },
    #[command(about = "环境与显示器检查")]
    Diagnostics {
        #[command(subcommand)]
        action: DiagnosticsAction,
    },
}

#[derive(Subcommand)]
enum DiagnosticsAction {
    #[command(about = "Check macOS instrumentation and installed targets")]
    Doctor,
    #[command(about = "List active macOS displays and their zero-based indices")]
    Displays,
}

fn run_diagnostics(action: DiagnosticsAction) -> Result<()> {
    #[cfg(target_os = "macos")]
    match action {
        DiagnosticsAction::Doctor => {
            platform::macos::doctor(&platform::macos::Macos);
            Ok(())
        }
        DiagnosticsAction::Displays => {
            println!("{}", serde_json::to_string_pretty(&platform::macos::active_displays()?)?);
            Ok(())
        }
    }
    #[cfg(not(target_os = "macos"))]
    match action {
        DiagnosticsAction::Doctor => anyhow::bail!("bench diagnostics doctor requires macOS"),
        DiagnosticsAction::Displays => anyhow::bail!("bench diagnostics displays requires macOS"),
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        #[cfg(target_os = "macos")]
        Commands::WindowProbe { pid, request } => platform::macos::capture::run(pid, &request),
        #[cfg(target_os = "macos")]
        Commands::DisplayProbe => platform::macos::native::displays::run(),
        Commands::Showcase(options) => showcase::run(options),
        Commands::Perf(options) => perf::run(options),
        Commands::Android(options) => android::run(options),
        Commands::Compare(args) => report::compare(args),
        Commands::Export { input, out } => report::showcase::export(&input, &out),
        Commands::Install { package } => {
            let size = core::package_mb(&package)?;
            println!("安装包 {size:.2} MB");
            Ok(())
        }
        Commands::Diagnostics { action } => run_diagnostics(action),
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn perf_android_and_compare_commands_parse_on_all_platforms() {
        for args in [
            vec!["perf", "--only", "startup,idle", "--runs", "1", "--display", "weston"],
            vec!["perf", "ios", "--variant", "debug", "--only", "startup,idle"],
            vec![
                "perf",
                "android",
                "--ace3",
                "--engine",
                "mpv",
                "--only",
                "startup",
                "--runs",
                "2",
                "--profile",
                "android-ace3-mpv",
                "--max-thermal",
                "1",
            ],
            vec!["perf", "remote", "--targets", "tvos-sim,ios-sim", "--dry-run"],
            vec![
                "perf",
                "import",
                "report.json",
                "--profile",
                "android-device-exo",
                "--update-baseline",
            ],
            vec!["android", "monitor", "--ace3", "--duration", "86400"],
            vec![
                "android",
                "startup",
                "--serial",
                "emulator-5588",
                "--kind",
                "warm",
                "--warm-mode",
                "resume",
            ],
            vec![
                "android",
                "trace",
                "analyze",
                "--input",
                "trace.pftrace",
                "--window",
                "0.2",
            ],
            vec!["compare", "--profile", "tvos-sim", "candidate.json"],
            vec![
                "showcase",
                "android",
                "run",
                "--ace3",
                "--runs",
                "3",
                "--codec",
                "avc",
                "--package",
                "giligili=app.apk",
                "--package",
                "bilibili=bili.apk",
            ],
            vec!["diagnostics", "doctor"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_ok(),
                "{args:?}"
            );
        }
        for args in [
            vec!["perf", "--runs", "0"],
            vec!["perf", "--display", "invalid"],
            vec!["perf", "--suite", "unknown"],
            vec!["perf", "--suite", "extended", "--only", "switch"],
            vec!["perf", "--suite", "core", "--only", "startup"],
            vec!["perf", "--suite", "extended", "baseline"],
            vec!["perf", "import", "report.json"],
            vec!["perf", "--only", "startup", "baseline"],
            vec!["perf", "android", "--ace3", "--only", "unknown"],
            vec!["perf", "android", "--ace3", "--profile", "../escape"],
            vec!["perf", "android", "--ace3", "--max-thermal", "7"],
            vec!["android", "sample", "--ace3", "--profile", "android-ace3-mpv"],
            vec!["android", "sample", "--ace3", "--duration", "NaN"],
            vec!["android", "sample", "--ace3", "--interval", "0"],
            vec!["showcase", "android", "run", "--ace3", "--runs", "0"],
            vec!["showcase", "android", "run", "--ace3", "--package", "chrome=c.apk"],
            vec!["showcase", "android", "online-1080p", "--ace3"],
            vec!["compare", "--profile", "tvos-sim", "a.json", "b.json"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_showcase_commands_parse() {
        for args in [
            vec![
                "showcase",
                "run",
                "--binary",
                "/usr/bin/giligili",
                "--runs",
                "3",
                "--display",
                "weston",
                "--package",
                "GiliGili.AppImage",
            ],
            vec!["showcase", "stress", "--bvid", "BV1R1e4zKEh1", "--display", "weston"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_ok(),
                "{args:?}"
            );
        }
        for args in [
            vec!["showcase", "run", "--runs", "0"],
            vec!["showcase", "home", "--seconds", "0"],
            vec!["showcase", "online-1080p"],
            vec!["showcase", "stress"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_showcase_and_diagnostics_commands_parse() -> Result<()> {
        use clap::CommandFactory;
        let command = Cli::command();
        let names: Vec<_> = command
            .find_subcommand("diagnostics")
            .into_iter()
            .flat_map(|diagnostics| diagnostics.get_subcommands())
            .map(|cmd| cmd.get_name())
            .collect();
        assert_eq!(names, ["doctor", "displays"]);

        for (args, expected) in [
            (vec!["bench", "showcase", "run"], vec![crate::core::TargetName::Giligili]),
            (
                vec!["bench", "showcase", "run", "--all"],
                crate::report::showcase::CLIENTS.iter().map(|c| c.0).collect(),
            ),
        ] {
            let Commands::Showcase(showcase) = Cli::try_parse_from(args)?.command else {
                anyhow::bail!("expected showcase");
            };
            let crate::showcase::Command::Desktop(crate::showcase::macos::Scenario::Run(options)) =
                showcase.command
            else {
                anyhow::bail!("expected desktop run");
            };
            assert_eq!(options.targets(), expected);
        }

        for args in [
            vec![
                "showcase",
                "run",
                "--runs",
                "3",
                "--package",
                "giligili=GiliGili.dmg",
                "--guided",
            ],
            vec!["showcase", "stress", "--bvid", "BV1GJ411x7h7", "--dense-danmaku"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_ok(),
                "{args:?}"
            );
        }
        for args in [
            vec!["showcase", "run", "--runs", "0"],
            vec!["showcase", "run", "--all", "--baseline", "data.json"],
            vec!["showcase", "run", "--package", "unknown=a.dmg"],
            vec!["showcase", "cold-start", "--warmup-runs", "1"],
            vec!["showcase", "home", "--seconds", "0"],
            vec!["showcase", "online-1080p"],
            vec!["showcase", "online-1080p", "--bvid", "BV1GJ411x7h7", "--dense-danmaku"],
            vec!["showcase", "stress", "--bvid", "BV1GJ411x7h7", "--xctrace", "metal"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
        Ok(())
    }
}
