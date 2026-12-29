//! Real catalog, guest store and navigation. Only player events are injected.
mod common;
use common::*;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn checkpoint(ui: &mut Headless, id: i64, position: u64) -> Result<(), &'static str> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"ready", "foreground":true, "firstFrame":true,
            "playing":false, "positionMs":position, "durationMs":565799,
        }),
    )
    .map_err(|_| "inject playback status")?;
    key(ui, "back")
}

fn shows_progress(screen: &nsh_testing::Screen, stamp: &str) -> bool {
    screen.texts().iter().any(|label| {
        label
            .split_once('/')
            .is_some_and(|(elapsed, total)| elapsed == stamp && !total.is_empty())
            || label.strip_prefix("看到 ") == Some(stamp)
    })
}

fn progress(ui: &mut Headless, stamp: &str) -> Result<(), &'static str> {
    ui.wait_until("history checkpoint", Duration::from_secs(3), |s| {
        shows_progress(s, stamp)
    })
    .map_err(|_| "history time not updated")
}

#[test]
#[ignore = "public guest upload, isolated local history"]
fn returning_to_history_keeps_the_row_and_updates_its_resume_and_removal_key()
-> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(false, false, false)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    let mut previous = 0;
    for (link, position) in [
        ("https://www.bilibili.com/video/BV1et411b73Z?p=2&t=7", 7906),
        (
            "https://www.bilibili.com/video/BV1et411b73Z?p=314&t=12",
            12345,
        ),
    ] {
        let count = ui.screen().dialogs().len();
        ui.send_url_scheme(link);
        ui.wait_until("offer", Duration::from_secs(5), |s| {
            s.dialogs().len() > count
        })
        .map_err(|_| "link")?;
        ui.answer_dialog(DialogAnswer::Press("打开".into()))
            .map_err(|_| "accept")?;
        previous = wait_media(&mut ui, previous)?;
        checkpoint(&mut ui, previous, position)?;
    }

    ui.press("id:rail-account").map_err(|_| "media")?;
    ui.press("id:mine-history").map_err(|_| "history")?;
    expect(&mut ui, "id:library-sections")?;
    expect(&mut ui, "id:video-card-1")?;
    progress(&mut ui, "00:07")?;
    progress(&mut ui, "00:12")?;
    ui.press("id:history-clear-all")
        .map_err(|_| "clear option")?;
    expect(&mut ui, "id:history-confirm")?;
    ui.press("id:history-cancel").map_err(|_| "cancel clear")?;
    ui.press("id:history-layout").map_err(|_| "history list")?;
    ui.wait_until(
        "history row retains time",
        Duration::from_secs(3),
        |screen| {
            screen.texts().iter().any(|s| s.contains("00:07/"))
                && screen.id("id:video-card-1").is_ok()
        },
    )
    .map_err(|_| "history list time")?;
    ui.press("id:history-layout").map_err(|_| "history grid")?;
    progress(&mut ui, "00:07")?;
    ui.press("id:video-card-1").map_err(|_| "second card")?;
    let id = wait_media(&mut ui, previous)?;
    checkpoint(&mut ui, id, 16377)?;
    progress(&mut ui, "00:16")?;
    progress(&mut ui, "00:12")?;
    key(&mut ui, "ok")?;
    let latest = wait_media(&mut ui, id)?;
    let player = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "native")?
        .ok_or("player")?;
    assert_eq!(player.props["source"]["positionMs"].as_u64(), Some(16377));
    checkpoint(&mut ui, latest, 23890)?;
    // Send menu immediately, even if the last database write has not finished.
    key(&mut ui, "menu")?;
    progress(&mut ui, "00:23")?;
    expect(&mut ui, "id:history-confirm")?;
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|label| label.starts_with("P2 · "))
    );
    ui.press("id:history-approve")
        .map_err(|_| "delete one in isolated store")?;
    ui.wait_until("only the other part remains", Duration::from_secs(4), |s| {
        s.id("id:history-confirm").is_err()
            && s.id("id:video-card-1").is_err()
            && shows_progress(s, "00:12")
    })
    .map_err(|_| "wrong or stale removal key")
}
