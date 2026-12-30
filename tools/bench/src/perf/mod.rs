mod android;
mod apple;
pub mod desktop;
mod mobile;
mod remote;

use crate::{
    platform::{Environment, install_interrupt_handler},
    report::perf::{PerfStore, Scene, Suite, run_baseline, run_import},
};
use anyhow::Result;
use clap::{Args, Subcommand, ValueEnum};
use std::path::PathBuf;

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
    #[command(about = "Android 核心离线回归采样（package/startup/idle/1080p/4k/opening）")]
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
}

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum DisplayMode {
    #[default]
    Auto,
    Native,
    Weston,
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
        };
    }
    desktop::run_local(&store, options)
}
