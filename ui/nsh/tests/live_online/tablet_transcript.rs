use crate::common::*;
use nsh_core::{Command, prelude::*};
use serde_json::json;

#[test]
#[ignore = "opens a subtitled upload in a guest tablet session"]
fn tablet_transcript_keeps_fullscreen_and_caption_policy() -> Result<(), String> {
    let (_private, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-home")?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    ui.native_event("id:native-player","status",json!({"id":id,"phase":"ready","foreground":true,"firstFrame":true,"playing":false,"durationMs":565000,"positionMs":12500}))?;
    assert!(ui.screen().id("id:detail-transcript").is_err());
    expect(&mut ui, "id:player-captions")?;
    let initially_enabled = ui
        .screen()
        .native_component("id:native-player")?
        .unwrap()
        .props["subtitles"]
        .clone();
    ui.press("id:player-fullscreen")?;
    ui.press("id:player-captions")?;
    expect(&mut ui, "text:字幕文本与搜索")?;
    ui.press("text:字幕文本与搜索")?;
    expect(&mut ui, "id:fullscreen-reader")?;
    assert!(stage_size(&ui)?.width.0 < 1280.);
    ui.clear_commands();
    key(&mut ui, "tab")?;
    key(&mut ui, "ok")?;
    assert!(
        ui.screen()
            .clipboard()
            .is_some_and(|v| v.starts_with("https://www.bilibili.com/video/BV1et411b73Z?p=2&t="))
    );
    assert!(
        !ui.screen()
            .commands()
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Native { name, .. } if name.as_ref() == "seek"))
    );
    key(&mut ui, "shiftTab")?;
    ui.press("id:caption-copy-all")?;
    assert!(
        ui.screen()
            .clipboard()
            .is_some_and(|value| value.contains('\n'))
    );
    for (width, height) in [(800., 1280.), (1280., 800.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        expect(&mut ui, "id:transcript")?;
        assert_eq!(media_id(ui.screen()), Some(id));
    }
    key(&mut ui, "back")?;
    assert_eq!(stage_size(&ui)?.width.0, 1280.);
    assert_eq!(
        ui.screen()
            .native_component("id:native-player")?
            .unwrap()
            .props["subtitles"],
        initially_enabled
    );
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail-transcript").is_err());
    expect(&mut ui, "id:player-captions")?;
    Ok(())
}
