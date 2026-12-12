#[cfg(target_os = "macos")]
mod player;
#[cfg(target_os = "macos")]
pub mod playback;

use crate::local::{Power, PowerBackend, Resources};
#[cfg(any(target_os = "macos", test))]
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

const WEB_ORIGIN: &str = "https://www.bilibili.com";

#[derive(Debug, Deserialize, Serialize)]
pub struct Video {
    bvid: String,
    part: Option<NonZeroU32>,
}

impl Video {
    #[cfg(any(target_os = "macos", test))]
    pub fn from_bvid(value: &str) -> Result<Self> {
        let (prefix, suffix) = value.split_at_checked(2).context("invalid Bilibili BV ID")?;
        ensure!(
            prefix.eq_ignore_ascii_case("BV")
                && suffix.len() == 10
                && suffix.bytes().all(|b| b.is_ascii_alphanumeric()),
            "invalid Bilibili BV ID"
        );
        Ok(Self { bvid: format!("BV{suffix}"), part: None })
    }

    pub fn bvid(&self) -> &str {
        &self.bvid
    }

    #[cfg(target_os = "macos")]
    pub fn part_number(&self) -> u32 {
        self.part.map_or(1, NonZeroU32::get)
    }

    pub fn web_url(&self) -> String {
        self.url(WEB_ORIGIN)
    }

    #[cfg(target_os = "macos")]
    pub fn native_url(&self) -> String {
        let mut url = format!("bilibili://video/{}", self.bvid);
        if let Some(part) = self.part {
            url.push_str(&format!("?p={part}"));
        }
        url
    }

    fn url(&self, origin: &str) -> String {
        let mut url = format!("{origin}/video/{}", self.bvid);
        if let Some(part) = self.part {
            url.push_str(&format!("?p={part}"));
        }
        url
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    pub video: Video,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danmaku_mask: Option<crate::danmaku_mask::Config>,
    pub play_secs: u64,
    pub guided: bool,
    #[serde(default)]
    pub chrome_login_source: crate::adapters::ChromeLoginSource,
    #[serde(default = "default_window_size")]
    pub window_size: crate::local::WindowSize,
    pub power_backend: PowerBackend,
}

fn default_window_size() -> crate::local::WindowSize {
    crate::local::WindowSize::DEFAULT
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OpenMethod {
    ChromeBilibiliNavigation,
    GiligiliBilibiliDeepLink,
    BilibiliGuided,
    BilibiliAxSearch,
    BilibiliDesktopSearch,
    PiliplusAxSearch,
    PiliplusGuided,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Playback {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<crate::viewport::Evidence>,
    pub open_method: OpenMethod,
    pub target_pid: Option<i32>,
    pub t0_host_ns: Option<u64>,
    pub steady_start_host_ns: Option<u64>,
    pub steady_end_host_ns: Option<u64>,
    pub confirmed_by_operator: bool,
    #[serde(default)]
    pub attempts: u32,
    pub video_advanced_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_clock_observation_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_start_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_end_secs: Option<f64>,
    #[serde(default)]
    pub initial_progress_confirmed: bool,
    #[serde(default)]
    pub video_width: Option<u32>,
    #[serde(default)]
    pub video_height: Option<u32>,
    #[serde(default)]
    pub player_paused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_quality: Option<PlayerQuality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_quality: Option<PlayerQuality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_quality: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_quality_unavailable_reason: Option<String>,
    #[serde(default)]
    pub progress_evidence: Option<ProgressEvidence>,
    #[serde(default)]
    pub window: Option<crate::local::WindowBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danmaku_mask: Option<crate::danmaku_mask::Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xctrace: Option<crate::local::Trace>,
    pub resources: Resources,
    pub power: Power,
    pub failure: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct PlayerQuality {
    pub offered: Vec<u16>,
    pub eligible: Vec<u16>,
    pub attempted: Vec<u16>,
    pub selected: Option<u16>,
    pub checked_samples: u32,
    pub minimum_width: Option<u32>,
    pub minimum_height: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressEvidence {
    #[serde(rename = "browser_media_clock")]
    Browser,
    #[serde(rename = "desktop_media_clock")]
    Desktop,
    #[serde(rename = "accessibility_media_clock")]
    Accessibility,
    #[serde(rename = "visual_media_clock")]
    Screen,
    ScreenMotion,
}

#[cfg(target_os = "macos")]
pub fn validate_options(targets: &[crate::adapters::TargetName]) -> Result<()> {
    use crate::adapters::TargetName::*;
    ensure!(
        targets
            .iter()
            .all(|name| matches!(name, Chrome | Giligili | Bilibili | Piliplus)),
        "在线播放测试支持 Chrome、GiliGili、哔哩哔哩和 PiliPlus"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn supports_piliplus_without_chrome_login_options() -> Result<()> {
        use crate::adapters::TargetName::*;
        validate_options(&[Giligili, Piliplus])?;
        assert!(validate_options(&[Piliplus, Safari]).is_err());
        Ok(())
    }
    #[test]
    fn keeps_parts_in_archived_video_urls() -> Result<()> {
        let video: Video = serde_json::from_str(r#"{"bvid":"BV1GJ411x7h7","part":2}"#)?;
        assert_eq!(video.web_url(), "https://www.bilibili.com/video/BV1GJ411x7h7?p=2");
        Ok(())
    }
    #[test]
    fn validates_bvid() -> Result<()> {
        assert_eq!(Video::from_bvid("bv1GJ411x7h7")?.bvid(), "BV1GJ411x7h7");
        for bvid in ["BV123", "BV1GJ411x7h!", "BV1GJ411x7好", " BV1GJ411x7h7", "AA1GJ411x7h7"] {
            assert!(Video::from_bvid(bvid).is_err());
        }
        Ok(())
    }
}
