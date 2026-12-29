//! Requires a guest manifest with a single unmarked short mp4 segment.
//! Use a fresh process so no previous history or settings can affect it.
mod common;
use common::*;
use nsh_core::Command;
use nsh_testing::DialogAnswer;
use serde_json::json;
use std::time::Duration;

#[test]
#[ignore = "public guest manifest and private history database"]
fn a_short_source_keeps_completion_and_resume_out_of_history() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(false, false, true)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1SMCtzXE3J?t=900");
    ui.wait_until("offer", Duration::from_secs(4), |s| !s.dialogs().is_empty())
        .map_err(|_| "no link offer")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "open")?;
    let id = wait_media(&mut ui, 0)?;
    expect(&mut ui, "id:partial-source")?;
    let native = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "native player")?
        .ok_or("missing player")?;
    let media = native.props.get("source").ok_or("missing source")?;
    assert_eq!(media["positionMs"].as_u64(), Some(0));
    assert_eq!(media["preview"].as_bool(), Some(false));
    assert_eq!(media["limitMs"].as_u64(), Some(0));
    let end = media["expectedMs"]
        .as_u64()
        .ok_or("missing expected duration")?;
    assert!(end > 0 && end < 900000);
    ui.send_host_event("giligili.shortcut", json!("shift-l"))
        .map_err(|_| "repeat")?;
    expect(&mut ui, "text:当前片段播完即停")?;
    ui.clear_commands();
    for (phase, position) in [("ready", 31000), ("ended", end)] {
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id, "phase":phase, "firstFrame":true, "playing":phase=="ready",
                "foreground":true, "durationMs":end, "positionMs":position
            }),
        )
        .map_err(|_| "status")?;
        if phase == "ready" {
            ui.wait_for_gone("id:partial-source", Duration::from_secs(8))
                .map_err(|_| "source badge stayed visible")?;
            ui.press("id:player-stage").map_err(|_| "show controls")?;
            expect(&mut ui, "id:partial-source")?;
        }
    }
    expect(&mut ui, "id:partial-ending")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    assert!(!ui.screen().commands().iter().any(|(_, c)| matches!(c,
        Command::Native {name,..} if name.as_ref()=="play")));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:rail-account").map_err(|_| "media")?;
    ui.press("id:mine-history").map_err(|_| "history")?;
    expect(&mut ui, "id:history-heading")?;
    expect(&mut ui, "id:grid-empty")?;
    Ok(())
}
