use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::{fs::MetadataExt as _, process::CommandExt as _},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::Duration,
};

use app_core::backup::UninstallData;
use objc2_foundation::{NSBundle, NSFileManager, NSString, NSURL};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{Access, access},
    process::{Pid, getppid},
};

const HELPER: &str = "--uninstall-after-exit";
const READY: u8 = b'1';

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Trash,
    Reveal,
}

#[derive(Clone, Copy)]
pub struct Cleanup {
    pub cache_and_logs: bool,
    pub configuration: bool,
}

#[derive(Clone)]
pub struct Target {
    bundle: PathBuf,
    removal: Removal,
}

impl Target {
    pub fn detect() -> Option<Self> {
        let bundle = bundle()?;
        let removal = if bundle
            .parent()
            .is_some_and(|parent| access(parent, Access::WRITE_OK | Access::EXEC_OK).is_ok())
        {
            Removal::Trash
        } else {
            Removal::Reveal
        };
        Some(Self { bundle, removal })
    }

    pub fn name(&self) -> String {
        self.bundle
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.app", crate::APP_NAME))
    }

    pub fn removal(&self) -> Removal {
        self.removal
    }

    pub fn launch(&self, cleanup: Cleanup) -> io::Result<()> {
        let mut command = Command::new(env::current_exe()?);
        command
            .arg(HELPER)
            .arg(process::id().to_string())
            .arg(match self.removal {
                Removal::Trash => "trash",
                Removal::Reveal => "reveal",
            })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .current_dir("/")
            .process_group(0);
        if cleanup.cache_and_logs {
            command.arg("cache");
        }
        if cleanup.configuration {
            command.arg("config");
        }
        let mut child = command.spawn()?;
        let result = (|| {
            let mut reply = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("无法读取卸载进程状态"))?;
            let timeout = Timespec {
                tv_sec: 5,
                tv_nsec: 0,
            };
            if poll(&mut [PollFd::new(&reply, PollFlags::IN)], Some(&timeout))? == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "卸载进程未就绪"));
            }
            let mut byte = [0];
            reply.read_exact(&mut byte)?;
            if byte != [READY] {
                return Err(io::Error::other("卸载进程未就绪"));
            }
            Ok(())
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
    let result = (|| {
        let parent = args
            .next()?
            .to_str()?
            .parse()
            .ok()
            .and_then(Pid::from_raw)?;
        if getppid() != Some(parent) || parent.as_raw_pid() <= 1 {
            return None;
        }
        let removal = match args.next()?.to_str()? {
            "trash" => Removal::Trash,
            "reveal" => Removal::Reveal,
            _ => return None,
        };
        let mut choices = Vec::new();
        for arg in args {
            choices.push(match arg.to_str()? {
                "cache" => UninstallData::CacheAndLogs,
                "config" => UninstallData::Configuration,
                _ => return None,
            });
        }
        let bundle = bundle()?;
        let before = identity(&bundle).ok()?;
        {
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(&[READY])
                .and_then(|()| stdout.flush())
                .ok()?;
        }
        while getppid() == Some(parent) {
            thread::sleep(Duration::from_millis(50));
        }
        let mut failures = Vec::new();
        for data in choices {
            if let Err(error) = clear(data) {
                let label = match data {
                    UninstallData::CacheAndLogs => "缓存与运行日志",
                    UninstallData::Configuration => "用户配置与登录数据",
                };
                failures.push(format!("未能完整清理{label}。{error}"));
            }
        }
        if removal == Removal::Trash {
            let moved = identity(&bundle).and_then(|after| {
                if before != after {
                    return Err(io::Error::other("应用文件已被替换"));
                }
                trash(&bundle)
            });
            match moved {
                Ok(()) => return Some(report(failures)),
                Err(error) => failures.push(format!("无法将应用移至废纸篓。{error}")),
            }
        }
        if let Err(error) = reveal(&bundle) {
            failures.push(format!(
                "无法在访达中定位应用。{}\n{error}",
                bundle.display()
            ));
        }
        Some(report(failures))
    })();
    Some(result.unwrap_or(1))
}

fn bundle() -> Option<PathBuf> {
    let bundle = crate::updates::installed_path()?;
    let identifier = NSBundle::mainBundle().bundleIdentifier()?;
    (identifier.to_string() == "io.github.wenmou.giligili").then_some(bundle)
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Err(io::Error::other("应用路径不是目录"));
    }
    Ok((metadata.dev(), metadata.ino()))
}

fn trash(path: &Path) -> io::Result<()> {
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::other("无法读取应用路径"))?;
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| io::Error::other(error.to_string()))
}

fn reveal(path: &Path) -> io::Result<()> {
    let status = Command::new("/usr/bin/open").arg("-R").arg(path).status()?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    Ok(())
}

fn report(failures: Vec<String>) -> i32 {
    if failures.is_empty() {
        return 0;
    }
    let _ = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display alert \"卸载未完整完成\" message (item 1 of argv) as warning",
            "-e",
            "end run",
        ])
        .arg(failures.join("\n"))
        .status();
    1
}
