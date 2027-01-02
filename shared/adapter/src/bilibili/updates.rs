mod parallel;

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, Write},
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::updates::{
    DownloadOutcome, DownloadProgress, Package, PackageKind, Release, UpdateChannel, UpdatePlatform,
    Updates,
};
use reqwest::{StatusCode, blocking::Response, header};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use super::{
    Api,
    network::{HttpError, ResponseRead, UpdateRequests, public_url},
};

const REPOSITORY: &str = "mengdehong/GiliGili";
const ORANGE_ORIGIN: &str = "https://orange.giligili.wenmou.top:8443";
const MIRROR_ORIGIN: &str = "https://download.giligili.wenmou.top";
const MANIFEST_SCHEMA: u32 = 1;
const RELEASE_LIMIT: u64 = 1024 * 1024;
const PACKAGE_LIMIT: u64 = 1024 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Deserialize)]
struct UpdateManifest {
    schema: u32,
    platform: UpdatePlatform,
    channel: UpdateChannel,
    version: String,
    tag: String,
    build: Option<u64>,
    notes_url: String,
    packages: BTreeMap<String, ManifestPackage>,
}

#[derive(Deserialize)]
struct ManifestPackage {
    name: String,
    url: String,
    size: u64,
    sha256: String,
}

impl UpdateManifest {
    fn into_release(
        mut self,
        expected_platform: UpdatePlatform,
        expected_channel: UpdateChannel,
        package: Option<PackageKind>,
    ) -> Result<Release, String> {
        if self.schema != MANIFEST_SCHEMA
            || self.platform != expected_platform
            || self.channel != expected_channel
        {
            return Err("更新清单与当前平台或渠道不匹配。".into());
        }
        let version = Version::parse(&self.version).map_err(|_| "更新清单返回了无效的版本号。")?;
        if UpdateChannel::for_version(&version) != Some(expected_channel)
            || self.tag != format!("v{version}")
        {
            return Err("更新清单的版本与标签不一致。".into());
        }
        let expected_notes = format!("https://github.com/{REPOSITORY}/releases/tag/{}", self.tag);
        if self.notes_url != expected_notes {
            return Err("更新清单的更新日志地址无效。".into());
        }
        let notes_url = Url::parse(&self.notes_url).map_err(|_| "更新日志地址无效。")?;
        let package = match package {
            Some(kind) => {
                if kind.platform() != expected_platform {
                    return Err("安装包类型与当前平台不匹配。".into());
                }
                let entry = self
                    .packages
                    .remove(kind.manifest_key())
                    .or_else(|| self.packages.into_values().find(|item| item.name == kind.asset_name()));
                if entry.as_ref().is_some_and(|item| item.name != kind.asset_name()) {
                    return Err("更新包与当前平台或架构不匹配。".into());
                }
                entry
                    .map(|item| parse_package(&self.tag, &item.name, &item.url, item.size, &item.sha256))
                    .transpose()?
                    .map(Box::new)
            }
            None => None,
        };
        Ok(Release { version, build: self.build, notes_url, package })
    }
}

fn parse_package(
    tag: &str,
    name: &str,
    download_url: &str,
    size: u64,
    sha256_hex: &str,
) -> Result<Package, String> {
    let url = Url::parse(download_url).map_err(|_| "安装包下载地址无效。")?;
    let path = format!("/{REPOSITORY}/releases/download/{tag}/{name}");
    if !public_url(&url)
        || url.host_str() != Some("github.com")
        || url.path() != path
        || url.query().is_some()
        || !(1..=PACKAGE_LIMIT).contains(&size)
    {
        return Err("发布源返回了无效的安装包信息。".into());
    }
    if sha256_hex.len() != 64 {
        return Err("安装包缺少有效的 SHA-256 校验值。".into());
    }
    let mut sha256 = [0; 32];
    for (index, byte) in sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(sha256_hex.get(index * 2..index * 2 + 2).unwrap_or_default(), 16)
            .map_err(|_| "安装包的 SHA-256 校验值无效。")?;
    }
    Ok(Package { url, size, sha256 })
}

fn asset_belongs_to_platform(name: &str, platform: UpdatePlatform) -> bool {
    match platform {
        UpdatePlatform::Desktop => {
            name.starts_with("giligili-linux-")
                || name.starts_with("giligili-macos-")
                || name.starts_with("giligili-windows-")
                || name.starts_with("giligili-arch-")
        }
        UpdatePlatform::Android => {
            name == PackageKind::AndroidArm64Apk.asset_name() || name.starts_with("giligili-android-")
        }
        UpdatePlatform::Ios => name.starts_with("giligili-ios-"),
        UpdatePlatform::Tvos => name.starts_with("giligili-tvos-"),
    }
}

#[derive(Deserialize)]
struct ReleaseResponse {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

impl ReleaseResponse {
    fn channel(&self) -> Option<UpdateChannel> {
        let version = Version::parse(self.tag_name.strip_prefix('v')?).ok()?;
        let channel = UpdateChannel::for_version(&version)?;
        (!self.draft && self.prerelease == (channel == UpdateChannel::Preview)).then_some(channel)
    }

    fn matches_platform(&self, platform: UpdatePlatform, package: Option<PackageKind>) -> bool {
        match package {
            Some(kind) => self
                .assets
                .iter()
                .any(|asset| asset.name == kind.asset_name() && asset.state == "uploaded"),
            None => self.assets.iter().any(|asset| {
                asset.state == "uploaded" && asset_belongs_to_platform(&asset.name, platform)
            }),
        }
    }

    fn into_release(self, package: Option<PackageKind>) -> Result<Release, String> {
        let tag = &self.tag_name;
        let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))
            .map_err(|_| "发布源返回了无效的版本号。")?;
        let notes_url = Url::parse(&format!("https://github.com/{REPOSITORY}/releases/tag/{tag}"))
            .map_err(|_| "更新日志地址无效。")?;
        let package = package
            .and_then(|kind| {
                self.assets
                    .into_iter()
                    .find(|asset| asset.name == kind.asset_name() && asset.state == "uploaded")
            })
            .map(|asset| asset.package(tag))
            .transpose()?
            .map(Box::new);
        Ok(Release { version, build: None, notes_url, package })
    }
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

impl Asset {
    fn package(self, tag: &str) -> Result<Package, String> {
        let digest = self
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .ok_or("安装包缺少有效的 SHA-256 校验值。")?;
        parse_package(tag, &self.name, &self.browser_download_url, self.size, digest)
    }
}

fn fetch_manifest(
    requests: &UpdateRequests,
    platform: UpdatePlatform,
    channel: UpdateChannel,
    package: Option<PackageKind>,
) -> Option<Release> {
    for origin in [MIRROR_ORIGIN, ORANGE_ORIGIN] {
        let Ok(url) =
            Url::parse(&format!("{origin}/updates/{}/{}.json", platform.as_str(), channel.as_str()))
        else {
            continue;
        };
        let Ok(request) = requests.get(url) else {
            continue;
        };
        let Ok(mut response) = request
            .no_retry()
            .header(header::CACHE_CONTROL, "no-cache")
            .call_allow_not_found()
        else {
            continue;
        };
        if response.status() == StatusCode::NOT_FOUND {
            continue;
        }
        let Ok(manifest) = response.read_json_limited::<UpdateManifest>(RELEASE_LIMIT) else {
            continue;
        };
        if let Ok(release) = manifest.into_release(platform, channel, package) {
            return Some(release);
        }
    }
    None
}

fn resolve_releases(
    platform: UpdatePlatform,
    channel: UpdateChannel,
    package: Option<PackageKind>,
    manifest: impl Fn(UpdateChannel) -> Option<Release>,
    latest: impl FnOnce() -> Result<Option<ReleaseResponse>, String>,
    recent: impl FnOnce() -> Result<Vec<ReleaseResponse>, String>,
) -> Result<Vec<Release>, String> {
    let mut stable = manifest(UpdateChannel::Stable);
    let preview = match channel {
        UpdateChannel::Stable => None,
        UpdateChannel::Preview => manifest(channel).filter(|release| release.package.is_some()),
    };
    let need_preview = channel == UpdateChannel::Preview && preview.is_none();
    let mut releases = Vec::new();
    if stable.is_none()
        && let Some(release) = latest()?
    {
        if release.channel() != Some(UpdateChannel::Stable) {
            return Err("发布源返回了无效的正式版本。".into());
        }
        if release.matches_platform(platform, package) {
            stable = Some(release.into_release(package)?);
        }
    }
    if stable.is_none() || need_preview {
        for release in recent()? {
            match release.channel() {
                Some(UpdateChannel::Stable)
                    if stable.is_none() && release.matches_platform(platform, package) =>
                {
                    stable = Some(release.into_release(package)?);
                }
                Some(UpdateChannel::Preview)
                    if need_preview && release.matches_platform(platform, package) =>
                {
                    releases.push(release.into_release(package)?);
                }
                _ => {}
            }
        }
    }
    releases.extend(preview);
    releases.extend(stable);
    Ok(releases)
}

fn component_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}")
}

pub fn component_package(tag: &str, name: &str, size: u64, sha256: &str) -> Result<Package, String> {
    parse_package(tag, name, &component_url(tag, name), size, sha256)
}

impl Updates for Api {
    fn download_component(&self, tag: &str, name: &str) -> Result<Box<dyn Read>, String> {
        let requests = self.transport.update_requests()?;
        let url = Url::parse(&component_url(tag, name)).map_err(|_| "组件下载地址无效。")?;
        let response = Source::GitHub(url).request(&requests, None, Duration::from_secs(120))?;
        if response.status() != StatusCode::OK {
            return Err(HttpError::StatusCode(response.status().as_u16()).to_string());
        }
        Ok(Box::new(response))
    }

    fn releases(
        &self,
        platform: UpdatePlatform,
        channel: UpdateChannel,
        package: Option<PackageKind>,
    ) -> Result<Vec<Release>, String> {
        let requests = self.transport.update_requests()?;
        let fetch = |suffix: &str| {
            let url = Url::parse(&format!("https://api.github.com/repos/{REPOSITORY}/releases{suffix}"))
                .map_err(|_| "发布源地址无效。".to_string())?;
            requests
                .get(url)
                .map(|request| request.header("Accept", "application/vnd.github+json"))
        };
        resolve_releases(
            platform,
            channel,
            package,
            |channel| fetch_manifest(&requests, platform, channel, package),
            || {
                let mut response =
                    fetch("/latest")?.call_allow_not_found().map_err(|e| e.to_string())?;
                if response.status() == StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                response
                    .read_json_limited(RELEASE_LIMIT)
                    .map(Some)
                    .map_err(|e| e.to_string())
            },
            || {
                fetch("?per_page=20")?
                    .call()
                    .map_err(|e| e.to_string())?
                    .read_json_limited(RELEASE_LIMIT)
                    .map_err(|e| e.to_string())
            },
        )
    }

    fn download_update(
        &self,
        package: &Package,
        output: &mut File,
        cache: &std::path::Path,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<DownloadOutcome, String> {
        if cancelled() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let requests = self.transport.update_requests()?;
        let sources = package_sources(&package.url)?;
        let cache =
            parallel::Cache::open(cache, package).map_err(|e| format!("无法打开更新缓存。{e}"))?;
        let result = download_package(
            &sources,
            package,
            &cache,
            output,
            cancelled,
            progress,
            move |source, range, timeout| source.request(&requests, range, timeout),
        );
        if matches!(result, Ok(DownloadOutcome::Verified)) {
            let _ = cache.clear();
        }
        result
    }
}

fn download_package(
    sources: &[Source],
    package: &Package,
    cache: &parallel::Cache,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    open: impl Fn(&Source, Option<&str>, Duration) -> Result<Response, String> + Send + Sync + 'static,
) -> Result<DownloadOutcome, String> {
    reset_output(output).map_err(|e| format!("无法重置安装包。{e}"))?;
    let open = Arc::new(open);
    let ranges = open.clone();
    let fallback = match parallel::download(
        sources,
        package,
        cache,
        output,
        cancelled,
        progress,
        move |source, range, timeout| ranges(source, Some(range), timeout),
    ) {
        Ok(parallel::Transfer::Finished(outcome)) => return Ok(outcome),
        Ok(parallel::Transfer::Single(indices)) => indices,
        Err(DownloadError::File(error)) => return Err(format!("无法读写安装包。{error}")),
        Err(DownloadError::Source(error)) => return Err(error),
        Err(DownloadError::Corrupt(_)) => (0..sources.len()).collect(),
    };
    download_from_sources(
        fallback.iter().map(|&i| &sources[i]),
        output,
        cancelled,
        progress,
        |source, output, progress| {
            if cancelled() {
                return Ok(DownloadOutcome::Cancelled);
            }
            let response = open(source, None, DOWNLOAD_TIMEOUT).map_err(DownloadError::Source)?;
            if response.status() != StatusCode::OK {
                return Err(DownloadError::Source(
                    HttpError::StatusCode(response.status().as_u16()).to_string(),
                ));
            }
            if response.content_length().is_some_and(|size| size != package.size) {
                return Err(DownloadError::Source("安装包大小与发布信息不符。".into()));
            }
            progress(DownloadProgress::Starting { received: 0 });
            copy_verified(response, package, output, cancelled, progress)
        },
    )
}

#[derive(Clone)]
enum Source {
    GitHub(Url),
    Cloudflare(Url),
    Orange(Url),
}

impl Source {
    fn name(&self) -> &'static str {
        match self {
            Self::GitHub(_) => "GitHub",
            Self::Cloudflare(_) => "Cloudflare R2",
            Self::Orange(_) => "新加坡直连",
        }
    }

    fn request(
        &self,
        requests: &UpdateRequests,
        range: Option<&str>,
        timeout: Duration,
    ) -> Result<Response, String> {
        let request = |url: Url, timeout: Option<Duration>| {
            let mut request = requests
                .get(url)?
                .no_retry()
                .header(header::ACCEPT_ENCODING, "identity");
            if let Some(timeout) = timeout {
                request = request.timeout(timeout);
            }
            if let Some(range) = range {
                request = request.header(header::RANGE, range);
            }
            if range.is_some() {
                request.update_response()
            } else {
                request.call()
            }
            .map_err(|error| error.to_string())
        };
        let start = Instant::now();
        let response = match self {
            Self::GitHub(url) => request(url.clone(), range.map(|_| timeout)),
            Self::Cloudflare(url) | Self::Orange(url) => request(url.clone(), Some(timeout)),
        }?;
        if !matches!(self, Self::GitHub(_)) || !response.status().is_redirection() {
            return Ok(response);
        }
        let url = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Url::parse(value).ok())
            .filter(|url| {
                public_url(url) && url.host_str() == Some("release-assets.githubusercontent.com")
            })
            .ok_or("安装包下载地址无效。")?;
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(HttpError::Timeout.to_string());
        }
        request(url, Some(remaining))
    }
}

fn package_sources(url: &Url) -> Result<Vec<Source>, String> {
    let path = url
        .path()
        .strip_prefix(&format!("/{REPOSITORY}/releases/download/"))
        .ok_or("安装包下载地址无效。")?;
    let version = path
        .strip_prefix('v')
        .and_then(|path| path.split_once('/'))
        .and_then(|(version, _)| Version::parse(version).ok())
        .ok_or("安装包版本号无效。")?;
    if !version.pre.is_empty() {
        return Ok(vec![Source::GitHub(url.clone())]);
    }
    let mirror = |origin: &str| {
        Url::parse(&format!("{origin}/releases/{path}")).map_err(|_| "镜像下载地址无效。".to_string())
    };
    Ok(vec![
        Source::GitHub(url.clone()),
        Source::Cloudflare(mirror(MIRROR_ORIGIN)?),
        Source::Orange(mirror(ORANGE_ORIGIN)?),
    ])
}

fn reset_output(output: &mut File) -> io::Result<()> {
    output.set_len(0)?;
    output.rewind()
}

fn download_from_sources<'a>(
    sources: impl IntoIterator<Item = &'a Source>,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    mut transfer: impl FnMut(
        &Source,
        &mut File,
        &mut dyn FnMut(DownloadProgress),
    ) -> Result<DownloadOutcome, DownloadError>,
) -> Result<DownloadOutcome, String> {
    let mut failures = Vec::new();
    for source in sources {
        if cancelled() {
            return Ok(DownloadOutcome::Cancelled);
        }
        reset_output(output).map_err(|error| format!("无法重置安装包。{error}"))?;

        match transfer(source, output, progress) {
            Ok(outcome) => return Ok(outcome),
            Err(DownloadError::File(error)) => return Err(format!("无法读写安装包。{error}")),
            Err(DownloadError::Source(error)) => {
                failures.push(format!("{}：{error}", source.name()));
            }
            Err(DownloadError::Corrupt(error)) => {
                failures.push(format!("{}：{error}", source.name()));
                progress(DownloadProgress::Starting { received: 0 });
            }
        }
    }
    Err(failures.join(" "))
}

#[derive(Debug)]
enum DownloadError {
    Corrupt(String),
    Source(String),
    File(io::Error),
}

fn copy_verified(
    input: impl Read,
    package: &Package,
    output: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
) -> Result<DownloadOutcome, DownloadError> {
    let mut input = input.take(package.size + 1);
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        if cancelled() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let count = input.read(&mut buffer);
        if cancelled() {
            return Ok(DownloadOutcome::Cancelled);
        }
        let count = count.map_err(|error| DownloadError::Source(HttpError::from(error).to_string()))?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > package.size {
            return Err(DownloadError::Source("安装包大小与发布信息不符。".into()));
        }
        let chunk = &buffer[..count];
        output.write_all(chunk).map_err(DownloadError::File)?;
        hash.update(chunk);
        progress(DownloadProgress::Downloading { received: bytes });
    }
    if bytes != package.size {
        return Err(DownloadError::Source("安装包大小与发布信息不符。".into()));
    }
    progress(DownloadProgress::Verifying);
    if cancelled() {
        return Ok(DownloadOutcome::Cancelled);
    }
    verify_digest(hash, package)
}

fn verify_digest(hash: Sha256, package: &Package) -> Result<DownloadOutcome, DownloadError> {
    let digest: [u8; 32] = hash.finalize().into();
    if digest != package.sha256 {
        return Err(DownloadError::Corrupt("安装包 SHA-256 校验失败。".into()));
    }
    Ok(DownloadOutcome::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_channel_requires_consistent_public_metadata() {
        let mut release = ReleaseResponse {
            tag_name: "v1.2.3-preview.42".into(),
            draft: false,
            prerelease: true,
            assets: vec![],
        };
        assert_eq!(release.channel(), Some(UpdateChannel::Preview));
        release.draft = true;
        assert_eq!(release.channel(), None);
        release.draft = false;
        release.prerelease = false;
        assert_eq!(release.channel(), None);
        release.tag_name = "v1.2.3".into();
        assert_eq!(release.channel(), Some(UpdateChannel::Stable));
        release.prerelease = true;
        assert_eq!(release.channel(), None);
    }

    #[test]
    fn release_notes_keep_the_exact_tag_without_a_package() {
        let release = ReleaseResponse {
            draft: false,
            prerelease: false,
            tag_name: "v1.2.3+build.4".into(),
            assets: Vec::new(),
        }
        .into_release(None)
        .unwrap();
        assert_eq!(release.version.to_string(), "1.2.3+build.4");
        assert_eq!(
            release.notes_url.as_str(),
            "https://github.com/mengdehong/GiliGili/releases/tag/v1.2.3+build.4"
        );
        assert!(release.package.is_none());
    }

    #[test]
    fn preview_packages_only_use_github() {
        let url = Url::parse(&format!(
            "https://github.com/{REPOSITORY}/releases/download/v1.2.3-preview.42/giligili-windows-x64.exe"
        ))
        .unwrap();
        let sources = package_sources(&url).unwrap();
        assert!(matches!(sources.as_slice(), [Source::GitHub(source)] if source == &url));
    }

    #[test]
    fn mirror_url_preserves_the_release_tag_and_asset_name() {
        let tag = "v1.2.3+build.4";
        let packages = [
            (PackageKind::DmgArm64, "giligili-macos-arm64.dmg"),
            (PackageKind::DmgX64, "giligili-macos-x64.dmg"),
            (PackageKind::AppImageArm64, "giligili-linux-arm64.AppImage"),
            (PackageKind::AppImageX64, "giligili-linux-x64.AppImage"),
            (PackageKind::WindowsArm64, "giligili-windows-arm64.exe"),
            (PackageKind::WindowsX64, "giligili-windows-x64.exe"),
            (PackageKind::WindowsPortableX64, "giligili-windows-x64.portable.zip"),
            (PackageKind::WindowsPortableArm64, "giligili-windows-arm64.portable.zip"),
            (PackageKind::AndroidArm64Apk, "giligili-android.apk"),
            (PackageKind::AndroidTvArm64Apk, "giligili-android-tv.apk"),
        ];
        for (kind, expected) in packages {
            let release = ReleaseResponse {
                draft: false,
                prerelease: false,
                tag_name: tag.into(),
                assets: packages
                    .map(|(_, name)| Asset {
                        name: name.into(),
                        state: "uploaded".into(),
                        size: 5,
                        digest: Some(format!(
                            "sha256:{}",
                            crate::bilibili::wire::hex(&Sha256::digest(b"hello"))
                        )),
                        browser_download_url: format!(
                            "https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
                        ),
                    })
                    .into(),
            }
            .into_release(Some(kind))
            .unwrap();
            let package = release.package.unwrap();
            let sources = package_sources(&package.url).unwrap();
            let [
                Source::GitHub(_),
                Source::Cloudflare(cloudflare),
                Source::Orange(orange),
            ] = sources.as_slice()
            else {
                panic!()
            };
            assert_eq!(
                orange.as_str(),
                format!("https://orange.giligili.wenmou.top:8443/releases/v1.2.3+build.4/{expected}")
            );
            assert_eq!(
                cloudflare.as_str(),
                format!("https://download.giligili.wenmou.top/releases/v1.2.3+build.4/{expected}")
            );
        }
    }

    fn staged_download<R: Read>(
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(DownloadProgress),
        mut open: impl FnMut(&Source) -> Result<R, String>,
    ) -> (DownloadOutcome, Vec<u8>) {
        let github = Url::parse("https://github.com/package").unwrap();
        let mirror = Url::parse(&format!("{MIRROR_ORIGIN}/releases/package")).unwrap();
        let package = Package {
            url: github.clone(),
            size: 5,
            sha256: Sha256::digest(b"hello").into(),
        };
        let sources = [Source::Cloudflare(mirror), Source::GitHub(github)];
        let (result, staged) = with_staging(|output| {
            download_from_sources(&sources, output, cancelled, progress, |source, output, progress| {
                let input = open(source).map_err(DownloadError::Source)?;
                copy_verified(input, &package, output, cancelled, progress)
            })
        });
        (result.unwrap(), staged)
    }

    pub(super) fn with_staging<T>(run: impl FnOnce(&mut File) -> T) -> (T, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let staging_path = dir.path().join("staging");
        let mut output = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&staging_path)
            .unwrap();
        let result = run(&mut output);
        drop(output);
        let staged = std::fs::read(&staging_path).unwrap();
        (result, staged)
    }

    #[test]
    fn cancellation_stops_writes_and_skips_the_other_source() {
        use std::cell::Cell;

        for stop in [
            DownloadProgress::Downloading { received: 2 },
            DownloadProgress::Verifying,
            DownloadProgress::Starting { received: 0 },
        ] {
            let cancelled = Cell::new(false);
            let mut opened = 0;
            let (outcome, bytes) = staged_download(
                &|| cancelled.get(),
                &mut |event| {
                    assert!(!cancelled.get());
                    cancelled.set(event == stop);
                },
                |_| {
                    opened += 1;
                    Ok(b"he".as_slice().chain(b"llx".as_slice()))
                },
            );
            assert_eq!(outcome, DownloadOutcome::Cancelled);
            assert_eq!(opened, 1);
            if matches!(stop, DownloadProgress::Downloading { .. }) {
                assert_eq!(bytes, b"he");
            }
        }
    }

    #[test]
    fn a_corrupt_download_is_restarted_with_the_other_source() {
        let mut progress = Vec::new();
        let (outcome, staged) =
            staged_download(&|| false, &mut |event| progress.push(event), |source| {
                Ok(match source {
                    Source::Cloudflare(_) | Source::Orange(_) => b"err01".as_slice(),
                    Source::GitHub(_) => b"hello".as_slice(),
                })
            });
        assert_eq!(outcome, DownloadOutcome::Verified);
        assert_eq!(staged, b"hello");
        assert_eq!(
            progress,
            [
                DownloadProgress::Downloading { received: 5 },
                DownloadProgress::Verifying,
                DownloadProgress::Starting { received: 0 },
                DownloadProgress::Downloading { received: 5 },
                DownloadProgress::Verifying,
            ]
        );
    }

    #[test]
    fn reports_bytes_then_verification_and_rejects_a_wrong_digest() {
        let package = Package {
            url: Url::parse("https://example.com/package").unwrap(),
            size: 5,
            sha256: Sha256::digest(b"hello").into(),
        };
        for (last_chunk, valid) in [(b"llo", true), (b"llx", false)] {
            let mut output = Vec::new();
            let mut progress = Vec::new();
            let result = copy_verified(
                b"he".as_slice().chain(last_chunk.as_slice()),
                &package,
                &mut output,
                &|| false,
                &mut |event| progress.push(event),
            );
            assert_eq!(result.is_ok(), valid);
            assert_eq!(&output[..2], b"he");
            assert_eq!(&output[2..], last_chunk);
            assert_eq!(
                progress,
                [
                    DownloadProgress::Downloading { received: 2 },
                    DownloadProgress::Downloading { received: 5 },
                    DownloadProgress::Verifying,
                ]
            );
        }
    }

    #[test]
    fn manifest_validates_platform_channel_tag_and_package_integrity() {
        let digest = crate::bilibili::wire::hex(&Sha256::digest(b"apk"));
        let make = |platform, channel, version: &str, tag: &str, url: &str| UpdateManifest {
            schema: 1,
            platform,
            channel,
            version: version.into(),
            tag: tag.into(),
            build: Some(7),
            notes_url: format!("https://github.com/{REPOSITORY}/releases/tag/{tag}"),
            packages: BTreeMap::from([(
                "android-universal-apk".into(),
                ManifestPackage {
                    name: "giligili-android-universal.apk".into(),
                    url: url.into(),
                    size: 3,
                    sha256: digest.clone(),
                },
            )]),
        };
        let valid_url = format!(
            "https://github.com/{REPOSITORY}/releases/download/v0.2.2/giligili-android-universal.apk"
        );
        let release =
            make(UpdatePlatform::Android, UpdateChannel::Stable, "0.2.2", "v0.2.2", &valid_url)
                .into_release(
                    UpdatePlatform::Android,
                    UpdateChannel::Stable,
                    Some(PackageKind::AndroidUniversalApk),
                )
                .unwrap();
        assert_eq!(release.version.to_string(), "0.2.2");
        assert_eq!(release.build, Some(7));
        assert_eq!(release.package.unwrap().size, 3);

        assert!(
            make(UpdatePlatform::Android, UpdateChannel::Stable, "0.2.2", "v0.2.2", &valid_url,)
                .into_release(
                    UpdatePlatform::Desktop,
                    UpdateChannel::Stable,
                    Some(PackageKind::DmgArm64),
                )
                .is_err()
        );
        assert!(
            make(UpdatePlatform::Android, UpdateChannel::Preview, "0.2.2", "v0.2.2", &valid_url,)
                .into_release(UpdatePlatform::Android, UpdateChannel::Preview, None)
                .is_err()
        );
        assert!(
            make(
                UpdatePlatform::Android,
                UpdateChannel::Stable,
                "0.2.2",
                "v0.2.2",
                "https://evil.example/giligili-android-universal.apk",
            )
            .into_release(
                UpdatePlatform::Android,
                UpdateChannel::Stable,
                Some(PackageKind::AndroidUniversalApk),
            )
            .is_err()
        );
    }

    #[test]
    fn a_portable_update_never_selects_an_installer() {
        let portable = PackageKind::WindowsPortableX64;
        let installer = PackageKind::WindowsX64.asset_name();
        let check = |key: &str| {
            UpdateManifest {
                schema: MANIFEST_SCHEMA,
                platform: UpdatePlatform::Desktop,
                channel: UpdateChannel::Stable,
                version: "1.0.0".into(),
                tag: "v1.0.0".into(),
                build: None,
                notes_url: format!("https://github.com/{REPOSITORY}/releases/tag/v1.0.0"),
                packages: BTreeMap::from([(
                    key.into(),
                    ManifestPackage {
                        name: installer.into(),
                        url: format!(
                            "https://github.com/{REPOSITORY}/releases/download/v1.0.0/{installer}"
                        ),
                        size: 1,
                        sha256: "00".repeat(32),
                    },
                )]),
            }
            .into_release(UpdatePlatform::Desktop, UpdateChannel::Stable, Some(portable))
        };
        assert!(check(PackageKind::WindowsX64.manifest_key()).unwrap().package.is_none());
        assert!(check(portable.manifest_key()).is_err());
    }

    #[test]
    fn stable_manifest_does_not_mask_a_github_preview() {
        let kind = PackageKind::DmgArm64;
        let tag = "v0.2.1-preview.1";
        let stable = |channel| {
            (channel == UpdateChannel::Stable).then(|| Release {
                version: Version::new(0, 2, 0),
                build: Some(11),
                notes_url: Url::parse(&format!("https://github.com/{REPOSITORY}/releases/tag/v0.2.0"))
                    .unwrap(),
                package: None,
            })
        };
        let check = |channel, recent| {
            resolve_releases(
                UpdatePlatform::Desktop,
                channel,
                Some(kind),
                stable,
                || Err("unexpected latest request".into()),
                || recent,
            )
        };
        let preview = ReleaseResponse {
            tag_name: tag.into(),
            draft: false,
            prerelease: true,
            assets: vec![Asset {
                name: kind.asset_name().into(),
                state: "uploaded".into(),
                size: 3,
                digest: Some(format!("sha256:{}", crate::bilibili::wire::hex(&Sha256::digest(b"dmg")))),
                browser_download_url: component_url(tag, kind.asset_name()),
            }],
        };
        let releases = check(UpdateChannel::Preview, Ok(vec![preview])).unwrap();
        assert_eq!(releases.len(), 2);
        assert!(releases.iter().any(|r| r.build == Some(11)));
        let preview = releases.into_iter().find(|r| r.package.is_some()).unwrap();
        assert_eq!(format!("v{}", preview.version), tag);
        assert!(check(UpdateChannel::Preview, Err("offline".into())).is_err());
        assert_eq!(check(UpdateChannel::Preview, Ok(vec![])).unwrap().len(), 1);
        assert_eq!(check(UpdateChannel::Stable, Err("offline".into())).unwrap().len(), 1);
    }

    #[test]
    fn github_fallback_filters_releases_by_platform_assets() {
        let digest = format!("sha256:{}", crate::bilibili::wire::hex(&Sha256::digest(b"apk")));
        let android_only = ReleaseResponse {
            tag_name: "v0.2.2".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "giligili-android.apk".into(),
                state: "uploaded".into(),
                size: 3,
                digest: Some(digest),
                browser_download_url: format!(
                    "https://github.com/{REPOSITORY}/releases/download/v0.2.2/giligili-android.apk"
                ),
            }],
        };
        assert!(android_only.matches_platform(UpdatePlatform::Android, None));
        assert!(
            android_only.matches_platform(UpdatePlatform::Android, Some(PackageKind::AndroidArm64Apk))
        );
        assert!(
            !android_only
                .matches_platform(UpdatePlatform::Android, Some(PackageKind::AndroidTvArm64Apk))
        );
        assert!(!android_only.matches_platform(UpdatePlatform::Desktop, None));
        assert!(!android_only.matches_platform(UpdatePlatform::Desktop, Some(PackageKind::AppImageX64)));
    }
}
