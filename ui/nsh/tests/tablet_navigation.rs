mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::{DragOptions, Screen};
use serde_json::json;

fn selected(screen: &Screen, id: &str) -> bool {
    screen.accessibility_state(id).is_ok_and(|a| a.selected)
}

fn position(screen: &Screen, id: &str) -> Option<(f32, f32)> {
    let item = screen.layout(id).ok()??;
    let at = item.bounds.origin;
    (!item.hidden && !item.clipped).then_some((at.x.0, at.y.0))
}

#[test]
fn tablet_workspace_keeps_grouped_navigation_in_narrow_windows() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    let left = point(px(-156.), px(12.));
    let right = point(px(156.), px(-12.));
    for width in [1280., 800., 640., 390.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        ui.wait_for("id:side-rail")?;
        for id in [
            "id:rail-account",
            "id:rail-live",
            "id:rail-notifications",
            "id:rail-settings",
            "id:search-open",
        ] {
            assert!(position(ui.screen(), id).is_some(), "{id}");
        }
        for id in [
            "id:nav-mine",
            "id:home-tab-live",
            "id:rail-brand",
            "id:bottom-nav",
        ] {
            assert!(ui.screen().id(id).is_err(), "{id}");
        }
        if width >= 640. {
            let rail = ui.screen().layout("id:side-rail")?.unwrap().bounds;
            let bounds = |id| ui.screen().layout(id).unwrap().unwrap().bounds;
            let first = bounds("id:home-tab-0");
            let last = bounds("id:home-tab-4");
            let center = (first.origin.x.0 + last.origin.x.0 + last.size.width.0) / 2.;
            assert!(
                (center - (width + rail.size.width.0) / 2.).abs() < 3.,
                "tabs center {center}"
            );
        }
        assert!(!ui.shows("GiliGili"));
    }
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(ui.screen().id("id:rail-brand").is_err());
    assert!(ui.screen().id("id:rail-search").is_err());
    assert!(ui.screen().id("id:search-open").is_ok());
    assert!(!ui.shows("搜索视频、番剧、UP主"));
    assert!(ui.screen().id("id:rail-history").is_err());
    assert!(ui.screen().id("id:rail-downloads").is_err());
    assert!(!ui.shows("GiliGili"));
    assert!(!ui.shows("首页"));
    assert!(!ui.shows("设置"));
    assert!(ui.screen().id("id:refresh").is_ok());
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-back")?
            .disabled
    );
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    let toolbar = ui.screen().layout("id:workspace-toolbar")?.unwrap().bounds;
    let rail = ui.screen().layout("id:side-rail")?.unwrap().bounds;
    assert!(toolbar.size.width.0 >= 1279. && rail.origin.y.0 >= toolbar.size.height.0);
    assert!((toolbar.size.height.0 - 42.).abs() < 2.);
    ui.press("id:recording-mode")?;
    ui.wait_for("text:本机观看和搜索记录")?;
    key(&mut ui, "back")?;
    ui.press("id:home-tab-1")?;
    ui.press("id:workspace-back")?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    assert!(
        !ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    ui.send_host_event("giligili.shortcut", json!("alt-right"))?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    ui.press("id:workspace-back")?;
    ui.press("id:rail-account")?;
    ui.press("id:mine-history")?;
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    ui.press("id:workspace-back")?;
    ui.wait_for("id:media-library")?;
    ui.press("id:workspace-back")?;
    assert!(selected(ui.screen(), "id:home-tab-0"));

    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-1"));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:home-tab-0"));
    ui.press("id:rail-live")?;
    ui.wait_for("id:areas-open")?;
    ui.press("id:rail-live")?;
    assert!(!ui.shows("直播分区"));
    ui.press("id:areas-open")?;
    ui.wait_for("text:直播分区")?;
    key(&mut ui, "back")?;
    ui.press("id:workspace-back")?;
    assert!(selected(ui.screen(), "id:home-tab-0"));

    ui.press("id:rail-social")?;
    ui.wait_for("id:topic-search")?;
    assert!(position(ui.screen(), "id:topic-search").is_some());
    ui.press("id:rail-account")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:grid-empty")?;
    key(&mut ui, "up")?;
    key(&mut ui, "right")?;
    key(&mut ui, "right")?;
    assert!(selected(ui.screen(), "id:history-find"));
    key(&mut ui, "left")?;
    assert!(selected(ui.screen(), "id:library-section-0"));
    assert!(selected(ui.screen(), "id:mine-media"));
    key(&mut ui, "down")?;
    ui.drag("id:grid-empty", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-1"));
    ui.drag("id:videos", left, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-1"));
    ui.drag("id:videos", right, DragOptions::default())?;
    assert!(selected(ui.screen(), "id:library-section-0"));

    ui.send_host_event("giligili.key", json!("back"))?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-0")?;
    assert!(ui.screen().id("id:settings-cat-1").is_ok());
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-navigation")?;
    assert!(ui.screen().id("id:settings-density").is_ok());
    key(&mut ui, "ok")?;
    ui.wait_for("text:首页与导航")?;
    assert!(!ui.shows("宽屏导航位置"));
    assert!(ui.shows("导航栏入口"));
    Ok(())
}
