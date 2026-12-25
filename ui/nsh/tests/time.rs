//! Real part metadata and stream, with a synthetic native playhead.
//! Clipboard assertions inspect only nsh-testing's own in-memory clipboard.
mod common;
use common::*;
use nsh_core::Command;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn ready(ui: &mut Headless, id: i64, position: u64) -> Result<(), &'static str> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"ready","firstFrame":true,"playing":false,
            "foreground":true,"positionMs":position,"durationMs":1183136,
        }),
    )
    .map_err(|_| "status")
}

fn copy(ui: &mut Headless) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!("shift-c"))
        .map_err(|_| "copy")
}

fn seeks(ui: &Headless) -> Vec<u64> {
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
#[ignore = "uses a public multi-part upload"]
fn validated_seek_and_canonical_confirmed_time_on_remote_and_keyboard() -> Result<(), &'static str>
{
    let (_dir, mut ui) = guest_with_pip(true)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1vYsL6AEu2?p=2&t=46.375&from=test");
    ui.wait_until("confirmation", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    ui.set_clipboard(Some("unmodified".into()));
    copy(&mut ui)?;
    assert_eq!(ui.screen().clipboard(), Some("unmodified"));
    ready(&mut ui, id, 52451)?;
    for k in ["down", "right", "up", "down", "ok"] {
        key(&mut ui, k)?;
    }
    expect(&mut ui, "id:share-qr")?;
    ready(&mut ui, id, 58400)?;
    key(&mut ui, "ok")?;
    let snapshot = "https://www.bilibili.com/video/BV1vYsL6AEu2?p=2&t=52.451";
    assert_eq!(ui.screen().clipboard(), Some(snapshot));
    key(&mut ui, "back")?;
    expect(&mut ui, "text:时间与分享")?;
    key(&mut ui, "up")?;
    key(&mut ui, "ok")?;
    let input = "id:seek-time";
    expect(&mut ui, input)?;
    ui.clear_commands();
    ui.type_text(input, "21:00").map_err(|_| "long")?;
    ui.submit(input).map_err(|_| "long submit")?;
    expect(&mut ui, "text:时间超过了播放时长。")?;
    assert!(seeks(&ui).is_empty());
    ui.clear(input).map_err(|_| "clear")?;
    ui.type_text(input, "1：.02375").map_err(|_| "ambiguous")?;
    ui.submit(input).map_err(|_| "ambiguous submit")?;
    expect(&mut ui, input)?;
    assert!(seeks(&ui).is_empty());
    ui.clear(input).map_err(|_| "clear")?;
    ui.type_text(input, "1： 02.375").map_err(|_| "valid")?;
    ui.submit(input).map_err(|_| "valid submit")?;
    assert_eq!(seeks(&ui), vec![62375]);
    copy(&mut ui)?;
    assert_eq!(ui.screen().clipboard(), Some(snapshot));
    ready(&mut ui, id, 62375)?;
    copy(&mut ui)?;
    assert_eq!(
        ui.screen().clipboard(),
        Some("https://www.bilibili.com/video/BV1vYsL6AEu2?p=2&t=62.375")
    );
    ui.press("id:player-time").map_err(|_| "time menu")?;
    ui.press("text:分享视频链接").map_err(|_| "share")?;
    expect(&mut ui, "id:share-qr")?;
    ui.press("id:share-copy").map_err(|_| "copy button")?;
    assert_eq!(
        ui.screen().clipboard(),
        Some("https://www.bilibili.com/video/BV1vYsL6AEu2?p=2")
    );
    ui.send_host_event("giligili.pipMode", json!(true))
        .map_err(|_| "pip")?;
    assert!(ui.screen().id("id:video-share").is_err());
    ui.send_host_event("giligili.pipMode", json!(false))
        .map_err(|_| "pip return")?;
    assert!(ui.screen().id("id:player-options").is_err());
    Ok(())
}
