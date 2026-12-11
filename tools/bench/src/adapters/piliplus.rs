use crate::{
    online::{OpenMethod, Video},
    platform::macos::capture,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use std::path::Path;

pub const BUNDLE: &str = "PiliPlus.app";
pub const BUNDLE_ID: &str = "com.example.piliplus";

pub fn opening_method(guided: bool) -> OpenMethod {
    if guided { OpenMethod::PiliplusGuided } else { OpenMethod::PiliplusAxSearch }
}

pub fn reject_local_playback() -> Result<()> {
    bail!("PiliPlus does not open standalone local MP4 files; its offline player only opens its own cached videos")
}

pub fn open(helper: &Path, pid: i32, video: &Video) -> Result<()> {
    capture::probe(helper, "piliplus-open", pid, [video.web_url()]).map(|_| ())
}

pub fn position(helper: &Path, pid: i32) -> Result<Option<f64>> {
    let result = capture::probe(helper, "piliplus-position", pid, [])?;
    Ok(if result.trim().is_empty() { None } else { Some(result.trim().parse()?) })
}

#[derive(Debug, Deserialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub quality: Option<u16>,
}

pub fn video_info(helper: &Path, pid: i32, window: u32) -> Result<VideoInfo> {
    let result = capture::probe(helper, "piliplus-video-info", pid, [window.to_string()])?;
    Ok(serde_json::from_str(&result)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_standalone_local_media() {
        let failure = reject_local_playback().unwrap_err();
        assert!(failure.to_string().contains("standalone local MP4"));
    }
}
