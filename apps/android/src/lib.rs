#![cfg(target_os = "android")]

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

const PACKAGE: &str = "io.github.giligili";

/// Called synchronously by our Activity with Context-provided private roots.
/// Re-entering the application in the same process cannot switch storage.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_longbridge_nsh_MainActivity_prepareStorage(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    files: JString<'_>,
    cache: JString<'_>,
) {
    let result = (|| {
        let files = PathBuf::from(String::from(env.get_string(&files).map_err(|_| ())?));
        let cache = PathBuf::from(String::from(env.get_string(&cache).map_err(|_| ())?));
        if !files.ends_with(PathBuf::from(PACKAGE).join("files"))
            || !cache.ends_with(PathBuf::from(PACKAGE).join("cache"))
            || cache.parent() != files.parent()
        {
            return Err(());
        }
        mobile_client::set_roots(files, cache).map_err(|_| ())
    })();
    if result.is_err() {
        let _ = env.exception_clear();
        // Local artwork is optional. Runtime bootstrap still validates and
        // initializes the private store independently of this read grant.
    }
}

fn root() -> nsh_core::element::Root {
    let mut capabilities = serde_json::json!({
        "host": ["giligili.environment", "giligili.getEnvironment", "giligili.homeVisible", "giligili.codecs", "giligili.key", "giligili.keyUp", "giligili.shortcut", "giligili.fullscreen", "giligili.rotate", "giligili.canRotate", "giligili.secure", "giligili.exportSettings", "giligili.finish", "giligili.pip", "giligili.pipMode"],
        "picker": true,
        "clipboard": true,
        "webview": {"hosts": []},
        "openUrl": {"schemes": ["https"]},
        "network": {"hosts": ["hdslb.com", "*.hdslb.com"]}
    });
    if let Ok(media) = storage::offline::media_root() {
        capabilities["fs"] = serde_json::json!({"read":[media]});
    }
    nsh_core::element::Root::of::<ui_nsh::App>()
        .app_id(PACKAGE)
        .links(ui_nsh::incoming_links())
        .appearance(nsh_core::element::Appearance::Dark)
        .capabilities_json(&capabilities.to_string())
}

nsh::main!(root());
