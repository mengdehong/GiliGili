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

fn expect_hidden_home_tab(ui: &mut Headless) -> Result<(), &'static str> {
    ui.wait_until("hidden home tab", Duration::from_secs(3), |s| {
        s.accessibility_state("id:nav-tab-0")
            .is_ok_and(|state| state.checked == Some(nsh_core::Checked::False))
    })
    .map_err(|_| "hidden home tab")
}

fn edit(ui: &mut Headless) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!("secondary-,"))
        .map_err(|_| "settings")?;
    open_setting(ui, "id:settings-navigation")?;
    expect(ui, "id:navigation-settings")
}

#[test]
fn handheld_navigation_survives_rotation_split_screen_and_settings() -> Result<(), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":[]}}"#);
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
        "secure_storage": false,
        "system_menu": true,
        "offline": true,
        "incoming": false,
        "clipboard": true,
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

    ui.wait_for("id:bottom-nav")?;
    assert!(ui.screen().id("id:rail-more").is_err());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:rail-settings").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(ui.screen().id("id:refresh").is_err());
    let mut widths = Vec::new();
    for id in ["id:rail-home", "id:rail-social", "id:nav-mine"] {
        let item = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!item.hidden && !item.clipped);
        widths.push(item.bounds.size.width.0);
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() <= 1.));
    ui.press("id:rail-social")?;
    ui.wait_for("id:social-heading")?;
    ui.press("id:rail-home")?;
    assert!(!ui.shows("每周必看"));
    assert!(!ui.shows("入站必刷"));
    for width in [390., 320.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(660.),
        })?;
        assert!(position(ui.screen(), "id:bottom-nav").is_some());
        assert!(position(ui.screen(), "id:home-tab-5").is_some());
        assert!(position(ui.screen(), "id:home-tab-6").is_some());
        assert!(ui.screen().id("id:rail-anime").is_err());
        assert!(ui.screen().id("id:rail-film").is_err());
    }
    let mut last = 0.;
    for item in ["live", "0", "1", "5", "6"] {
        let id = format!("id:home-tab-{item}");
        let bounds = ui.screen().layout(&id)?.ok_or("tab")?;
        assert!(
            !bounds.clipped && !bounds.hidden && bounds.bounds.origin.x.0 >= last,
            "{id}"
        );
        last = bounds.bounds.origin.x.0 + bounds.bounds.size.width.0;
    }
    let button = ui.screen().layout("id:search-open")?.ok_or("search")?;
    assert_eq!(
        button.bounds.size,
        Size {
            width: px(48.),
            height: px(48.)
        }
    );
    assert!(button.bounds.origin.x.0 >= last - 0.1);
    assert!(!ui.shows("搜索"));

    let left = point(px(-156.), px(12.));
    let right = point(px(156.), px(-12.));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-live"));
    assert!(selected(ui.screen(), "id:rail-home"));
    ui.wait_for("id:areas-open")?;
    ui.wait_for("id:search-open")?;
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-live"));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.press("id:home-tab-live")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    for delta in [point(px(-18.), px(0.)), point(px(-80.), px(-160.))] {
        ui.drag("id:videos", delta, DragOptions::default())?;
        assert!(selected(ui.screen(), "id:home-tab-0"));
    }
    ui.drag("id:home-tab-1", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drag_and_hold("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drop_held()?;
    assert!(selected(ui.screen(), "id:home-tab-1"));

    assert!(ui.screen().id("id:popular-chips").is_err());
    let mut widths = Vec::new();
    for i in 0..3 {
        let id = format!("id:popular-entry-{i}");
        assert!(position(ui.screen(), &id).is_some());
        widths.push(ui.screen().layout(&id)?.unwrap().bounds.size.width.0);
        ui.press(&id)?;
        ui.wait_for("id:chart-title")?;
        for hidden in [
            "id:home-tab-1",
            "id:channel-bar",
            "id:bottom-nav",
            "id:search-open",
        ] {
            assert!(ui.screen().id(hidden).is_err(), "{hidden}");
        }
        ui.wait_for("id:play-list")?;
        ui.drag("id:videos", left, DragOptions::default())?;
        ui.drag("id:videos", right, DragOptions::default())?;
        assert!(position(ui.screen(), "id:chart-title").is_some());
        if i == 0 {
            ui.press("id:chart-title")?;
            ui.wait_for("text:排行榜分区")?;
            key(&mut ui, "back")?;
            assert!(position(ui.screen(), "id:chart-title").is_some());
            ui.press("id:chart-back")?;
        } else {
            key(&mut ui, "back")?;
        }
        assert!(selected(ui.screen(), "id:home-tab-1"));
        ui.wait_for("id:bottom-nav")?;
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() <= 1.));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-5"));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    ui.wait_for("id:popular-entries")?;
    ui.set_viewport(Size {
        width: px(412.),
        height: px(915.),
    })?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-recent")?;
    ui.drag("text:暂无搜索记录", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:search-hot"));
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(selected(ui.screen(), "id:home-tab-1"));

    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-downloads")?;
    assert!(ui.screen().id("id:mine-account").is_err());
    ui.press("id:mine-settings")?;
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

    ui.send_host_event("giligili.key", json!("back"))?;
    ui.wait_until("settings closed", Duration::from_secs(2), |s| {
        s.id("id:settings").is_err()
    })?;

    ui.wait_for("id:mine-history")?;
    ui.set_viewport(Size {
        width: px(915.),
        height: px(412.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:bottom-nav").is_err());
    assert!(ui.screen().id("id:rail-brand").is_err());
    assert!(selected(ui.screen(), "id:nav-mine"));
    ui.press("id:rail-home")?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("设置"));

    ui.press("id:nav-mine")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:library-section-0")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:mine-history")?;
    Ok(())
}

#[test]
#[ignore = "uses the public home and popular lists"]
fn reordered_routes_keep_identity_and_hidden_tabs_leave_the_back_stack() -> Result<(), &'static str>
{
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "up")?;
    for _ in 0..4 {
        key(&mut ui, "right")?;
    }
    assert!(ui.screen().id("id:refresh").is_ok());
    assert!(selected(ui.screen(), "id:home-tab-4"));
    assert!(ui.screen().id("id:home-tab-6").is_err());
    for (width, height, bottom, end_id) in [
        (390., 780., false, "id:rail-settings"),
        (640., 800., false, "id:rail-settings"),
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
    steps(&mut ui, &["back", "back", "back"])?;
    assert!(selected(ui.screen(), "id:video-card-1"));
    ui.press("id:rail-account").map_err(|_| "media")?;
    ui.press("id:mine-history").map_err(|_| "history")?;
    expect(&mut ui, "id:history-heading")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    key(&mut ui, "tab")?;
    assert!(selected(ui.screen(), "id:video-card-1"));
    edit(&mut ui)?;
    steps(&mut ui, &["down", "ok", "down", "ok"])?;
    expect_hidden_home_tab(&mut ui)?;
    steps(&mut ui, &["back", "back", "back"])?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(ui.screen().id("id:home-tab-0").is_err());
    assert!(selected(ui.screen(), "id:home-tab-1"));
    key(&mut ui, "left")?;
    for id in [
        "id:rail-social",
        "id:rail-live",
        "id:rail-anime",
        "id:rail-film",
        "id:rail-settings",
        "id:rail-account",
    ] {
        key(&mut ui, "down")?;
        assert!(selected(ui.screen(), id), "{id}");
    }
    steps(&mut ui, &["ok", "back"])?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    assert!(ui.screen().id("id:home-tab-0").is_err());
    edit(&mut ui)?;
    steps(&mut ui, &["down", "ok", "pageDown", "ok"])?;
    expect(&mut ui, "text:恢复默认首页栏目？")?;
    key(&mut ui, "ok")?;
    expect_hidden_home_tab(&mut ui)?;
    steps(&mut ui, &["ok", "down", "ok"])?;
    expect(&mut ui, "id:navigation-order")?;
    steps(&mut ui, &["back", "back", "back"])?;
    expect(&mut ui, "id:home-tab-0")?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    Ok(())
}
