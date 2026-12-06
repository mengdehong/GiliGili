pub mod accounts;
pub mod backup;
pub mod cache;
mod error_log;
pub mod history;
pub mod offline;
mod paths;
mod reset;
mod settings;
#[cfg(target_os = "macos")]
pub mod uninstall;

pub struct Repositories;

impl app_core::Repositories for Repositories {
    fn accounts(&self) -> Result<Box<dyn app_core::accounts::Accounts>, String> {
        accounts::account_repository()
    }

    fn history(&self) -> Result<Box<dyn app_core::history::History>, String> {
        let path = paths::data_dir()?.join(history::HistoryStore::FILENAME);
        history::HistoryStore::open(path)
            .map(|store| Box::new(store) as _)
            .map_err(|error| error.to_string())
    }
}
