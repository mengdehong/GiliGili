//! Navigation, immediate TV Search tab switching, and Apple TV non-hijacking Search.
mod common;
use common::*;
use nsh_core::{
    platform::Os,
    prelude::{Size, point, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use serde_json::{Value, json};

fn selected(ui: &Headless, id: &str) -> bool {
    ui.screen()
        .accessibility_state(id)
        .is_ok_and(|s| s.selected)
}

#[test]
fn apple_tv_home_chrome_and_immediate_search_tab_switching() -> Result<(), String> {
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":false,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":[]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Ios;
    cfg.viewport = Size {
        width: px(1038.),
        height: px(584.),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let launch = json!({
        "tv": true,
        "device_kind": "apple_tv",
        "smallest_width_dp": 584,
        "fullscreen_input": true,
        "can_rotate": false,
        "online_audio": true,
        "background_audio": false,
        "pip": false,
        "secure_storage": false,
        "system_menu": false,
        "offline": false,
        "incoming": false,
        "clipboard": false,
        "offline_replay": true,
        "files": dir.join("files"),
        "cache": dir.join("cache")
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render().map_err(|e| e.to_string())?;

    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:rail-brand").is_err());
    assert!(!ui.shows("GiliGili"));
    assert!(ui.screen().id("id:rail-home").is_ok());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:rail-settings").is_ok());
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("搜索"));
    assert!(!ui.shows("设置"));
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(ui.screen().id("id:recording-mode").is_ok());

    ui.drag(
        "id:videos",
        point(px(-160.), px(0.)),
        DragOptions::default(),
    )?;
    assert!(selected(&ui, "id:home-tab-0"));

    // Open Search on Apple TV: modal shows History/Hot Search without hijacking fullscreen input,
    // and pressing down -> right switches to Hot Search tab immediately without requiring OK.
    ui.send_host_event("giligili.key", json!("search"))?;
    ui.wait_for("id:search-box")?;
    assert!(selected(&ui, "id:search-recent"));
    ui.send_host_event("giligili.key", json!("down"))?;
    ui.send_host_event("giligili.key", json!("right"))?;
    assert!(selected(&ui, "id:search-hot"));
    ui.send_host_event("giligili.key", json!("back"))?;

    ui.press("id:rail-account")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:library-section-0")?;
    ui.wait_for("id:grid-empty")?;
    ui.send_host_event("giligili.key", json!("search"))?;
    ui.wait_for("id:search-input")?;
    assert!(ui.screen().id("id:search-recent").is_err());
    assert!(ui.screen().id("id:search-suggestions").is_err());
    ui.type_text("id:search-input", "local")?;
    ui.submit("id:search-input")?;
    ui.wait_for("text:没有符合条件的条目")?;
    assert!(ui.screen().id("id:search-box").is_err());
    ui.send_host_event("giligili.key", json!("back"))?;
    ui.wait_for("text:还没有观看记录")?;

    // Open Settings on Apple TV: 2-pane categorized Settings with Siri Remote-accurate copy.
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-0")?;
    assert!(ui.shows("画质与音质"));
    assert!(ui.shows("外观") && ui.shows("观看") && ui.shows("字幕"));
    assert!(
        !ui.screen().texts().iter().any(|t| t.contains("按上键")),
        "Apple TV settings should not mention Android D-pad up-key shortcut"
    );
    Ok(())
}

#[test]
#[ignore = "requires public catalog and suggestion endpoints"]
fn choose_suggested_query_and_reopen_recent_history() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    assert!(selected(&ui, "id:search-recent"));
    assert!(ui.screen().id("id:search-words").is_err());
    for event in ["down", "right", "ok"] {
        key(&mut ui, event)?;
    }
    expect(&mut ui, "id:search-word-0")?;
    assert!(selected(&ui, "id:search-hot"));
    assert!(ui.screen().id("id:clear-searches").is_err());

    ui.press("id:search-suggestions").map_err(|_| "suggest")?;
    ui.type_text("id:search-input", "Rust")
        .map_err(|_| "type")?;
    ui.press("id:search-recent").map_err(|_| "local")?;
    assert!(ui.screen().id("id:search-words").is_err());
    ui.press("id:search-suggestions")
        .map_err(|_| "suggest again")?;
    expect(&mut ui, "id:search-word-0")?;
    assert!(selected(&ui, "id:search-suggestions"));
    ui.press("id:search-word-0").map_err(|_| "choose")?;
    expect(&mut ui, "id:search-categories")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:clear-searches")?;
    assert!(selected(&ui, "id:search-recent"));
    assert!(ui.screen().id("id:search-word-1").is_err());
    Ok(())
}
