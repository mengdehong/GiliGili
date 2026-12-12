use crate::online::Video;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::time::Duration;

pub struct PublicVideo {
    pub title: String,
    pub duration: f64,
}

#[derive(Deserialize)]
struct Reply {
    code: i64,
    data: Option<Detail>,
}

#[derive(Deserialize)]
struct Detail {
    title: String,
    duration: f64,
    pages: Option<Vec<Part>>,
}

#[derive(Deserialize)]
struct Part {
    page: u32,
    duration: f64,
}

impl Reply {
    fn select(self, part: u32) -> Result<PublicVideo> {
        ensure!(self.code == 0, "public video request failed (code {})", self.code);
        let video = self.data.context("missing public video data")?;
        ensure!(!video.title.trim().is_empty(), "empty public video title");
        let pages = video.pages.unwrap_or_default();
        let duration = if pages.is_empty() && part == 1 {
            video.duration
        } else {
            pages
                .iter()
                .find(|p| p.page == part)
                .context("missing requested video part")?
                .duration
        };
        ensure!(duration.is_finite() && duration > 0.0, "invalid public video duration");
        Ok(PublicVideo { title: video.title, duration })
    }
}

pub fn public_video(video: &Video) -> Result<PublicVideo> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(7))
        .build()?;
    client
        .get("https://api.bilibili.com/x/web-interface/view")
        .query(&[("bvid", video.bvid())])
        .send()?
        .error_for_status()?
        .json::<Reply>()?
        .select(video.part_number())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_by_page_and_never_substitutes_total_duration_for_missing_parts() -> Result<()> {
        let detail = || {
            serde_json::from_str::<Reply>(
                r#"{"code":0,"data":{"title":"video","duration":30,"pages":[{"page":2,"duration":12}]}}"#,
            )
        };
        assert_eq!(detail()?.select(2)?.duration, 12.0);
        assert!(detail()?.select(1).is_err());
        let single =
            || serde_json::from_str::<Reply>(r#"{"code":0,"data":{"title":"video","duration":30}}"#);
        assert_eq!(single()?.select(1)?.duration, 30.0);
        assert!(single()?.select(2).is_err());
        Ok(())
    }
}
