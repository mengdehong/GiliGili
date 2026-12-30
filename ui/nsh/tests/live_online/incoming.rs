use std::time::Duration;

use crate::common::*;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;

fn receive(ui: &mut Headless, value: &str) -> Result<(), &'static str> {
    let count = ui.screen().dialogs().len();
    ui.send_url_scheme(value);
    ui.wait_until("dialog", Duration::from_secs(6), move |s| {
        s.dialogs().len() > count
    })
    .map_err(|_| "missing preview")
}

fn open(ui: &mut Headless) -> Result<(), &'static str> {
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept share")
}

fn media_state(ui: &Headless) -> Option<(u64, bool)> {
    let v = ui.screen().native_component("id:native-player").ok()??;
    let source = v.props.get("source")?;
    Some((
        source.get("positionMs")?.as_u64()?,
        source.get("playing")?.as_bool()?,
    ))
}

#[test]
#[ignore = "requires a public video and guest catalog"]
fn newer_offer_supersedes_old_and_return_restores_paused_parent() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    ui.answer_dialogs_myself();
    receive(&mut ui, "https://b23.tv/abc?tracking=discard")?;
    let old = ui.pending_dialog().ok_or("preview")?.id;
    receive(
        &mut ui,
        "https://www.bilibili.com/video/BV1B7411m7LV?t=12&tag=discard",
    )?;
    assert!(ui.screen().dialog_closed(old));
    assert!(media_id(ui.screen()).is_none());
    let summary = ui
        .pending_dialog()
        .and_then(|d| d.message.as_deref())
        .ok_or("new preview")?;
    assert!(summary.contains("12 秒") && !summary.contains("discard"));
    open(&mut ui)?;
    let first = wait_media(&mut ui, 0)?;
    assert_eq!(media_state(&ui), Some((12000, true)));
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id": first, "phase":"ready", "foreground":true,"playing":false, "firstFrame":true,
            "positionMs":28750, "durationMs":590000}),
    )
    .map_err(|_| "parent location")?;
    receive(&mut ui, "https://www.bilibili.com/video/BV1B7411m7LV?t=75")?;
    ui.answer_dialog(DialogAnswer::Dismiss)
        .map_err(|_| "decline")?;
    assert_eq!(media_id(ui.screen()), Some(first));
    receive(&mut ui, "https://www.bilibili.com/video/BV1B7411m7LV?t=75")?;
    open(&mut ui)?;
    let next = wait_media(&mut ui, first)?;
    assert_eq!(media_state(&ui), Some((75000, true)));
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    wait_media(&mut ui, next)?;
    assert_eq!(media_state(&ui), Some((28750, false)));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    assert!(ui.screen().id("id:clear-searches").is_err());
    Ok(())
}
