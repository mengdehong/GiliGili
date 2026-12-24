//! Real NSH tree and guest catalog. Media time is provided by the test.
//! Do not dump native source props, signed addresses or the transcript.
mod common;

use common::*;
use nsh_testing::{DialogAnswer, Headless, Screen};
use serde_json::{Value, json};
use std::time::Duration;

fn selecting(screen: &Screen, enabled: bool) -> bool {
    screen
        .native_component("id:native-player")
        .ok()
        .flatten()
        .is_some_and(|v| v.props.get("subtitles") == Some(&Value::Bool(enabled)))
}

fn with_cues(screen: &Screen) -> bool {
    screen
        .native_component("id:native-player")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<Value>(v.props.get("overlay")?.as_str()?).ok())
        .is_some_and(|timeline| {
            timeline["subtitles"]
                .as_array()
                .is_some_and(|s| !s.is_empty())
        })
}

fn press(ui: &mut Headless, id: &'static str) -> Result<(), &'static str> {
    expect(ui, id)?;
    ui.press(id).map_err(|_| id)
}

#[test]
#[ignore = "uses a public tutorial with one automatic Chinese subtitle track"]
fn mute_policy_transcript_search_and_return() -> Result<(), &'static str> {
    let (_private, mut ui) = guest()?;
    expect(&mut ui, "id:video-card-0")?;
    press(&mut ui, "id:rail-settings")?;
    open_setting(&mut ui, "id:settings-subtitles")?;
    expect(&mut ui, "text:默认字幕")?;
    for step in ["down", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:已保存")?;
    key(&mut ui, "back")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1vYsL6AEu2");
    ui.wait_until("preview", Duration::from_secs(4), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "missing preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept")?;
    let id = wait_media(&mut ui, 0)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id":id,"phase":"ready","foreground":true,"playing":false,"firstFrame":true,
            "positionMs":40000,"durationMs":1228562}),
    )
    .map_err(|_| "first frame")?;
    assert!(selecting(ui.screen(), false));
    press(&mut ui, "id:player-more")?;
    press(&mut ui, "id:more-sound")?;
    press(&mut ui, "id:player-choice-0")?;
    ui.wait_until("automatic captions", Duration::from_secs(16), |s| {
        selecting(s, true) && with_cues(s)
    })
    .map_err(|_| "AI track absent or not selected when muted")?;
    press(&mut ui, "id:player-more")?;
    press(&mut ui, "id:more-sound")?;
    press(&mut ui, "id:player-choice-0")?;
    assert!(selecting(ui.screen(), false));
    press(&mut ui, "id:player-more")?;
    press(&mut ui, "id:more-captions")?;
    expect(&mut ui, "text:字幕文本与搜索")?;
    for step in ["down", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "id:transcript")?;
    assert!(selecting(ui.screen(), true));
    let filter = "id:caption-filter";
    ui.type_text(filter, "G2").map_err(|_| "filter")?;
    ui.submit(filter).map_err(|_| "submit")?;
    ui.wait_until("matching rows", Duration::from_secs(4), |s| {
        s.texts().iter().any(|v| v.starts_with("匹配 ")) && s.id("id:caption-line-0").is_ok()
    })
    .map_err(|_| "expected filtered cue")?;
    key(&mut ui, "pageDown")?;
    key(&mut ui, "ok")?;
    press(&mut ui, "id:caption-follow")?;
    ui.type_text(filter, "NoMatchingCue007")
        .map_err(|_| "empty filter")?;
    ui.submit(filter).map_err(|_| "empty submit")?;
    expect(&mut ui, "text:没有匹配的字幕")?;
    key(&mut ui, "ok")?;
    ui.wait_until("unfiltered", Duration::from_secs(3), |s| {
        s.texts().iter().any(|v| v.ends_with("跟随播放"))
    })
    .map_err(|_| "follow")?;
    key(&mut ui, "back")?;
    assert_eq!(stage_size(&ui)?.width.0, 960.);
    assert!(ui.screen().id("id:transcript").is_err());
    assert_eq!(media_id(ui.screen()), Some(id));
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    assert!(ui.screen().id("id:clear-searches").is_err());
    Ok(())
}
