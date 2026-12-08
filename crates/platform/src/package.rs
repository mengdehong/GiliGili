use std::{io, ptr};

use windows_sys::Win32::{
    Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER},
    Storage::Packaging::Appx::GetCurrentPackageFullName,
};

pub fn is_packaged() -> io::Result<bool> {
    let mut length = 0;
    match unsafe { GetCurrentPackageFullName(&mut length, ptr::null_mut()) } {
        ERROR_INSUFFICIENT_BUFFER => Ok(true),
        APPMODEL_ERROR_NO_PACKAGE => Ok(false),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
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
