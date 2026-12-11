use crate::{
    local::OfflineCache,
    online::{OpenMethod, Video},
    platform::macos::capture,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{fs::File, path::Path, process::Command};

pub const BUNDLE: &str = "PiliPlus.app";
pub const BUNDLE_ID: &str = "com.example.piliplus";

pub fn opening_method(guided: bool) -> OpenMethod {
    if guided {
        OpenMethod::PiliplusGuided
    } else {
        OpenMethod::PiliplusAxSearch
    }
}

#[derive(Deserialize)]
struct Entry {
    title: String,
    bvid: String,
    prefered_video_quality: u16,
    type_tag: String,
    page_data: Part,
}

#[derive(Deserialize)]
struct Part {
    cid: u64,
    part: String,
}

pub fn offline_cache(directory: &Path, media: &Path) -> Result<OfflineCache> {
    let directory = directory
        .canonicalize()
        .context("resolve PiliPlus cache entry directory")?;
    let entry: Entry = serde_json::from_reader(File::open(directory.join("entry.json"))?)
        .context("read PiliPlus cache entry")?;
    let quality = entry.prefered_video_quality;
    ensure!(
        quality > 0
            && entry.type_tag.parse::<u16>().ok() == Some(quality)
            && entry.page_data.cid > 0
            && !entry.title.trim().is_empty()
            && !entry.page_data.part.trim().is_empty()
            && entry.bvid.len() == 12
            && entry.bvid.starts_with("BV")
            && entry.bvid.bytes().all(|byte| byte.is_ascii_alphanumeric()),
        "PiliPlus cache entry has invalid identity or quality"
    );
    let source = directory.join(quality.to_string());
    let video_path = source.join("video.m4s").canonicalize().context("locate cached video")?;
    let audio_path = source.join("audio.m4s");
    let audio_path = audio_path.is_file().then(|| audio_path.canonicalize()).transpose()?;
    let video_packets_verified = verify_packets(&video_path, media, "v:0")?;
    let audio_packets_verified = audio_path
        .as_ref()
        .map(|audio| verify_packets(audio, media, "a:0"))
        .transpose()?;
    Ok(OfflineCache {
        title: entry.title,
        part_title: entry.page_data.part,
        bvid: entry.bvid,
        cid: entry.page_data.cid,
        quality,
        video_path,
        audio_path,
        video_packets_verified,
        audio_packets_verified,
    })
}

fn packet_hashes(path: &Path, stream: &str) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Probe {
        packets: Vec<Packet>,
    }
    #[derive(Deserialize)]
    struct Packet {
        data_hash: String,
    }
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            stream,
            "-show_packets",
            "-show_data_hash",
            "SHA256",
            "-show_entries",
            "packet=data_hash",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .output()
        .context("run ffprobe compressed packet verification")?;
    ensure!(output.status.success(), "ffprobe could not hash compressed media packets");
    let probe: Probe = serde_json::from_slice(&output.stdout).context("read packet hash sequence")?;
    Ok(probe.packets.into_iter().map(|packet| packet.data_hash).collect())
}

fn verify_packets(source: &Path, remux: &Path, stream: &str) -> Result<usize> {
    let source = packet_hashes(source, stream)?;
    let remux = packet_hashes(remux, stream)?;
    same_packets(&source, &remux)
}

fn same_packets<T: Eq>(source: &[T], remux: &[T]) -> Result<usize> {
    ensure!(
        !source.is_empty() && source == remux,
        "remux compressed packets differ from the PiliPlus cache"
    );
    Ok(source.len())
}

pub fn prepare_offline(helper: &Path, pid: i32, cache: &OfflineCache) -> Result<()> {
    capture::probe(
        helper,
        "piliplus-offline-prepare",
        pid,
        [cache.title.clone(), cache.part_title.clone()],
    )
    .map(|_| ())
}

pub fn play_prepared_offline(helper: &Path, pid: i32, cache: &OfflineCache) -> Result<u64> {
    Ok(
        capture::probe(helper, "piliplus-offline-play", pid, [cache.part_title.clone()])?
            .trim()
            .parse()?,
    )
}

pub fn open_offline(helper: &Path, pid: i32, cache: &OfflineCache) -> Result<u64> {
    Ok(capture::probe(
        helper,
        "piliplus-offline",
        pid,
        [cache.title.clone(), cache.part_title.clone()],
    )?
    .trim()
    .parse()?)
}

pub fn owns_cache_files(pid: i32, cache: &OfflineCache) -> Result<bool> {
    let paths = std::iter::once(&cache.video_path)
        .chain(cache.audio_path.iter())
        .collect::<Vec<_>>();
    let output = Command::new("/usr/sbin/lsof")
        .args(["-a", "-p", &pid.to_string(), "-Fn"])
        .args(&paths)
        .output()
        .context("observe PiliPlus cache file descriptors")?;
    let stdout = String::from_utf8(output.stdout).context("read cache file descriptor paths")?;
    Ok(output.status.success()
        && paths.iter().all(|path| {
            stdout
                .lines()
                .filter_map(|line| line.strip_prefix('n'))
                .any(|name| Path::new(name) == *path)
        }))
}

pub fn open(helper: &Path, pid: i32, video: &Video) -> Result<()> {
    capture::probe(helper, "piliplus-open", pid, [video.web_url()]).map(|_| ())
}

pub fn position(helper: &Path, pid: i32, window: u32) -> Result<Option<f64>> {
    let result = capture::probe(helper, "piliplus-position", pid, [window.to_string()])?;
    Ok(if result.trim().is_empty() {
        None
    } else {
        Some(result.trim().parse()?)
    })
}

#[derive(Debug, Deserialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub quality: Option<u16>,
    pub codec: Option<String>,
    pub hardware_decoder: Option<String>,
}

pub fn video_info(helper: &Path, pid: i32, window: u32) -> Result<VideoInfo> {
    let result = capture::probe(helper, "piliplus-video-info", pid, [window.to_string()])?;
    Ok(serde_json::from_str(&result)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_ordered_nonempty_packet_sequences() -> Result<()> {
        assert_eq!(same_packets(&[1, 2, 1], &[1, 2, 1])?, 3);
        assert!(same_packets(&[1, 2], &[2, 1]).is_err());
        assert!(same_packets(&[1, 2], &[1]).is_err());
        assert!(same_packets::<u8>(&[], &[]).is_err());
        Ok(())
    }
}
