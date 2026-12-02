mod archive;
mod font;
mod webdav;

use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

use giligili::{
    bilibili::accounts::{AccountBackup, AccountStore},
    history::{HistoryPreferences, HistoryStore},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use tempfile::NamedTempFile;

use crate::preferences::Settings;

pub(crate) use font::{inspect_font, install_font, load_font, reset_font};
pub(crate) use webdav::WebDavPrefs;

const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
const APPLICATION: &str = "giligili";
const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Format {
    Settings,
    Accounts,
    Archive,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Settings,
    Accounts,
    Archive,
}

impl Format {
    pub(crate) const fn filename(self) -> &'static str {
        match self {
            Self::Settings => "giligili-settings.json",
            Self::Accounts => "giligili-accounts.json",
            Self::Archive => "giligili-data.zip",
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Settings | Self::Accounts => MAX_JSON_BYTES,
            Self::Archive => archive::MAX_BYTES,
        }
    }

    pub fn read(self, path: &Path) -> Result<Import, String> {
        let file = File::open(path).map_err(|_| "无法打开备份文件。")?;
        self.decode(&read_bounded(file, self.max_bytes())?)
    }

    pub fn decode(self, bytes: &[u8]) -> Result<Import, String> {
        check_size(bytes.len(), self.max_bytes())?;
        let import = match self {
            Self::Settings => ImportData::Settings(Box::new(SettingsSnapshot::decode(bytes)?)),
            Self::Accounts => ImportData::Accounts(decode_json(bytes, Kind::Accounts)?),
            Self::Archive => ImportData::Archive(Box::new(archive::Archive::decode(bytes)?)),
        };
        Ok(Import(import))
    }

    pub fn encode(self, settings: &Settings, data_dir: &Path) -> Result<Vec<u8>, String> {
        let bytes = match self {
            Self::Settings => {
                SettingsSnapshot::capture(settings, &history_store(data_dir)?)?.encode()?
            }
            Self::Accounts => encode_accounts(&account_store(data_dir)?)?,
            Self::Archive => archive::encode(settings, data_dir)?,
        };
        check_size(bytes.len(), self.max_bytes())?;
        Ok(bytes)
    }

    pub fn write(self, path: &Path, settings: &Settings, data_dir: &Path) -> Result<(), String> {
        let bytes = self.encode(settings, data_dir)?;
        write_private(path, &bytes).map_err(|_| "无法保存备份文件。".to_owned())
    }
}

#[derive(Deserialize, Serialize)]
struct Header {
    app: String,
    version: u32,
    kind: Kind,
}

impl Header {
    fn new(kind: Kind) -> Self {
        Self {
            app: APPLICATION.to_owned(),
            version: SCHEMA_VERSION,
            kind,
        }
    }

    fn check(&self, kind: Kind) -> Result<(), String> {
        if self.app != APPLICATION {
            return Err("此备份来自其他应用。".to_owned());
        }
        if self.version != SCHEMA_VERSION {
            return Err(format!("此版本不支持格式版本 {} 的备份。", self.version));
        }
        if self.kind != kind {
            return Err("备份类别与所选导入方式不符。".to_owned());
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Envelope<T> {
    #[serde(flatten)]
    header: Header,
    data: T,
}

fn encode_json<T: Serialize>(value: &T, kind: Kind) -> Result<Vec<u8>, String> {
    let envelope = Envelope {
        header: Header::new(kind),
        data: value,
    };
    serde_json::to_vec_pretty(&envelope).map_err(|_| "无法生成备份内容。".to_owned())
}

fn decode_json<T: DeserializeOwned>(bytes: &[u8], kind: Kind) -> Result<T, String> {
    #[derive(Deserialize)]
    struct Encoded<'a> {
        #[serde(flatten)]
        header: Header,
        #[serde(borrow)]
        data: &'a RawValue,
    }

    let envelope: Encoded<'_> = serde_json::from_slice(bytes).map_err(|_| "备份格式有误。")?;
    envelope.header.check(kind)?;
    serde_json::from_str(envelope.data.get()).map_err(|_| "备份数据格式有误。".to_owned())
}

#[derive(Deserialize, Serialize)]
struct SettingsSnapshot {
    #[serde(serialize_with = "serialize_settings")]
    settings: Settings,
    preferences: HistoryPreferences,
}

fn serialize_settings<S: serde::Serializer>(
    settings: &Settings,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut value = serde_json::to_value(settings).map_err(serde::ser::Error::custom)?;
    value
        .as_object_mut()
        .expect("Settings is an object")
        .remove("webdav");
    value.serialize(serializer)
}

impl SettingsSnapshot {
    fn capture(settings: &Settings, history: &HistoryStore) -> Result<Self, String> {
        let mut settings = settings.clone();
        settings.webdav = WebDavPrefs::default();
        let preferences = history
            .backup_preferences()
            .map_err(|_| "无法读取播放和搜索偏好。")?;
        Ok(Self {
            settings,
            preferences,
        })
    }

    fn encode(&self) -> Result<Vec<u8>, String> {
        encode_json(self, Kind::Settings)
    }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut snapshot: Self = decode_json(bytes, Kind::Settings)?;
        snapshot.settings.normalize();
        snapshot.preferences.normalize()?;
        Ok(snapshot)
    }

    fn apply(
        self,
        current_settings: &Settings,
        history: &Result<HistoryStore, String>,
        report: &mut ApplyReport,
    ) {
        let mut settings = self.settings;
        settings.webdav = current_settings.webdav.clone();
        let saved = settings.save().map_err(|_| "无法保存设置。".to_owned());
        if report.record("应用设置", saved) {
            report.settings = Some(settings);
        }
        report.record(
            "播放和搜索偏好",
            update_history(history, |store| {
                store.restore_preferences(&self.preferences)
            }),
        );
    }
}

pub(crate) struct Import(ImportData);

enum ImportData {
    Settings(Box<SettingsSnapshot>),
    Accounts(AccountBackup),
    Archive(Box<archive::Archive>),
    ResetSettings,
}

impl Import {
    pub fn reset_settings() -> Self {
        Self(ImportData::ResetSettings)
    }

    pub fn confirmation(&self) -> String {
        match &self.0 {
            ImportData::Settings(_) => "将覆盖应用设置、播放和搜索偏好。".to_owned(),
            ImportData::Accounts(_) => "将覆盖本地登录信息和各用途的账号选择。".to_owned(),
            ImportData::Archive(backup) => backup.confirmation(),
            ImportData::ResetSettings => "将重置应用设置、播放和搜索偏好。".to_owned(),
        }
    }

    pub fn apply(self, current_settings: &Settings, data_dir: &Path) -> ApplyReport {
        let mut report = ApplyReport::default();
        match self.0 {
            ImportData::Settings(snapshot) => {
                snapshot.apply(current_settings, &history_store(data_dir), &mut report);
            }
            ImportData::Accounts(accounts) => report.apply_accounts(Ok(accounts), data_dir),
            ImportData::Archive(backup) => backup.apply(current_settings, data_dir, &mut report),
            ImportData::ResetSettings => {
                let snapshot = SettingsSnapshot {
                    settings: Settings::default(),
                    preferences: HistoryPreferences::default(),
                };
                snapshot.apply(current_settings, &history_store(data_dir), &mut report);
            }
        }
        report
    }
}

#[derive(Default)]
pub(crate) struct ApplyReport {
    pub settings: Option<Settings>,
    pub accounts_changed: bool,
    pub font_changed: bool,
    succeeded: Vec<&'static str>,
    failed: Vec<(&'static str, String)>,
}

impl ApplyReport {
    fn record(&mut self, label: &'static str, result: Result<(), String>) -> bool {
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

    fn apply_accounts(&mut self, accounts: Result<AccountBackup, String>, data_dir: &Path) {
        let result = accounts.and_then(|accounts| {
            account_store(data_dir)?
                .restore_backup(&accounts)
                .map_err(|error| error.to_string())
        });
        self.accounts_changed = self.record("登录信息", result);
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

fn account_store(data_dir: &Path) -> Result<AccountStore, String> {
    AccountStore::open(data_dir.join(AccountStore::FILENAME)).map_err(|error| error.to_string())
}

fn encode_accounts(store: &AccountStore) -> Result<Vec<u8>, String> {
    let snapshot = store.backup().map_err(|error| error.to_string())?;
    encode_json(&snapshot, Kind::Accounts)
}

fn history_store(data_dir: &Path) -> Result<HistoryStore, String> {
    HistoryStore::open(data_dir.join(HistoryStore::FILENAME))
        .map_err(|_| "无法访问本地历史数据库。".to_owned())
}

fn update_history(
    history: &Result<HistoryStore, String>,
    apply: impl FnOnce(&HistoryStore) -> rusqlite::Result<()>,
) -> Result<(), String> {
    apply(history.as_ref().map_err(Clone::clone)?)
        .map_err(|_| "无法写入本地历史数据库。".to_owned())
}

fn read_bounded(input: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取备份内容。")?;
    check_size(bytes.len(), limit)?;
    Ok(bytes)
}

fn check_size(size: usize, limit: usize) -> Result<(), String> {
    if size <= limit {
        Ok(())
    } else {
        Err("备份内容超过大小限制。".to_owned())
    }
}

fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = NamedTempFile::new_in(directory)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
