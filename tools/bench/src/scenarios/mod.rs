use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    ColdStart,
    WarmStart,
    OnlinePlay,
    DanmakuMask,
    #[value(name = "local-4k-play")]
    #[serde(rename = "local-4k-play")]
    Local4kPlay,
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ColdStart => "cold-start",
            Self::WarmStart => "warm-start",
            Self::OnlinePlay => "online-play",
            Self::DanmakuMask => "danmaku-mask",
            Self::Local4kPlay => "local-4k-play",
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Parameters {
    pub runs: u32,
    #[serde(default)]
    pub warmup_runs: u32,
    pub settle_secs: u64,
    pub cooldown_secs: u64,
    pub sample_ms: u64,
    pub window_poll_ms: u64,
    pub startup_timeout_secs: u64,
    pub min_window_width_pt: f64,
    pub min_window_height_pt: f64,
}
