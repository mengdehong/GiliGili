use std::io::Write;

use semver::Version;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    AppImage,
    Dmg,
    WindowsInstaller,
}

impl PackageKind {
    pub fn asset_name(self) -> &'static str {
        match self {
            Self::AppImage => "giligili-linux-x64.AppImage",
            Self::Dmg => "giligili-macos-arm64.dmg",
            Self::WindowsInstaller => "giligili-windows-x64.exe",
        }
    }
}

pub struct Package {
    pub url: Url,
    pub size: u64,
    pub sha256: [u8; 32],
}

pub struct Release {
    pub version: Version,
    pub package: Option<Package>,
}

pub enum Check {
    Unpublished,
    Current,
    Available(Release),
}

pub trait Updates {
    fn latest_release(&self, package: Option<PackageKind>) -> Result<Option<Release>, String>;
    fn download_update(&self, package: &Package, output: &mut dyn Write) -> Result<(), String>;
}

pub fn check_update(
    updates: &dyn Updates,
    current: &str,
    package: Option<PackageKind>,
) -> Result<Check, String> {
    let Some(release) = updates.latest_release(package)? else {
        return Ok(Check::Unpublished);
    };
    let current = Version::parse(current).expect("Cargo package version");
    Ok(if release.version.cmp_precedence(&current).is_gt() {
        Check::Available(release)
    } else {
        Check::Current
    })
}
