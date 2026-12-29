mod common;

use common::*;
use mobile_client::preferences::{CaptionPosition, Preferences};
use nsh_core::prelude::{Size, point, px};
use nsh_testing::{DragOptions, Screen, TouchAction, TouchPointer};
use serde_json::json;
use std::time::Duration;

fn layout(screen: &Screen) -> Option<serde_json::Value> {
    screen
        .native_component("id:native-player")
        .ok()??
        .props
        .get("captionLayout")
        .cloned()
}

fn custom(screen: &Screen) -> Option<f64> {
    layout(screen)?["custom"].as_f64()
}

#[test]
fn phone_exposes_drag_captions_setting() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(390))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-cat-3")?;
    ui.wait_for("id:settings-drag-captions")?;
    assert!(!Preferences::load().map_err(|_| "prefs")?.drag_captions);
    ui.press("id:settings-drag-captions")?;
    ui.wait_for("text:已保存")?;
    assert!(Preferences::load().map_err(|_| "prefs")?.drag_captions);
    Ok(())
}

#[test]
#[ignore = "uses a public guest upload with a Chinese subtitle track"]
fn drag_active_caption_in_picture_coordinates_and_save_only_on_release() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-cat-3")?;
    ui.press("id:settings-drag-captions")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-subtitles")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("text:已保存")?;
    key(&mut ui, "back")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1vYsL6AEu2")?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id":id,"phase":"ready","foreground":true,"playing":false,"firstFrame":true,
            "positionMs":40000,"durationMs":1228562}),
    )?;
    ui.wait_until("draggable subtitles", Duration::from_secs(16), |s| {
        layout(s).is_some_and(|value| value["draggable"] == true)
    })?;
    let stage = "id:player-stage";
    let h = stage_size(&ui)?.height.0;
    let movement = point(px(0.), px(-0.15 * h));
    let bounds = |id| json!({"id":id,"rect":[0.35,0.4,0.65,0.6],"start":0.5,"travel":0.75});
    ui.native_event("id:native-player", "captionBounds", bounds(id + 1))?;
    ui.drag(stage, movement, DragOptions::default())?;
    assert!(custom(ui.screen()).is_none());
    ui.native_event("id:native-player", "captionBounds", bounds(id))?;
    let b = ui.screen().layout(stage)?.ok_or("stage")?.bounds;
    ui.touch(&[TouchPointer::new(
        1,
        vec![
            TouchAction::Down {
                target: stage.into(),
                position: None,
            },
            TouchAction::Move {
                position: point(
                    b.origin.x + b.size.width * 0.5,
                    b.origin.y + b.size.height * 0.65,
                ),
            },
            TouchAction::Cancel,
        ],
    )])?;
    assert!(custom(ui.screen()).is_none());
    ui.drag_and_hold(stage, movement, DragOptions::default())?;
    assert!(custom(ui.screen()).is_some_and(|v| (v - 0.30).abs() < 0.02));
    assert_eq!(
        Preferences::load().map_err(|_| "prefs")?.caption_position,
        CaptionPosition::Bottom
    );
    ui.drop_held()?;
    ui.wait_until("saved dragged position", Duration::from_secs(4), |_| {
        Preferences::load()
            .is_ok_and(|p| matches!(p.caption_position, CaptionPosition::Custom(29..=31)))
    })?;
    ui.set_viewport(Size {
        width: px(800.),
        height: px(1280.),
    })?;
    assert!(custom(ui.screen()).is_some_and(|v| (v - 0.30).abs() < 0.02));
    ui.native_event("id:native-player", "captionBounds", json!({"id":id}))?;
    ui.drag(stage, point(px(0.), px(80.)), DragOptions::default())?;
    assert!(custom(ui.screen()).is_some_and(|v| (v - 0.30).abs() < 0.02));
    Ok(())
}
