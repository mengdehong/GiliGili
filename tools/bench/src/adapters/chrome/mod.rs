mod devtools;
mod profile;

pub use devtools::{Browser, Page, VideoState};
pub use profile::Profile;

use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const HOME_PAGE: &str = "https://www.bilibili.com/";

pub fn verify_login_browser(target: &super::AppTarget) -> Result<()> {
    let status = Command::new("/usr/bin/codesign").args([
        "--verify", "-R", r#"=anchor apple generic and certificate leaf[subject.OU] = "EQHXZ8M8AV" and identifier "com.google.Chrome""#,
    ]).arg(&target.path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    ensure!(
        status.success(),
        "Chrome login state requires the Google-signed Chrome application"
    );
    Ok(())
}

#[derive(Clone)]
pub struct Launch {
    profile: PathBuf,
    name: String,
    page: String,
}

impl Launch {
    pub fn new(profile: &Profile, page: String) -> Self {
        Self {
            profile: profile.path().to_owned(),
            name: profile.name().to_owned(),
            page,
        }
    }

    pub fn command(&self, executable: &Path) -> Result<(Command, Browser)> {
        profile::verify_not_running(&self.profile)?;
        let mut command = Command::new(executable);
        command.args(self.arguments());
        let browser = Browser::prepare(&mut command)?;
        Ok((command, browser))
    }

    pub fn verify_login(&self, browser: &mut Browser) -> Result<()> {
        let page = browser.page(&self.page)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if browser.page_ready(&page)? {
                match browser.web_logged_in(&page)? {
                    Some(true) => return Ok(()),
                    Some(false) => {
                        anyhow::bail!("B 站网页处于未登录状态，请在 Chrome 测试 Profile 重新扫码登录")
                    }
                    None => {}
                }
            }
            ensure!(Instant::now() < deadline, "B 站网页登录状态校验超时");
            crate::platform::macos::observation::wait_until(
                Instant::now() + Duration::from_millis(250),
            )?;
        }
    }

    fn arguments(&self) -> Vec<OsString> {
        let mut profile = OsString::from("--user-data-dir=");
        profile.push(&self.profile);
        let mut args: Vec<OsString> = [
            profile,
            format!("--profile-directory={}", self.name).into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-background-networking".into(),
            "--disable-crashpad-for-testing".into(),
            "--disable-sync".into(),
            "--disable-extensions".into(),
            "--disable-session-crashed-bubble".into(),
            "--remote-debugging-pipe".into(),
        ]
        .into();
        args.push(self.page.clone().into());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_command_is_direct_and_scoped_without_disabling_gpu() -> Result<()> {
        let out = tempfile::tempdir()?;
        let profile = Profile::new(out.path(), "Default")?;
        let path = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        let (command, _) = Launch::new(&profile, HOME_PAGE.into()).command(path)?;
        assert_eq!(command.get_program(), path.as_os_str());
        let args = command.get_args().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>();
        assert_eq!(args[0], format!("--user-data-dir={}", profile.path().display()));
        assert_eq!(args.last().map(|v| v.as_ref()), Some(HOME_PAGE));
        assert!(args.contains(&"--profile-directory=Default".into()));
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
}
