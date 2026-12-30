#![cfg(any(target_os = "ios", target_os = "tvos"))]

mod credentials;
#[cfg(target_os = "ios")]
mod documents;
#[cfg(target_os = "ios")]
mod qr_scan;
mod video;
pub use native_overlay::{
    giligili_next_motion, giligili_plan_comments, picture::giligili_picture_size,
};

use nsh_core::element::{Appearance, Root};
use nsh_engine::HostCall;
use nsh_platform_ios::{AppView, SurfaceOptions};
use objc2::MainThreadMarker;
use objc2_ui_kit::UIView;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::{CStr, c_char},
    path::PathBuf,
    ptr,
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

static CAN_ROTATE: AtomicBool = AtomicBool::new(false);
static ROTATE_ID: AtomicU64 = AtomicU64::new(1);
static ROTATE_CALLS: Mutex<Option<HashMap<u64, HostCall>>> = Mutex::new(None);
static PIP_ID: AtomicU64 = AtomicU64::new(1);
static PIP_CALLS: Mutex<Option<HashMap<u64, HostCall>>> = Mutex::new(None);
static CLEAR_ID: AtomicU64 = AtomicU64::new(1);
static CLEAR_CALLS: Mutex<Option<HashMap<u64, HostCall>>> = Mutex::new(None);
static SAVE_MEDIA_ID: AtomicU64 = AtomicU64::new(1);
static SAVE_MEDIA_CALLS: Mutex<Option<HashMap<u64, HostCall>>> = Mutex::new(None);
static WEB_SESSION_ID: AtomicU64 = AtomicU64::new(1);
static WEB_SESSION_CALLS: Mutex<Option<HashMap<u64, HostCall>>> = Mutex::new(None);

struct Log;
impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
            || matches!(
                metadata.target(),
                "ui_nsh::features::player::session"
                    | "ui_nsh::features::player::layers"
                    | "ui_nsh::features::detail"
                    | "ui_nsh::features::feed"
                    | "ui_nsh::features::live"
            )
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        if record.level() <= log::Level::Warn {
            storage::error_log::record(
                &format!("[{}] {}", record.level(), record.target()),
                &message,
            );
        }
        eprintln!(
            "[giligili] {}",
            storage::error_log::sanitize_detail(&message)
        );
    }
    fn flush(&self) {}
}

/// # Safety
/// Called on the main thread. The parent is a live UIView and the UTF-8 path
/// is owned by the Swift caller until the call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_install(
    parent: *mut UIView,
    files: *const c_char,
    cache: *const c_char,
) -> *mut AppView {
    let Some(mtm) = MainThreadMarker::new() else {
        return ptr::null_mut();
    };
    if parent.is_null() || files.is_null() || cache.is_null() {
        return ptr::null_mut();
    }
    let (parent, files, cache) =
        unsafe { (&*parent, CStr::from_ptr(files), CStr::from_ptr(cache)) };
    let (Ok(files), Ok(cache)) = (files.to_str(), cache.to_str()) else {
        return ptr::null_mut();
    };
    let files = PathBuf::from(files);
    let cache = PathBuf::from(cache);
    if !files.is_absolute() || !cache.is_absolute() || files == cache {
        return ptr::null_mut();
    }
    let _ = storage::set_roots(files.join("giligili"), cache.join("giligili"));
    storage::error_log::install_panic_hook();
    if let Err(error) = storage::reset::run_pending() {
        storage::error_log::record("应用数据重置未完成", &error);
    }
    if log::set_logger(&Log).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
        storage::error_log::mark_logger_persisting();
    }
    ui_nsh::set_bootstrap(|req| {
        Box::pin(mobile_client::open_from_launch(
            req.params,
            req.offline,
            req.offline_replay,
        ))
    });
    let mut options = SurfaceOptions::default();
    options.support_dir = Some(cache.join("giligili").join("runtime"));
    options.limits = nsh_engine::Limits::standalone();
    const TV: bool = cfg!(target_os = "tvos");
    const UI_SCALE: f64 = if TV { 1.85 } else { 1.0 };
    let bounds = parent.bounds();
    let min_side = bounds.size.width.min(bounds.size.height);
    let smallest_width_dp = if min_side.is_finite() && min_side > 0.0 {
        (min_side / UI_SCALE).round() as u32
    } else {
        584
    };
    let view = AppView::new(mtm, bounds, options);
    let host = view.host();
    CAN_ROTATE.store(!TV, Ordering::Relaxed);
    let params = json!({
        "tv": TV,
        "device_kind": if TV { "apple_tv" } else { "handheld" },
        "smallest_width_dp": smallest_width_dp,
        "files": files,
        "cache": cache,
        "secure_storage": credentials::install(),
        "offline": !TV,
        "background_download": !TV,
        "online_audio": !TV,
        "background_audio": !TV,
        "system_media": true,
        "audio_disconnect": true,
        "playback_tuning": true,
        "caption_drag": true,
        "pip": !TV,
        "can_rotate": !TV,
        "incoming": !TV,
        "foreground_links": !TV,
        "clipboard": !TV,
        "qr_scan": !TV,
        "screenshot": !TV,
        "app_update": false,
        "auto_update_check": true,
        "system_menu": TV,
        "fullscreen_input": TV,
    });
    let environment = params.clone();
    if host.send("giligili.environment", params).is_err() {
        return ptr::null_mut();
    }
    host.handle("giligili.getEnvironment", move |call| {
        let mut current = environment.clone();
        current["can_rotate"] = Value::Bool(CAN_ROTATE.load(Ordering::Relaxed));
        call.resolve(current);
    });
    host.handle("giligili.codecs", |call| {
        call.resolve(json!(["video/hevc", "video/avc"]))
    });
    host.handle("giligili.canBack", |call| {
        unsafe extern "C" {
            fn giligili_back_state(active: bool);
        }
        // SAFETY: The Swift thunk accepts a value and posts to its main queue.
        unsafe {
            giligili_back_state(call.data().as_bool().unwrap_or(false));
        }
        call.resolve(Value::Null);
    });
    let parent_id = std::ptr::from_ref(parent) as usize;
    #[cfg(target_os = "ios")]
    {
        host.handle("giligili.clipboardLinks", move |call| {
            unsafe extern "C" {
                fn giligili_clipboard_enabled(parent: usize, enabled: bool);
            }
            let enabled = call.data().as_bool() == Some(true);
            unsafe { giligili_clipboard_enabled(parent_id, enabled) };
            call.resolve(Value::Null);
        });
        host.handle("giligili.exportSettings", move |call| {
            documents::export(parent_id, call)
        });
        host.handle("giligili.scanQr", move |call| {
            qr_scan::start(parent_id, call)
        });
    }
    host.handle("giligili.secure", |call| {
        unsafe extern "C" {
            fn giligili_account_privacy(active: bool);
        }
        unsafe { giligili_account_privacy(call.data().as_bool().unwrap_or(false)) };
        call.resolve(Value::String("privacy-shield".into()));
    });
    host.handle("giligili.fullscreen", move |call| {
        unsafe extern "C" {
            fn giligili_fullscreen(parent: usize, active: bool);
        }
        let active = call.data().as_bool().unwrap_or(false);
        unsafe { giligili_fullscreen(parent_id, active) };
        call.resolve(Value::Null);
    });
    host.handle("giligili.rotate", move |call| {
        let mode = match call.data() {
            Value::Bool(true) => Some("toggle"),
            Value::String(s) => match s.as_str() {
                "toggle" => Some("toggle"),
                "landscape" => Some("landscape"),
                "portrait" => Some("portrait"),
                "lock" => Some("lock"),
                "unlock" => Some("unlock"),
                "release" => Some("release"),
                "return_portrait" => Some("return_portrait"),
                _ => None,
            },
            _ => None,
        };
        let Some(mode) = mode else {
            call.resolve(Value::Bool(false));
            return;
        };
        let id = ROTATE_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = ROTATE_CALLS.lock().unwrap_or_else(|e| e.into_inner());
            pending.get_or_insert_with(HashMap::new).insert(id, call);
        }
        unsafe extern "C" {
            fn giligili_rotate_request(id: u64, parent: usize, bytes: *const u8, length: usize);
        }
        unsafe { giligili_rotate_request(id, parent_id, mode.as_ptr(), mode.len()) };
    });
    host.handle("giligili.pip", move |call| {
        if TV {
            call.resolve(Value::Bool(false));
            return;
        }
        let Some(active) = call.data().as_bool() else {
            call.resolve(Value::Bool(false));
            return;
        };
        let id = PIP_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = PIP_CALLS.lock().unwrap_or_else(|e| e.into_inner());
            pending.get_or_insert_with(HashMap::new).insert(id, call);
        }
        unsafe extern "C" {
            fn giligili_pip_request(id: u64, parent: usize, active: bool);
        }
        unsafe { giligili_pip_request(id, parent_id, active) };
    });
    let clear_files = files.clone();
    let clear_cache = cache.clone();
    host.handle("giligili.clearAppData", move |call| {
        let Ok(files_c) = std::ffi::CString::new(clear_files.to_string_lossy().as_bytes()) else {
            call.resolve(Value::Bool(false));
            return;
        };
        let Ok(cache_c) = std::ffi::CString::new(clear_cache.to_string_lossy().as_bytes()) else {
            call.resolve(Value::Bool(false));
            return;
        };
        let id = CLEAR_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = CLEAR_CALLS.lock().unwrap_or_else(|e| e.into_inner());
            pending.get_or_insert_with(HashMap::new).insert(id, call);
        }
        unsafe extern "C" {
            fn giligili_clear_app_data(id: u64, files: *const c_char, cache: *const c_char);
        }
        unsafe { giligili_clear_app_data(id, files_c.as_ptr(), cache_c.as_ptr()) };
    });
    host.handle("giligili.saveMedia", move |call| {
        if TV {
            call.resolve(json!({"ok": false, "message": "当前设备不支持保存到相册"}));
            return;
        }
        let Some(path) = call.data().get("path").and_then(Value::as_str) else {
            call.resolve(json!({"ok": false, "message": "导出参数无效"}));
            return;
        };
        let Ok(path_c) = std::ffi::CString::new(path.as_bytes()) else {
            call.resolve(json!({"ok": false, "message": "导出路径无效"}));
            return;
        };
        let is_video = call
            .data()
            .get("video")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let id = SAVE_MEDIA_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = SAVE_MEDIA_CALLS.lock().unwrap_or_else(|e| e.into_inner());
            pending.get_or_insert_with(HashMap::new).insert(id, call);
        }
        unsafe extern "C" {
            fn giligili_save_media(id: u64, path: *const c_char, is_video: bool);
        }
        unsafe { giligili_save_media(id, path_c.as_ptr(), is_video) };
    });
    host.handle("giligili.backgroundDownload", |call| {
        let data = call.data();
        let remaining = data
            .get("remaining")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let phase = data.get("phase").and_then(Value::as_str);
        let percent = if phase == Some("transferring") {
            data.get("percent")
                .and_then(Value::as_u64)
                .filter(|n| *n < 100)
                .map_or(-1, |n| n as i32)
        } else {
            -1
        };
        unsafe extern "C" {
            fn giligili_background_download_state(
                remaining: u32,
                waiting_for_wifi: bool,
                percent: i32,
            );
        }
        unsafe { giligili_background_download_state(remaining, phase == Some("waiting"), percent) };
        call.resolve(Value::Bool(true));
    });
    host.handle("giligili.webSession", |call| {
        if TV {
            call.resolve(Value::Bool(false));
            return;
        }
        let Ok(payload) = serde_json::to_vec(call.data()) else {
            call.resolve(Value::Bool(false));
            return;
        };
        let id = WEB_SESSION_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = WEB_SESSION_CALLS.lock().unwrap_or_else(|e| e.into_inner());
            pending.get_or_insert_with(HashMap::new).insert(id, call);
        }
        unsafe extern "C" {
            fn giligili_web_session(id: u64, bytes: *const u8, length: usize);
        }
        unsafe { giligili_web_session(id, payload.as_ptr(), payload.len()) };
    });
    host.handle("giligili.finish", |call| call.resolve(Value::Null));
    view.set_ui_scale(UI_SCALE as f32);
    view.set_font_scale(Some(1.0));
    view.register_component("giligili.video", Rc::new(video::make));
    parent.addSubview(view.view());
    let mut capabilities = json!({
        "host": [
            "giligili.environment",
            "giligili.getEnvironment",
            "giligili.key",
            "giligili.keyUp",
            "giligili.shortcut",
            "giligili.codecs",
            "giligili.fullscreen",
            "giligili.rotate",
            "giligili.canRotate",
            "giligili.pip",
            "giligili.pipMode",
            "giligili.finish",
            "giligili.secure",
            "giligili.exportSettings",
            "giligili.scanQr",
            "giligili.saveMedia",
            "giligili.clearAppData",
            "giligili.webSession",
            "giligili.clipboardLinks",
            "giligili.clipboardSuggestion",
            "giligili.backgroundDownload",
            "giligili.backgroundDownloadControl",
            "giligili.canBack"
        ],
        "picker": true,
        "clipboard": true,
        "notifications": !TV,
        "webview": {"hosts": if TV { &[][..] } else { ui_nsh::webview_hosts() }},
        "openUrl": {"schemes": ["https"]},
        "network": {"hosts": ["hdslb.com", "*.hdslb.com"]}
    });
    if !TV && let Ok(media) = storage::offline::media_root() {
        capabilities["fs"] = json!({"read": [media]});
    }
    let mut links = ui_nsh::incoming_links();
    if !TV {
        links.set_schemes(["giligili"]);
    }
    view.run(
        Root::of::<ui_nsh::App>()
            .app_id(if TV {
                "io.github.giligili.tv"
            } else {
                "io.github.giligili.ios"
            })
            .links(links)
            .appearance(Appearance::Dark)
            .capabilities_json(&capabilities.to_string()),
    );
    Box::into_raw(Box::new(view))
}

/// # Safety
/// The handle must come from giligili_install and still be owned by GiliGiliController.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_pip_mode(host: *mut AppView, active: bool) {
    if host.is_null() {
        return;
    }
    let view = unsafe { &*host };
    let _ = view.host().send("giligili.pipMode", Value::Bool(active));
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_clear_app_data_result(request: u64, ok: bool) {
    let call = CLEAR_CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|pending| pending.remove(&request));
    if let Some(call) = call {
        call.resolve(Value::Bool(ok));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_suspend_background_downloads() {
    mobile_client::suspend_background_downloads();
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_pip_result(request: u64, ok: bool) {
    let call = PIP_CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|pending| pending.remove(&request));
    if let Some(call) = call {
        call.resolve(Value::Bool(ok));
    }
}

/// # Safety
/// The handle must come from giligili_install and still be owned by GiliGiliController.
/// The URL string remains valid during this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_open_url(host: *mut AppView, url: *const c_char) {
    if host.is_null() || url.is_null() {
        return;
    }
    let (view, url) = unsafe { (&*host, CStr::from_ptr(url)) };
    if let Ok(url) = url.to_str() {
        view.open_url(url);
    }
}

/// # Safety
/// The handle must come from giligili_install and still be owned by GiliGiliController.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_can_rotate(host: *mut AppView, allowed: bool) {
    CAN_ROTATE.store(allowed, Ordering::Relaxed);
    if host.is_null() {
        return;
    }
    let view = unsafe { &*host };
    let _ = view.host().send("giligili.canRotate", Value::Bool(allowed));
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_rotate_result(request: u64, ok: bool) {
    let call = ROTATE_CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|pending| pending.remove(&request));
    if let Some(call) = call {
        call.resolve(Value::Bool(ok));
    }
}

/// # Safety
/// `message` must be either null or a valid NUL-terminated UTF-8 string for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_save_media_result(
    request: u64,
    ok: bool,
    message: *const c_char,
) {
    let text = if message.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    };
    let call = SAVE_MEDIA_CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|pending| pending.remove(&request));
    if let Some(call) = call {
        call.resolve(json!({"ok": ok, "message": text}));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_web_session_result(request: u64, ok: bool) {
    let call = WEB_SESSION_CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|pending| pending.remove(&request));
    if let Some(call) = call {
        call.resolve(Value::Bool(ok));
    }
}

/// # Safety
/// The handle must come from giligili_install and still be owned by GiliGiliController.
/// The key string remains valid during this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_key(host: *mut AppView, key: *const c_char) {
    if host.is_null() || key.is_null() {
        return;
    }
    // SAFETY: Both values are borrowed from the live controller.
    let (view, key) = unsafe { (&*host, CStr::from_ptr(key)) };
    if let Ok(key) = key.to_str() {
        let (event, value) = match key {
            "okUp" => ("giligili.keyUp", "ok"),
            "rightUp" => ("giligili.keyUp", "right"),
            "cancelKeys" => ("giligili.keyUp", "cancel"),
            _ => match key.strip_prefix("shortcut:") {
                Some(chord) => ("giligili.shortcut", chord),
                None => ("giligili.key", key),
            },
        };
        let _ = view.host().send(event, Value::String(value.to_owned()));
    }
}

/// # Safety
/// Releases the controller's unique handle exactly once, on the main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_close(host: *mut AppView) {
    if !host.is_null() {
        // SAFETY: Paired with the successful Box::into_raw in giligili_install.
        drop(unsafe { Box::from_raw(host) });
    }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
unsafe extern "C" fn giligili_clipboard_suggestion(host: *mut AppView, url: *const c_char) {
    if host.is_null() || url.is_null() {
        return;
    }
    let (view, url) = unsafe { (&*host, CStr::from_ptr(url)) };
    if let Ok(url) = url.to_str() {
        let _ = view.host().send(
            "giligili.clipboardSuggestion",
            Value::String(url.to_owned()),
        );
    }
}
