use std::{collections::HashMap, sync::Mutex};

use app_core::RequestError;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use nsh_client::{
    LocalStore,
    preferences::appearance::{Asset, Slot},
};
use nsh_core::storage::Storage;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub struct BrowserLocalStore {
    scope: String,
    fallback: Mutex<FallbackCache>,
}

#[derive(Default)]
struct FallbackCache {
    settings: Option<Value>,
    assets: HashMap<String, Vec<u8>>,
    kv: HashMap<String, String>,
}

fn asset_error() -> RequestError {
    RequestError::Unavailable(String::from("无法读写浏览器本地外观资源，请重试。"))
}

fn asset_name(asset: Asset) -> &'static str {
    match asset {
        Asset::Font => "font",
        Asset::Wallpaper => "wallpaper",
    }
}

fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::First => "a",
        Slot::Second => "b",
    }
}

impl BrowserLocalStore {
    pub fn new(scope: impl Into<String>) -> Self {
        Self {
            scope: scope.into(),
            fallback: Mutex::new(FallbackCache::default()),
        }
    }

    fn key(&self, suffix: &str) -> String {
        format!("giligili:{}:{suffix}", self.scope)
    }

    fn asset_key(&self, asset: Asset, slot: Slot) -> String {
        self.key(&format!("asset:{}:{}", asset_name(asset), slot_name(slot)))
    }

    pub fn get_json<T: DeserializeOwned>(&self, suffix: &str) -> Option<T> {
        let storage_key = self.key(suffix);
        let raw = Storage::get_item(&storage_key).or_else(|| {
            self.fallback
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .kv
                .get(&storage_key)
                .cloned()
        })?;
        serde_json::from_str(&raw).ok()
    }

    pub fn set_json<T: Serialize>(&self, suffix: &str, value: &T) {
        let Ok(encoded) = serde_json::to_string(value) else {
            return;
        };
        let storage_key = self.key(suffix);
        self.fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kv
            .insert(storage_key.clone(), encoded.clone());
        let _ = Storage::set_item(storage_key, encoded);
    }
}

impl LocalStore for BrowserLocalStore {
    fn load_settings(&self) -> Result<Value, RequestError> {
        let settings_key = self.key("settings");
        if let Some(raw) = Storage::get_item(&settings_key)
            && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
        {
            return Ok(parsed);
        }
        let guard = self.fallback.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.settings.clone().unwrap_or(Value::Null))
    }

    fn save_settings(&self, value: &Value) -> Result<(), RequestError> {
        let encoded = serde_json::to_string(value)
            .map_err(|_| RequestError::Unavailable(String::from("无法编码本地设置。")))?;
        let settings_key = self.key("settings");
        self.fallback.lock().unwrap_or_else(|e| e.into_inner()).settings = Some(value.clone());
        let _ = Storage::set_item(settings_key.clone(), encoded.clone());
        ui_nsh::host::post(
            "giligili.idbPut",
            json!({
                "key": settings_key,
                "value": encoded,
            }),
        );
        Ok(())
    }

    fn read_asset(&self, asset: Asset, slot: Slot) -> Result<Vec<u8>, RequestError> {
        let key = self.asset_key(asset, slot);
        if let Some(b64) = Storage::get_item(&key)
            && let Ok(bytes) = BASE64.decode(b64.trim())
            && !bytes.is_empty()
            && bytes.len() <= asset.limit()
        {
            return Ok(bytes);
        }
        let guard = self.fallback.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = guard.assets.get(&key).ok_or_else(asset_error)?;
        if bytes.is_empty() || bytes.len() > asset.limit() {
            return Err(asset_error());
        }
        Ok(bytes.clone())
    }

    fn save_asset(&self, asset: Asset, slot: Slot, bytes: &[u8]) -> Result<(), RequestError> {
        if bytes.is_empty() || bytes.len() > asset.limit() {
            return Err(asset_error());
        }
        let key = self.asset_key(asset, slot);
        let b64 = BASE64.encode(bytes);
        self.fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assets
            .insert(key.clone(), bytes.to_vec());
        let _ = Storage::set_item(key.clone(), b64.clone());
        ui_nsh::host::post(
            "giligili.idbPut",
            json!({
                "key": key,
                "value": b64,
            }),
        );
        Ok(())
    }

    fn remove_asset(&self, asset: Asset, slot: Slot) -> Result<(), RequestError> {
        let key = self.asset_key(asset, slot);
        self.fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assets
            .remove(&key);
        Storage::remove_item(&key);
        ui_nsh::host::post("giligili.idbDelete", json!({ "key": key }));
        Ok(())
    }
}
