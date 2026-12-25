mod common;
#[path = "common/navigation.rs"]
mod navigation;
use common::*;
use navigation::{position, selected};
use nsh_core::prelude::{Size, px};
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;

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
        "id:rail-notifications",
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
    assert!(selected(ui.screen(), "id:nav-reset"));
    steps(&mut ui, &["ok", "down", "ok"])?;
    expect(&mut ui, "id:navigation-order")?;
    steps(&mut ui, &["back", "back", "back"])?;
    expect(&mut ui, "id:home-tab-0")?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    Ok(())
}
