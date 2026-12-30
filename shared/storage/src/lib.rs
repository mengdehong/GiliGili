pub mod accounts;
pub mod backup;
pub mod cache;
pub mod cli;
pub mod error_log;
pub mod history;
pub mod offline;
mod paths;
pub use paths::cache_dir;
#[cfg(feature = "test-roots")]
pub use paths::reset_roots_for_test;
pub use paths::set_roots;
pub mod reset;
pub mod settings;
pub mod snapshots;
pub mod uninstall;

pub struct Repositories;

impl app_core::Repositories for Repositories {
    fn accounts(&self) -> Result<Box<dyn app_core::accounts::Accounts>, String> {
        accounts::account_repository()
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
