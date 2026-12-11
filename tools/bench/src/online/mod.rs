#[cfg(target_os = "macos")]
mod runner;
#[cfg(target_os = "macos")]
pub use runner::run;

use crate::local::{Power, PowerBackend, Resources};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use url::Url;

const WEB_ORIGIN: &str = "https://www.bilibili.com";

#[derive(Debug, Deserialize, Serialize)]
pub struct Video {
    bvid: String,
    part: Option<NonZeroU32>,
}

impl Video {
    pub fn from_args(url: Option<&str>, bvid: Option<&str>) -> Result<Self> {
        match (url, bvid) {
            (None, Some(bvid)) => Self::from_bvid(bvid, None),
            (Some(value), None) => {
                let url =
                    Url::parse(value).map_err(|_| anyhow::anyhow!("invalid Bilibili video URL"))?;
                ensure!(
                    url.scheme() == "https"
                        && matches!(
                            url.host_str(),
                            Some("www.bilibili.com" | "m.bilibili.com" | "bilibili.com")
                        )
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.port().is_none(),
                    "--url must be an HTTPS Bilibili video URL"
                );
                let path = url.path().strip_suffix('/').unwrap_or(url.path());
                let bvid = path.strip_prefix("/video/").context("expected /video/BV… in --url")?;
                let mut part = None;
                for (_, value) in url.query_pairs().filter(|(key, _)| key == "p") {
                    ensure!(part.is_none(), "the Bilibili video URL has repeated p parameters");
                    part = Some(value.parse().context("expected a positive Bilibili video part")?);
                }
                Self::from_bvid(bvid, part)
            }
            _ => anyhow::bail!("online-play requires exactly one of --url and --bvid"),
        }
    }

    fn from_bvid(value: &str, part: Option<NonZeroU32>) -> Result<Self> {
        let (prefix, suffix) = value.split_at_checked(2).context("invalid Bilibili BV ID")?;
        ensure!(
            prefix.eq_ignore_ascii_case("BV")
                && suffix.len() == 10
                && suffix.bytes().all(|b| b.is_ascii_alphanumeric()),
            "invalid Bilibili BV ID"
        );
        Ok(Self { bvid: format!("BV{suffix}"), part })
    }

    pub fn bvid(&self) -> &str {
        &self.bvid
    }

    #[cfg(target_os = "macos")]
    pub fn part_number(&self) -> u32 {
        self.part.map_or(1, NonZeroU32::get)
    }

    #[cfg(target_os = "macos")]
    pub fn web_url_at(&self, seconds: Option<u64>) -> String {
        append_query(self.web_url(), "t", seconds)
    }

    #[cfg(target_os = "macos")]
    pub fn native_url_at(&self, seconds: Option<u64>) -> String {
        append_query(self.native_url(), "start_progress", seconds.map(|value| value * 1000))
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

#[cfg(target_os = "macos")]
fn append_query(mut url: String, key: &str, value: Option<u64>) -> String {
    if let Some(value) = value {
        let separator = if url.contains('?') { '&' } else { '?' };
        use std::fmt::Write;
        let _ = write!(url, "{separator}{key}={value}");
    }
    url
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

#[cfg(target_os = "macos")]
impl Playback {
    pub fn quality_mut(&mut self) -> Option<&mut PlayerQuality> {
        self.chrome_quality.as_mut().or(self.desktop_quality.as_mut())
    }
}

pub fn quality_label(code: u16) -> &'static str {
    match code {
        6 => "240p",
        16 => "360p",
        32 => "480p",
        64 => "720p",
        74 => "720p60",
        80 => "1080p",
        112 => "1080p+",
        116 => "1080p60",
        120 => "4K",
        125 => "HDR",
        126 => "Dolby Vision",
        127 => "8K",
        129 => "HDR Vivid",
        100 => "super resolution",
        _ => "unrecognized",
    }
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
pub fn validate_options(
    targets: &[crate::adapters::TargetName],
    seed: Option<&std::path::Path>,
) -> Result<()> {
    use crate::adapters::TargetName::*;
    ensure!(
        targets
            .iter()
            .all(|name| matches!(name, Chrome | Giligili | Bilibili | Piliplus)),
        "online-play supports Chrome, GiliGili, Bilibili and PiliPlus"
    );
    ensure!(
        seed.is_none() || targets.contains(&Chrome),
        "--chrome-profile requires the Chrome target"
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
        validate_options(&[Giligili, Piliplus], None)?;
        assert!(validate_options(&[Piliplus, Safari], None).is_err());
        assert!(validate_options(&[Piliplus], Some(std::path::Path::new("test-profile"))).is_err());
        Ok(())
    }

    #[test]
    fn validates_bilibili_url_and_bvid() -> Result<()> {
        let video = Video::from_args(
            Some("https://m.bilibili.com/video/BV1GJ411x7h7/?p=2&share_source=copy#tag"),
            None,
        )?;
        assert_eq!(video.web_url(), "https://www.bilibili.com/video/BV1GJ411x7h7?p=2");
        #[cfg(target_os = "macos")]
        assert_eq!(video.native_url(), "bilibili://video/BV1GJ411x7h7?p=2");
        assert_eq!(
            Video::from_args(None, Some("bv1GJ411x7h7"))?.web_url(),
            "https://www.bilibili.com/video/BV1GJ411x7h7"
        );
        for url in [
            "http://www.bilibili.com/video/BV1GJ411x7h7",
            "https://evil.test/video/BV1GJ411x7h7",
            "https://bilibili.com.evil.test/video/BV1GJ411x7h7",
            "https://name@bilibili.com/video/BV1GJ411x7h7",
            "https://www.bilibili.com:8888/video/BV1GJ411x7h7",
            "https://www.bilibili.com/video/BV1GJ411x7h7/other",
            "https://www.bilibili.com/video/BV1GJ411x7h7?p=0",
            "https://www.bilibili.com/video/BV1GJ411x7h7?p=1&p=2",
            "https://www.bilibili.com/video/AV1234",
            "https://b23.tv/example",
        ] {
            assert!(Video::from_args(Some(url), None).is_err(), "{url}");
        }
        for bvid in ["BV123", "BV1GJ411x7h!", "BV1GJ411x7好", " BV1GJ411x7h7", "AA1GJ411x7h7"] {
            assert!(Video::from_args(None, Some(bvid)).is_err());
        }
        assert!(Video::from_args(None, None).is_err());
        assert!(
            Video::from_args(Some("https://bilibili.com/video/BV1GJ411x7h7"), Some("BV1GJ411x7h7"))
                .is_err()
        );
        Ok(())
    }
}
