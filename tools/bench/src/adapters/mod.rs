use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{fmt, path::PathBuf};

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
pub mod presets;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeLoginSource {
    #[default]
    Guest,
    CookieFile,
    TestProfile,
    RealProfile,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeStartupMode {
    #[default]
    Isolated,
    RealProfileCold,
    ResidentTabOpen,
}

#[cfg(target_os = "macos")]
impl ChromeStartupMode {
    pub fn validate(
        self,
        cold_start: bool,
        has_chrome: bool,
        isolated_options: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self == Self::Isolated || (cold_start && has_chrome && !isolated_options),
            "real-profile Chrome modes require cold-start with Chrome and no isolated profile or URL options"
        );
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub mod chrome;

#[cfg(target_os = "macos")]
pub mod piliplus;

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn real_chrome_modes_require_the_native_cold_start_entry_point() {
        for mode in [ChromeStartupMode::RealProfileCold, ChromeStartupMode::ResidentTabOpen] {
            assert!(mode.validate(true, true, false).is_ok());
            assert!(mode.validate(false, true, false).is_err());
            assert!(mode.validate(true, false, false).is_err());
            assert!(mode.validate(true, true, true).is_err());
        }
        assert!(ChromeStartupMode::Isolated.validate(false, true, true).is_ok());
    }
}
