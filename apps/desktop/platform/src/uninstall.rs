#[cfg(target_os = "linux")]
#[path = "uninstall/linux.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "uninstall/macos.rs"]
mod native;
#[cfg(windows)]
#[path = "uninstall/windows.rs"]
mod native;
#[cfg(unix)]
mod unix;

use std::{
    env,
    io::{self, Read, Write},
    process::{self, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use app_core::backup::{UninstallData, UninstallScope};

use native::Installation;
#[cfg(windows)]
use native::{Parent, configure_helper};
#[cfg(unix)]
use unix::{Parent, configure_helper};

const HELPER: &str = "--uninstall-after-exit";
const READY: u8 = b'1';

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Homebrew,
    Trash,
    Reveal,
    Installer,
    Package,
    AppImage,
}

#[derive(Clone)]
pub struct Target(Installation);

impl Target {
    pub fn available() -> bool {
        #[cfg(target_os = "macos")]
        return native::bundle().is_some();
        #[cfg(not(target_os = "macos"))]
        Self::detect().is_some()
    }

    pub fn detect() -> Option<Self> {
        Installation::detect().map(Self)
    }

    pub fn name(&self) -> String {
        self.0.name()
    }

    pub fn removal(&self) -> Removal {
        self.0.removal()
    }

    pub fn launch(&self, scope: UninstallScope) -> io::Result<()> {
        if self.removal() == Removal::Homebrew {
            return Err(io::Error::other("请通过 Homebrew 卸载 GiliGili。"));
        }
        if Installation::detect().as_ref() != Some(&self.0) {
            return Err(io::Error::other("找不到当前安装对应的卸载目标。"));
        }

        let mut command = Command::new(env::current_exe()?);
        command
            .arg(HELPER)
            .arg(process::id().to_string())
            .args(scope.selected().map(scope_argument))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure_helper(&mut command);

        let mut child = command.spawn()?;
        let result = (|| {
            let mut reply = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("无法读取卸载进程状态"))?;
            let (sender, receiver) = mpsc::sync_channel(1);
            thread::Builder::new().spawn(move || {
                let mut byte = [0];
                let _ = sender.send(reply.read_exact(&mut byte).map(|()| byte[0]));
            })?;

            match receiver.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(READY)) => Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    Err(io::Error::new(io::ErrorKind::TimedOut, "卸载进程未就绪"))
                }
                _ => Err(io::Error::other("卸载进程未就绪")),
            }
        })();
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}

pub fn run_helper(clear: impl Fn(UninstallData) -> io::Result<()>) -> Option<i32> {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(HELPER.as_ref()) {
        return None;
    }
    let prepare = || {
        let parent = Parent::open(args.next()?.to_str()?.parse().ok()?)?;
        let installation = Installation::detect()?;
        if installation.removal() == Removal::Homebrew {
            return None;
        }
        let selected = args
            .map(|arg| match arg.to_str()? {
                "cache" => Some(UninstallData::CacheAndLogs),
                "config" => Some(UninstallData::Configuration),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let mut stdout = io::stdout().lock();
        stdout.write_all(&[READY]).ok()?;
        stdout.flush().ok()?;
        Some((parent, installation, selected))
    };
    let Some((parent, installation, selected)) = prepare() else {
        return Some(1);
    };

    let result = (|| {
        parent.wait()?;
        if !installation.is_current() {
            return Err(io::Error::other("卸载目标已发生变化，请重新打开应用后重试。"));
        }
        let failures = selected
            .into_iter()
            .filter_map(|data| {
                let error = clear(data).err()?;
                let label = match data {
                    UninstallData::CacheAndLogs => "缓存与运行日志",
                    UninstallData::Configuration => "用户配置与登录数据",
                };
                Some(format!("未能完整清理{label}。{error}"))
            })
            .collect::<Vec<_>>();
        if !failures.is_empty() {
            return Err(io::Error::other(failures.join("\n")));
        }
        #[cfg(unix)]
        crate::desktop::launchers::set_present(false)?;
        installation.remove()
    })();
    match result {
        Ok(()) => Some(0),
        Err(error) => {
            native::report_failure(&error.to_string());
            Some(1)
        }
    }
}

fn scope_argument(data: UninstallData) -> &'static str {
    match data {
        UninstallData::CacheAndLogs => "cache",
        UninstallData::Configuration => "config",
    }
}
