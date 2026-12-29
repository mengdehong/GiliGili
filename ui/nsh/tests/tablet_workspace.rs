mod common;
use common::*;
use nsh_core::{
    EventKind, EventPayload,
    prelude::{Size, point, px},
};
use nsh_testing::{Headless, TouchAction, TouchPointer};
use serde_json::json;
use std::time::Duration;

fn rail_width(ui: &Headless) -> Result<f32, String> {
    Ok(ui
        .screen()
        .layout("id:side-rail")?
        .ok_or("missing rail")?
        .bounds
        .size
        .width
        .0)
}

fn focus_border_visible(ui: &Headless, selector: &str) -> Result<bool, String> {
    let style = ui.screen().view_style(selector)?.ok_or("missing style")?;
    let visible = (style.border_colors[0] & 0xff) > 0 && style.border_widths[0].0 > 0.;
    Ok(visible)
}

#[test]
fn tablet_workspace_handles_rail_hybrid_input_and_live_ime() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert_eq!(rail_width(&ui)?, 56.);
    assert!(!focus_border_visible(&ui, "id:rail-home")?);

    ui.press("id:recording-mode")?;
    ui.wait_for("text:本机观看和搜索记录")?;
    key(&mut ui, "back")?;
    ui.wait_for_gone("text:本机观看和搜索记录", Duration::from_secs(2))?;
    assert!(!focus_border_visible(&ui, "id:rail-home")?);
    assert!(!focus_border_visible(&ui, "id:recording-mode")?);

    ui.send_host_event("giligili.shortcut", json!("shift-/"))?;
    ui.wait_for("id:keys-help")?;
    key(&mut ui, "back")?;
    ui.wait_for_gone("id:keys-help", Duration::from_secs(2))?;

    key(&mut ui, "left")?;
    assert!(focus_border_visible(&ui, "id:rail-home")?);
    ui.press("id:home-tab-1")?;
    assert!(!focus_border_visible(&ui, "id:rail-home")?);
    assert!(!focus_border_visible(&ui, "id:home-tab-1")?);

    ui.send_host_event("giligili.shortcut", json!("secondary-b"))?;
    ui.wait_until("rail expanded", Duration::from_secs(2), |s| {
        s.layout("id:side-rail")
            .ok()
            .flatten()
            .is_some_and(|l| (l.bounds.size.width.0 - 110.).abs() < 1.)
    })?;
    assert!(ui.shows("首页"));
    ui.wait_until(
        "navigation sidebar width saved",
        Duration::from_secs(2),
        |_| {
            mobile_client::preferences::Preferences::load().is_ok_and(|prefs| {
                prefs.sidebars.navigation
                    == Some(mobile_client::preferences::SidebarWidths::RAIL_DEFAULT)
            })
        },
    )?;

    for (width, height, expected) in [
        (800., 1280., 110.),
        (640., 744., 110.),
        (390., 800., 56.),
        (1280., 800., 110.),
    ] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        assert_eq!(rail_width(&ui)?, expected);
    }

    ui.send_host_event("giligili.shortcut", json!("secondary-b"))?;
    ui.wait_until("rail collapsed", Duration::from_secs(2), |s| {
        s.layout("id:side-rail")
            .ok()
            .flatten()
            .is_some_and(|l| (l.bounds.size.width.0 - 56.).abs() < 1.)
    })?;
    ui.wait_until(
        "navigation sidebar collapse saved",
        Duration::from_secs(2),
        |_| {
            mobile_client::preferences::Preferences::load()
                .is_ok_and(|prefs| prefs.sidebars.navigation.is_none())
        },
    )?;

    let down = TouchAction::Down {
        target: "id:sidebar-divider".into(),
        position: None,
    };
    ui.touch(&[TouchPointer::new(
        1,
        vec![down.clone(), TouchAction::Up, down.clone(), TouchAction::Up],
    )])?;
    assert_eq!(rail_width(&ui)?, 110.);

    ui.wait(Duration::from_millis(400))?;
    ui.touch(&[TouchPointer::new(
        2,
        vec![down.clone(), TouchAction::Up, down, TouchAction::Up],
    )])?;
    assert_eq!(rail_width(&ui)?, 56.);

    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-1")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-shortcuts")?;
    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    assert!(ui.shows("切换导航侧栏"));
    assert!(ui.shows("切换播放器侧栏"));
    key(&mut ui, "back")?;
    ui.wait_for_gone("id:keys-help", Duration::from_secs(2))?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-cat-1")?;
    ui.set_viewport(Size {
        width: px(640.),
        height: px(744.),
    })?;
    assert!(ui.screen().id("id:settings-cat-1").is_ok());
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    assert!(ui.screen().id("id:settings-cat-1").is_ok());
    key(&mut ui, "back")?;

    ui.press("id:rail-live")?;
    ui.wait_for("id:live-open")?;
    ui.press("id:live-open")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "12345")?;
    ui.press("id:search-submit")?;
    ui.wait_for("id:live-room")?;
    ui.wait_for("id:live-input")?;

    ui.set_viewport(Size {
        width: px(800.),
        height: px(1280.),
    })?;
    ui.wait_for("id:live-input")?;

    ui.set_viewport(Size {
        width: px(640.),
        height: px(380.),
    })?;
    ui.set_environment("show tablet ime", |env| env.keyboard_height = px(260.))?;
    ui.wait_until("live input avoids ime", Duration::from_secs(2), |s| {
        s.layout("id:live-input")
            .ok()
            .flatten()
            .is_some_and(|l| l.bounds.origin.y.0 + l.bounds.size.height.0 <= 380. - 260.)
    })?;

    ui.set_environment("hide tablet ime", |env| env.keyboard_height = px(0.))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:live-stage")?;
    let stage = ui.screen().id("id:live-stage")?;
    let pos = point(px(120.), px(120.));
    ui.engine().control().dispatch_event(
        stage,
        EventKind::ContextMenu,
        EventPayload::ContextMenu(nsh_core::ContextMenuEvent::new(
            pos,
            pos,
            Default::default(),
            Some(nsh_core::PointerType::Mouse),
        )),
    );
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:live-more-quality").is_err());
    assert!(ui.screen().id("id:live-more-stats").is_ok());
    key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
    Ok(())
}
