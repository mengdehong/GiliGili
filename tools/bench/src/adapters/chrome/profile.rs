use super::{cookies::Cookies, super::ChromeLoginSource};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io,
    os::{fd::AsRawFd, unix::fs::DirBuilderExt},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;

const DEFAULT: &str = "Default";
const TEST_PROFILE: &str = "outputs/bench/chrome-test-profile";
const SINGLETON_FILES: &[&str] = &["SingletonLock", "SingletonSocket", "SingletonCookie"];

pub enum Source {
    CookieFile(Arc<Cookies>),
    TestProfile(TestProfile),
}

impl Source {
    pub fn resolve(
        reuse: bool,
        path: Option<&Path>,
        name: Option<&str>,
        cookies: Option<&Path>,
    ) -> Result<Option<Self>> {
        if let Some(path) = cookies {
            return Ok(Some(Self::CookieFile(Arc::new(Cookies::read(path)?))));
        }
        let path = path.or(reuse.then(|| Path::new(TEST_PROFILE)));
        path.map(|path| TestProfile::new(path, name.unwrap_or(DEFAULT)).map(Self::TestProfile))
            .transpose()
    }

    pub fn kind(&self) -> ChromeLoginSource {
        match self {
            Self::CookieFile(_) => ChromeLoginSource::CookieFile,
            Self::TestProfile(_) => ChromeLoginSource::TestProfile,
        }
    }
}

pub struct TestProfile {
    root: PathBuf,
    name: String,
    _lease: File,
}

impl TestProfile {
    fn new(path: &Path, name: &str) -> Result<Self> {
        ensure!(valid_name(name), "invalid Chrome test profile directory name");
        let home = std::env::home_dir().context("cannot locate the Chrome data directory")?;
        let root = resolve_root(path)?;
        ensure!(
            outside_regular_chrome(&root, &home),
            "choose a dedicated Chrome test user-data directory, outside installed Chrome profiles"
        );
        ensure!(
            !root.join("Preferences").is_file(),
            "--chrome-profile expects a test user-data directory, not its profile subdirectory"
        );
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)
            .context("create dedicated Chrome test profile")?;
        let lease = File::open(&root).context("open Chrome test user-data directory")?;
        ensure!(
            unsafe { libc::flock(lease.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
            "Chrome test user-data directory is already in use by another benchmark"
        );
        verify_not_running(&root)?;
        Ok(Self { root, name: name.into(), _lease: lease })
    }
}

fn valid_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(component)) if component == name)
        && components.next().is_none()
        && !name.starts_with('.')
        && !name.contains(['\\', '\0'])
}

fn resolve_root(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if let Ok(root) = absolute.canonicalize() {
        ensure!(root.is_dir(), "Chrome test user-data directory is not a directory");
        return Ok(root);
    }
    let mut pending = Vec::new();
    let mut parent = absolute.as_path();
    let mut root = loop {
        if let Ok(path) = parent.canonicalize() {
            break path;
        }
        pending.push(parent.file_name().context("invalid Chrome test user-data directory")?);
        parent = parent.parent().context("invalid Chrome test user-data directory")?;
    };
    ensure!(
        pending
            .iter()
            .all(|component| !component.is_empty() && *component != ".."),
        "invalid Chrome test user-data directory"
    );
    root.extend(pending.into_iter().rev());
    Ok(root)
}

fn outside_regular_chrome(root: &Path, home: &Path) -> bool {
    let google = home.join("Library/Application Support/Google");
    let google = google.canonicalize().unwrap_or(google);
    if google.starts_with(root) {
        return false;
    }
    if let Ok(path) = root.strip_prefix(&google)
        && path.components().next().is_some_and(|part| {
            part.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("chrome")
        })
    {
        return false;
    }
    for product in [
        "Chrome",
        "Chrome Beta",
        "Chrome Dev",
        "Chrome Canary",
        "Chrome for Testing",
    ] {
        if let Ok(daily) = google.join(product).canonicalize()
            && (root.starts_with(&daily) || daily.starts_with(root))
        {
            return false;
        }
    }
    true
}

pub fn verify_not_running(root: &Path) -> Result<()> {
    for name in SINGLETON_FILES {
        match fs::symlink_metadata(root.join(name)) {
            Ok(_) => anyhow::bail!(
                "Chrome test user-data directory is in use; quit the test Chrome before benchmarking"
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("inspect Chrome test user-data directory"),
        }
    }
    Ok(())
}

pub struct Profile {
    root: PathBuf,
    name: String,
    ephemeral: Option<TempDir>,
    pub(super) cookies: Option<Arc<Cookies>>,
}

impl Profile {
    pub fn new(directory: &Path, source: Option<&Source>) -> Result<Self> {
        if let Some(Source::TestProfile(profile)) = source {
            return Ok(Self {
                root: profile.root.clone(),
                name: profile.name.clone(),
                ephemeral: None,
                cookies: None,
            });
        }
        let profile = tempfile::Builder::new()
            .prefix("chrome-profile-")
            .tempdir_in(directory)?;
        let cookies = match source {
            Some(Source::CookieFile(cookies)) => Some(cookies.clone()),
            _ => None,
        };
        Ok(Self {
            root: profile.path().to_owned(),
            name: DEFAULT.into(),
            ephemeral: Some(profile),
            cookies,
        })
    }

    pub fn path(&self) -> &Path {
        &self.root
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn close(self) -> Result<()> {
        self.ephemeral
            .map_or(Ok(()), |root| root.close().context("remove temporary Chrome profile"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn daily_chrome_and_browser_data_root_are_not_test_profiles() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path();
        let daily = home.join("Library/Application Support/Google/Chrome");
        fs::create_dir_all(daily.join("Profile 1"))?;
        let alias = home.join("alias");
        symlink(&daily, &alias)?;
        assert!(!outside_regular_chrome(&resolve_root(&alias)?, home));
        assert!(!outside_regular_chrome(&resolve_root(&daily.join("Profile 1"))?, home));
        assert!(!outside_regular_chrome(&resolve_root(home)?, home));
        assert!(outside_regular_chrome(&resolve_root(&home.join("bench/chrome"))?, home));
        Ok(())
    }

    #[test]
    fn a_browser_lock_and_a_second_benchmark_are_not_adopted() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("sandboxed-test");
        let profile = TestProfile::new(&root, "Profile 3")?;
        assert!(TestProfile::new(&root, "Default").is_err());
        drop(profile);
        symlink("/private/tmp/nonexistent-placeholder", root.join("SingletonLock"))?;
        assert!(TestProfile::new(&root, DEFAULT).is_err());
        for invalid in ["..", "../Default", "Default/", "", "/Default", "A\\B"] {
            assert!(!valid_name(invalid));
        }
        Ok(())
    }
}
