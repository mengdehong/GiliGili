use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use app_core::cli::{
    AvailableFrontends, Command as CliCommand, DefaultAction, DefaultLaunchMode, ENV_MODE, Environment,
    LaunchMode, LaunchSelection, LaunchTarget, OPEN_FILE_FLAG, TuiGraphics, TuiOptions, WebOptions,
    help_text, parse_args, resolve_mode, resolve_target, validate_local_path_syntax,
};

const DETACHED_ENV: &str = "GILIGILI_DETACHED";
const FOREGROUND_ENV: &str = "GILIGILI_FOREGROUND";
#[cfg(windows)]
const TERMINAL_ENV: &str = "GILIGILI_TERMINAL";

pub enum Outcome {
    Exit(i32),
    RunGui(Option<LaunchTarget>),
}

pub fn dispatch() -> Outcome {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let command = match parse_args(args) {
        Ok(command) => command,
        Err(error) => {
            attach_console();
            eprintln!("{error}");
            return Outcome::Exit(1);
        }
    };

    match command {
        CliCommand::Help(topic) => {
            attach_console();
            println!("{}", help_text(topic));
            Outcome::Exit(0)
        }
        CliCommand::Version => {
            attach_console();
            println!("giligili {}", env!("CARGO_PKG_VERSION"));
            Outcome::Exit(0)
        }
        CliCommand::Default(action) => {
            attach_console();
            handle_default(action)
        }
        CliCommand::OpenFile(path) => match resolve_open_file(path) {
            Ok(target) => launch_gui(Some(target), false),
            Err(error) => {
                attach_console();
                eprintln!("{error}");
                Outcome::Exit(1)
            }
        },
        CliCommand::Launch { selection, target } => handle_launch(selection, target),
    }
}

fn handle_default(action: DefaultAction) -> Outcome {
    match action {
        DefaultAction::Show => {
            let saved = match storage::cli::load_default_mode() {
                Ok(mode) => mode,
                Err(error) => {
                    eprintln!("无法读取终端默认启动配置：{error}");
                    return Outcome::Exit(1);
                }
            };
            let env_mode = env::var(ENV_MODE).ok();
            let environment = detect_environment();
            let frontends = detect_frontends();
            match saved {
                DefaultLaunchMode::Auto => {
                    match resolve_mode(
                        &LaunchSelection::Default,
                        None,
                        DefaultLaunchMode::Auto,
                        environment,
                        frontends,
                    ) {
                        Ok(resolved) => {
                            println!(
                                "auto（当前环境将启动 {} · {}）",
                                resolved.mode,
                                resolved.mode.label()
                            );
                        }
                        Err(_) => {
                            println!("auto（当前环境无法自动启动桌面端或终端版，可使用 gili web）");
                        }
                    }
                }
                DefaultLaunchMode::Fixed(mode) => {
                    println!("{}（{}）", mode, mode.label());
                }
            }
            if let Some(raw) = env_mode.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                println!("当前环境变量覆盖：{ENV_MODE}={raw}");
            }
            Outcome::Exit(0)
        }
        DefaultAction::Set(mode) => {
            if let Err(error) = storage::cli::save_default_mode(DefaultLaunchMode::Fixed(mode)) {
                eprintln!("无法保存终端默认启动配置：{error}");
                return Outcome::Exit(1);
            }
            println!("已将终端默认启动模式设为 {}（{}）", mode, mode.label());
            let frontends = detect_frontends();
            match mode {
                LaunchMode::Tui if !frontends.tui => {
                    println!("提示：当前未检测到 giligili-tui，安装后即可生效。");
                }
                LaunchMode::Web if !frontends.web => {
                    println!("提示：当前未检测到 giligili-web，安装后即可生效。");
                }
                _ => {}
            }
            Outcome::Exit(0)
        }
        DefaultAction::Reset => {
            if let Err(error) = storage::cli::save_default_mode(DefaultLaunchMode::Auto) {
                eprintln!("无法保存终端默认启动配置：{error}");
                return Outcome::Exit(1);
            }
            println!("已恢复终端默认启动模式为 auto（按当前环境自动选择）");
            Outcome::Exit(0)
        }
    }
}

fn handle_launch(selection: LaunchSelection, raw_target: Vec<OsString>) -> Outcome {
    #[cfg(windows)]
    if env::var_os(TERMINAL_ENV).is_some()
        || matches!(selection, LaunchSelection::Tui(_) | LaunchSelection::Web(_))
    {
        attach_console();
    }

    let tui_binary = find_companion_binary("giligili-tui");
    let web_binary = find_companion_binary("giligili-web");
    let frontends = AvailableFrontends {
        gui: true,
        tui: tui_binary.is_some(),
        web: web_binary.is_some(),
    };
    let environment = detect_environment();
    let env_mode = env::var(ENV_MODE).ok();
    let has_env_mode = env_mode.as_deref().is_some_and(|value| !value.trim().is_empty());

    let mode = if matches!(selection, LaunchSelection::Default)
        && !has_env_mode
        && is_non_terminal_gui_activation(&raw_target, environment)
    {
        LaunchMode::Gui
    } else {
        let saved_default = match storage::cli::load_default_mode() {
            Ok(mode) => mode,
            Err(error) => {
                attach_console();
                eprintln!("无法读取终端默认启动配置：{error}");
                return Outcome::Exit(1);
            }
        };
        match resolve_mode(&selection, env_mode.as_deref(), saved_default, environment, frontends) {
            Ok(resolved) => resolved.mode,
            Err(error) => {
                attach_console();
                eprintln!("{error}");
                return Outcome::Exit(1);
            }
        }
    };

    let cwd = match env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            attach_console();
            eprintln!("无法读取当前目录：{error}");
            return Outcome::Exit(1);
        }
    };
    let home = dirs::home_dir();
    let target = match resolve_target(&raw_target, &cwd, home.as_deref(), Path::is_file) {
        Ok(target) => target,
        Err(error) => {
            attach_console();
            eprintln!("{error}");
            return Outcome::Exit(1);
        }
    };

    match mode {
        LaunchMode::Gui => launch_gui(target, should_detach_gui(environment)),
        LaunchMode::Tui => {
            let Some(binary) = tui_binary else {
                attach_console();
                eprintln!("未安装终端版（找不到 giligili-tui），可改用 gili gui 或 gili web");
                return Outcome::Exit(1);
            };
            let options = match selection {
                LaunchSelection::Tui(options) => options,
                _ => TuiOptions::default(),
            };
            launch_tui(&binary, options, target)
        }
        LaunchMode::Web => {
            if matches!(target, Some(LaunchTarget::LocalVideo(_))) {
                attach_console();
                eprintln!("网页版暂不支持直接打开本地文件路径，请改用 gili gui 或 gili tui");
                return Outcome::Exit(1);
            }
            let Some(binary) = web_binary else {
                attach_console();
                eprintln!("未安装网页版服务端（找不到 giligili-web），可改用 gili gui 或 gili tui");
                return Outcome::Exit(1);
            };
            let options = match selection {
                LaunchSelection::Web(options) => options,
                _ => WebOptions::default(),
            };
            launch_web(&binary, &options, target)
        }
    }
}

fn resolve_open_file(path: OsString) -> io::Result<LaunchTarget> {
    let absolute = std::path::absolute(path)?;
    validate_local_path_syntax(&absolute)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    Ok(LaunchTarget::LocalVideo(absolute))
}

fn launch_gui(target: Option<LaunchTarget>, detach: bool) -> Outcome {
    #[cfg(target_os = "macos")]
    if let Err(error) = platform::desktop::launchers::open_from_terminal(target.as_ref()) {
        eprintln!("无法打开 GiliGili：{error}");
        return Outcome::Exit(1);
    }

    if detach {
        match spawn_detached_gui(target.as_ref()) {
            Ok(()) => return Outcome::Exit(0),
            Err(error) => {
                attach_console();
                eprintln!("无法启动 GiliGili：{error}");
                return Outcome::Exit(1);
            }
        }
    }

    Outcome::RunGui(target)
}

fn spawn_detached_gui(target: Option<&LaunchTarget>) -> io::Result<()> {
    let executable = env::current_exe()?;
    let mut command = Command::new(executable);
    command.env(DETACHED_ENV, "1");
    #[cfg(windows)]
    command.env_remove(TERMINAL_ENV);
    match target {
        None => {
            command.arg("gui");
        }
        Some(LaunchTarget::LocalVideo(path)) => {
            command.arg(OPEN_FILE_FLAG).arg(path);
        }
        Some(target) => {
            command.arg("gui").arg("--");
            if let Some(url) = target.to_url_string() {
                command.arg(url);
            }
        }
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    let _child = command.spawn()?;
    Ok(())
}

fn launch_tui(binary: &Path, options: TuiOptions, target: Option<LaunchTarget>) -> Outcome {
    let mut command = Command::new(binary);
    match options.graphics {
        Some(TuiGraphics::Kitty) => {
            command.arg("--kitty");
        }
        Some(TuiGraphics::Blocks) => {
            command.arg("--blocks");
        }
        None => {}
    }
    if options.fps {
        command.arg("--fps");
    }
    if let Some(target) = target {
        command.arg("--").arg(target.to_tui_arg());
    }
    exec_or_wait(command, "终端版")
}

fn launch_web(binary: &Path, options: &WebOptions, target: Option<LaunchTarget>) -> Outcome {
    let mut command = Command::new(binary);
    command
        .arg("--host")
        .arg(&options.host)
        .arg("--port")
        .arg(options.port.to_string());
    if !options.open {
        command.arg("--no-open");
    }
    if let Some(url) = target.as_ref().and_then(LaunchTarget::to_url_string) {
        command.arg("--").arg(url);
    }
    exec_or_wait(command, "网页版服务端")
}

fn exec_or_wait(mut command: Command, label: &str) -> Outcome {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        let error = command.exec();
        eprintln!("无法启动{label}：{error}");
        Outcome::Exit(1)
    }
    #[cfg(not(unix))]
    {
        match command.status() {
            Ok(status) => Outcome::Exit(status.code().unwrap_or(1)),
            Err(error) => {
                eprintln!("无法启动{label}：{error}");
                Outcome::Exit(1)
            }
        }
    }
}

fn detect_frontends() -> AvailableFrontends {
    AvailableFrontends {
        gui: true,
        tui: find_companion_binary("giligili-tui").is_some(),
        web: find_companion_binary("giligili-web").is_some(),
    }
}

fn detect_environment() -> Environment {
    let is_ssh = env::var_os("SSH_CONNECTION").is_some()
        || env::var_os("SSH_CLIENT").is_some()
        || env::var_os("SSH_TTY").is_some();
    let is_tty = io::stdin().is_terminal() && io::stdout().is_terminal();
    #[cfg(target_os = "linux")]
    let has_gui = env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || env::var_os("DISPLAY").is_some_and(|value| !value.is_empty());
    #[cfg(not(target_os = "linux"))]
    let has_gui = !is_ssh;
    Environment { has_gui, is_tty, is_ssh }
}

fn is_non_terminal_gui_activation(raw_target: &[OsString], environment: Environment) -> bool {
    let protocol_handler = raw_target.len() == 1
        && raw_target[0].to_str().is_some_and(|arg| {
            arg.split_once("://")
                .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("bilibili"))
        })
        && !environment.is_tty;

    #[cfg(target_os = "macos")]
    let desktop_bundle = !env::current_exe().is_ok_and(|path| path.is_symlink())
        && !environment.is_tty
        && !io::stdout().is_terminal();
    #[cfg(windows)]
    let desktop_bundle =
        env::var_os(TERMINAL_ENV).is_none() && !environment.is_tty && !io::stdout().is_terminal();
    #[cfg(not(any(target_os = "macos", windows)))]
    let desktop_bundle = false;

    protocol_handler || desktop_bundle
}

fn should_detach_gui(environment: Environment) -> bool {
    if env::var_os(DETACHED_ENV).is_some()
        || env::var_os(FOREGROUND_ENV).is_some()
        || env::var_os("GILIGILI_TRACE_STARTUP").is_some()
        || env::var_os("GILIGILI_PERF_WORKER").is_some()
    {
        return false;
    }

    #[cfg(target_os = "macos")]
    {
        let _ = environment;
        false
    }

    #[cfg(windows)]
    {
        env::var_os(TERMINAL_ENV).is_some() || environment.is_tty
    }

    #[cfg(target_os = "linux")]
    {
        !cfg!(debug_assertions) && (environment.is_tty || io::stdout().is_terminal())
    }
}

fn find_companion_binary(name: &str) -> Option<PathBuf> {
    let file_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };

    let mut dirs_to_search = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs_to_search.push(parent.to_path_buf());
        }
        if let Ok(canonical) = fs::canonicalize(&exe)
            && let Some(parent) = canonical.parent()
            && !dirs_to_search.iter().any(|dir| dir == parent)
        {
            dirs_to_search.push(parent.to_path_buf());
        }
    }
    if let Some(appdir) = env::var_os("APPDIR") {
        let bin = PathBuf::from(appdir).join("usr/bin");
        if !dirs_to_search.iter().any(|dir| dir == &bin) {
            dirs_to_search.push(bin);
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            if !dir.as_os_str().is_empty() && !dirs_to_search.iter().any(|item| item == &dir) {
                dirs_to_search.push(dir);
            }
        }
    }

    dirs_to_search
        .into_iter()
        .map(|dir| dir.join(&file_name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn attach_console() {
    #[cfg(windows)]
    {
        let _ = platform::attach_parent_console();
    }
}
