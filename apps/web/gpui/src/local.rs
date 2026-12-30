use std::{
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use app_core::backup::{
    ApplyReport, BackupInput, BackupSettings, CustomFont, FontFile, Format, LocalData, PreparedImport,
    UninstallData,
};
use app_ui::Settings;

const SETTINGS_STORAGE_KEY: &str = "giligili.gpui.demo.settings";

pub struct WebLocalData {
    settings_json: Mutex<Option<String>>,
    errors: Mutex<String>,
    pending_reset: Mutex<bool>,
}

impl Default for WebLocalData {
    fn default() -> Self {
        let initial =
            browser_storage().and_then(|storage| storage.get_item(SETTINGS_STORAGE_KEY).ok().flatten());
        Self {
            settings_json: Mutex::new(initial),
            errors: Mutex::new(String::new()),
            pending_reset: Mutex::new(false),
        }
    }
}

fn browser_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

struct WebSettingsImport {
    label: String,
    settings: Settings,
}

impl PreparedImport<Settings> for WebSettingsImport {
    fn confirmation(&self) -> String {
        self.label.clone()
    }

    fn apply(self: Box<Self>, current_settings: &Settings) -> Result<ApplyReport<Settings>, String> {
        let mut next = self.settings;
        next.normalize_backup();
        next.retain_webdav(current_settings);
        let mut report = ApplyReport::default();
        report.record("应用设置", Ok(()));
        report.settings = Some(next);
        Ok(report)
    }
}

struct WebSettingsReset;

impl PreparedImport<Settings> for WebSettingsReset {
    fn confirmation(&self) -> String {
        "将界面与播放偏好恢复为默认值。".to_owned()
    }

    fn apply(self: Box<Self>, current_settings: &Settings) -> Result<ApplyReport<Settings>, String> {
        let mut report = ApplyReport::default();
        report.record("默认设置", Ok(()));
        report.settings = Some(current_settings.reset_preferences());
        Ok(report)
    }
}

impl LocalData<Settings> for WebLocalData {
    fn load_settings(&self) -> io::Result<Settings> {
        let raw = self
            .settings_json
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match raw {
            Some(text) if !text.trim().is_empty() => serde_json::from_str(&text)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            _ => Ok(Settings {
                watch_sync_enabled: Some(false),
                ..Settings::default()
            }),
        }
    }

    fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        let encoded = serde_json::to_string_pretty(settings)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some(storage) = browser_storage() {
            let _ = storage.set_item(SETTINGS_STORAGE_KEY, &encoded);
        }
        *self.settings_json.lock().unwrap_or_else(PoisonError::into_inner) = Some(encoded);
        Ok(())
    }

    fn encode_backup(&self, format: Format, settings: &Settings) -> Result<Vec<u8>, String> {
        match format {
            Format::Settings => serde_json::to_vec_pretty(settings).map_err(|error| error.to_string()),
            Format::Accounts | Format::Archive => {
                Err("浏览器演示环境不支持导出本地账号归档。".to_owned())
            }
        }
    }

    fn write_backup(&self, _format: Format, _path: &Path, _settings: &Settings) -> Result<(), String> {
        Err("浏览器演示环境不支持直接写入本地文件系统。".to_owned())
    }

    fn prepare_backup(
        &self,
        format: Format,
        input: BackupInput<'_>,
    ) -> Result<Box<dyn PreparedImport<Settings>>, String> {
        if format != Format::Settings {
            return Err("浏览器演示环境仅支持导入设置 JSON。".to_owned());
        }
        let bytes = match input {
            BackupInput::Bytes(bytes) => bytes,
            BackupInput::File(_) => {
                return Err("浏览器演示环境不支持直接读取本地文件路径。".to_owned());
            }
        };
        let mut settings: Settings =
            serde_json::from_slice(bytes).map_err(|error| format!("设置文件格式无效：{error}"))?;
        settings.normalize_backup();
        Ok(Box::new(WebSettingsImport {
            label: "即将应用导入的界面与播放偏好设置。".to_owned(),
            settings,
        }))
    }

    fn prepare_settings_reset(&self) -> Box<dyn PreparedImport<Settings>> {
        Box::new(WebSettingsReset)
    }

    fn load_font(&self) -> Result<Option<CustomFont>, String> {
        Ok(None)
    }

    fn install_font(&self, _path: &Path) -> Result<FontFile, String> {
        Err("浏览器演示环境使用内置字体与系统回退字体。".to_owned())
    }

    fn remove_font(&self) -> Result<(), String> {
        Ok(())
    }

    fn schedule_reset(&self) -> io::Result<()> {
        *self.pending_reset.lock().unwrap_or_else(PoisonError::into_inner) = true;
        Ok(())
    }

    fn run_pending_reset(&self) -> Result<bool, String> {
        let should_reset = std::mem::replace(
            &mut *self.pending_reset.lock().unwrap_or_else(PoisonError::into_inner),
            false,
        );
        if should_reset {
            if let Some(storage) = browser_storage() {
                let _ = storage.remove_item(SETTINGS_STORAGE_KEY);
            }
            *self.settings_json.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        Ok(should_reset)
    }

    fn record_error(&self, event: &str, detail: &str) {
        let mut log = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        if !log.is_empty() {
            log.push('\n');
        }
        log.push_str(event);
        log.push_str(": ");
        log.push_str(detail);
    }

    fn error_log_directory(&self) -> io::Result<PathBuf> {
        Ok(PathBuf::from("/browser-session"))
    }

    fn error_log_size(&self) -> io::Result<u64> {
        let len = self.errors.lock().unwrap_or_else(PoisonError::into_inner).len();
        Ok(len as u64)
    }

    fn read_error_log(&self) -> io::Result<String> {
        Ok(self.errors.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    fn clear_error_log(&self) -> io::Result<()> {
        self.errors.lock().unwrap_or_else(PoisonError::into_inner).clear();
        Ok(())
    }

    fn uninstall_data_size(&self, _data: UninstallData) -> io::Result<u64> {
        let settings_len = self
            .settings_json
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(0, String::len);
        Ok(settings_len as u64)
    }
}
