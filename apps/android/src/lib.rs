#![cfg(target_os = "android")]
#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

mod credentials;
pub use native_overlay::{
    Java_io_github_giligili_VideoOverlay_layoutBatch,
    Java_io_github_giligili_VideoOverlay_nextMotion,
    picture::Java_io_github_giligili_VideoSurface_pictureSize,
};

use nsh::jni::{
    JNIEnv,
    objects::{JClass, JString},
};
use std::path::PathBuf;

const PACKAGE: &str = if cfg!(all(
    feature = "screenshots",
    not(feature = "screenshots-signed-in")
)) {
    "io.github.giligili.screenshots"
} else {
    "io.github.giligili"
};

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_longbridge_nsh_MainActivity_prepareStorage(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    files: JString<'_>,
    cache: JString<'_>,
) {
    let _scope = mobile_client::maintenance::enter_diagnostic_scope("android_jni::prepare_storage");
    let result = (|| {
        let files = PathBuf::from(String::from(
            env.get_string(&files).map_err(|_| "jni_files_string")?,
        ));
        let cache = PathBuf::from(String::from(
            env.get_string(&cache).map_err(|_| "jni_cache_string")?,
        ));
        if !files.ends_with(PathBuf::from(PACKAGE).join("files"))
            || !cache.ends_with(PathBuf::from(PACKAGE).join("cache"))
            || cache.parent() != files.parent()
        {
            return Err("invalid_roots");
        }
        mobile_client::set_roots(files, cache).map_err(|_| "set_roots_failed")?;
        mobile_client::maintenance::install_diagnostics();
        nsh::set_error_sink(mobile_client::maintenance::record_log);
        mobile_client::maintenance::mark_logger_persisting();
        nsh::set_panic_scope_hook(
            mobile_client::maintenance::push_diagnostic_scope,
            mobile_client::maintenance::pop_diagnostic_scope,
        );
        let _ = mobile_client::maintenance::run_pending_reset();
        Ok(())
    })();
    if let Err(reason) = result {
        let _ = env.exception_clear();
        mobile_client::maintenance::record_error("Android 存储初始化失败", reason);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_longbridge_nsh_MainActivity_suspendBackgroundDownloads(
    _env: JNIEnv<'_>,
    _: JClass<'_>,
) {
    let _scope =
        mobile_client::maintenance::enter_diagnostic_scope("android_jni::suspend_downloads");
    mobile_client::suspend_background_downloads();
}

fn root() -> nsh_core::element::Root {
    ui_nsh::set_bootstrap(|req| {
        Box::pin(mobile_client::open_from_launch(
            req.params,
            req.offline,
            req.offline_replay,
        ))
    });
    let mut capabilities = serde_json::json!({
        "host": ["giligili.environment", "giligili.getEnvironment", "giligili.homeVisible", "giligili.clipboardSuggestion", "giligili.clipboardLinks", "giligili.codecs", "giligili.key", "giligili.keyUp", "giligili.shortcut", "giligili.fullscreen", "giligili.rotate", "giligili.canRotate", "giligili.secure", "giligili.exportSettings", "giligili.installUpdate", "giligili.clearAppData", "giligili.saveMedia", "giligili.webSession", "giligili.finish", "giligili.pip", "giligili.pipMode", "giligili.multiWindow", "giligili.scanQr", "giligili.voiceSearch", "giligili.backgroundDownload", "giligili.backgroundDownloadControl"],
        "picker": true,
        "clipboard": true,
        "notifications": true,
        "webview": {"hosts": ui_nsh::webview_hosts()},
        "openUrl": {"schemes": ["https"]},
        "network": {"hosts": ["hdslb.com", "*.hdslb.com"]}
    });
    if let Some(object) = capabilities.as_object_mut() {
        #[cfg(feature = "screenshots")]
        if let Some(host) = object
            .get_mut("host")
            .and_then(serde_json::Value::as_array_mut)
        {
            host.push("giligili.screenshotReady".into());
        }
        if let Ok(media) = storage::offline::media_root() {
            object.insert("fs".into(), serde_json::json!({"read":[media]}));
        }
    }
    nsh_core::element::Root::of::<ui_nsh::App>()
        .app_id(PACKAGE)
        .links(ui_nsh::incoming_links())
        .appearance(nsh_core::element::Appearance::Dark)
        .capabilities_json(&capabilities.to_string())
}

nsh::main!(root());
