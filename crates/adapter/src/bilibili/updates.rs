use std::{
    io::{Read, Write},
    time::Duration,
};

use app_core::updates::{DownloadProgress, Package, PackageKind, Release, Updates};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use super::{
    Api,
    network::{HttpError, ResponseRead, public_url},
};

const REPOSITORY: &str = "mengdehong/GiliGili";
const RELEASE_LIMIT: u64 = 1024 * 1024;
const PACKAGE_LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct ReleaseResponse {
    tag_name: String,
    assets: Vec<Asset>,
}

impl ReleaseResponse {
    fn into_release(self, package: Option<PackageKind>) -> Result<Release, String> {
        let tag = &self.tag_name;
        let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))
            .map_err(|_| "发布源返回了无效的版本号。")?;
        let notes_url = Url::parse(&format!(
            "https://github.com/{REPOSITORY}/releases/tag/{tag}"
        ))
        .map_err(|_| "更新日志地址无效。")?;
        let package = package
            .and_then(|kind| {
                self.assets
                    .into_iter()
                    .find(|asset| asset.name == kind.asset_name() && asset.state == "uploaded")
            })
            .map(|asset| asset.package(tag))
            .transpose()?;
        Ok(Release {
            version,
            notes_url,
            package,
        })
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
        let url = Url::parse(&self.browser_download_url).map_err(|_| "安装包下载地址无效。")?;
        let path = format!("/{REPOSITORY}/releases/download/{tag}/{}", self.name);
        if !public_url(&url)
            || url.host_str() != Some("github.com")
            || url.path() != path
            || url.query().is_some()
            || !(1..=PACKAGE_LIMIT).contains(&self.size)
        {
            return Err("发布源返回了无效的安装包信息。".into());
        }
        let digest = self
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|digest| digest.len() == 64)
            .ok_or("安装包缺少有效的 SHA-256 校验值。")?;
        let mut sha256 = [0; 32];
        for (index, byte) in sha256.iter_mut().enumerate() {
            *byte =
                u8::from_str_radix(digest.get(index * 2..index * 2 + 2).unwrap_or_default(), 16)
                    .map_err(|_| "安装包的 SHA-256 校验值无效。")?;
        }
        Ok(Package {
            url,
            size: self.size,
            sha256,
        })
    }
}

impl Updates for Api {
    fn latest_release(&self, package: Option<PackageKind>) -> Result<Option<Release>, String> {
        let response = self
            .transport
            .get(format!(
                "https://api.github.com/repos/{REPOSITORY}/releases/latest"
            ))
            .no_redirect()
            .header("Accept", "application/vnd.github+json")
            .call();
        let mut response = match response {
            Ok(response) if response.status().is_success() => response,
            Err(HttpError::StatusCode(404)) => return Ok(None),
            Ok(response) => {
                return Err(HttpError::StatusCode(response.status().as_u16()).to_string());
            }
            Err(error) => return Err(error.to_string()),
        };
        let release: ReleaseResponse = response
            .read_json_limited(RELEASE_LIMIT)
            .map_err(|error| error.to_string())?;
        release.into_release(package).map(Some)
    }

    fn download_update(
        &self,
        package: &Package,
        output: &mut dyn Write,
        progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), String> {
        let response = self
            .transport
            .get(package.url.clone())
            .no_redirect()
            .call()
            .map_err(|error| error.to_string())?;
        let response = if response.status().is_redirection() {
            let url = response
                .headers()
                .get("Location")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| Url::parse(value).ok())
                .filter(|url| {
                    public_url(url)
                        && url.host_str() == Some("release-assets.githubusercontent.com")
                })
                .ok_or("安装包下载地址无效。")?;
            self.transport
                .get(url)
                .no_redirect()
                .timeout(Duration::from_secs(15 * 60))
                .call()
                .map_err(|error| error.to_string())?
        } else {
            response
        };
        if response.status() != reqwest::StatusCode::OK {
            return Err(HttpError::StatusCode(response.status().as_u16()).to_string());
        }
        if response
            .content_length()
            .is_some_and(|size| size != package.size)
        {
            return Err("安装包大小与发布信息不符。".into());
        }
        copy_verified(response, package, output, progress)
    }
}

fn copy_verified(
    input: impl Read,
    package: &Package,
    output: &mut dyn Write,
    progress: &mut dyn FnMut(DownloadProgress),
) -> Result<(), String> {
    let mut input = input.take(package.size + 1);
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = input
            .read(&mut buffer)
            .map_err(|error| HttpError::from(error).to_string())?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > package.size {
            return Err("安装包大小与发布信息不符。".into());
        }
        let chunk = &buffer[..count];
        output
            .write_all(chunk)
            .map_err(|error| format!("无法写入安装包。{error}"))?;
        hash.update(chunk);
        progress(DownloadProgress::Downloading { received: bytes });
    }
    if bytes != package.size {
        return Err("安装包大小与发布信息不符。".into());
    }
    progress(DownloadProgress::Verifying);
    let digest: [u8; 32] = hash.finalize().into();
    if digest != package.sha256 {
        return Err("安装包 SHA-256 校验失败。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_keep_the_exact_tag_without_a_package() {
        let release = ReleaseResponse {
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
}
