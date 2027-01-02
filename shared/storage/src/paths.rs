#[cfg(any(not(feature = "test-roots"), test))]
use std::sync::OnceLock;
#[cfg(feature = "test-roots")]
use std::sync::RwLock;
use std::{io, path::PathBuf};

#[derive(Clone, PartialEq)]
struct Roots {
    files: PathBuf,
    cache: PathBuf,
    accounts: PathBuf,
}

#[cfg(not(feature = "test-roots"))]
static ROOTS: OnceLock<Option<Roots>> = OnceLock::new();

#[cfg(feature = "test-roots")]
static ROOTS: RwLock<Option<Option<Roots>>> = RwLock::new(None);

fn requires_explicit_roots(os: &str) -> bool {
    matches!(os, "android" | "ios" | "tvos")
}

impl Roots {
    fn private(files: PathBuf, cache: PathBuf) -> Self {
        Self { accounts: files.join("data"), files, cache }
    }

    fn validate(&self) -> io::Result<()> {
        if !self.files.is_absolute()
            || !self.cache.is_absolute()
            || !self.accounts.is_absolute()
            || self.files == self.cache
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "需要独立的绝对路径"));
        }
        Ok(())
    }
}

#[cfg(any(not(feature = "test-roots"), test))]
fn set_roots_in(slot: &OnceLock<Option<Roots>>, requested: Roots) -> io::Result<()> {
    requested.validate()?;
    if let Err(other) = slot.set(Some(requested))
        && slot.get() != Some(&other)
    {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "不可切换运行中的数据目录"));
    }
    Ok(())
}

#[cfg(any(not(feature = "test-roots"), test))]
fn roots_in(slot: &OnceLock<Option<Roots>>, explicit_only: bool) -> io::Result<Option<&Roots>> {
    if explicit_only {
        return slot
            .get()
            .and_then(Option::as_ref)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "未设置应用私有目录"));
    }
    Ok(slot.get_or_init(|| None).as_ref())
}

pub fn set_roots(files: PathBuf, cache: PathBuf) -> io::Result<()> {
    bind(Roots::private(files, cache))
}

#[cfg(windows)]
pub const COMPONENT_PORTABLE_ROOT: &str = "GILIGILI_COMPONENT_PORTABLE_ROOT";

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
fn component_portable_root() -> Option<PathBuf> {
    #[cfg(windows)]
    return std::env::var_os(COMPONENT_PORTABLE_ROOT).map(PathBuf::from);
    #[cfg(not(windows))]
    None
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
pub fn terminal_directories() -> io::Result<(PathBuf, PathBuf)> {
    if let Some(root) = component_portable_root() {
        if !root.is_absolute() {
            return Err(io::Error::other("无效的便携目录"));
        }
        return Ok((root.join("tui"), root.join("cache/tui")));
    }
    let private = |base: Option<PathBuf>| {
        base.map(|path| path.join("giligili-tui"))
            .ok_or_else(|| io::Error::other("找不到用户数据目录"))
    };
    let data = private(dirs::data_local_dir())?;
    let mut cache = private(dirs::cache_dir())?;
    if cache == data {
        cache.push("cache");
    }
    Ok((data, cache))
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
pub fn set_terminal_roots(files: PathBuf, cache: PathBuf) -> io::Result<()> {
    let base = files.parent().ok_or_else(|| io::Error::other("找不到用户数据目录"))?;
    bind(Roots {
        accounts: component_portable_root()
            .map_or_else(|| base.join(APPLICATION_DIRECTORY), |root| root.join("data")),
        files: files.join(APPLICATION_DIRECTORY),
        cache: cache.join(APPLICATION_DIRECTORY),
    })
}

#[cfg(not(feature = "test-roots"))]
fn bind(requested: Roots) -> io::Result<()> {
    set_roots_in(&ROOTS, requested)
}

#[cfg(feature = "test-roots")]
fn bind(requested: Roots) -> io::Result<()> {
    requested.validate()?;
    let mut slot = ROOTS.write().unwrap_or_else(|e| e.into_inner());
    match slot.as_ref() {
        None => {
            *slot = Some(Some(requested));
            Ok(())
        }
        Some(Some(existing)) if *existing == requested => Ok(()),
        Some(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists, "不可切换运行中的数据目录")),
    }
}

#[cfg(feature = "test-roots")]
pub fn reset_roots_for_test() {
    *ROOTS.write().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(not(feature = "test-roots"))]
fn roots() -> io::Result<Option<Roots>> {
    roots_in(&ROOTS, requires_explicit_roots(std::env::consts::OS)).map(|r| r.cloned())
}

#[cfg(feature = "test-roots")]
fn roots() -> io::Result<Option<Roots>> {
    let explicit_only = requires_explicit_roots(std::env::consts::OS);
    {
        let slot = ROOTS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(bound) = slot.as_ref() {
            return if explicit_only && bound.is_none() {
                Err(io::Error::new(io::ErrorKind::NotConnected, "未设置应用私有目录"))
            } else {
                Ok(bound.clone())
            };
        }
    }
    if explicit_only {
        return Err(io::Error::new(io::ErrorKind::NotConnected, "未设置应用私有目录"));
    }
    let mut slot = ROOTS.write().unwrap_or_else(|e| e.into_inner());
    Ok(slot.get_or_insert(None).clone())
}

const APPLICATION_DIRECTORY: &str = "giligili";

#[cfg(any(feature = "cli", feature = "full"))]
pub fn config_dir() -> io::Result<PathBuf> {
    if let Some(roots) = roots()? {
        return Ok(roots.files.join("settings"));
    }
    let root = dirs::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到应用配置目录"))?;
    Ok(root.join(APPLICATION_DIRECTORY))
}

pub fn data_root() -> Result<PathBuf, String> {
    if let Some(roots) = roots().map_err(|error| error.to_string())? {
        return Ok(roots.files.join("data"));
    }
    dirs::data_local_dir()
        .map(|root| root.join(APPLICATION_DIRECTORY))
        .ok_or_else(|| "找不到应用数据目录。".to_owned())
}

pub fn cache_dir() -> Result<PathBuf, String> {
    if let Some(roots) = roots().map_err(|error| error.to_string())? {
        return Ok(roots.cache.clone());
    }
    match dirs::cache_dir() {
        Some(root) => Ok(root.join(APPLICATION_DIRECTORY)),
        None => data_root().map(|root| root.join("cache")),
    }
}

#[cfg(feature = "full")]
pub fn http_cache_dir() -> Result<PathBuf, String> {
    cache_dir().map(|root| root.join("http-cache"))
}

#[cfg(feature = "accounts")]
pub fn accounts_root() -> Result<PathBuf, String> {
    match roots().map_err(|error| error.to_string())? {
        Some(roots) => Ok(roots.accounts),
        None => data_root(),
    }
}

#[cfg(feature = "accounts")]
pub fn accounts_dir() -> Result<PathBuf, String> {
    ensure_dir(accounts_root()?)
}

#[cfg(feature = "full")]
pub fn data_dir() -> Result<PathBuf, String> {
    ensure_dir(data_root()?)
}

#[cfg(any(feature = "accounts", feature = "full"))]
fn ensure_dir(path: PathBuf) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&path).map_err(|error| format!("无法创建应用数据目录。{error}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ios_requires_explicit_roots_without_locking_before_set_roots() {
        for os in ["android", "ios", "tvos"] {
            assert!(requires_explicit_roots(os), "{os} should require explicit roots");
        }
        for os in ["linux", "macos", "windows"] {
            assert!(!requires_explicit_roots(os), "{os} should allow default roots");
        }

        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        let cache = dir.path().join("cache");

        let ios_slot = OnceLock::new();
        let error = roots_in(&ios_slot, requires_explicit_roots("ios")).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotConnected);
        set_roots_in(&ios_slot, Roots::private(files.clone(), cache.clone())).unwrap();
        let bound = roots_in(&ios_slot, requires_explicit_roots("ios")).unwrap().unwrap();
        assert_eq!(bound.files, files);
        assert_eq!(bound.cache, cache);

        let desktop_slot = OnceLock::new();
        assert!(
            roots_in(&desktop_slot, requires_explicit_roots("linux"))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            set_roots_in(&desktop_slot, Roots::private(files, cache))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
    }
}
