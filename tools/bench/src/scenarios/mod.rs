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

#[cfg(target_os = "macos")]
impl Scenario {
    pub fn cache_semantics(self) -> &'static str {
        match self {
            Self::DanmakuMask => {
                "Same BV and requested media interval, online streams and user filters may differ. Cache is read-only density input. A visible overlay or an available track does not alone verify masking."
            }
            Self::OnlinePlay => {
                "Online playback. Network, server/CDN, login, selected quality and codec are uncontrolled; not comparable with local-4k-play."
            }
            Self::ColdStart => {
                "Process-cold: warm-up launches excluded, no cache purge; OS file pages and native app caches may already be warm; Chrome opens the configured website with an isolated profile each round."
            }
            Self::Local4kPlay => {
                "Target restarted, then window ready and idle before local open. OS/media caches not purged."
            }
            Self::WarmStart => {
                "Process restart with warm caches: one launch and steady observation per target before its first timed restart; caches are preserved and the process fully exits; Chrome opens the configured website and retains only the isolated profile created for this benchmark."
            }
        }
    }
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

#[cfg(target_os = "macos")]
mod runner;

#[cfg(target_os = "macos")]
pub use runner::{BenchmarkRunner, Options};
