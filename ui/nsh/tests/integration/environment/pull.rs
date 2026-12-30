//! Regression test for Ace 3 splash-hang resilience: if the initial
//! `giligili.environment` push is missed on a retained view, `with_shell()`
//! pulls `giligili.getEnvironment` after 300ms and guarantees single-shot bootstrap.
use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[test]
fn missed_push_recovers_via_get_environment_pull_fallback_single_shot() -> Result<(), &'static str>
{
    crate::common::install_native_bootstrap();
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.environment.pull.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(412.),
        height: px(915.),
    };
    cfg.data_dir = Some(dir.join("state"));
    cfg.support_dir = Some(dir.join("runtime"));
    let files = dir.join("files");
    let cache = dir.join("cache");
    let pulled = Arc::new(AtomicBool::new(false));
    let pulled_flag = pulled.clone();
    cfg.host.handle("giligili.getEnvironment", move |call| {
        pulled_flag.store(true, Ordering::SeqCst);
        call.resolve(json!({
            "tv": false,
            "device_kind": "handheld",
            "smallest_width_dp": 412.0,
            "secure_storage": false,
            "offline_replay": true,
            "files": files,
            "cache": cache,
        }));
    });
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
    ui.first_render().map_err(|_| "render")?;
    // Push was intentionally omitted; the 300ms pull fallback must recover and mount Browse.
    ui.wait_for_within("id:rail-home", Duration::from_secs(3))
        .map_err(|_| "pull fallback did not mount app")?;
    assert!(pulled.load(Ordering::SeqCst));
    // Sending a late bogus environment push after bootstrap must be ignored (single-shot).
    ui.send_host_event("giligili.environment", json!({"files": dir.join("bogus")}))
        .map_err(|_| "late push")?;
    assert!(ui.screen().id("id:rail-home").is_ok());
    assert!(!dir.join("bogus").exists());
    Ok(())
}
