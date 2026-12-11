mod devtools;

pub use devtools::{Browser, Page};

use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub struct Profile(TempDir);

impl Profile {
    pub fn new(directory: &Path, seed: Option<&Path>) -> Result<Self> {
        let profile = tempfile::Builder::new()
            .prefix("chrome-profile-")
            .tempdir_in(directory)?;
        if let Some(seed) = seed {
            let seed = seed.canonicalize().context("resolve Chrome test profile")?;
            ensure!(seed.is_dir(), "Chrome test profile is not a directory");
            if let Some(home) = std::env::home_dir() {
                let daily = home.join("Library/Application Support/Google/Chrome");
                let daily = daily.canonicalize().unwrap_or(daily);
                ensure!(
                    !seed.starts_with(&daily) && !daily.starts_with(&seed),
                    "--chrome-profile requires an independent test user data directory"
                );
            }
            ensure!(
                !profile.path().canonicalize()?.starts_with(&seed),
                "Chrome test profile must not contain the benchmark output directory"
            );
            ensure!(
                fs::symlink_metadata(seed.join("SingletonLock")).is_err()
                    && fs::symlink_metadata(seed.join("SingletonSocket")).is_err(),
                "close the Chrome test profile before copying it"
            );
            copy_dir(&seed, profile.path()).context("copy independent Chrome test profile")?;
        }
        Ok(Self(profile))
    }

    pub fn close(self) -> Result<()> {
        self.0.close().context("remove temporary Chrome profile")
    }
}

fn copy_dir(source: &Path, destination: &Path) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_dir(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct Launch {
    profile: PathBuf,
    app_page: Option<String>,
}

impl Launch {
    pub fn new(profile: &Profile, app_page: Option<&str>) -> Self {
        Self {
            profile: profile.0.path().to_owned(),
            app_page: app_page.map(str::to_owned),
        }
    }

    pub fn command(&self, executable: &Path) -> Result<(Command, Browser)> {
        let mut command = Command::new(executable);
        command.args(self.arguments());
        let browser = Browser::prepare(&mut command)?;
        Ok((command, browser))
    }

    fn arguments(&self) -> Vec<OsString> {
        let mut profile = OsString::from("--user-data-dir=");
        profile.push(&self.profile);
        let page = self
            .app_page
            .as_ref()
            .map_or_else(|| "about:blank".into(), |page| format!("--app={page}"));
        [
            profile,
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-background-networking".into(),
            "--disable-crashpad-for-testing".into(),
            "--remote-debugging-pipe".into(),
            page.into(),
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn chrome_command_is_direct_and_scoped_without_disabling_gpu() -> Result<()> {
        let out = tempfile::tempdir()?;
        let profile = Profile::new(out.path(), None)?;
        let path = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        let (command, _) = Launch::new(&profile, Some("http://127.0.0.1:1234/idle")).command(path)?;
        assert_eq!(command.get_program(), path.as_os_str());
        let args = command.get_args().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>();
        assert_eq!(args[0], format!("--user-data-dir={}", profile.0.path().display()));
        assert!(args.contains(&"--app=http://127.0.0.1:1234/idle".into()));
        assert!(args.contains(&"--remote-debugging-pipe".into()));
        assert!(args.contains(&"--no-first-run".into()));
        assert!(args.contains(&"--no-default-browser-check".into()));
        assert!(args.contains(&"--disable-background-networking".into()));
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("disable-gpu") || arg.contains("disable-accelerated"))
        );
        Ok(())
    }

    #[test]
    fn profile_copy_does_not_follow_symlinks_or_mutate_the_seed() -> Result<()> {
        let out = tempfile::tempdir()?;
        let seed = out.path().join("seed");
        fs::create_dir(&seed)?;
        fs::write(seed.join("Preferences"), "seed")?;
        symlink(seed.join("Preferences"), seed.join("link"))?;
        let profile = Profile::new(out.path(), Some(&seed))?;
        let path = profile.0.path().to_owned();
        assert!(!path.join("link").exists());
        fs::write(path.join("Preferences"), "changed")?;
        assert_eq!(fs::read_to_string(seed.join("Preferences"))?, "seed");
        profile.close()?;
        assert!(!path.exists());
        Ok(())
    }
}
