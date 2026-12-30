#![cfg(feature = "screenshots")]

use std::time::Duration;

use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;

#[test]
fn screenshot_launch_opens_requested_settings_surface() -> Result<(), &'static str> {
    ui_nsh::set_bootstrap(|req| {
        Box::pin(mobile_client::open_from_launch(
            req.params,
            req.offline,
            req.offline_replay,
        ))
    });
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "private storage")?;
    let dir = private.path();
    let registry: serde_json::Value =
        serde_json::from_str(include_str!("../../../scripts/mobile/screenshot-ids.json"))
            .map_err(|_| "invalid registry")?;
    for (width, height, id, target) in [
        (412, 892, "P003", "id:settings-subtitles"),
        (412, 892, "P004", "id:danmaku-preview"),
        (412, 892, "P005", "id:caption-preview"),
        (412, 892, "P007", "id:settings-proxy"),
        (1280, 800, "P008", "id:keys-help"),
        (412, 892, "P009", "id:cache-settings"),
    ] {
        let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.screenshotReady"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(width as f32),
            height: px(height as f32),
        };
        cfg.support_dir = Some(dir.join("runtime"));
        cfg.data_dir = Some(dir.join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false, "smallest_width_dp": width.min(height), "secure_storage": false,
                    "files": dir.join("files"), "cache": dir.join("cache"),
                    "screenshot_route": registry["pages"][id][2],
                }),
            )
            .map_err(|_| "launch environment")?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
        ui.first_render().map_err(|_| "initial render")?;
        ui.wait_until("settings surface", Duration::from_secs(5), |s| {
            s.id(target).is_ok()
        })
        .map_err(|_| target)?;
    }
    Ok(())
}
