//! Real NSH touch delivery and native component properties. The player status
//! and focus loss are injected; window ownership is checked on Android.
mod common;
use common::*;
use nsh_core::{
    Command,
    geometry::point,
    prelude::{Size, px},
};
use nsh_testing::{DialogAnswer, Headless, TouchAction, TouchPointer};
use serde_json::json;
use std::time::Duration;

fn read(ui: &Headless, name: &str) -> Result<f64, &'static str> {
    ui.screen()
        .native_component("id:native-player")
        .map_err(|_| "component")?
        .and_then(|player| player.props.get(name)?.as_f64())
        .ok_or("value")
}

fn drag(ui: &mut Headless, x: f32, dy: f32, end: TouchAction) -> Result<(), &'static str> {
    let stage = "id:player-stage";
    let bounds = ui
        .screen()
        .layout(stage)
        .map_err(|_| "layout")?
        .ok_or("stage")?
        .bounds;
    let x = bounds.size.width.0 * x;
    let y = bounds.size.height.0 * 0.5;
    ui.touch(&[TouchPointer::new(
        1,
        vec![
            TouchAction::Down {
                target: stage.into(),
                position: Some(point(px(x), px(y))),
            },
            TouchAction::Move {
                position: point(px(x), px(y + dy)),
            },
            end,
        ],
    )])
    .map_err(|_| "vertical drag")
}

#[test]
#[ignore = "reads a public guest video"]
fn vertical_adjustments_cancel_restore_and_never_clear_mute_or_seek() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, true, false)?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV?t=12");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"ready", "systemLight":50, "foreground":true, "firstFrame":true,
            "durationMs":589622,"positionMs":12000,"width":1920,"height":1080
        }),
    )
    .map_err(|_| "status")?;
    ui.set_viewport(Size {
        width: px(480.),
        height: px(800.),
    })
    .map_err(|_| "narrow layout")?;
    assert!(ui.screen().id("id:player-mute").is_err());
    ui.press("id:player-more").map_err(|_| "compact controls")?;
    expect(&mut ui, "text:声音与亮度")?;
    ui.press("id:more-sound").map_err(|_| "compact volume")?;
    expect(&mut ui, "id:player-options")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:more-sound")?;
    key(&mut ui, "back")?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })
    .map_err(|_| "wide layout")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    assert!(ui.screen().id("id:player-mute").is_err());
    ui.press("id:player-more").map_err(|_| "controls")?;
    ui.press("id:more-sound").map_err(|_| "volume")?;
    expect(&mut ui, "label:亮度恢复跟随系统")?;
    ui.press("id:player-choice-0").map_err(|_| "mute")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.clear_commands();
    drag(&mut ui, 0.22, -80., TouchAction::Cancel)?;
    assert_eq!(read(&ui, "windowBrightness")?, 0.);
    assert!(ui.screen().id("id:player-level").is_err());
    drag(&mut ui, 0.25, -80., TouchAction::Up)?;
    expect(&mut ui, "id:player-level")?;
    let brightness = read(&ui, "windowBrightness")?;
    assert!((51.0..=100.).contains(&brightness));
    drag(&mut ui, 0.8, 92., TouchAction::Cancel)?;
    assert_eq!(read(&ui, "volume")?, 1.);
    drag(&mut ui, 0.8, 92., TouchAction::Up)?;
    let volume = read(&ui, "volume")?;
    assert!(volume > 0. && volume < 1.);
    assert_eq!(read(&ui, "windowBrightness")?, brightness);
    drag(&mut ui, 0.5, -110., TouchAction::Up)?;
    assert_eq!(read(&ui, "volume")?, volume);
    assert_eq!(read(&ui, "windowBrightness")?, brightness);
    assert!(ui.screen().id("id:player-unmute").is_ok());
    assert!(!ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd,Command::Native { name, .. } if matches!(name.as_ref(),"hold"|"seek"|"mute"|"toggle"))
    }));
    for pip in [true, false] {
        ui.send_host_event("giligili.pipMode", json!(pip))
            .map_err(|_| "picture in picture")?;
        assert_eq!(
            read(&ui, "windowBrightness")?,
            if pip { 0. } else { brightness }
        );
    }
    ui.press("id:player-more").map_err(|_| "menu")?;
    ui.press("id:more-sound").map_err(|_| "sound")?;
    expect(&mut ui, "id:player-options")?;
    for _ in 0..3 {
        key(&mut ui, "pageUp")?;
    }
    expect(&mut ui, "label:亮度恢复跟随系统")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:player-choice-0")
            .map_err(|_| "mute switch")?
            .checked,
        Some(nsh_core::Checked::True)
    );
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    assert_eq!(read(&ui, "windowBrightness")?, 0.);
    assert_eq!(read(&ui, "volume")?, volume);
    // Reaching zero and then explicitly unmuting must not leave a silent
    // player behind an apparently active speaker icon.
    let height = stage_size(&ui)?.height.0;
    drag(&mut ui, 0.8, height, TouchAction::Up)?;
    assert_eq!(read(&ui, "volume")?, 0.);
    ui.press("id:player-unmute").map_err(|_| "unmute at zero")?;
    assert_eq!(read(&ui, "volume")?, 0.25);
    assert!(ui.screen().id("id:player-mute").is_err());
    assert!(ui.screen().id("id:player-unmute").is_err());
    let stage = "id:player-stage";
    let bounds = ui
        .screen()
        .layout(stage)
        .map_err(|_| "layout")?
        .ok_or("stage")?
        .bounds;
    let x = px(bounds.size.width.0 * 0.8);
    ui.touch(&[TouchPointer::new(
        3,
        vec![
            TouchAction::Down {
                target: stage.into(),
                position: Some(point(x, px(160.))),
            },
            TouchAction::Move {
                position: point(x, px(70.)),
            },
        ],
    )])
    .map_err(|_| "move")?;
    assert!(read(&ui, "volume")? > 0.25);
    ui.send_host_event("giligili.keyUp", json!("cancel"))
        .map_err(|_| "focus loss")?;
    assert_eq!(read(&ui, "volume")?, 0.25);
    ui.touch(&[TouchPointer::new(3, vec![TouchAction::Up])])
        .map_err(|_| "release")?;
    assert_eq!(read(&ui, "volume")?, 0.25);
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
