use std::sync::{Mutex, MutexGuard};

use app_core::{Application, NetworkPrefs, RequestError};
use storage::{backup::WebDav, cache::Cache, offline::LocalFiles};

pub struct Roots {
    dir: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Roots {
    fn drop(&mut self) {
        storage::reset_roots_for_test();
    }
}

pub fn guest() -> Result<(Roots, Application), &'static str> {
    static LOCK: Mutex<()> = Mutex::new(());
    let roots = Roots {
        dir: tempfile::tempdir().map_err(|_| "temporary root")?,
        _lock: LOCK.lock().unwrap_or_else(|e| e.into_inner()),
    };
    let dir = roots.dir.path();
    mobile_client::set_roots(dir.join("files"), dir.join("cache")).map_err(|_| "private roots")?;
    #[expect(deprecated, reason = "Keep the mobile ring provider shared with NSH")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cache = Cache::open_or_memory(8 << 20);
    let api = adapter::connect(
        &NetworkPrefs::default(),
        cache,
        adapter::MediaBudget::Compact,
        env!("CARGO_PKG_VERSION"),
    );
    Ok((
        roots,
        Application::new(api, storage::Repositories, WebDav, LocalFiles),
    ))
}

pub fn public<T>(request: Result<T, RequestError>) -> Result<T, &'static str> {
    request.map_err(|e| e.diagnostic())
}
