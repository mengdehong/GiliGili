use std::{
    env, fs, io,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{
            Common::ITEMIDLIST, ILIsEqual, IShellLinkW, SHCNE_CREATE, SHCNE_DELETE, SHCNE_ID,
            SHCNE_UPDATEDIR, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHChangeNotify, SHParseDisplayName,
            ShellLink,
        },
    },
    core::{HSTRING, Interface},
};
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

use crate::APP_NAME;

pub fn present() -> io::Result<bool> {
    let _apartment = Apartment::enter()?;
    let path = shortcut_path()?;
    existing(&path)
}

pub fn set_present(present: bool) -> io::Result<bool> {
    let _apartment = Apartment::enter()?;
    let path = shortcut_path()?;
    let directory = path.parent().expect("desktop directory");
    if present == existing(&path)? {
        return Ok(present);
    }
    if present {
        let link = new_link()?;
        let target = Target::current()?;
        unsafe {
            match target {
                Target::Executable(exe) => {
                    link.SetPath(&HSTRING::from(exe.as_os_str()))?;
                    if let Some(directory) = exe.parent() {
                        link.SetWorkingDirectory(&HSTRING::from(directory.as_os_str()))?;
                    }
                }
                Target::Packaged(name) => link.SetIDList(ItemId::parse(&name)?.0.as_ptr())?,
            }
        }
        let staged = tempfile::Builder::new()
            .suffix(".lnk")
            .tempfile_in(directory)?
            .into_temp_path();
        let persist = link.cast::<IPersistFile>()?;
        unsafe { persist.Save(&HSTRING::from(staged.as_os_str()), false)? };
        staged
            .persist_noclobber(&path)
            .map_err(|error| error.error)?;
    } else {
        remove(&path)?;
    }
    notify_shell(if present { SHCNE_CREATE } else { SHCNE_DELETE }, &path);
    notify_shell(SHCNE_UPDATEDIR, directory);
    Ok(present)
}

fn remove(path: &Path) -> io::Result<()> {
    let mut delays = [25, 50, 100, 200, 400].into_iter();
    loop {
        let error = match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => error,
        };
        if error.raw_os_error() != Some(ERROR_SHARING_VIOLATION as i32) {
            return Err(error);
        }
        let Some(delay) = delays.next() else {
            return Err(error);
        };
        thread::sleep(Duration::from_millis(delay));
        if !existing(path)? {
            return Ok(());
        }
    }
}

fn notify_shell(event: SHCNE_ID, path: &Path) {
    let path = HSTRING::from(path.as_os_str());
    unsafe {
        SHChangeNotify(
            event,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(path.as_ptr().cast()),
            None,
        );
    }
}

fn shortcut_path() -> io::Result<PathBuf> {
    let desktop = dirs::desktop_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到当前用户的桌面"))?;
    Ok(desktop.join(format!("{APP_NAME}.lnk")))
}

fn new_link() -> windows::core::Result<IShellLinkW> {
    unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
}

fn existing(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Err(name_conflict()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let link = new_link()?;
    let persist = link.cast::<IPersistFile>()?;
    unsafe { persist.Load(&HSTRING::from(path.as_os_str()), STGM_READ) }
        .map_err(|_| name_conflict())?;
    let actual = ItemId(NonNull::new(unsafe { link.GetIDList() }?).ok_or_else(name_conflict)?);
    let target = Target::current()?;
    let expected = ItemId::parse(&target.parsing_name())?;
    if unsafe { ILIsEqual(actual.0.as_ptr(), expected.0.as_ptr()) }.as_bool() {
        Ok(true)
    } else {
        Err(name_conflict())
    }
}

fn name_conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("桌面上已有同名的 {APP_NAME}.lnk，请先在桌面上重命名或移走它。"),
    )
}

enum Target {
    Executable(PathBuf),
    Packaged(HSTRING),
}

impl Target {
    fn current() -> io::Result<Self> {
        let Some(id) = crate::package::application_user_model_id()? else {
            return env::current_exe().map(Self::Executable);
        };
        let mut name: Vec<u16> = r"shell:AppsFolder\".encode_utf16().collect();
        name.extend_from_slice(&id);
        Ok(Self::Packaged(HSTRING::from_wide(&name)))
    }

    fn parsing_name(&self) -> HSTRING {
        match self {
            Self::Executable(path) => HSTRING::from(path.as_os_str()),
            Self::Packaged(name) => name.clone(),
        }
    }
}

struct ItemId(NonNull<ITEMIDLIST>);

impl ItemId {
    fn parse(name: &HSTRING) -> io::Result<Self> {
        let mut id = ptr::null_mut();
        unsafe { SHParseDisplayName(name, None, &mut id, 0, None)? };
        NonNull::new(id)
            .map(Self)
            .ok_or_else(|| io::Error::other("无法解析快捷方式目标"))
    }
}

impl Drop for ItemId {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast())) };
    }
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
