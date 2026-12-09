use std::{env, io, path::PathBuf, ptr};

use windows_sys::Win32::{
    Foundation::{
        APPMODEL_ERROR_NO_APPLICATION, APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER,
        ERROR_SUCCESS,
    },
    Storage::Packaging::Appx::{GetCurrentApplicationUserModelId, GetCurrentPackageFullName},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub fn is_packaged() -> io::Result<bool> {
    let mut length = 0;
    match unsafe { GetCurrentPackageFullName(&mut length, ptr::null_mut()) } {
        ERROR_INSUFFICIENT_BUFFER => Ok(true),
        APPMODEL_ERROR_NO_PACKAGE => Ok(false),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

pub(crate) fn full_name() -> io::Result<Option<windows::core::HSTRING>> {
    let mut length = 0;
    match unsafe { GetCurrentPackageFullName(&mut length, ptr::null_mut()) } {
        ERROR_INSUFFICIENT_BUFFER => {}
        APPMODEL_ERROR_NO_PACKAGE => return Ok(None),
        error => return Err(io::Error::from_raw_os_error(error as i32)),
    }
    let mut name = vec![0; length as usize];
    let status = unsafe { GetCurrentPackageFullName(&mut length, name.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    name.truncate(length.saturating_sub(1) as usize);
    Ok(Some(windows::core::HSTRING::from_wide(&name)))
}

pub(crate) fn application_user_model_id() -> io::Result<Option<windows::core::HSTRING>> {
    let mut length = 0;
    match unsafe { GetCurrentApplicationUserModelId(&mut length, ptr::null_mut()) } {
        APPMODEL_ERROR_NO_APPLICATION => return Ok(None),
        ERROR_INSUFFICIENT_BUFFER => {}
        status => return Err(io::Error::from_raw_os_error(status as i32)),
    }
    let mut id = vec![0; length as usize];
    let status = unsafe { GetCurrentApplicationUserModelId(&mut length, id.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    id.truncate(length.saturating_sub(1) as usize);
    Ok(Some(windows::core::HSTRING::from_wide(&id)))
}

pub fn default_apps_settings_url() -> url::Url {
    let mut url = url::Url::parse("ms-settings:defaultapps").expect("Windows default apps URL");
    if let Ok(Some(id)) = application_user_model_id() {
        url.query_pairs_mut()
            .append_pair("registeredAUMID", &id.to_string_lossy());
    }
    url
}

pub(crate) fn registered_exe() -> Option<(RegKey, PathBuf)> {
    let uninstall = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall")
        .ok()?;
    let exe = env::current_exe().ok()?.canonicalize().ok()?;
    ["GiliGili_is1", "GiliGili"].into_iter().find_map(|name| {
        let key = uninstall.open_subkey(name).ok()?;
        let path = PathBuf::from(key.get_value::<String, _>("InstallLocation").ok()?);
        (path.is_absolute() && path.join("giligili.exe").canonicalize().ok()? == exe)
            .then_some((key, path))
    })
}

pub(crate) fn require_unpacked() -> io::Result<()> {
    if is_packaged()? {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "此操作由 Windows 应用包管理。",
        ))
    } else {
        Ok(())
    }
}
