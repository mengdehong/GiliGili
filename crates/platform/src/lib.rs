#[cfg(any(target_os = "macos", target_os = "windows"))]
pub mod audio_output;
pub mod desktop;
pub mod media_session;
#[cfg(target_os = "macos")]
pub mod memory_pressure;
#[cfg(target_os = "linux")]
pub mod notification;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod uninstall;
pub mod updates;

#[cfg(windows)]
pub mod package;

pub const REPOSITORY_URL: &str = "https://github.com/mengdehong/GiliGili";
pub const APP_NAME: &str = "GiliGili";

const APP_ID: &str = "giligili";
