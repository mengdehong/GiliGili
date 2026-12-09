use std::{
    env, io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{self, Command},
    ptr,
};

use windows::{
    Management::Deployment::PackageManager,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    },
    UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW},
};

use super::Removal;
use crate::{APP_NAME, package};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Installation {
    Exe { uninstaller: PathBuf, inno: bool },
    Msix(HSTRING),
}

impl Installation {
    pub(super) fn detect() -> Option<Self> {
        if let Some(name) = package::full_name().ok()? {
            return Some(Self::Msix(name));
        }
        let (key, directory) = package::registered_exe()?;
        let command = key.get_value::<String, _>("UninstallString").ok()?;
        registered_uninstaller(&command, &directory)
    }

    pub(super) fn name(&self) -> String {
        match self {
            Self::Exe { .. } => format!("{APP_NAME} (EXE)"),
            Self::Msix(_) => format!("{APP_NAME} (MSIX)"),
        }
    }

    pub(super) fn removal(&self) -> Removal {
        match self {
            Self::Exe { .. } => Removal::Installer,
            Self::Msix(_) => Removal::Package,
        }
    }

    pub(super) fn is_current(&self) -> bool {
        Self::detect().as_ref() == Some(self)
    }

    pub(super) fn remove(self) -> io::Result<()> {
        match self {
            Self::Exe { uninstaller, inno } => {
                let mut command = Command::new(uninstaller);
                command.current_dir(env::temp_dir());
                if inno {
                    command.arg(format!("/UNINSTALLPID={}", process::id()));
                }
                command.spawn().map(|_| ()).map_err(|error| {
                    io::Error::other(format!("无法启动 Windows 卸载程序。{error}"))
                })
            }
            Self::Msix(name) => remove_package(&name)
                .map_err(|error| io::Error::other(format!("无法移除应用包。{error}"))),
        }
    }
}

pub(super) fn configure_helper(command: &mut Command) {
    command.current_dir(env::temp_dir());
}

pub(super) struct Parent(OwnedHandle);

impl Parent {
    pub(super) fn open(pid: u32) -> Option<Self> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
        while found != 0 && entry.th32ProcessID != process::id() {
            found = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
        }
        if found == 0 || pid == 0 || entry.th32ParentProcessID != pid {
            return None;
        }
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return None;
        }
        Some(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub(super) fn wait(self) -> io::Result<()> {
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            status => Err(io::Error::other(format!("无法等待应用退出（{status}）"))),
        }
    }
}

pub(super) fn report_failure(message: &str) {
    let message = HSTRING::from(message);
    let title = HSTRING::from("卸载未完整完成");
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

fn registered_uninstaller(command: &str, directory: &Path) -> Option<Installation> {
    let path = Path::new(command.strip_prefix('"')?.strip_suffix('"')?);
    let file = path.file_name()?.to_str()?.to_ascii_lowercase();
    let inno = file
        .strip_prefix("unins")
        .and_then(|file| file.strip_suffix(".exe"))
        .is_some_and(|index| index.len() == 3 && index.bytes().all(|digit| digit.is_ascii_digit()));
    if !path.is_absolute() || !(inno || file == "uninstall.exe") {
        return None;
    }
    let resolved = path.canonicalize().ok()?;
    (resolved.is_file() && resolved.parent()? == directory.canonicalize().ok()?).then(|| {
        Installation::Exe {
            uninstaller: path.to_owned(),
            inno,
        }
    })
}

fn remove_package(name: &HSTRING) -> windows::core::Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let result = PackageManager::new()
        .and_then(|manager| manager.RemovePackageAsync(name))
        .map(drop);
    unsafe { RoUninitialize() };
    result
}
