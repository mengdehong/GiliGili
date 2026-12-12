use std::{io, path::PathBuf};

pub(super) fn load_library() -> io::Result<()> {
    if libmpv2_sys::library().is_some() {
        return Ok(());
    }
    let path = library_path()?;
    unsafe { libmpv2_sys::load(&path) }.map_err(io::Error::other)
}

#[cfg(windows)]
fn library_path() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("libmpv-2.dll"))
}

#[cfg(target_os = "linux")]
fn library_path() -> io::Result<PathBuf> {
    Ok(PathBuf::from("libmpv.so.2"))
}

#[cfg(target_os = "macos")]
fn library_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let directory = exe.parent().ok_or_else(|| io::Error::other("无法定位应用目录"))?;
    let directory = if directory.ends_with("Contents/MacOS") {
        directory.join("../Frameworks")
    } else if cfg!(target_arch = "aarch64") {
        PathBuf::from("/opt/homebrew/opt/mpv/lib")
    } else {
        PathBuf::from("/usr/local/opt/mpv/lib")
    };
    Ok(directory.join("libmpv.2.dylib"))
}
