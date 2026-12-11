mod cookies;
mod devtools;
mod profile;

pub use devtools::{Browser, Page, VideoState, WebAccount};
pub use profile::{Profile, Source};

use anyhow::{Result, ensure};
use cookies::Cookies;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};
use url::Url;

pub const HOME_PAGE: &str = "https://www.bilibili.com/";

pub fn startup_url(value: Option<&str>, seeded: bool) -> Result<Url> {
    let url =
        Url::parse(value.unwrap_or(HOME_PAGE)).map_err(|_| anyhow::anyhow!("invalid --chrome-url"))?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "--chrome-url requires an HTTPS URL without user information"
    );
    ensure!(
        !seeded || (url.host_str() == Some("www.bilibili.com") && url.port().is_none()),
        "a Chrome login source is only used on the Bilibili website"
    );
    Ok(url)
}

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
    page: InitialPage,
    cookies: Option<Arc<Cookies>>,
}

#[derive(Clone)]
pub enum InitialPage {
    LocalPlayer(String),
    Website(String),
}

impl Launch {
    pub fn new(profile: &Profile, page: InitialPage) -> Self {
        Self {
            profile: profile.path().to_owned(),
            name: profile.name().to_owned(),
            page,
            cookies: profile.cookies.clone(),
        }
    }

    pub fn command(&self, executable: &Path) -> Result<(Command, Browser)> {
        profile::verify_not_running(&self.profile)?;
        let mut command = Command::new(executable);
        command.args(self.arguments());
        let browser = Browser::prepare(&mut command)?;
        Ok((command, browser))
    }

    pub fn open_initial_page(&self, browser: &mut Browser) -> Result<()> {
        if let Some(cookies) = &self.cookies {
            let InitialPage::Website(url) = &self.page else {
                anyhow::bail!("cookie input is only used for the Bilibili website")
            };
            browser.open_with_cookies(url, cookies)?;
        }
        Ok(())
    }

    fn arguments(&self) -> Vec<OsString> {
        let mut profile = OsString::from("--user-data-dir=");
        profile.push(&self.profile);
        let page = match &self.page {
            InitialPage::LocalPlayer(url) => format!("--app={url}"),
            InitialPage::Website(_) if self.cookies.is_some() => "about:blank".into(),
            InitialPage::Website(url) => url.clone(),
        };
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
        if self.cookies.is_some() {
            args.push("--incognito".into());
        }
        args.push(page.into());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_command_is_direct_and_scoped_without_disabling_gpu() -> Result<()> {
        let out = tempfile::tempdir()?;
        let profile = Profile::new(out.path(), None)?;
        let path = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        let (command, _) =
            Launch::new(&profile, InitialPage::Website(HOME_PAGE.into())).command(path)?;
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
        let image = profile.path().to_owned();
        profile.close()?;
        assert!(!image.exists());
        Ok(())
    }

    #[test]
    fn startup_overrides_do_not_send_cloned_state_to_other_domains() -> Result<()> {
        assert_eq!(startup_url(None, true)?.as_str(), HOME_PAGE);
        assert!(startup_url(Some("https://example.org/"), false).is_ok());
        for url in [
            "https://www.bilibili.com.example.org/",
            "https://www.bilibili.com:8080/",
            "https://user:secret@www.bilibili.com/",
            "file:///tmp/profile",
        ] {
            let error = startup_url(Some(url), true)
                .err()
                .ok_or_else(|| anyhow::anyhow!("accepted unsafe URL"))?;
            assert!(!error.to_string().contains(url));
        }
        Ok(())
    }
}
