use std::{
    fs, io,
    os::unix::{fs::MetadataExt as _, process::CommandExt as _},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use objc2_foundation::{NSBundle, NSFileManager, NSString, NSURL};
use rustix::{
    fs::{Access, access},
    process::{Pid, getppid},
};

use super::Removal;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Installation {
    bundle: PathBuf,
    identity: (u64, u64),
    removal: Removal,
}

impl Installation {
    pub(super) fn detect() -> Option<Self> {
        let bundle = bundle()?;
        let identity = identity(&bundle).ok()?;
        let removal = if bundle
            .parent()
            .is_some_and(|parent| access(parent, Access::WRITE_OK | Access::EXEC_OK).is_ok())
        {
            Removal::Trash
        } else {
            Removal::Reveal
        };
        Some(Self {
            bundle,
            identity,
            removal,
        })
    }

    pub(super) fn name(&self) -> String {
        self.bundle
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.app", crate::APP_NAME))
    }

    pub(super) fn removal(&self) -> Removal {
        self.removal
    }

    pub(super) fn remove(self) -> io::Result<()> {
        if self.identity != identity(&self.bundle)? {
            return Err(io::Error::other("应用文件已被替换"));
        }
        if self.removal == Removal::Trash {
            if let Err(error) = trash(&self.bundle) {
                let fallback = reveal(&self.bundle)
                    .err()
                    .map(|error| format!("\n无法在访达中定位应用。{error}"))
                    .unwrap_or_default();
                return Err(io::Error::other(format!(
                    "无法将应用移至废纸篓。{error}{fallback}"
                )));
            }
            return Ok(());
        }
        reveal(&self.bundle).map_err(|error| {
            io::Error::other(format!(
                "无法在访达中定位应用。{}\n{error}",
                self.bundle.display()
            ))
        })
    }
}

pub(super) fn configure_helper(command: &mut Command) {
    command.current_dir("/").process_group(0);
}

pub(super) struct Parent(Pid);

impl Parent {
    pub(super) fn open(pid: u32) -> Option<Self> {
        let pid = i32::try_from(pid).ok().and_then(Pid::from_raw)?;
        (pid.as_raw_pid() > 1 && getppid() == Some(pid)).then_some(Self(pid))
    }

    pub(super) fn wait(self) -> io::Result<()> {
        while getppid() == Some(self.0) {
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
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

pub(super) fn report_failure(message: &str) {
    let _ = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display alert \"卸载未完整完成\" message (item 1 of argv) as warning",
            "-e",
            "end run",
        ])
        .arg(message)
        .status();
}
