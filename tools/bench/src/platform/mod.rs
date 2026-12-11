use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Environment {
    pub os: String,
    pub os_version: Option<String>,
    pub os_build: Option<String>,
    pub machine: Option<String>,
    pub chip: Option<String>,
    pub cpu_physical_cores: Option<u32>,
    pub cpu_logical_cores: Option<u32>,
    pub gpus: Vec<Gpu>,
    pub memory_bytes: Option<u64>,
    pub primary_display: Option<Display>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Gpu {
    pub model: String,
    pub cores: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Display {
    pub width_px: usize,
    pub height_px: usize,
    pub logical_width: usize,
    pub logical_height: usize,
    pub scale: f64,
    pub refresh_hz: Option<f64>,
}

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "macos")]
pub mod contracts;

#[cfg(target_os = "macos")]
pub use contracts::*;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Shutdown {
    pub requested_gui_quit: bool,
    pub signaled_pids: Vec<i32>,
    pub remaining_pids: Vec<i32>,
}
