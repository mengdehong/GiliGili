use crate::common::*;
use nsh_core::{Command, prelude::*};
use nsh_testing::{DragOptions, Headless};
use serde_json::json;

fn press_retry(ui: &mut Headless) -> Result<(), String> {
    let retry = ui
        .screen()
        .layout("id:player-status-action")?
        .ok_or("retry")?;
    assert!(!retry.hidden && !retry.clipped);
    assert!(retry.bounds.size.height.0 >= 44. && retry.bounds.size.width.0 >= 44.);
    ui.press("id:player-status-action")?;
    Ok(())
}

fn seek_targets(ui: &Headless) -> Vec<u64> {
    ui.screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Native { name, args } if name.as_ref() == "seek" => args.as_u64(),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "uses public video metadata with multiple playable qualities"]
fn phone_quality_grid_preserves_selection_when_changing_enhancement() -> Result<(), String> {
    let (_dir, mut ui) = guest_live_with_device(false, true, false, false, Some(390))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1vYsL6AEu2")?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id,"phase":"ready","firstFrame":true,"foreground":true,"playing":false,
            "positionMs":12000,"durationMs":1228562
        }),
    )?;
    ui.press("id:player-tracks")?;
    ui.wait_for("id:player-sr-option-1")?;
    assert!(!ui.shows("听视频"));
    let choices: Vec<_> = (0..12)
        .map(|index| format!("id:player-choice-{index}"))
        .take_while(|id| ui.screen().id(id).is_ok())
        .collect();
    let selected = |ui: &Headless| {
        choices.iter().position(|id| {
            ui.screen()
                .accessibility_state(id)
                .is_ok_and(|s| s.selected)
        })
    };
    let before = selected(&ui).ok_or("current quality")?;
    let first = ui.screen().layout(&choices[0])?.ok_or("first")?;
    let last = ui
        .screen()
        .layout(choices.last().ok_or("last")?)?
        .ok_or("last")?;
    assert!(!first.clipped && !last.clipped);
    assert_eq!(
        first.bounds.origin.y == last.bounds.origin.y,
        choices.len() <= 4
    );
    ui.press("id:player-sr-option-1")?;
    wait_media(&mut ui, id)?;
    let player = ui
        .screen()
        .native_component("id:native-player")?
        .ok_or("player")?;
    let source = player.props.get("source").ok_or("source")?;
    assert_eq!(source["positionMs"].as_u64(), Some(12000));
    assert_eq!(source["playing"].as_bool(), Some(false));
    assert!(
        source["superResolution"]
            .as_str()
            .is_some_and(|s| s != "off")
    );
    assert_eq!(selected(&ui), Some(before));
    assert!(
        ui.screen()
            .accessibility_state("id:player-sr-option-1")?
            .selected
    );
    ui.press(&choices[before])?;
    ui.press("id:player-more")?;
    ui.wait_for("id:more-auto-quality")?;
    ui.press("id:more-auto-quality")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-auto-quality").is_err());
    Ok(())
}

#[test]
#[ignore = "uses public video metadata"]
fn portrait_timeline_spans_above_one_row_of_touch_targets() -> Result<(), String> {
    let (_dir, mut ui) = guest_live_with_device(false, true, false, false, Some(320))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(690.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1vYsL6AEu2")?;
    for (width, duration) in [(320., 54_000_000), (412., 1_183_136)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(760.),
        })?;
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id, "phase":"ready","firstFrame":true,"playing":true,"requested":true,
                "foreground":true,"positionMs":duration-5000,"durationMs":duration,
            }),
        )?;
        ui.wait_for("id:player-progress")?;
        let s = ui.screen();
        let stage = s.layout("id:player-stage")?.ok_or("stage")?.bounds;
        let track = s.layout("id:player-progress")?.ok_or("progress")?;
        assert!(!track.hidden && !track.clipped);
        assert!(track.bounds.size.width.0 >= width - 24.);
        assert!(track.bounds.size.height.0 >= 44.);
        let mut edge = stage.origin.x.0;
        for name in [
            "id:player-pause",
            "id:player-time",
            "id:player-danmaku",
            "id:player-compose",
            "id:player-tracks",
            "id:player-fullscreen",
        ] {
            let item = s.layout(name)?.ok_or(name)?;
            let b = item.bounds;
            assert!(!item.clipped && !item.hidden, "{name}");
            assert!(
                b.size.width.0 >= 44. && b.size.height.0 >= 44.,
                "{name} {:?}",
                b
            );
            assert!(b.origin.x.0 >= edge - 0.1, "{name}");
            assert!(b.origin.y.0 >= track.bounds.origin.y.0 + track.bounds.size.height.0 - 0.1);
            edge = b.origin.x.0 + b.size.width.0;
            assert!(
                (b.origin.y.0 + b.size.height.0 - stage.origin.y.0 - stage.size.height.0).abs()
                    < 1.,
                "{name}"
            );
        }
        assert!((edge - (width - 4.)).abs() < 1.);
        check_double_tap_playback(&mut ui, 0.5)?;
        ui.clear_commands();
        for fraction in [0.2, 0.8] {
            let at = point(px(width * fraction), stage.size.height * 0.5);
            ui.press_at("id:player-stage", at)?;
            ui.press_at("id:player-stage", at)?;
        }
        let seeks = seek_targets(&ui);
        assert_eq!(seeks.len(), 2);
        assert!(seeks[0] < seeks[1], "{width}: {seeks:?}");
        assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
        ui.clear_commands();
        ui.drag(
            "id:player-progress",
            point(px(12.), px(0.)),
            DragOptions::default(),
        )?;
        let seeks = seek_targets(&ui);
        assert_eq!(seeks.len(), 1);
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id, "phase":"ready","firstFrame":true,"playing":false,
                "foreground":true,"positionMs":seeks[0],"durationMs":duration,
            }),
        )?;
        ui.press("id:player-time")?;
        ui.wait_for("id:player-options")?;
        ui.back()?;
    }
    let bar = |ui: &Headless| -> Result<_, String> {
        let panel = ui.screen().layout("id:player-bottom-bar")?.ok_or("panel")?;
        Ok(panel.bounds)
    };
    let before = bar(&ui)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"error", "errorCategory":"audio_output",
            "foreground":true, "positionMs":5000
        }),
    )?;
    ui.wait_for("id:player-status-action")?;
    assert!(ui.screen().id("id:player-progress").is_err());
    assert_eq!(bar(&ui)?, before);
    press_retry(&mut ui)?;
    ui.wait_for("id:player-progress")?;
    Ok(())
}
