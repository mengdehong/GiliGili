//! Real guest UI and playback sources. Only player time and host chords are
//! injected. Platform key dispatch is verified separately on Android.
mod common;

use common::*;
use nsh_core::Command;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::{Value, json};
use std::time::Duration;

fn chord(ui: &mut Headless, key: &str) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!(key))
        .map_err(|_| "shortcut")
}

fn commands(ui: &Headless, key: &str) -> Vec<Value> {
    ui.screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Native { name, args } if name.as_ref() == key => Some(args.clone()),
            _ => None,
        })
        .collect()
}

fn check_statistics(ui: &mut Headless, id: i64) -> Result<(), &'static str> {
    ui.clear_commands();
    chord(ui, "shift-i")?;
    expect(ui, "id:media-statistics")?;
    ui.wait_until("statistics request", Duration::from_secs(2), |s| {
        s.commands().iter().any(
            |(_, cmd)| matches!(cmd, Command::Native { name, .. } if name.as_ref() == "statistics"),
        )
    })
    .map_err(|_| "start")?;
    let token = commands(ui, "statistics")
        .first()
        .and_then(Value::as_u64)
        .ok_or("snapshot request")?;
    let report = |ui: &mut Headless, session, request, n| {
        ui.native_event(
            "id:native-player",
            "statistics",
            json!({
                "id":session, "request":request, "width":1920, "height":1080,
                "sourceFps":25., "videoCodec":"hevc", "renderedFrames":n,
                "droppedFrames":0, "firstFrameMs":432, "bufferMs":12400
            }),
        )
        .map_err(|_| "snapshot")
    };
    report(ui, id + 1, token, 3)?;
    report(ui, id, token + 1, 4)?;
    assert!(ui.screen().id("text:正在读取播放器信息…").is_ok());
    report(ui, id, token, 5)?;
    expect(ui, "text:输出 5 · 丢弃 0")?;
    report(ui, id, token, 8)?;
    expect(ui, "text:输出 8 · 丢弃 0")?;
    chord(ui, "9")?;
    chord(ui, "m")?;
    assert!(commands(ui, "seek").is_empty() && commands(ui, "mute").is_empty());
    chord(ui, "shift-i")?;
    ui.clear_commands();
    ui.wait(Duration::from_millis(1150)).map_err(|_| "wait")?;
    assert!(ui.screen().id("id:media-statistics").is_err());
    assert!(commands(ui, "statistics").is_empty());
    ui.press("id:player-more").map_err(|_| "more")?;
    ui.press("id:more-stats").map_err(|_| "stats button")?;
    expect(ui, "id:media-statistics")?;
    report(ui, id, token, 9)?;
    assert!(ui.screen().id("text:正在读取播放器信息…").is_ok());
    expect(ui, "text:播放器未响应，可关闭后重试")?;
    assert_eq!(commands(ui, "statistics").len(), 3);
    key(ui, "back")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());
    Ok(())
}

#[test]
#[ignore = "uses a guest video and checks NSH shortcut dispatch"]
fn browser_player_and_modal_focus_use_shared_shortcuts() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, true, true)?;
    expect(&mut ui, "id:video-card-0")?;
    chord(&mut ui, "shift-/")?;
    expect(&mut ui, "id:keys-help")?;
    chord(&mut ui, "secondary-f")?;
    assert!(ui.screen().id("id:search-input").is_err());
    chord(&mut ui, "shift-/")?;
    chord(&mut ui, "secondary-f")?;
    expect(&mut ui, "id:search-input")?;
    key(&mut ui, "back")?;
    chord(&mut ui, "secondary-,")?;
    expect(&mut ui, "id:settings")?;
    key(&mut ui, "back")?;
    chord(&mut ui, "secondary-2")?;
    expect(&mut ui, "id:large-social-body")?;
    chord(&mut ui, "secondary-1")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1vYsL6AEu2?t=40");
    ui.wait_until("preview", Duration::from_secs(4), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    ui.clear_commands();
    chord(&mut ui, "9")?;
    assert!(commands(&ui, "seek").is_empty());
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id":id,"phase":"ready","foreground":true,
        "positionMs":40000,"durationMs":1228562,"firstFrame":true,"playing":false}),
    )
    .map_err(|_| "frame")?;
    for key in ["5", ".", ".", ",", "z", "m", "f"] {
        chord(&mut ui, key)?;
    }
    expect(&mut ui, "id:player-exit-fullscreen")?;
    assert_eq!(commands(&ui, "seek"), vec![json!(614281)]);
    assert_eq!(
        commands(&ui, "rate"),
        vec![json!(1.25), json!(1.5), json!(1.25), json!(1.)]
    );
    assert_eq!(commands(&ui, "mute"), vec![json!(true)]);
    assert!(ui.screen().id("id:rotate-screen").is_err());
    ui.send_host_event("giligili.canRotate", json!(true))
        .map_err(|_| "single window")?;
    expect(&mut ui, "id:rotate-screen")?;
    ui.press("id:rotate-screen")
        .map_err(|_| "rotation request")?;
    expect(&mut ui, "text:当前窗口无法旋转")?;
    chord(&mut ui, "l")?;
    expect(&mut ui, "id:locked-stage")?;
    assert!(ui.screen().id("id:rotate-screen").is_err());
    key(&mut ui, "back")?;
    expect(&mut ui, "id:rotate-screen")?;
    ui.send_host_event("giligili.canRotate", json!(false))
        .map_err(|_| "multi window")?;
    ui.wait_until("split", Duration::from_secs(3), |s| {
        s.id("id:rotate-screen").is_err()
    })
    .map_err(|_| "rotation control still present")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    check_statistics(&mut ui, id)?;
    ui.clear_commands();
    chord(&mut ui, "shift-q")?;
    expect(&mut ui, "id:player-options")?;
    for key in ["0", ".", "f", "m", "u", "secondary-f"] {
        chord(&mut ui, key)?;
    }
    for name in ["rate", "seek", "mute"] {
        assert!(commands(&ui, name).is_empty());
    }
    assert!(ui.screen().id("id:player-options").is_ok());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());
    chord(&mut ui, "o")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    assert_eq!(media_id(ui.screen()), Some(id));
    expect(&mut ui, "id:detail-inline-description")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail-inline-description").is_err());
    assert_eq!(media_id(ui.screen()), Some(id));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail").is_err());
    Ok(())
}
