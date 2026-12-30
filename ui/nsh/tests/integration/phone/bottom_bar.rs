use crate::common::navigation::{position, selected};
use nsh_core::{
    platform::Os,
    prelude::{Size, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use std::time::Duration;

#[test]
fn phone_bottom_bar_customization_pinned_tabs_and_search_restore() -> Result<(), String> {
    crate::common::install_native_bootstrap();
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":true,"host":["giligili.secure","giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":[]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(412.),
        height: px(915.),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let launch = json!({
        "tv": false,
        "device_kind": "handheld",
        "smallest_width_dp": 412,
        "can_rotate": true,
        "online_audio": true,
        "background_audio": true,
        "pip": false,
        "secure_storage": true,
        "system_menu": true,
        "offline": true,
        "incoming": false,
        "clipboard": true,
        "offline_replay": true,
        "files": dir.join("files"),
        "cache": dir.join("cache")
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.secure", |call| call.resolve(json!(true)));
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render().map_err(|e| e.to_string())?;

    ui.wait_for("id:bottom-nav")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-navigation")?;
    ui.press("id:settings-navigation")?;
    ui.wait_for("id:settings-phone-bar")?;
    assert!(ui.screen().id("id:settings-home-tabs").is_err());
    assert!(ui.screen().id("id:settings-rail-order").is_err());
    assert!(ui.shows("显示 4 个"));

    ui.press("id:settings-phone-bar")?;
    ui.wait_for("id:navigation-order")?;
    assert!(ui.shows("首页固定在最左，我的固定在最右，共 3–5 项"));
    assert!(ui.shows("始终显示"));
    assert!(ui.screen().accessibility_state("id:nav-link-1")?.disabled);
    ui.press("text:历史")?;
    ui.wait_until("history checked", Duration::from_secs(2), |s| {
        s.accessibility_state("id:nav-link-2")
            .is_ok_and(|state| state.checked == Some(nsh_core::Checked::True))
    })?;
    ui.press("text:离线缓存")?;
    ui.wait_for("text:底部栏最多显示 5 项")?;
    ui.press("text:动态")?;
    ui.wait_until("social unchecked", Duration::from_secs(2), |s| {
        s.accessibility_state("id:nav-link-6")
            .is_ok_and(|state| state.checked == Some(nsh_core::Checked::False))
    })?;
    ui.press("text:离线缓存")?;
    ui.wait_until("downloads checked", Duration::from_secs(2), |s| {
        s.accessibility_state("id:nav-link-7")
            .is_ok_and(|state| state.checked == Some(nsh_core::Checked::True))
    })?;

    ui.back()?;
    ui.wait_for("id:settings-phone-bar")?;
    assert!(ui.shows("显示 5 个"));
    ui.back()?;
    ui.back()?;
    ui.wait_for("id:bottom-nav")?;
    assert!(ui.screen().id("id:rail-social").is_err());
    assert!(ui.screen().id("id:rail-history").is_ok());
    assert!(ui.screen().id("id:rail-downloads").is_ok());

    ui.press("id:rail-history")?;
    ui.wait_for("id:history-heading")?;
    assert!(selected(ui.screen(), "id:rail-history"));
    assert!(ui.screen().id("id:browse-back").is_err());
    ui.back()?;
    ui.wait_for("id:home-tab-0")?;
    assert!(selected(ui.screen(), "id:rail-home"));

    ui.press("id:rail-downloads")?;
    ui.wait_for("id:downloads-heading")?;
    assert!(selected(ui.screen(), "id:rail-downloads"));
    assert!(position(ui.screen(), "id:bottom-nav").is_some());
    assert!(ui.screen().id("id:browse-back").is_err());
    ui.press("id:rail-home")?;
    ui.wait_for("id:home-tab-0")?;
    assert!(ui.screen().id("id:downloads-heading").is_err());

    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "Rust")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    assert!(selected(ui.screen(), "id:rail-search"));
    ui.press("id:rail-home")?;
    ui.wait_for("id:home-tab-0")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-categories")?;
    assert!(ui.screen().id("id:search-input").is_err());
    ui.press("id:rail-search")?;
    ui.wait_for("id:search-input")?;
    ui.back()?;
    ui.wait_for("id:search-categories")?;
    ui.back()?;
    ui.wait_for("id:home-tab-0")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.back()?;

    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-cat-1")?;
    ui.press("id:settings-navigation")?;
    ui.press("id:settings-phone-bar")?;
    ui.press("id:nav-reset")?;
    ui.wait_until("social restored", Duration::from_secs(2), |s| {
        s.accessibility_state("id:nav-link-6")
            .is_ok_and(|state| state.checked == Some(nsh_core::Checked::True))
    })?;
    ui.wait_for("id:navigation-order")?;
    ui.back()?;
    ui.wait_for("id:settings-phone-bar")?;
    assert!(ui.shows("显示 4 个"));
    ui.back()?;
    ui.back()?;
    ui.wait_for("id:bottom-nav")?;
    assert!(ui.screen().id("id:rail-social").is_ok());
    assert!(ui.screen().id("id:rail-history").is_err());
    assert!(ui.screen().id("id:rail-downloads").is_err());
    Ok(())
}
