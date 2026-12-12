use crate::local::WindowBounds;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Windowed,
    Fullscreen,
    #[value(name = "native-4k")]
    #[serde(rename = "native-4k")]
    Native4k,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Windowed => "窗口",
            Self::Fullscreen => "全屏",
            Self::Native4k => "原生 4K",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

impl fmt::Display for Pixels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}×{} px", self.width, self.height)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Display {
    pub id: u32,
    pub index: usize,
    pub name: String,
    pub main: bool,
    pub physical_px: Option<Pixels>,
    pub backing_px: Pixels,
    pub bounds_pt: WindowBounds,
    pub work_area_pt: WindowBounds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_safe_area_pt: Option<WindowBounds>,
    pub scale: f64,
    pub refresh_hz: Option<f64>,
    pub max_refresh_hz: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Plan {
    pub viewport_mode: Mode,
    pub display: Display,
    pub requested_backing_px: Pixels,
    pub planned_backing_px: Pixels,
    pub clamped: bool,
    pub player_fullscreen: bool,
    pub preparation_bounds_pt: WindowBounds,
    pub sampling_bounds_pt: WindowBounds,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Evidence {
    pub actual_backing_px: Pixels,
    pub window_id: u32,
    pub sampling_bounds_pt: WindowBounds,
    pub backing_scale: f64,
    pub layout: Layout,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_window_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_exited: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    OuterWindow,
    PlayerFullscreen,
    BarcodeVerifiedPlayerFullscreen,
}
