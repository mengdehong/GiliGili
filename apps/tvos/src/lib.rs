#![cfg(any(target_os = "ios", target_os = "tvos"))]

mod credentials;
#[cfg(target_os = "ios")]
mod documents;
mod video;
pub use native_overlay::{giligili_plan_comments, picture::giligili_picture_size};

use nsh_core::element::{Appearance, Root};
use nsh_platform_ios::{AppView, SurfaceOptions};
use objc2::MainThreadMarker;
use objc2_ui_kit::UIView;
use serde_json::{Value, json};
use std::{
    ffi::{CStr, c_char},
    path::PathBuf,
    ptr,
    rc::Rc,
};

struct Log;
impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        matches!(
            metadata.target(),
            "ui_nsh::features::player::session"
                | "ui_nsh::features::player::layers"
                | "ui_nsh::features::detail"
                | "ui_nsh::features::feed"
                | "ui_nsh::features::live"
        )
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("[giligili] {}", record.args());
        }
    }
    fn flush(&self) {}
}

/// # Safety
/// Called on the main thread. The parent is a live UIView and the UTF-8 path
/// is owned by the Swift caller until the call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_install(
    parent: *mut UIView,
    cache: *const c_char,
) -> *mut AppView {
    let Some(mtm) = MainThreadMarker::new() else {
        return ptr::null_mut();
    };
    // SAFETY: GiliGiliController owns its view and lends the NUL-terminated cache path.
    let (parent, cache) = unsafe { (&*parent, CStr::from_ptr(cache)) };
    let Ok(cache) = cache.to_str() else {
        return ptr::null_mut();
    };
    let base = PathBuf::from(cache).join("giligili");
    if !base.is_absolute() {
        return ptr::null_mut();
    }
    if log::set_logger(&Log).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let mut options = SurfaceOptions::default();
    options.support_dir = Some(base.join("runtime"));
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
    let params = json!({
        "tv": TV,
        "device_kind": if TV { "apple_tv" } else { "handheld" },
        "smallest_width_dp": smallest_width_dp,
        "files": base.join("library"),
        "cache": base.join("cache"),
        "secure_storage": credentials::install(),
        "offline": false,
        "audio_disconnect": true,
        "playback_tuning": true,
        "caption_drag": true,
        "clipboard": !TV,
        "system_menu": TV,
        "fullscreen_input": TV,
    });
    let environment = params.clone();
    if host.send("giligili.environment", params).is_err() {
        return ptr::null_mut();
    }
    host.handle("giligili.getEnvironment", move |call| {
        call.resolve(environment.clone());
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
    #[cfg(target_os = "ios")]
    {
        let id = std::ptr::from_ref(parent) as usize;
        host.handle("giligili.exportSettings", move |call| {
            documents::export(id, call)
        });
    }
    host.handle("giligili.secure", |call| {
        unsafe extern "C" {
            fn giligili_account_privacy(active: bool);
        }
        unsafe { giligili_account_privacy(call.data().as_bool().unwrap_or(false)) };
        call.resolve(Value::String("privacy-shield".into()));
    });
    for method in ["giligili.fullscreen", "giligili.finish"] {
        host.handle(method, |call| call.resolve(Value::Null));
    }
    view.set_ui_scale(UI_SCALE as f32);
    view.set_font_scale(Some(1.0));
    view.register_component("giligili.video", Rc::new(video::make));
    parent.addSubview(view.view());
    view.run(Root::of::<ui_nsh::App>()
        .app_id(if TV { "io.github.giligili.tv" } else { "io.github.giligili.ios" })
        .appearance(Appearance::Dark)
        .capabilities_json(r#"{
          "host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.finish","giligili.secure","giligili.exportSettings","giligili.canBack"],
          "picker":true,
          "clipboard":true,
          "webview":{"hosts":[]},
          "openUrl":{"schemes":["https"]},
          "network":{"hosts":["hdslb.com","*.hdslb.com"]}
        }"#));
    Box::into_raw(Box::new(view))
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
