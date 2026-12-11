use crate::local::TraceMode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg(any(target_os = "macos", test))]
mod density;
#[cfg(target_os = "macos")]
pub(crate) mod probe;

#[cfg(target_os = "macos")]
pub const DEFAULT_BVID: &str = "BV1yt4y1Q7SS";
#[cfg(target_os = "macos")]
pub const DEFAULT_CID: u64 = 210738676;
pub const DEFAULT_START: u64 = 16;
#[cfg(target_os = "macos")]
const PRESET_PORTRAIT_END: u64 = 138;
pub const DEFAULT_PLAY: u64 = 12;

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    pub start_secs: u64,
    pub density: Option<Density>,
    pub preset_cid: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait_safe_end_secs: Option<u64>,
    pub xctrace: TraceMode,
    pub greybox: bool,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Mask,
    Off,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Density {
    pub cid: u64,
    pub duration_ms: u64,
    pub total: u64,
    pub per_second: Vec<u64>,
    pub peak_second: u64,
    pub peak_second_count: u64,
    pub peak_window: Window,
}

impl Density {
    fn count_window(&self, start: u64, end: u64) -> Option<u64> {
        Some(
            self.per_second
                .get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)?
                .iter()
                .sum(),
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Window {
    pub start_secs: u64,
    pub end_secs: u64,
    pub count: u64,
}

#[cfg(target_os = "macos")]
impl Config {
    pub fn new(
        bvid: &str,
        start: Option<u64>,
        play: u64,
        cache: Option<&std::path::Path>,
        xctrace: TraceMode,
        greybox: bool,
        mode: Mode,
    ) -> anyhow::Result<Self> {
        let preset_cid = (bvid == DEFAULT_BVID).then_some(DEFAULT_CID);
        let density = cache.map(|path| density::read(path, bvid, preset_cid)).transpose()?;
        let portrait_safe_end_secs = preset_cid.map(|_| PRESET_PORTRAIT_END);
        let start_secs = start
            .or_else(|| (preset_cid.is_some() && play == DEFAULT_PLAY).then_some(DEFAULT_START))
            .or_else(|| density.as_ref().map(|d| d.sample_start(play, portrait_safe_end_secs)))
            .or(preset_cid.map(|_| DEFAULT_START.min(PRESET_PORTRAIT_END.saturating_sub(play))))
            .unwrap_or_default();
        let end = start_secs
            .checked_add(play)
            .ok_or_else(|| anyhow::anyhow!("sample end overflow"))?;
        if let Some(density) = &density {
            anyhow::ensure!(
                end.saturating_mul(1000) <= density.duration_ms,
                "the requested sample extends beyond the cached media duration"
            );
        }
        Ok(Self {
            start_secs,
            density,
            preset_cid,
            portrait_safe_end_secs,
            xctrace,
            greybox,
            mode,
        })
    }
}

impl Config {
    pub fn caption(&self, bvid: &str, play: u64) -> String {
        let cid = self
            .density
            .as_ref()
            .map(|d| d.cid)
            .or(self.preset_cid)
            .map_or_else(String::new, |cid| format!(" / {cid}"));
        let window = self.density.as_ref().map_or_else(
            || "未读取缓存密度".into(),
            |d| {
                let w = d.peak_window;
                format!("峰值弹幕窗口 {}–{} s · {} 条", w.start_secs, w.end_secs, w.count)
            },
        );
        let end = self.start_secs.saturating_add(play);
        let count = self
            .density
            .as_ref()
            .and_then(|d| d.count_window(self.start_secs, end))
            .map_or_else(String::new, |count| format!("（{count} 条）"));
        let limit = self.portrait_safe_end_secs.map_or_else(String::new, |limit| {
            if end > limit {
                format!(" · 越过片尾前的整秒边界 {limit} s")
            } else {
                format!(" · 位于黑底片尾前（整秒边界 {limit} s）")
            }
        });
        let workload =
            if self.preset_cid.is_some() && self.start_secs == DEFAULT_START && play == DEFAULT_PLAY {
                " · 密度＋人像遮罩联合窗口"
            } else {
                ""
            };
        format!(
            "{bvid}{cid} · {window} · 采样 {}–{end} s{count}{workload}{limit}",
            self.start_secs
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MaskVerification {
    Verified,
    Inactive,
    Unsupported,
    #[default]
    Unverified,
}

impl MaskVerification {
    pub fn label(self) -> &'static str {
        match self {
            Self::Verified => "已验证",
            Self::Inactive => "未激活",
            Self::Unsupported => "不支持",
            Self::Unverified => "未验证",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDensity {
    Normal,
    More,
    Most,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Snapshot {
    pub danmaku_enabled: Option<bool>,
    pub smart_mask_enabled: Option<bool>,
    pub smart_mask_verified: MaskVerification,
    pub active_danmaku_nodes: Option<u32>,
    pub cumulative_danmaku_exposures: Option<u64>,
    pub web_density: Option<WebDensity>,
    pub canvas_danmaku_visible: bool,
    pub painted_mask_layers: u32,
    pub non_neutral_svg_layers: u32,
    pub media_secs: Option<f64>,
    pub video_width: Option<u32>,
    pub video_height: Option<u32>,
    pub evidence_source: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Evidence {
    pub before: Snapshot,
    pub middle: Snapshot,
    pub after: Snapshot,
    pub steady_screenshot: Option<PathBuf>,
    pub screenshot_failure: Option<String>,
    pub greybox: Option<crate::local::DecodeEvidence>,
}

impl Evidence {
    pub fn mask_status(&self) -> MaskVerification {
        if self.middle.non_neutral_svg_layers > 0
            && self.middle.danmaku_enabled == Some(true)
            && self.middle.smart_mask_enabled != Some(false)
        {
            return MaskVerification::Verified;
        }
        use MaskVerification::*;
        match (
            self.before.smart_mask_verified,
            self.middle.smart_mask_verified,
            self.after.smart_mask_verified,
        ) {
            (_, Verified, _) => Verified,
            (Unsupported, Unsupported, Unsupported) => Unsupported,
            (Inactive, Inactive, Inactive) => Inactive,
            _ => Unverified,
        }
    }
}
