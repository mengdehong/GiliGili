//! A missing or late host event must not hang the root or launch guest
//! services with default data directories, and the missing-environment
//! timeout screen must offer a working retry CTA.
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
fn missing_then_invalid_launch_is_visible_and_does_not_open_a_store() -> Result<(), &'static str> {
    crate::common::install_native_bootstrap();
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.environment.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key"]}"#,
        );
    let mut config = EngineConfig::new(root);
    config.data_dir = Some(private.path().join("state"));
    config.support_dir = Some(private.path().join("runtime"));
    let mut ui = Headless::start(config).map_err(|_| "headless")?;
    ui.first_render().map_err(|_| "render")?;
    ui.wait_for_within(
        "text:未收到启动配置，请重新打开应用",
        Duration::from_secs(5),
    )
    .map_err(|_| "missing event")?;
    assert!(ui.shows("重试"));
    ui.send_host_event("giligili.key", json!("ok"))
        .map_err(|_| "remote retry")?;
    ui.wait_for_within("text:正在打开 GiliGili", Duration::from_secs(1))
        .map_err(|_| "retry did not start")?;
    assert!(!ui.shows("重试"));
    let files = private.path().join("files");
    ui.send_host_event("giligili.environment", json!({"files":files}))
        .map_err(|_| "late event")?;
    ui.wait_for_within("text:无法获取应用目录", Duration::from_secs(1))
        .map_err(|_| "invalid event")?;
    assert!(!files.exists());
    Ok(())
}

#[test]
fn retry_button_pulls_environment_after_timeout() -> Result<(), &'static str> {
    crate::common::install_native_bootstrap();
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.environment.retry.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    cfg.data_dir = Some(dir.join("state"));
    cfg.support_dir = Some(dir.join("runtime"));
    let ready_to_answer = Arc::new(AtomicBool::new(false));
    let gate = ready_to_answer.clone();
    let files = dir.join("files");
    let cache = dir.join("cache");
    cfg.host.handle("giligili.getEnvironment", move |call| {
        if gate.load(Ordering::SeqCst) {
            call.resolve(json!({
                "tv": true,
                "device_kind": "android_tv",
                "smallest_width_dp": 540.0,
                "secure_storage": false,
                "offline_replay": true,
                "files": files,
                "cache": cache,
            }));
        } else {
            call.resolve(Value::Null);
        }
    });
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
    ui.first_render().map_err(|_| "render")?;
    ui.wait_for_within(
        "text:未收到启动配置，请重新打开应用",
        Duration::from_secs(5),
    )
    .map_err(|_| "timeout screen")?;
    ready_to_answer.store(true, Ordering::SeqCst);
    ui.press("text:重试").map_err(|_| "press retry")?;
    ui.wait_for_within("id:rail-home", Duration::from_secs(3))
        .map_err(|_| "retry did not recover")?;
    Ok(())
}
