#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::sync::Arc;

use app_core::Application;
use storage::{backup::WebDav, cache::MemoryCache, offline::LocalFiles};

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
#[global_allocator]
static ALLOCATOR: memory_allocator::MiMalloc = memory_allocator::MiMalloc;

fn main() {
    #[cfg(target_os = "linux")]
    memory_allocator::initialize_linux();

    #[cfg(target_os = "macos")]
    if let Some(status) = platform::uninstall::run_helper(storage::uninstall::clear) {
        std::process::exit(status);
    }

    app_ui::run(
        storage::backup::LocalFiles,
        media_mpv::MpvBackend::default(),
        |prefs| {
            let cache = Arc::new(MemoryCache::new(prefs.cache_max_bytes));
            Ok(Application::new(
                adapter::connect(prefs, cache)?,
                storage::Repositories,
                WebDav,
                LocalFiles,
            ))
        },
    );
}
