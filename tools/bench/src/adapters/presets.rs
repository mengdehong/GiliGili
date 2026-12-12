use super::{AppTarget, TargetName};
use crate::platform::AppController;
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub const INSTALLED_PRESETS: [TargetName; 5] = [
    TargetName::Giligili,
    TargetName::Bilibili,
    TargetName::Chrome,
    TargetName::Safari,
    TargetName::Piliplus,
];

pub trait TargetAdapter {
    fn resolve(&self, platform: &impl AppController, path: Option<&Path>) -> Result<AppTarget>;
}

impl TargetAdapter for TargetName {
    fn resolve(&self, platform: &impl AppController, path: Option<&Path>) -> Result<AppTarget> {
        if let Some(path) = path {
            return platform.inspect_target(*self, path, None);
        }
        let (bundle, id) = match self {
            Self::Giligili => ("GiliGili.app", "io.github.wenmou.giligili"),
            Self::Bilibili => ("哔哩哔哩.app", "com.bilibili.bilibiliPC"),
            Self::Chrome => ("Google Chrome.app", "com.google.Chrome"),
            Self::Safari => ("Safari.app", "com.apple.Safari"),
            Self::Piliplus => ("PiliPlus.app", "com.example.piliplus"),
            Self::Custom => return Err(anyhow!("custom requires --target-override custom=PATH")),
        };
        let path = [
            Some(PathBuf::from("/Applications")),
            Some(PathBuf::from("/System/Applications")),
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications")),
        ]
        .into_iter()
        .flatten()
        .map(|directory| directory.join(bundle))
        .find(|path| path.is_dir())
        .ok_or_else(|| anyhow!("{bundle} not found in system or user Applications"))?;
        platform.inspect_target(*self, &path, Some(id))
    }
}

pub fn resolve_targets(
    platform: &impl AppController,
    names: &[TargetName],
    paths: &[(TargetName, PathBuf)],
) -> Result<Vec<AppTarget>> {
    let mut overrides = HashMap::new();
    for (name, path) in paths {
        ensure!(
            names.contains(name),
            "--target-override provided for unselected target {name}"
        );
        ensure!(
            overrides.insert(*name, path.as_path()).is_none(),
            "duplicate --target-override for {name}"
        );
    }
    let mut targets = Vec::<AppTarget>::new();
    for name in names {
        let target = name
            .resolve(platform, overrides.get(name).copied())
            .with_context(|| format!("resolve target {name}"))?;
        ensure!(
            !targets.iter().any(|other| other.name == *name
                || other.executable == target.executable
                || (other.bundle_id.is_some() && other.bundle_id == target.bundle_id)),
            "{name} duplicates an earlier target"
        );
        targets.push(target);
    }
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{adapters::TargetKind, platform::macos::Macos};
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn resolves_explicit_piliplus_bundle_without_using_the_installed_app() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let bundle = temporary.path().join("Alternate.app");
        let executable = bundle.join("Contents/MacOS/Player");
        fs::create_dir_all(executable.parent().unwrap())?;
        fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>Player</string><key>CFBundleIdentifier</key><string>test.player</string></dict></plist>"#,
        )?;
        fs::write(&executable, b"")?;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;
        let targets =
            resolve_targets(&Macos, &[TargetName::Piliplus], &[(TargetName::Piliplus, bundle.clone())])?;
        let [target] = targets.as_slice() else {
            panic!("expected exactly one resolved target")
        };
        assert_eq!(target.name, TargetName::Piliplus);
        assert_eq!(target.kind, TargetKind::Bundle);
        assert_eq!(target.path, bundle.canonicalize()?);
        assert_eq!(target.executable, executable.canonicalize()?);
        assert_eq!(target.bundle_id.as_deref(), Some("test.player"));
        Ok(())
    }
}
