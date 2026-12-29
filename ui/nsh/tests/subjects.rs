//! Observe the native overlay contract through the real NSH player menu.
//! Only status events are supplied here, without a decoder or an account.
mod common;

use common::*;
use nsh_testing::{DialogAnswer, Headless, Screen};
use serde_json::json;
use std::time::Duration;

fn window(screen: &Screen) -> Option<u64> {
    let video = screen.native_component("id:native-player").ok()??;
    video.props.get("subjects")?.as_u64()
}

fn position(ui: &mut Headless, id: i64, ms: u64) -> Result<(), &'static str> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id":id,"phase":"ready","foreground":true,"playing":false,
            "firstFrame":true,"durationMs":212240,"positionMs":ms}),
    )
    .map_err(|_| "player status")
}

fn wait_window(ui: &mut Headless, after: u64) -> Result<u64, &'static str> {
    ui.wait_until("mask window", Duration::from_secs(16), |s| {
        window(s).is_some_and(|key| key > after)
    })
    .map_err(|_| "mask window")?;
    window(ui.screen()).ok_or("window key")
}

#[test]
#[ignore = "needs a public video with a subject track"]
fn change_seek_cancel_and_leave() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1GJ411x7h7?t=12");
    ui.wait_until("preview", Duration::from_secs(6), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    position(&mut ui, id, 12_000)?;
    ui.long_press("id:player-danmaku")
        .map_err(|_| "open controls")?;
    expect(&mut ui, "id:player-options")?;
    assert_eq!(window(ui.screen()), Some(0));
    for step in ["down", "down", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    let first = wait_window(&mut ui, 0)?;
    position(&mut ui, id, 13_000)?;
    assert_eq!(window(ui.screen()), Some(first));
    position(&mut ui, id, 41_000)?;
    position(&mut ui, id, 51_000)?;
    position(&mut ui, id, 81_000)?;
    let later = wait_window(&mut ui, first)?;
    position(&mut ui, id, 45_000)?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:避开画面主体")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:player-choice-4")
            .map_err(|_| "subject switch")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    assert_eq!(window(ui.screen()), Some(0));
    key(&mut ui, "ok")?;
    wait_window(&mut ui, later)?;
    position(&mut ui, id, 148_000)?;
    for _ in 0..3 {
        key(&mut ui, "back")?;
    }
    expect(&mut ui, "id:video-card-0")?;
    assert!(window(ui.screen()).is_none());
    Ok(())
}
