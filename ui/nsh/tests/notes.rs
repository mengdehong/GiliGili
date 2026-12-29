//! Live visitor data. The platform playhead is injected. Never print article
//! text, author names, response bodies or the native source.
mod common;
use common::*;
use nsh_testing::DialogAnswer;
use serde_json::json;
use std::time::Duration;

#[test]
#[ignore = "guest upload, public notes, second page and article"]
fn second_page_returns_to_the_note_and_a_paused_player() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, false, false)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1et411b73Z?p=2&t=46");
    ui.wait_until("confirmation", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let first = wait_media(&mut ui, 0)?;
    ui.native_event("id:native-player","status",json!({"id":first,"positionMs":59231,"durationMs":565799,"firstFrame":true,"phase":"ready","playing":true,"foreground":true})).map_err(|_|"status")?;
    let initial_title = ui
        .screen()
        .native_component("id:native-player")
        .ok()
        .flatten()
        .ok_or("initial player")?
        .props["source"]["title"]
        .clone();
    assert!(
        initial_title
            .as_str()
            .is_some_and(|title| title.contains("HelloWorld"))
    );
    ui.press("label:笔记").map_err(|_| "tab")?;
    expect(&mut ui, "id:video-note-0")?;
    for k in ["down", "pageDown", "pageDown"] {
        key(&mut ui, k)?;
    }
    expect(&mut ui, "id:notes-page-2")?;
    assert!(
        ui.screen()
            .accessibility_state("id:notes-page-2")
            .is_ok_and(|s| s.selected)
    );
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:notes-list-2")?;
    let note = "id:video-note-0";
    expect(&mut ui, note)?;
    let title = ui
        .screen()
        .accessibility(Some(note))
        .ok()
        .flatten()
        .and_then(|a| a.label)
        .ok_or("title")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:article-body")?;
    assert!(media_id(ui.screen()).is_none());
    key(&mut ui, "back")?;
    let second = wait_media(&mut ui, first)?;
    assert!(second > first);
    expect(&mut ui, "id:notes-list-2")?;
    let row = ui
        .screen()
        .accessibility(Some(note))
        .ok()
        .flatten()
        .ok_or("bookmark")?;
    assert!(row.label.as_ref() == Some(&title));
    assert!(
        ui.screen()
            .accessibility_state(note)
            .is_ok_and(|s| s.selected)
    );
    let player = ui
        .screen()
        .native_component("id:native-player")
        .ok()
        .flatten()
        .ok_or("player")?;
    let source = &player.props["source"];
    assert_eq!(source["positionMs"].as_u64(), Some(59231));
    assert_eq!(source["title"], initial_title);
    assert_eq!(source["playing"].as_bool(), Some(false));
    ui.press("id:detail-parts").map_err(|_| "parts")?;
    expect(&mut ui, "id:find-episode")?;
    assert_eq!(media_id(ui.screen()), Some(second));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")
}
