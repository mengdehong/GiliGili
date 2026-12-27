#[cfg(target_os = "macos")]
mod player;
#[cfg(target_os = "macos")]
pub mod playback;

#[cfg(any(target_os = "macos", target_os = "linux", test))]
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[cfg(any(target_os = "macos", test))]
const WEB_ORIGIN: &str = "https://www.bilibili.com";

#[derive(Debug, Deserialize, Serialize)]
pub struct Video {
    bvid: String,
    part: Option<NonZeroU32>,
}

impl Video {
    #[cfg(any(target_os = "macos", target_os = "linux", test))]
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

    #[cfg(any(target_os = "macos", test))]
    pub fn web_url(&self) -> String {
        self.url(WEB_ORIGIN)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn native_url(&self) -> String {
        let mut url = format!("bilibili://video/{}", self.bvid);
        if let Some(part) = self.part {
            url.push_str(&format!("?p={part}"));
        }
        url
    }

    #[cfg(any(target_os = "macos", test))]
    fn url(&self, origin: &str) -> String {
        let mut url = format!("{origin}/video/{}", self.bvid);
        if let Some(part) = self.part {
            url.push_str(&format!("?p={part}"));
        }
        url
    }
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
