use crate::common::*;
use mobile_client::maintenance;
use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn clear_all_data_requires_confirmation_invokes_host_hook_and_schedules_reset() -> Result<(), String>
{
    let dir = mobile_client::IsolatedProcessGuard::new().map_err(|_| "tempdir")?;
    let giligili_files = dir.path().join("files/giligili");
    std::fs::create_dir_all(giligili_files.join("settings")).map_err(|_| "mkdir settings")?;
    std::fs::create_dir_all(giligili_files.join("data")).map_err(|_| "mkdir data")?;
    std::fs::write(
        giligili_files.join("settings/settings.json"),
        r#"{"muted":true,"skip_seconds":30}"#,
    )
    .map_err(|_| "write stale settings")?;
    std::fs::write(giligili_files.join("data/errors.log"), "stale log line\n")
        .map_err(|_| "write stale log")?;
    std::fs::write(giligili_files.join("giligili-reset-pending"), b"")
        .map_err(|_| "write pending marker")?;

    let clear_calls = Arc::new(AtomicUsize::new(0));
    let clear_calls_hook = clear_calls.clone();
    crate::common::install_native_bootstrap();

    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":true,"picker":true,"host":["giligili.secure","giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.clearAppData","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":["hdslb.com","*.hdslb.com"]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    cfg.support_dir = Some(dir.path().join("runtime"));
    cfg.data_dir = Some(dir.path().join("state"));
    let launch = json!({
        "tv": false,
        "smallest_width_dp": 800,
        "can_rotate": false,
        "online_audio": true,
        "system_media": true,
        "audio_disconnect": true,
        "playback_tuning": true,
        "caption_drag": true,
        "background_audio": true,
        "pip": false,
        "secure_storage": true,
        "system_menu": true,
        "offline": false,
        "incoming": true,
        "clipboard": true,
        "offline_replay": true,
        "files": dir.path().join("files"),
        "cache": dir.path().join("cache")
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|_| "launch environment")?;
    cfg.host
        .handle("giligili.secure", |call| call.resolve(json!(true)));
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host
        .handle("giligili.rotate", |call| call.resolve(json!(false)));
    cfg.host.handle("giligili.clearAppData", move |call| {
        clear_calls_hook.fetch_add(1, Ordering::SeqCst);
        call.resolve(json!(true));
    });

    let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
    ui.first_render().map_err(|_| "initial render")?;

    ui.wait_for("id:rail-settings")?;
    assert!(!giligili_files.join("giligili-reset-pending").exists());
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "load after cold reset")?
            .muted
    );
    assert_eq!(
        maintenance::error_log_size().map_err(|_| "log after cold reset")?,
        0
    );

    maintenance::record_error("test", "before clear all data");
    assert!(maintenance::error_log_size().map_err(|_| "size")? > 0);

    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-muted")?;
    ui.press("id:settings-muted")?;
    ui.wait_for("text:已保存")?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "load saved")?
            .muted
    );

    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-reset")?;
    ui.wait_for("id:settings-clear-all-data")?;

    ui.press("id:settings-clear-all-data")?;
    ui.wait_for("id:settings-confirm-clear-all-data")?;
    key(&mut ui, "ok")?;
    assert_eq!(clear_calls.load(Ordering::SeqCst), 0);
    assert!(mobile_client::load_preferences().map_err(|_| "load")?.muted);
    assert!(
        !dir.path()
            .join("files/giligili/giligili-reset-pending")
            .exists()
    );

    ui.press("id:settings-clear-all-data")?;
    ui.wait_for("id:settings-confirm-clear-all-data")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已清除全部数据，重启应用后生效")?;

    assert_eq!(clear_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        maintenance::error_log_size().map_err(|_| "cleared size")?,
        0
    );
    assert!(giligili_files.join("giligili-reset-pending").exists());
    Ok(())
}
