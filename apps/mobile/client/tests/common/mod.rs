use app_core::{Application, NetworkPrefs, RequestError};
use storage::{backup::WebDav, cache::Cache, offline::LocalFiles};

pub fn guest() -> Result<(tempfile::TempDir, Application), &'static str> {
    let dir = tempfile::tempdir().map_err(|_| "tempdir")?;
    mobile_client::set_roots(dir.path().join("files"), dir.path().join("cache"))
        .map_err(|_| "private roots")?;
    #[expect(deprecated, reason = "Keep the mobile ring provider shared with NSH")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let prefs = NetworkPrefs::default();
    let cache = Cache::open_or_memory(8 << 20);
    let api = adapter::connect(&prefs, cache, adapter::MediaBudget::Compact)
        .map_err(|_| "guest network")?;
    Ok((
        dir,
        Application::new(api, storage::Repositories, WebDav, LocalFiles),
    ))
}

pub fn public<T>(request: Result<T, RequestError>) -> Result<T, &'static str> {
    request.map_err(|e| e.diagnostic())
}
