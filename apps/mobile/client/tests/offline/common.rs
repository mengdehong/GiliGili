use app_core::{Application, NetworkPrefs, RequestError};
use storage::{backup::WebDav, cache::Cache, offline::LocalFiles};

#[cfg(feature = "test-fixtures")]
pub type ProcessGuard = mobile_client::IsolatedProcessGuard;

#[cfg(feature = "test-fixtures")]
pub fn isolated_guard() -> Result<ProcessGuard, &'static str> {
    mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")
}

#[cfg(not(feature = "test-fixtures"))]
pub struct ProcessGuard {
    dir: tempfile::TempDir,
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(not(feature = "test-fixtures"))]
impl ProcessGuard {
    pub fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

#[cfg(not(feature = "test-fixtures"))]
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        storage::reset_roots_for_test();
    }
}

#[cfg(not(feature = "test-fixtures"))]
pub fn isolated_guard() -> Result<ProcessGuard, &'static str> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    storage::reset_roots_for_test();
    let dir = tempfile::tempdir().map_err(|_| "temporary root")?;
    Ok(ProcessGuard { dir, _lock: lock })
}

pub fn guest() -> Result<(ProcessGuard, Application), &'static str> {
    let dir = isolated_guard()?;
    mobile_client::set_roots(dir.path().join("files"), dir.path().join("cache"))
        .map_err(|_| "private roots")?;
    #[expect(deprecated, reason = "Keep the mobile ring provider shared with NSH")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let prefs = NetworkPrefs::default();
    let cache = Cache::open_or_memory(8 << 20);
    let api = adapter::connect(&prefs, cache, adapter::MediaBudget::Compact);
    Ok((
        dir,
        Application::new(api, storage::Repositories, WebDav, LocalFiles),
    ))
}

pub fn public<T>(request: Result<T, RequestError>) -> Result<T, &'static str> {
    request.map_err(|e| e.diagnostic())
}
