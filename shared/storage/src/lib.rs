#[cfg(feature = "accounts")]
pub mod accounts;
#[cfg(feature = "full")]
pub mod backup;
#[cfg(feature = "full")]
pub mod cache;
#[cfg(feature = "cli")]
pub mod cli;
#[cfg(all(
    feature = "accounts",
    any(
        target_os = "android",
        target_os = "ios",
        target_os = "tvos",
        feature = "test-roots"
    )
))]
pub mod credentials;
#[cfg(feature = "full")]
pub mod error_log;
#[cfg(feature = "full")]
pub mod history;
#[cfg(feature = "full")]
pub mod offline;
mod paths;
pub use paths::cache_dir;
#[cfg(windows)]
pub use paths::COMPONENT_PORTABLE_ROOT;
#[cfg(feature = "test-roots")]
pub use paths::reset_roots_for_test;
pub use paths::set_roots;
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
pub use paths::{set_terminal_roots, terminal_directories};
#[cfg(feature = "full")]
pub mod reset;
#[cfg(feature = "full")]
pub mod settings;
#[cfg(feature = "full")]
pub mod snapshots;
#[cfg(feature = "full")]
pub mod uninstall;

#[cfg(feature = "full")]
pub fn component_dir() -> Result<std::path::PathBuf, String> {
    Ok(paths::data_root()?.join("components"))
}

pub fn web_accounts_dir() -> Result<std::path::PathBuf, String> {
    Ok(paths::data_root()?.join("web").join("accounts"))
}

#[cfg(feature = "full")]
pub struct Repositories;

#[cfg(feature = "full")]
impl app_core::Repositories for Repositories {
    fn accounts(&self) -> Result<Box<dyn app_core::accounts::Accounts>, String> {
        accounts::account_repository()
    }

    fn account_revision(&self) -> Option<std::time::SystemTime> {
        let path = paths::accounts_root().ok()?.join(accounts::AccountStore::FILENAME);
        match std::fs::metadata(path) {
            Ok(metadata) => metadata.modified().ok(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(std::time::UNIX_EPOCH),
            Err(_) => None,
        }
    }

    fn playback_reader(&self) -> Result<Box<dyn app_core::history::PlaybackHistory>, String> {
        let path = paths::data_dir()?.join(history::HistoryStore::FILENAME);
        history::HistoryStore::open_read_only(path)
            .map(|store| Box::new(store) as _)
            .map_err(|error| error.to_string())
    }

    fn history(&self) -> Result<Box<dyn app_core::history::History>, String> {
        let path = paths::data_dir()?.join(history::HistoryStore::FILENAME);
        history::HistoryStore::open(path)
            .map(|store| Box::new(store) as _)
            .map_err(|error| error.to_string())
    }
}
