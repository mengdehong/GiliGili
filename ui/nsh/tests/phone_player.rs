mod common;
use common::*;
use nsh_core::{
    Command,
    prelude::{Size, point, px},
};
use nsh_testing::DragOptions;
use serde_json::json;

#[test]
#[ignore = "uses public video metadata"]
fn portrait_timeline_spans_above_one_row_of_touch_targets() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, true, false, false, Some(320))?;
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
                "id":id, "phase":"ready","firstFrame":true,"playing":false,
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
            "id:player-play",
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
        ui.clear_commands();
        ui.drag(
            "id:player-progress",
            point(px(12.), px(0.)),
            DragOptions::default(),
        )?;
        let seeks = ui.screen().commands().iter()
            .filter(|(_, command)| matches!(command, Command::Native { name, .. } if name.as_ref() == "seek"))
            .count();
        assert_eq!(seeks, 1);
        ui.press("id:player-time")?;
        ui.wait_for("id:player-options")?;
        key(&mut ui, "back")?;
    }
    Ok(())
}
