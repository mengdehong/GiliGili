use crate::common::navigation::{position, selected};
use nsh_core::{
    platform::Os,
    prelude::{Size, point, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use serde_json::{Value, json};
use std::time::Duration;

fn check_rank_tabs(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rank-All")?;
    for id in [
        "chart-back",
        "rank-All",
        "rank-Game",
        "rank-Tech",
        "rank-Knowledge",
        "rank-directory",
    ] {
        assert!(position(ui.screen(), &format!("id:{id}")).is_some(), "{id}");
    }
    assert!(selected(ui.screen(), "id:rank-All"));
    assert!(ui.screen().id("id:rank-Music").is_err());
    let left = point(px(-156.), px(3.));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:rank-Game"));
    ui.press("id:rank-directory")?;
    ui.wait_for("id:rank-option-Music")?;
    ui.press("id:rank-option-Music")?;
    assert!(selected(ui.screen(), "id:rank-Music"));
    ui.drag("id:videos", point(px(156.), px(3.)), DragOptions::default())?;
    assert!(selected(ui.screen(), "id:rank-Knowledge"));
    assert!(ui.screen().id("id:rank-Music").is_err());
    ui.press("id:rank-All")?;
    ui.press("id:rank-directory")?;
    ui.press("id:rank-edit")?;
    assert!(
        ui.screen()
            .accessibility_state("id:rank-option-All")?
            .disabled
    );
    ui.press("id:rank-option-Knowledge")?;
    ui.press("id:rank-option-Music")?;
    ui.drag(
        "id:rank-option-Tech",
        point(px(-98.), px(0.)),
        DragOptions::default(),
    )?;
    ui.press("id:rank-done")?;
    ui.wait_for("id:rank-Music")?;
    assert!(ui.screen().id("id:rank-Knowledge").is_err());
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:rank-Tech"));
    ui.press("id:rank-Music")?;
    for (width, height) in [(660., 320.), (320., 660.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        assert!(selected(ui.screen(), "id:rank-Music"));
        assert!(position(ui.screen(), "id:rank-directory").is_some());
    }
    ui.press("id:rank-directory")?;
    ui.press("id:rank-edit")?;
    for rank in ["Anime", "Guochuang", "Douga", "Dance"] {
        ui.press(&format!("id:rank-option-{rank}"))?;
    }
    assert!(
        ui.screen()
            .accessibility_state("id:rank-option-Food")?
            .disabled
    );
    ui.back()?;
    assert!(ui.screen().id("id:rank-sheet").is_err());
    assert!(ui.screen().id("id:rank-Guochuang").is_err());
    assert!(selected(ui.screen(), "id:rank-Music"));
    Ok(())
}

#[test]
fn handheld_navigation_survives_rotation_split_screen_and_settings() -> Result<(), String> {
    crate::common::install_native_bootstrap();
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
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

    ui.wait_for("id:bottom-nav")?;
    let top = ui
        .screen()
        .layout("id:phone-toolbar")?
        .ok_or("phone toolbar")?;
    assert_eq!(top.bounds.size.height, px(56.));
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
    let mine = ui.screen().layout("id:nav-mine")?.ok_or("mine")?;
    let social = ui.screen().layout("id:rail-social")?.ok_or("social")?;
    assert_eq!(button.bounds.origin.y, mine.bounds.origin.y);
    assert!(button.bounds.origin.x.0 >= social.bounds.origin.x.0 + social.bounds.size.width.0);
    assert!(mine.bounds.origin.x.0 >= button.bounds.origin.x.0 + button.bounds.size.width.0);
    assert_eq!(button.bounds.size, mine.bounds.size);
    assert!(button.bounds.size.height.0 >= 48.);
    assert!(ui.shows("搜索"));

    let left = point(px(-156.), px(12.));
    let right = point(px(156.), px(-12.));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-live"));
    assert!(selected(ui.screen(), "id:rail-home"));
    assert!(ui.screen().id("id:areas-open").is_err());
    ui.wait_for("id:search-open")?;
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-live"));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.press("id:home-tab-live")?;
    ui.back()?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drag(
        "id:videos",
        point(px(-80.), px(-160.)),
        DragOptions::default(),
    )?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drag("id:home-tab-1", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.drag_and_hold(
        "id:videos",
        point(px(-17.), px(13.)),
        DragOptions::default(),
    )?;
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
        ui.wait_for("id:chart-back")?;
        for hidden in [
            "id:home-tab-1",
            "id:channel-bar",
            "id:bottom-nav",
            "id:search-open",
            "id:play-list",
        ] {
            assert!(ui.screen().id(hidden).is_err(), "{hidden}");
        }
        ui.drag("id:videos", left, DragOptions::default())?;
        ui.drag("id:videos", right, DragOptions::default())?;
        if i == 0 {
            check_rank_tabs(&mut ui)?;
            ui.press("id:chart-back")?;
        } else {
            assert!(position(ui.screen(), "id:chart-title").is_some());
            ui.back()?;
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
    ui.wait_for("id:search-hot")?;
    ui.wait_for("id:search-discovery")?;
    let bounds = ui
        .screen()
        .layout("id:search-panel")?
        .ok_or("search")?
        .bounds;
    let nav_bounds = ui
        .screen()
        .layout("id:bottom-nav")?
        .ok_or("bottom-nav")?
        .bounds;
    assert_eq!(bounds.size.width, px(412.));
    assert_eq!(bounds.origin.y, px(0.));
    assert_eq!(bounds.origin.y + bounds.size.height, nav_bounds.origin.y);
    assert!(selected(ui.screen(), "id:rail-search"));
    ui.type_text("id:search-input", "C++")?;
    ui.press("id:search-clear")?;
    assert!(ui.screen().id("id:search-clear").is_err());
    assert!(ui.screen().id("id:search-categories").is_err());
    ui.back()?;
    assert!(selected(ui.screen(), "id:home-tab-1"));

    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-downloads")?;
    assert!(ui.screen().id("id:mine-account").is_err());
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings")?;
    assert!(selected(ui.screen(), "id:settings-viewing"));
    assert!(ui.screen().id("id:settings-cat-0").is_err());
    assert!(ui.shows("画质与音质"));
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

    ui.back()?;
    ui.wait_until("settings closed", Duration::from_secs(2), |s| {
        s.id("id:settings").is_err()
    })?;

    ui.wait_for("id:mine-history")?;
    ui.set_environment("landscape cutout", |env| {
        env.safe_area.left = px(36.);
        env.safe_area.bottom = px(24.);
    })?;
    ui.set_viewport(Size {
        width: px(915.),
        height: px(412.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:bottom-nav").is_err());
    assert!(ui.screen().id("id:rail-brand").is_err());
    assert!(selected(ui.screen(), "id:nav-mine"));
    for id in ["id:rail-home", "id:rail-social", "id:nav-mine"] {
        let button = ui.screen().layout(id)?.ok_or(id)?.bounds;
        assert!(button.origin.x.0 >= 36. && button.bottom().0 <= 412. - 24.);
        assert!(button.size.width.0 >= ui_nsh::tokens::MIN_TOUCH_TARGET);
        assert_eq!(button.size.width, button.size.height);
    }
    ui.press("id:rail-home")?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("设置"));

    ui.press("id:nav-mine")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:history-find")?;
    ui.back()?;
    ui.wait_for("id:mine-history")?;
    Ok(())
}
