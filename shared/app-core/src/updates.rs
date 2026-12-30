use std::{fs::File, io::Read};

use semver::Version;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    Preview,
}

impl UpdateChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
        }
    }

    pub fn for_version(version: &Version) -> Option<Self> {
        if !version.build.is_empty() {
            return None;
        }
        if version.pre.is_empty() {
            return Some(Self::Stable);
        }
        version
            .pre
            .strip_prefix("preview.")?
            .parse::<std::num::NonZeroU64>()
            .ok()?;
        Some(Self::Preview)
    }

    pub fn installed(version: &str) -> Self {
        Version::parse(version)
            .ok()
            .and_then(|version| Self::for_version(&version))
            .unwrap_or(Self::Stable)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePlatform {
    Desktop,
    Android,
    Ios,
    Tvos,
}

impl UpdatePlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Tvos => "tvos",
        }
    }

    pub fn current() -> Self {
        #[cfg(target_os = "android")]
        return Self::Android;
        #[cfg(target_os = "ios")]
        return Self::Ios;
        #[cfg(target_os = "tvos")]
        return Self::Tvos;
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
        Self::Desktop
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    AppImageX64,
    AppImageArm64,
    DmgArm64,
    DmgX64,
    WindowsX64,
    WindowsArm64,
    AndroidUniversalApk,
    AndroidArm64Apk,
    AndroidTvArm64Apk,
    AndroidX86_64Apk,
    IosArm64App,
    TvosArm64App,
}

impl PackageKind {
    pub fn asset_name(self) -> &'static str {
        match self {
            Self::AppImageArm64 => "giligili-linux-arm64.AppImage",
            Self::AppImageX64 => "giligili-linux-x64.AppImage",
            Self::DmgArm64 => "giligili-macos-arm64.dmg",
            Self::DmgX64 => "giligili-macos-x64.dmg",
            Self::WindowsArm64 => "giligili-windows-arm64.exe",
            Self::WindowsX64 => "giligili-windows-x64.exe",
            Self::AndroidUniversalApk => "giligili-android-universal.apk",
            Self::AndroidArm64Apk => "giligili-android.apk",
            Self::AndroidTvArm64Apk => "giligili-android-tv.apk",
            Self::AndroidX86_64Apk => "giligili-android-x86_64.apk",
            Self::IosArm64App => "giligili-ios-arm64.app.zip",
            Self::TvosArm64App => "giligili-tvos-arm64.app.zip",
        }
    }

    pub fn manifest_key(self) -> &'static str {
        match self {
            Self::AppImageArm64 => "linux-arm64-appimage",
            Self::AppImageX64 => "linux-x64-appimage",
            Self::DmgArm64 => "macos-arm64-dmg",
            Self::DmgX64 => "macos-x64-dmg",
            Self::WindowsArm64 => "windows-arm64-exe",
            Self::WindowsX64 => "windows-x64-exe",
            Self::AndroidUniversalApk => "android-universal-apk",
            Self::AndroidArm64Apk => "android-arm64-v8a-apk",
            Self::AndroidTvArm64Apk => "android-tv-arm64-v8a-apk",
            Self::AndroidX86_64Apk => "android-x86_64-apk",
            Self::IosArm64App => "ios-arm64-app",
            Self::TvosArm64App => "tvos-arm64-app",
        }
    }

    pub fn platform(self) -> UpdatePlatform {
        match self {
            Self::AppImageX64
            | Self::AppImageArm64
            | Self::DmgArm64
            | Self::DmgX64
            | Self::WindowsX64
            | Self::WindowsArm64 => UpdatePlatform::Desktop,
            Self::AndroidUniversalApk
            | Self::AndroidArm64Apk
            | Self::AndroidTvArm64Apk
            | Self::AndroidX86_64Apk => UpdatePlatform::Android,
            Self::IosArm64App => UpdatePlatform::Ios,
            Self::TvosArm64App => UpdatePlatform::Tvos,
        }
    }
}

#[derive(Clone)]
pub struct Package {
    pub url: Url,
    pub size: u64,
    pub sha256: [u8; 32],
}

pub struct Release {
    pub version: Version,
    pub build: Option<u64>,
    pub notes_url: Url,
    pub package: Option<Box<Package>>,
}

pub enum Check {
    Unpublished,
    Current,
    WaitingForStable,
    Available(Release),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadProgress {
    Downloading { received: u64 },
    Starting { received: u64 },
    Verifying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Verified,
    Cancelled,
}

pub trait Updates {
    fn download_component(&self, tag: &str, name: &str) -> Result<Box<dyn Read>, String>;
    fn releases(
        &self,
        platform: UpdatePlatform,
        channel: UpdateChannel,
        package: Option<PackageKind>,
    ) -> Result<Vec<Release>, String>;
    fn download_update(
        &self,
        package: &Package,
        output: &mut File,
        cache: &std::path::Path,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<DownloadOutcome, String>;
}

pub fn check_update(
    updates: &dyn Updates,
    current: &str,
    platform: UpdatePlatform,
    channel: UpdateChannel,
    package: Option<PackageKind>,
) -> Result<Check, String> {
    let current = Version::parse(current).map_err(|_| "当前版本号格式无效。")?;
    let releases = updates.releases(platform, channel, package)?;
    Ok(select_update(releases, &current, channel))
}

fn select_update(releases: Vec<Release>, current: &Version, channel: UpdateChannel) -> Check {
    let latest = releases
        .into_iter()
        .filter(|release| match UpdateChannel::for_version(&release.version) {
            Some(UpdateChannel::Stable) => true,
            Some(UpdateChannel::Preview) => {
                channel == UpdateChannel::Preview && release.package.is_some()
            }
            None => false,
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version));
    if let Some(release) = latest {
        if release.version.cmp_precedence(current).is_gt() {
            return Check::Available(release);
        }
        if channel == UpdateChannel::Stable
            && UpdateChannel::for_version(current) == Some(UpdateChannel::Preview)
        {
            return Check::WaitingForStable;
        }
        Check::Current
    } else {
        Check::Unpublished
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct ReleaseSource {
        requested: Cell<bool>,
    }

    impl Updates for ReleaseSource {
        fn download_component(&self, _: &str, _: &str) -> Result<Box<dyn Read>, String> {
            unreachable!()
        }

        fn releases(
            &self,
            _: UpdatePlatform,
            _: UpdateChannel,
            _: Option<PackageKind>,
        ) -> Result<Vec<Release>, String> {
            self.requested.set(true);
            Ok(vec![Release {
                version: Version::new(1, 0, 0),
                build: Some(1),
                notes_url: Url::parse("https://example.com/releases/1.0.0").unwrap(),
                package: None,
            }])
        }

        fn download_update(
            &self,
            _: &Package,
            _: &mut File,
            _: &std::path::Path,
            _: &dyn Fn() -> bool,
            _: &mut dyn FnMut(DownloadProgress),
        ) -> Result<DownloadOutcome, String> {
            unreachable!()
        }
    }

    fn check(channel: UpdateChannel, current: &str, versions: &[&str]) -> Check {
        let releases = versions
            .iter()
            .map(|v| Release {
                version: v.parse().unwrap(),
                build: None,
                notes_url: Url::parse("https://example.com/releases").unwrap(),
                package: Some(Box::new(Package {
                    url: Url::parse("https://example.com/package").unwrap(),
                    size: 1,
                    sha256: [0; 32],
                })),
            })
            .collect();
        select_update(releases, &current.parse().unwrap(), channel)
    }

    #[test]
    fn installed_channel_uses_the_application_version() {
        assert_eq!(UpdateChannel::installed("0.2.0-preview.3"), UpdateChannel::Preview);
        assert_eq!(UpdateChannel::installed("0.2.0"), UpdateChannel::Stable);
        assert_eq!(UpdateChannel::installed("0.2.0-dev"), UpdateChannel::Stable);
    }

    #[test]
    fn preview_is_opt_in_and_uses_numeric_precedence() {
        let versions = [
            "1.0.1-preview.10",
            "1.0.1-preview.9",
            "1.0.0",
            "1.1.0-beta.1",
            "2.0.0-preview.1.2",
        ];
        assert!(matches!(check(UpdateChannel::Stable, "1.0.0", &versions), Check::Current));
        assert!(matches!(check(UpdateChannel::Preview, "1.0.1-preview.9", &versions),
            Check::Available(r) if r.version.to_string() == "1.0.1-preview.10"));
        assert!(matches!(
            check(UpdateChannel::Stable, "1.0.1-preview.9", &versions),
            Check::WaitingForStable
        ));
    }

    #[test]
    fn final_release_supersedes_preview_on_both_channels() {
        for channel in [UpdateChannel::Stable, UpdateChannel::Preview] {
            assert!(matches!(check(channel, "1.0.1-preview.9", &["1.0.1", "1.0.1-preview.10"]),
                Check::Available(r) if r.version.to_string() == "1.0.1"));
        }
    }

    #[test]
    fn invalid_current_version_is_rejected_before_request() {
        let updates = ReleaseSource { requested: Cell::new(false) };

        assert!(
            check_update(
                &updates,
                "invalid-version",
                UpdatePlatform::Desktop,
                UpdateChannel::Stable,
                None
            )
            .is_err()
        );
        assert!(!updates.requested.get());
    }
}
