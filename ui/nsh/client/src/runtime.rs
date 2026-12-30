use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use app_core::{Application, RequestError};
use serde_json::Value;

use crate::{
    article,
    downloads::{BackgroundObserver, Downloads, NetworkState},
    preferences::{
        Preferences,
        appearance::{Asset, Slot},
    },
    rich,
    updates::UpdateInstaller,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queue {
    Interactive,
    Playback,
    Background,
    Local,
    Write,
    Watch,
}

pub type Job = Box<dyn FnOnce(&Application) + Send>;

pub trait Executor: Send + Sync {
    fn submit(&self, queue: Queue, job: Job) -> Result<(), RequestError>;

    fn force_submit(&self, queue: Queue, job: Job) -> Result<bool, RequestError> {
        self.submit(queue, job).map(|()| false)
    }
}

pub struct InlineExecutor {
    app: Application,
}

impl InlineExecutor {
    pub fn new(app: Application) -> Self {
        Self { app }
    }
}

impl Executor for InlineExecutor {
    fn submit(&self, _queue: Queue, job: Job) -> Result<(), RequestError> {
        job(&self.app);
        Ok(())
    }
}

pub trait LocalStore: Send + Sync {
    fn load_settings(&self) -> Result<Value, RequestError>;
    fn save_settings(&self, value: &Value) -> Result<(), RequestError>;
    fn read_asset(&self, asset: Asset, slot: Slot) -> Result<Vec<u8>, RequestError>;
    fn save_asset(&self, asset: Asset, slot: Slot, bytes: &[u8]) -> Result<(), RequestError>;
    fn remove_asset(&self, asset: Asset, slot: Slot) -> Result<(), RequestError>;
}

struct MemoryState {
    settings: Value,
    assets: HashMap<(Asset, Slot), Vec<u8>>,
}

pub struct MemoryLocalStore {
    state: Mutex<MemoryState>,
}

impl Default for MemoryLocalStore {
    fn default() -> Self {
        Self::new()
    }
}

fn asset_file_error() -> RequestError {
    RequestError::Unavailable("无法读写本机外观文件，请重试。".into())
}

impl MemoryLocalStore {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryState {
                settings: Value::Null,
                assets: HashMap::new(),
            }),
        }
    }

    pub fn with_preferences(preferences: &Preferences) -> Self {
        let settings = preferences
            .encode_document(Value::Null)
            .unwrap_or(Value::Null);
        Self {
            state: Mutex::new(MemoryState {
                settings,
                assets: HashMap::new(),
            }),
        }
    }
}

impl LocalStore for MemoryLocalStore {
    fn load_settings(&self) -> Result<Value, RequestError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .clone())
    }

    fn save_settings(&self, value: &Value) -> Result<(), RequestError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings = value.clone();
        Ok(())
    }

    fn read_asset(&self, asset: Asset, slot: Slot) -> Result<Vec<u8>, RequestError> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let data = state
            .assets
            .get(&(asset, slot))
            .ok_or_else(asset_file_error)?;
        if data.is_empty() || data.len() > asset.limit() {
            return Err(asset_file_error());
        }
        Ok(data.clone())
    }

    fn save_asset(&self, asset: Asset, slot: Slot, bytes: &[u8]) -> Result<(), RequestError> {
        if bytes.is_empty() || bytes.len() > asset.limit() {
            return Err(asset_file_error());
        }
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assets
            .insert((asset, slot), bytes.to_vec());
        Ok(())
    }

    fn remove_asset(&self, asset: Asset, slot: Slot) -> Result<(), RequestError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assets
            .remove(&(asset, slot));
        Ok(())
    }
}

pub trait OfflineService: Send + Sync {
    fn start(&self);
    fn get(&self) -> Option<Downloads>;
    fn set_wifi_only(&self, wifi_only: bool);
    fn set_background_supported(&self, supported: bool);
    fn set_background_observer(&self, observer: BackgroundObserver);
    fn suspend_background(&self);
    fn set_visible(&self, visible: bool);
    fn set_network(&self, network: NetworkState);
}

pub trait MediaExporter: Send + Sync {
    fn save_original_image(
        &self,
        app: &Application,
        url: &str,
    ) -> Result<rich::SavedMedia, RequestError>;

    fn save_live_photo(
        &self,
        app: &Application,
        motion_url: &str,
    ) -> Result<rich::SavedMedia, RequestError>;

    fn export_dynamic_long_image(
        &self,
        app: &Application,
        post: &app_core::dynamics::Post,
    ) -> Result<article::SavedImage, RequestError>;
}

pub trait Diagnostics: Send + Sync {
    fn residual_offline_bytes(&self) -> Option<u64>;
    fn clear_residual_offline(&self) -> Result<(), RequestError>;
    fn error_log_size(&self) -> Result<u64, RequestError>;
    fn read_error_log(&self) -> Result<String, RequestError>;
    fn clear_error_log(&self) -> Result<(), RequestError>;
    fn schedule_reset(&self) -> Result<(), RequestError>;
    fn record_error(&self, event: &str, detail: &str);
    fn warn(&self, target: &str, detail: &str);
}

pub struct NoopDiagnostics;

impl Diagnostics for NoopDiagnostics {
    fn residual_offline_bytes(&self) -> Option<u64> {
        None
    }

    fn clear_residual_offline(&self) -> Result<(), RequestError> {
        Ok(())
    }

    fn error_log_size(&self) -> Result<u64, RequestError> {
        Ok(0)
    }

    fn read_error_log(&self) -> Result<String, RequestError> {
        Ok(String::new())
    }

    fn clear_error_log(&self) -> Result<(), RequestError> {
        Ok(())
    }

    fn schedule_reset(&self) -> Result<(), RequestError> {
        Ok(())
    }

    fn record_error(&self, event: &str, detail: &str) {
        log::warn!("{event}: {detail}");
    }

    fn warn(&self, target: &str, detail: &str) {
        log::warn!(target: target, "{detail}");
    }
}

pub struct Runtime {
    pub app: Application,
    pub preferences: Preferences,
    pub executor: Arc<dyn Executor>,
    pub store: Arc<dyn LocalStore>,
    pub downloads: Option<Arc<dyn OfflineService>>,
    pub exporter: Option<Arc<dyn MediaExporter>>,
    pub diagnostics: Arc<dyn Diagnostics>,
    pub updater: Option<Arc<dyn UpdateInstaller>>,
}

impl Runtime {
    pub fn in_memory(app: Application, preferences: Preferences) -> Self {
        let store = Arc::new(MemoryLocalStore::with_preferences(&preferences));
        Self {
            executor: Arc::new(InlineExecutor::new(app.clone())),
            app,
            preferences,
            store,
            downloads: None,
            exporter: None,
            diagnostics: Arc::new(NoopDiagnostics),
            updater: None,
        }
    }
}
