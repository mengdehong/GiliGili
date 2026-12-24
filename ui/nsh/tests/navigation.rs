//! Navigation across form factors (Portrait Phone 4+更多 Bottom Sheet, Landscape
//! Phone 56dp compact rail, Tablet labeled rail/bottom bar, and route reordering).
mod common;
use common::*;
use nsh_core::{
    platform::Os,
    prelude::{Size, point, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, Screen, windowed_root};
use serde_json::{Value, json};
use std::time::Duration;

fn selected(screen: &Screen, id: &str) -> bool {
    screen.accessibility_state(id).is_ok_and(|a| a.selected)
}

fn position(screen: &Screen, id: &str) -> Option<(f32, f32)> {
    let item = screen.layout(id).ok()??;
    let at = item.bounds.origin;
    (!item.hidden && !item.clipped).then_some((at.x.0, at.y.0))
}

fn steps(ui: &mut Headless, keys: &[&'static str]) -> Result<(), &'static str> {
    for step in keys {
        key(ui, step)?;
    }
    Ok(())
}

fn edit(ui: &mut Headless) -> Result<(), &'static str> {
    ui.send_host_event("lab.shortcut", json!("secondary-,"))
        .map_err(|_| "settings")?;
    open_setting(ui, "id:settings-navigation")?;
    expect(ui, "id:navigation-settings")
}

#[test]
fn responsive_phone_overflow_sheet_shortwide_rail_tablet_two_pane_and_b12_hiding()
-> Result<(), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.lab.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":true,"host":["lab.environment","lab.getEnvironment","lab.key","lab.keyUp","lab.shortcut","lab.codecs","lab.fullscreen","lab.rotate","lab.canRotate","lab.finish","lab.canBack","lab.pip","lab.pipMode"],"network":{"hosts":[]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    // Start in Portrait Phone (Compact, sw=412) with offline enabled (7 primary destinations -> 4 + 更多).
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
        "secure_storage": false,
        "system_menu": true,
        "offline": true,
        "incoming": false,
        "clipboard": true,
        "files": dir.join("files"),
        "cache": dir.join("cache")
    });
    cfg.host
        .send("lab.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("lab.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["lab.canBack", "lab.fullscreen", "lab.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render().map_err(|e| e.to_string())?;

    // 1. Portrait Phone: 5-slot labeled bottom bar (4 primary + 更多), zero duplicate Search, no Refresh.
    ui.wait_for("id:bottom-nav")?;
    assert!(ui.screen().id("id:rail-more").is_ok());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:rail-settings").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(ui.screen().id("id:refresh").is_err());
    assert!(ui.shows("每周必看"));
    assert!(ui.shows("入站必刷"));

    let left = point(px(-156.), px(12.));
    let right = point(px(156.), px(-12.));
    for delta in [right, point(px(-18.), px(0.)), point(px(-80.), px(-160.))] {
        ui.drag("id:videos", delta, DragOptions::default())?;
        assert!(selected(ui.screen(), "id:home-tab-0"));
    }
    ui.drag("id:home-tab-1", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drag_and_hold("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drop_held()?;
    assert!(selected(ui.screen(), "id:home-tab-1"));

    ui.press("id:search-open")?;
    ui.wait_for("id:search-recent")?;
    ui.drag(
        "text:暂无搜索记录。支持 BV、av、cv、图文、直播和 UP 主空间链接。",
        left,
        DragOptions::default(),
    )?;
    assert!(selected(ui.screen(), "id:search-hot"));
    ui.send_host_event("lab.key", json!("back"))?;
    assert!(selected(ui.screen(), "id:home-tab-1"));

    // Open "更多" Bottom Sheet -> Settings and Downloads are reachable.
    ui.press("id:rail-more")?;
    ui.wait_for("id:nav-more-sheet")?;
    assert!(ui.screen().id("id:rail-downloads").is_ok());
    assert!(ui.screen().id("id:rail-settings").is_ok());

    // Open Settings from overflow sheet -> grouped list (not 2-pane) + B12 hides Browse container.
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings")?;
    assert!(ui.screen().id("id:settings-cat-0").is_err());
    assert!(ui.shows("播放与画质"));
    let browse_hidden = ui
        .screen()
        .layout("id:bottom-nav")
        .ok()
        .flatten()
        .is_none_or(|l| l.hidden);
    assert!(
        browse_hidden,
        "Browse chrome should be invisible behind opaque Settings"
    );

    // Back closes Settings cleanly.
    ui.send_host_event("lab.key", json!("back"))?;
    ui.wait_until("settings closed", Duration::from_secs(2), |s| {
        s.id("id:settings").is_err()
    })?;

    // 2. Rotate to Landscape Phone (ShortWide, 915x412, sw=412) -> switches to 56dp compact side rail.
    ui.set_viewport(Size {
        width: px(915.),
        height: px(412.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:bottom-nav").is_err());
    assert!(ui.screen().id("id:rail-brand").is_err());
    assert!(ui.screen().id("id:rail-search").is_ok());
    assert!(ui.screen().id("id:rail-settings").is_ok());
    assert!(ui.screen().id("id:search-open").is_err());
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("设置"));

    // 3. Resize to 50/50 Split-Screen Tablet (Medium, 640x800) -> 5-slot bottom bar (4 + 更多), zero duplicate Search, no Refresh, brand visible.
    ui.set_viewport(Size {
        width: px(640.),
        height: px(800.),
    })?;
    ui.wait_for("id:bottom-nav")?;
    assert!(ui.screen().id("id:rail-more").is_ok());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:rail-settings").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(ui.screen().id("id:refresh").is_err());
    assert!(ui.shows("GiliGili"));

    // 4. Resize to Landscape Tablet (Expanded, 1280x800) -> labeled side rail, no duplicate search, no top-bar Refresh.
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:rail-brand").is_ok());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(ui.shows("搜索视频、番剧、UP主"));
    assert!(!ui.shows("GiliGili"));
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("设置"));
    assert!(ui.screen().id("id:refresh").is_err());

    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.press("id:rail-history")?;
    ui.wait_for("id:grid-empty")?;
    ui.drag("id:grid-empty", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-1"));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-1"));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-0"));

    // Opening Settings on Expanded Tablet uses 2-pane categorized layout.
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-0")?;
    assert!(ui.screen().id("id:settings-cat-1").is_ok());
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-navigation")?;
    assert!(ui.screen().id("id:settings-density").is_ok());
    Ok(())
}

#[test]
#[ignore = "uses the public home and popular lists"]
fn reordered_routes_keep_identity_and_hidden_tabs_leave_the_back_stack() -> Result<(), &'static str>
{
    let (_private, mut ui) = guest_platform(false, false, true)?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "up")?;
    for _ in 0..7 {
        key(&mut ui, "right")?;
    }
    // On Expanded Tablet with side rail, Search is in the rail and top-bar Refresh is removed.
    assert!(ui.screen().id("id:refresh").is_err());
    assert!(selected(ui.screen(), "id:home-tab-6"));
    for (width, height, bottom, end_id) in [
        (390., 780., true, "id:rail-more"),
        (640., 800., true, "id:rail-more"),
        (960., 540., false, "id:rail-settings"),
    ] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })
        .map_err(|_| "viewport")?;
        expect(&mut ui, end_id)?;
        let home = position(ui.screen(), "id:rail-home").ok_or("first rail button")?;
        let end = position(ui.screen(), end_id).ok_or("last rail button")?;
        assert_eq!(home.1 == end.1, bottom);
    }
    steps(&mut ui, &["down", "right"])?;
    assert!(selected(ui.screen(), "id:video-card-1"));
    edit(&mut ui)?;
    steps(&mut ui, &["down", "ok", "down", "left"])?;
    ui.wait_until("popular first", Duration::from_secs(3), |s| {
        position(s, "id:nav-tab-1")
            .zip(position(s, "id:nav-tab-0"))
            .is_some_and(|(popular, recommended)| popular.1 < recommended.1)
    })
    .map_err(|_| "reorder tabs")?;
    assert!(selected(ui.screen(), "id:nav-tab-1"));
    steps(&mut ui, &["back", "down", "ok"])?;
    expect(&mut ui, "id:nav-link-2-up")?;
    ui.press("id:nav-link-2-up").map_err(|_| "move history")?;
    ui.wait_until("history first", Duration::from_secs(3), |s| {
        position(s, "id:nav-link-2")
            .zip(position(s, "id:nav-link-1"))
            .is_some_and(|(history, search)| history.1 < search.1)
    })
    .map_err(|_| "reorder rail")?;
    steps(&mut ui, &["back", "back", "back"])?;
    assert!(selected(ui.screen(), "id:video-card-1"));
    ui.send_host_event("lab.shortcut", json!("secondary-2"))
        .map_err(|_| "shortcut")?;
    expect(&mut ui, "id:history-heading")?;
    key(&mut ui, "back")?;
    assert!(selected(ui.screen(), "id:video-card-1"));
    edit(&mut ui)?;
    steps(&mut ui, &["down", "ok", "down", "ok"])?;
    expect(&mut ui, "text:已隐藏")?;
    steps(&mut ui, &["back", "back", "back"])?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(ui.screen().id("id:home-tab-0").is_err());
    assert!(selected(ui.screen(), "id:home-tab-1"));
    key(&mut ui, "left")?;
    key(&mut ui, "down")?;
    assert!(selected(ui.screen(), "id:rail-history"));
    steps(&mut ui, &["ok", "back"])?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    assert!(ui.screen().id("id:home-tab-0").is_err());
    edit(&mut ui)?;
    steps(&mut ui, &["down", "ok", "pageDown", "ok"])?;
    expect(&mut ui, "text:恢复默认首页栏目？")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:已隐藏")?;
    steps(&mut ui, &["ok", "down", "ok"])?;
    expect(&mut ui, "id:navigation-order")?;
    steps(&mut ui, &["back", "back", "back"])?;
    expect(&mut ui, "id:home-tab-0")?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    Ok(())
}
