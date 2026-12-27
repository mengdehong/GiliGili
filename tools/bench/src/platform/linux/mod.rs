#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod parse;

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
pub mod desktop;
#[cfg(target_os = "linux")]
mod environment;
#[cfg(target_os = "linux")]
mod processes;
#[cfg(target_os = "linux")]
mod weston;

#[cfg(target_os = "linux")]
pub use environment::snapshot_with_runtime;
#[cfg(target_os = "linux")]
pub use processes::Session;
#[cfg(target_os = "linux")]
pub use weston::{WestonSession, detect_native_display};

#[cfg(target_os = "linux")]
pub struct Linux;
