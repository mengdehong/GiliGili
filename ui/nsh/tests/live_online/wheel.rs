//! NSH routes the wheel to a view over a native video. The source is
//! real and the ready status is injected. Android covers line deltas.
use crate::common::*;
use nsh_core::{
    Command,
    geometry::point,
    prelude::{Size, px},
};
use nsh_testing::Headless;
use serde_json::json;

fn read(ui: &Headless, name: &str) -> Result<f64, &'static str> {
    ui.screen()
        .native_component("id:native-player")
        .map_err(|_| "component")?
        .and_then(|player| player.props.get(name)?.as_f64())
        .ok_or("value")
}

#[test]
#[ignore = "reads a public guest video"]
fn wheel_routes_both_axes_without_changing_mute_or_brightness() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, true, false)?;
    ui.answer_dialogs_myself();
    accept_incoming(&mut ui, "https://www.bilibili.com/video/BV1B7411m7LV?t=12")?;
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
        width: px(1280.),
        height: px(800.),
    })
    .map_err(|_| "wide layout")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    ui.press("id:player-mute").map_err(|_| "mute")?;
    ui.clear_commands();
    let stage = "id:player-stage";
    ui.wheel(stage, point(px(0.), px(24.)))
        .map_err(|_| "down")?;
    let volume = read(&ui, "volume")?;
    assert!(
        volume > 0. && volume < 1.,
        "vertical wheel did not lower volume"
    );
    assert!(ui.screen().id("id:player-level").is_ok());
    assert!(ui.screen().id("id:player-unmute").is_ok());
    assert_eq!(read(&ui, "windowBrightness")?, 0.);
    ui.wheel(stage, point(px(8.), px(0.)))
        .map_err(|_| "right")?;
    assert_eq!(read(&ui, "volume")?, volume);
    let seeks = ui
        .screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Native { name, args } if name.as_ref() == "seek" => args.as_i64(),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(seeks.len(), 1);
    assert!(seeks[0] > 12_000);
    assert!(ui.screen().id("id:player-unmute").is_ok());
    ui.long_press("id:player-unmute")
        .map_err(|_| "sound settings")?;
    expect(&mut ui, "id:player-options")?;
    ui.wheel(stage, point(px(0.), px(48.)))
        .map_err(|_| "covered")?;
    assert_eq!(read(&ui, "volume")?, volume);
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-options").is_err());
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
