use std::time::Duration;

use nsh_core::{
    element::{host_call, host_call_with, host_post, on_host_event},
    host_channel::{HostCallOptions, HostError},
};
use serde_json::Value;

pub const ENVIRONMENT: &str = "giligili.environment";
pub const GET_ENVIRONMENT: &str = "giligili.getEnvironment";
pub const FORM_FACTOR: &str = "giligili.formFactor";
pub const THEME: &str = "giligili.theme";
pub const HOME_VISIBLE: &str = "giligili.homeVisible";
pub const CLIPBOARD_SUGGESTION: &str = "giligili.clipboardSuggestion";
pub const CLIPBOARD_LINKS: &str = "giligili.clipboardLinks";
pub const CODECS: &str = "giligili.codecs";
pub const KEY: &str = "giligili.key";
pub const KEY_UP: &str = "giligili.keyUp";
pub const SHORTCUT: &str = "giligili.shortcut";
pub const FULLSCREEN: &str = "giligili.fullscreen";
pub const ROTATE: &str = "giligili.rotate";
pub const CAN_ROTATE: &str = "giligili.canRotate";
pub const SECURE: &str = "giligili.secure";
pub const EXPORT_SETTINGS: &str = "giligili.exportSettings";
pub const INSTALL_UPDATE: &str = "giligili.installUpdate";
pub const CLEAR_APP_DATA: &str = "giligili.clearAppData";
pub const SAVE_MEDIA: &str = "giligili.saveMedia";
pub const WEB_SESSION: &str = "giligili.webSession";
pub const FINISH: &str = "giligili.finish";
pub const CAN_BACK: &str = "giligili.canBack";
pub const PIP: &str = "giligili.pip";
pub const PIP_MODE: &str = "giligili.pipMode";
pub const MULTI_WINDOW: &str = "giligili.multiWindow";
pub const SCAN_QR: &str = "giligili.scanQr";
pub const VOICE_SEARCH: &str = "giligili.voiceSearch";
pub const BACKGROUND_DOWNLOAD: &str = "giligili.backgroundDownload";
pub const BACKGROUND_DOWNLOAD_CONTROL: &str = "giligili.backgroundDownloadControl";
pub const SCREENSHOT_READY: &str = "giligili.screenshotReady";

pub const WEB_HOST_CHANNELS: &[&str] = &[
    ENVIRONMENT,
    GET_ENVIRONMENT,
    FORM_FACTOR,
    THEME,
    HOME_VISIBLE,
    CLIPBOARD_SUGGESTION,
    CLIPBOARD_LINKS,
    CODECS,
    KEY,
    KEY_UP,
    SHORTCUT,
    FULLSCREEN,
    ROTATE,
    CAN_ROTATE,
    SECURE,
    EXPORT_SETTINGS,
    FINISH,
    CAN_BACK,
    MULTI_WINDOW,
];

pub async fn call(name: &str, data: Value) -> Result<Value, HostError> {
    host_call(name, data).await
}

pub async fn call_unbounded(name: &str, data: Value) -> Result<Value, HostError> {
    host_call_with(
        name,
        data,
        HostCallOptions::default().timeout(Duration::ZERO),
    )
    .await
}

pub fn post(name: &str, data: Value) {
    host_post(name, data);
}

pub fn on_event(name: &str, handler: impl Fn(&Value) + 'static) {
    on_host_event(name, handler);
}
