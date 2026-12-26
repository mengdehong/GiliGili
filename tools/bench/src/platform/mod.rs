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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtualized: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_metric: Option<String>,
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

pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

pub mod windows;

pub mod contracts;

pub use contracts::*;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Shutdown {
    pub requested_gui_quit: bool,
    pub signaled_pids: Vec<i32>,
    pub remaining_pids: Vec<i32>,
}
