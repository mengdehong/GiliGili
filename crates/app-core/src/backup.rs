use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::Application;

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct WebDavPrefs {
    pub address: String,
    pub username: String,
    pub password: String,
    pub directory: String,
}

pub trait BackupTransfer: Send + Sync {
    fn check(&self, prefs: &WebDavPrefs) -> Result<(), String>;
    fn upload(&self, prefs: &WebDavPrefs, bytes: &[u8]) -> Result<(), String>;
    fn download(&self, prefs: &WebDavPrefs) -> Result<Vec<u8>, String>;
}

pub trait BackupSettings: Default + Serialize + DeserializeOwned {
    fn normalize_backup(&mut self);
    fn retain_webdav(&mut self, current: &Self);
    fn reset_preferences(&self) -> Self;
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Format {
    Settings,
    Accounts,
    Archive,
}

impl Format {
    pub const fn filename(self) -> &'static str {
        match self {
            Self::Settings => "giligili-settings.json",
            Self::Accounts => "giligili-accounts.json",
            Self::Archive => "giligili-data.zip",
        }
    }
}

pub enum BackupInput<'a> {
    File(&'a Path),
    Bytes(&'a [u8]),
}

pub struct CustomFont {
    pub file: FontFile,
    pub bytes: Vec<u8>,
    pub family: String,
}

#[derive(Clone)]
pub struct FontFile {
    pub name: String,
    pub content_id: u64,
}

impl FontFile {
    pub fn new(name: String, bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self {
            name,
            content_id: hasher.finish(),
        }
    }
}

pub enum FontChange {
    Installed(FontFile),
    Removed,
}

pub trait LocalData<S>: Send + Sync {
    fn load_settings(&self) -> io::Result<S>;

    fn save_settings(&self, settings: &S) -> io::Result<()>;

    fn encode_backup(&self, format: Format, settings: &S) -> Result<Vec<u8>, String>;

    fn write_backup(&self, format: Format, path: &Path, settings: &S) -> Result<(), String>;

    fn prepare_backup(
        &self,
        format: Format,
        input: BackupInput<'_>,
    ) -> Result<Box<dyn PreparedImport<S>>, String>;

    fn prepare_settings_reset(&self) -> Box<dyn PreparedImport<S>>;

    fn load_font(&self) -> Result<Option<CustomFont>, String>;

    fn install_font(&self, path: &Path) -> Result<FontFile, String>;

    fn remove_font(&self) -> Result<(), String>;

    fn schedule_reset(&self) -> io::Result<()>;

    fn run_pending_reset(&self) -> Result<bool, String>;

    fn record_error(&self, event: &str, detail: &str);

    fn error_log_size(&self) -> io::Result<u64>;

    fn read_error_log(&self) -> io::Result<String>;

    fn clear_error_log(&self) -> io::Result<()>;

    fn uninstall_data_size(&self, data: UninstallData) -> io::Result<u64>;
}

#[derive(Clone, Copy)]
pub enum UninstallData {
    CacheAndLogs,
    Configuration,
}

#[derive(Clone, Copy)]
pub struct UninstallScope {
    pub cache_and_logs: bool,
    pub configuration: bool,
}

impl Default for UninstallScope {
    fn default() -> Self {
        Self {
            cache_and_logs: true,
            configuration: false,
        }
    }
}

impl UninstallScope {
    pub fn selected(self) -> impl Iterator<Item = UninstallData> {
        [
            self.cache_and_logs.then_some(UninstallData::CacheAndLogs),
            self.configuration.then_some(UninstallData::Configuration),
        ]
        .into_iter()
        .flatten()
    }
}

pub trait PreparedImport<S>: Send {
    fn confirmation(&self) -> String;

    fn apply(self: Box<Self>, current_settings: &S) -> Result<ApplyReport<S>, String>;
}

#[derive(Default)]
pub struct ApplyReport<S> {
    pub settings: Option<S>,
    pub accounts_changed: bool,
    pub font_change: Option<FontChange>,
    succeeded: Vec<&'static str>,
    failed: Vec<(&'static str, String)>,
}

impl<S> ApplyReport<S> {
    pub fn record(&mut self, label: &'static str, result: Result<(), String>) -> bool {
        match result {
            Ok(()) => {
                self.succeeded.push(label);
                true
            }
            Err(error) => {
                self.failed.push((label, error));
                false
            }
        }
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }

    pub fn message(&self) -> String {
        let mut lines = Vec::new();
        if !self.succeeded.is_empty() {
            lines.push(format!("已恢复：{}。", self.succeeded.join("、")));
        }
        for (label, error) in &self.failed {
            lines.push(format!("{label}恢复失败。{error}"));
        }
        lines.join("\n")
    }
}

impl Application {
    pub fn check_webdav(&self, prefs: &WebDavPrefs) -> Result<(), String> {
        self.backup.check(prefs)
    }

    pub fn upload_settings_backup<S>(
        &self,
        local: &dyn LocalData<S>,
        prefs: &WebDavPrefs,
        settings: &S,
    ) -> Result<(), String> {
        let bytes = local.encode_backup(Format::Settings, settings)?;
        self.backup.upload(prefs, &bytes)
    }

    pub fn prepare_webdav_restore<S>(
        &self,
        local: &dyn LocalData<S>,
        prefs: &WebDavPrefs,
    ) -> Result<Box<dyn PreparedImport<S>>, String> {
        let bytes = self.backup.download(prefs)?;
        local.prepare_backup(Format::Settings, BackupInput::Bytes(&bytes))
    }
}
