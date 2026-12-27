mod adapters;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod benchmark;
#[cfg(target_os = "macos")]
mod local;
mod metrics;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod online;
mod perf;
mod platform;
#[cfg(target_os = "macos")]
mod viewport;

#[cfg(target_os = "macos")]
mod desktop;
#[cfg(target_os = "linux")]
mod desktop_linux;
mod install;
mod diagnostics;

#[cfg(target_os = "macos")]
use adapters::TargetName;
use anyhow::Result;
use clap::{Parser, Subcommand};
#[cfg(target_os = "macos")]
use clap::ValueEnum;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "客户端性能测试")]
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
    #[command(about = "安装包体积（MB）")]
    Install { package: PathBuf },
    #[cfg(target_os = "macos")]
    #[command(flatten)]
    Desktop(desktop::Scenario),
    #[cfg(target_os = "linux")]
    #[command(flatten)]
    Desktop(desktop_linux::Scenario),
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[command(about = "对比两份 GiliGili 基准测试 JSON 并输出跨版本性能对比表格")]
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
        #[arg(long, help = "允许测试环境或内存口径不同（例如跨平台横向参考）")]
        allow_env_diff: bool,
        #[arg(long, value_name = "FILE", help = "将 Markdown 表格写入指定文件")]
        out: Option<PathBuf>,
    },
    #[command(about = "跨平台性能测试与基线对比")]
    Perf(perf::Options),
    #[cfg(target_os = "macos")]
    #[command(about = "从四端测试 JSON 导出 Markdown 和 PNG")]
    Export {
        input: PathBuf,
        #[arg(long, default_value = "outputs/bench")]
        out: PathBuf,
    },
    #[command(about = "环境检查")]
    Diagnostics(Box<diagnostics::Cli>),
}

#[cfg(target_os = "macos")]
fn path_override(value: &str) -> Result<(TargetName, PathBuf), String> {
    let (name, path) = value.split_once('=').ok_or("expected NAME=PATH")?;
    if path.trim().is_empty() {
        return Err("override path cannot be empty".into());
    }
    Ok((TargetName::from_str(name, false)?, PathBuf::from(path)))
}

fn main() -> Result<()> {
    match Cli::parse().command {
        #[cfg(target_os = "macos")]
        Commands::WindowProbe { pid, request } => platform::macos::capture::run(pid, &request),
        #[cfg(target_os = "macos")]
        Commands::DisplayProbe => platform::macos::native::displays::run(),
        Commands::Install { package } => install::run(&package),
        #[cfg(target_os = "macos")]
        Commands::Desktop(scenario) => desktop::run(scenario),
        #[cfg(target_os = "linux")]
        Commands::Desktop(scenario) => desktop_linux::run(scenario),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        Commands::Compare { baseline, candidate, allow_env_diff, out } => {
            benchmark::compare::run(&baseline, &candidate, allow_env_diff, out.as_deref())
        }
        Commands::Perf(options) => perf::run(options),
        #[cfg(target_os = "macos")]
        Commands::Export { input, out } => benchmark::export(&input, &out),
        Commands::Diagnostics(cli) => diagnostics::execute(*cli),
    }
}

#[cfg(test)]
mod perf_cli_tests {
    use super::*;

    #[test]
    fn perf_subcommands_and_flags_parse_on_all_platforms() {
        for args in [
            vec!["perf"],
            vec!["perf", "ios", "--variant", "debug", "--only", "startup,idle"],
            vec!["perf", "tvos", "--runs", "1", "--only", "package", "--out", "-"],
            vec!["perf", "android", "journey", "--ace3", "--history-first-ms", "12000"],
            vec!["perf", "android", "trace", "capture", "--serial", "emulator-5588"],
            vec![
                "perf",
                "android",
                "trace",
                "analyze",
                "--input",
                "trace.pftrace",
                "--window",
                "0.2",
            ],
            vec!["perf", "remote", "--targets", "tvos-sim,ios-sim", "--dry-run"],
            vec!["perf", "--suite", "core"],
            vec!["perf", "--suite", "extended"],
            vec!["perf", "--suite", "all"],
            vec!["perf", "--only", "startup", "--runs", "1", "--display", "weston"],
            vec!["perf", "--only", "startup,idle", "--runs", "1", "--display", "weston"],
            vec!["perf", "--only", "switch,hidden,detail-ui,idle-anim"],
            vec!["perf", "--only", "startup,switch,hidden"],
            vec![
                "perf",
                "--only",
                "package,startup,1080p",
                "--package",
                "GiliGili.AppImage",
            ],
            vec!["perf", "--only", "package", "--package", "GiliGili.AppImage"],
            vec!["perf", "--profile", "linux-x86_64-wayland", "--display", "native"],
            vec!["perf", "baseline"],
            vec!["perf", "baseline", "--profile", "linux-x86_64-weston"],
            vec!["perf", "import", "report.json", "--profile", "android-device-exo"],
            vec![
                "perf",
                "import",
                "report.json",
                "--profile",
                "android-device-exo",
                "--update-baseline",
            ],
            vec!["perf", "compare", "--profile", "tvos-sim"],
            vec!["perf", "compare", "--profile", "tvos-sim", "candidate.json"],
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
            vec!["perf", "compare"],
            vec!["perf", "--only", "startup", "baseline"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_cli_tests {
    use super::*;

    #[test]
    fn linux_desktop_and_compare_commands_parse() {
        for args in [
            vec!["run"],
            vec![
                "run",
                "--binary",
                "/usr/bin/giligili",
                "--version-label",
                "v0.1.24",
                "--runs",
                "3",
                "--display",
                "weston",
                "--allow-unverified-stream",
                "--package",
                "GiliGili.AppImage",
                "--out",
                "outputs/bench/v0.1.24",
            ],
            vec![
                "cold-start",
                "--binary",
                "/usr/bin/giligili",
                "--display",
                "native",
                "--runs",
                "3",
            ],
            vec!["home", "--seconds", "30"],
            vec!["online-1080p", "--bvid", "BV1GJ411x7h7"],
            vec!["stress", "--bvid", "BV1R1e4zKEh1", "--display", "weston"],
            vec!["compare", "a.json", "b.json"],
            vec!["compare", "a.json", "b.json", "--allow-env-diff", "--out", "diff.md"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_ok(),
                "{args:?}"
            );
        }
        for args in [
            vec!["run", "--runs", "0"],
            vec!["home", "--seconds", "0"],
            vec!["online-1080p"],
            vec!["stress"],
            vec!["compare", "only-one.json"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_only_exposes_environment_checks() {
        use clap::CommandFactory;
        let command = Cli::command();
        let names: Vec<_> = command
            .find_subcommand("diagnostics")
            .into_iter()
            .flat_map(|diagnostics| diagnostics.get_subcommands())
            .map(|cmd| cmd.get_name())
            .collect();
        assert_eq!(names, ["doctor", "displays"]);
    }

    #[test]
    fn scenarios_expose_only_their_own_controls() {
        for args in [
            vec!["run"],
            vec!["run", "--runs", "3", "--package", "giligili=GiliGili.dmg", "--guided"],
            vec!["export", "benchmark.json", "--out", "outputs/bench"],
            vec!["install", "release.dmg"],
            vec!["cold-start", "--targets", "giligili,chrome"],
            vec!["home", "--seconds", "30"],
            vec!["online-1080p", "--bvid", "BV1GJ411x7h7"],
            vec!["stress", "--bvid", "BV1GJ411x7h7", "--dense-danmaku"],
            vec!["diagnostics", "doctor"],
            vec!["diagnostics", "displays"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_ok(),
                "{args:?}"
            );
        }
        for args in [
            vec!["run", "--runs", "0"],
            vec!["run", "--package", "unknown=a.dmg"],
            vec!["cold-start", "--warmup-runs", "1"],
            vec!["home", "--seconds", "0"],
            vec!["online-1080p"],
            vec!["online-1080p", "--bvid", "BV1GJ411x7h7", "--dense-danmaku"],
            vec!["stress", "--bvid", "BV1GJ411x7h7", "--xctrace", "metal"],
            vec!["diagnostics", "report", "result.json"],
            vec!["diagnostics", "compare", "baseline.json", "current.json"],
            vec!["recovery"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("bench").chain(args.iter().copied())).is_err(),
                "{args:?}"
            );
        }
    }
}
