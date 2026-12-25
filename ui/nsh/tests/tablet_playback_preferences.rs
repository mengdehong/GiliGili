mod common;

use common::*;
use nsh_core::{
    Command,
    prelude::{Size, px},
};
use nsh_testing::Headless;
use serde_json::json;

fn report(ui: &mut Headless, id: i64, phase: &str, position: u64) -> Result<(), String> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":phase, "foreground":true, "firstFrame":phase != "loading",
            "playing":phase == "ready", "requested":phase != "ended",
            "positionMs":position, "bufferedMs":90000, "durationMs":120000
        }),
    )
}

#[test]
#[ignore = "opens a public guest upload to exercise playback layout changes"]
fn tablet_playback_uses_the_selected_meter_and_consumes_fullscreen_once() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    wait_selected(&mut ui, "id:settings-progress-style-option-0")?;
    ui.press("id:settings-hold")?;
    ui.wait_for("id:setting-choice-4 >> text:1.50×")?;
    ui.press("id:setting-choice-4")?;
    ui.wait_for("id:settings-hold >> text:1.50×")?;
    ui.press("id:settings-enter-fullscreen")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-end-behavior")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-progress-style-option-1")?;
    wait_selected(&mut ui, "id:settings-progress-style-option-1")?;
    key(&mut ui, "back")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    report(&mut ui, id, "loading", 0)?;
    let initial = stage_size(&ui)?;
    assert!(initial.height.0 < 540.);
    report(&mut ui, id, "ready", 30000)?;
    assert_eq!(stage_size(&ui)?.height.0, 540.);
    ui.press("id:player-stage")?;
    let meter = "id:player-progress-meter";
    ui.wait_for(meter)?;
    let size = ui.screen().layout(meter)?.ok_or("meter")?.bounds.size;
    assert_eq!((size.width.0, size.height.0), (960., 2.));
    let played = "id:player-progress-played";
    let progress = |ui: &Headless| {
        ui.screen()
            .layout(played)
            .ok()
            .flatten()
            .map(|l| l.bounds.size.width.0)
    };
    assert_eq!(progress(&ui), Some(240.));
    report(&mut ui, id, "ready", 60000)?;
    assert_eq!(progress(&ui), Some(480.));
    ui.set_viewport(Size {
        width: px(800.),
        height: px(1280.),
    })?;
    assert_eq!(progress(&ui), Some(400.));
    ui.press("id:player-stage")?;
    assert!(ui.screen().id(meter).is_err());
    key(&mut ui, "back")?;
    let inline = stage_size(&ui)?;
    assert!(inline.height.0 < 1280.);
    report(&mut ui, id, "ready", 65000)?;
    assert_eq!(stage_size(&ui)?, inline);
    ui.send_host_event("giligili.shortcut", json!("f"))?;
    assert_eq!(stage_size(&ui)?.height.0, 1280.);
    ui.clear_commands();
    ui.long_press("id:player-stage")?;
    let rates: Vec<_> = ui
        .screen()
        .commands()
        .iter()
        .filter_map(|(_, c)| match c {
            Command::Native { name, args } if name.as_ref() == "hold" => args.as_f64(),
            _ => None,
        })
        .collect();
    assert_eq!(rates, [1.5, 0.]);
    report(&mut ui, id, "ended", 120000)?;
    assert_eq!(stage_size(&ui)?, inline);
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
