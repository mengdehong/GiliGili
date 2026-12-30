pub mod media;
pub mod metrics;
pub mod process;

use anyhow::{Context, Result, ensure};
use chrono::Local;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt, fs,
    io::Read,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum TargetName {
    Giligili,
    Bilibili,
    Chrome,
    Safari,
    Piliplus,
    Custom,
}

impl fmt::Display for TargetName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Giligili => "giligili",
            Self::Bilibili => "bilibili",
            Self::Chrome => "chrome",
            Self::Safari => "safari",
            Self::Piliplus => "piliplus",
            Self::Custom => "custom",
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AppTarget {
    pub name: TargetName,
    pub path: PathBuf,
    pub executable: PathBuf,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    pub build: Option<String>,
    pub architectures: Vec<String>,
    pub kind: TargetKind,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Bundle,
    Executable,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DanmakuState {
    #[serde(rename = "false")]
    Off,
    #[serde(rename = "mixed")]
    Reduced,
    #[serde(rename = "true")]
    On,
}

#[cfg(target_os = "macos")]
pub fn path_override(value: &str) -> Result<(TargetName, PathBuf), String> {
    let (name, path) = value.split_once('=').ok_or("expected NAME=PATH")?;
    if path.trim().is_empty() {
        return Err("override path cannot be empty".into());
    }
    Ok((TargetName::from_str(name, false)?, PathBuf::from(path)))
}

#[cfg(any(target_os = "macos", test))]
const WEB_ORIGIN: &str = "https://www.bilibili.com";

#[derive(Debug, Deserialize, Serialize)]
pub struct Video {
    bvid: String,
    part: Option<NonZeroU32>,
}

impl Video {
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

pub fn package_mb(package: &Path) -> Result<f64> {
    let package = package
        .metadata()
        .with_context(|| format!("读取 {}", package.display()))?;
    ensure!(package.is_file(), "安装包必须是文件");
    ensure!(package.len() > 0, "安装包不能为空");
    Ok(metrics::megabytes(package.len()))
}

pub fn validate_profile(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    ensure!(!trimmed.is_empty(), "配置档名称不能为空");
    ensure!(
        !trimmed.starts_with('.')
            && !trimmed.contains("..")
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')),
        "无效的配置档名称：{name}"
    );
    Ok(trimmed)
}

pub fn cli_profile(value: &str) -> Result<String, String> {
    if value.len() <= 64 && validate_profile(value).is_ok_and(|name| name == value) {
        Ok(value.into())
    } else {
        Err("invalid_profile_name".into())
    }
}

pub fn nonnegative(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|&s| {
            Duration::try_from_secs_f64(s).is_ok_and(|d| Instant::now().checked_add(d).is_some())
        })
        .ok_or_else(|| "invalid duration".into())
}

pub fn positive(value: &str) -> Result<f64, String> {
    nonnegative(value).and_then(|s| {
        if s >= 1e-9 {
            Ok(s)
        } else {
            Err("duration must be positive".into())
        }
    })
}

pub fn read_command(cmd: &mut Command) -> Result<String> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "{cmd:?} 执行失败，{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

pub fn app_version() -> String {
    let manifest = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"));
    fs::read_to_string(manifest)
        .ok()
        .and_then(|text| parse_workspace_version(&text))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

fn parse_workspace_version(manifest: &str) -> Option<String> {
    let mut in_section = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == "[workspace.package]";
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "version"
        {
            return v
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(str::to_owned);
        }
    }
    None
}

pub fn git_commit() -> Result<String> {
    let mut commit = read_command(Command::new("git").args(["rev-parse", "HEAD"]))?;
    if !read_command(Command::new("git").args(["status", "--porcelain"]))?.is_empty() {
        commit.push_str("-dirty");
    }
    Ok(commit)
}

pub fn now_timestamp() -> String {
    Local::now().format("%Y-%m-%d-%H%M%S").to_string()
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("打开 {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn stderr_tail(path: &Path) -> String {
    fs::read_to_string(path)
        .ok()
        .map(|text| {
            text.lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn reads_app_version_from_root_workspace_manifest() {
        let ver = app_version();
        assert!(!ver.is_empty());
        assert_ne!(ver, "0.1.0");
        assert_eq!(
            parse_workspace_version("[workspace.package]\nversion = \"0.2.0-preview.1\"\n"),
            Some("0.2.0-preview.1".into())
        );
    }
}
