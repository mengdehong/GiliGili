pub mod barcode;

use anyhow::{Context, Result};
use std::path::PathBuf;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Rate {
    pub numerator: u32,
    pub denominator: u32,
}

impl Rate {
    pub fn fps(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Media {
    pub path: PathBuf,
    pub sha256: String,
    pub ffprobe: Value,
    pub source_rate: Rate,
    pub mode: MediaMode,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaMode {
    Stamped {
        manifest: PathBuf,
        geometry: barcode::Geometry,
        frame_count: u32,
    },
    Unstamped,
}

fn video(probe: &Value) -> Result<&Value> {
    probe["streams"]
        .as_array()
        .and_then(|streams| streams.iter().find(|v| v["codec_type"] == "video"))
        .context("ffprobe did not find a video stream")
}

impl Media {
    pub fn stream_label(&self) -> Option<String> {
        let stream = video(&self.ffprobe).ok()?;
        let codec = match stream["codec_name"].as_str()? {
            "hevc" => "HEVC",
            "h264" => "H.264",
            "av1" => "AV1",
            _ => return None,
        };
        let range = match stream["color_transfer"].as_str() {
            Some("bt709") => " SDR",
            Some("smpte2084") if is_hdr10(stream) => " HDR10",
            Some("smpte2084") => " PQ",
            Some("arib-std-b67") => " HLG",
            _ => "",
        };
        Some(format!("{codec}{range}"))
    }
}
fn is_hdr10(stream: &Value) -> bool {
    stream["pix_fmt"] == "yuv420p10le"
        && stream["color_transfer"] == "smpte2084"
        && stream["color_space"] == "bt2020nc"
        && stream["color_primaries"] == "bt2020"
}
