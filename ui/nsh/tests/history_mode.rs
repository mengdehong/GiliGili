//! Real guest pages and local writer. Only the native playhead is injected.
//! Never dump a title, URI, media properties or the private profile.
mod common;
use common::*;
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;

fn checkpoint(
    ui: &mut Headless,
    id: i64,
    hidden: bool,
    position: u64,
) -> Result<u64, &'static str> {
    let native = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "native")?
        .ok_or("no source")?;
    let source = native.props.get("source").ok_or("no source")?;
    let start = source
        .get("positionMs")
        .and_then(|p| p.as_u64())
        .ok_or("start position")?;
    let title = source
        .get("title")
        .and_then(|s| s.as_str())
        .ok_or("system title")?;
    assert_eq!(title == "GiliGili", hidden);
    assert_eq!(
        ui.screen()
            .texts()
            .iter()
            .any(|t| t.starts_with("不记进度 · ")),
        hidden
    );
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"ready", "firstFrame":true, "playing":false,
            "foreground":true, "durationMs":180000, "positionMs":position
        }),
    )
    .map_err(|_| "native status")?;
    key(ui, "back")?;
    expect(ui, "id:video-card-0")?;
    Ok(start)
}

fn mode(ui: &mut Headless, forward: bool) -> Result<(), &'static str> {
    ui.press("id:rail-settings").map_err(|_| "settings")?;
    open_setting(ui, "id:settings-remember")?;
    expect(ui, "id:settings-picker")?;
    key(ui, if forward { "down" } else { "up" })?;
    key(ui, "ok")?;
    ui.wait_until("settings committed", Duration::from_secs(3), |s| {
        s.id("id:settings-picker").is_err() && s.id("text:已保存").is_ok()
    })
    .map_err(|_| "save")?;
    key(ui, "back")
}

#[test]
#[ignore = "reads the public guest catalog and online media, uses a private progress store"]
fn playing_without_history_keeps_earlier_resume_point_and_hides_system_title()
-> Result<(), &'static str> {
    let (_private, mut ui) = guest_platform(false, false, true)?;
    expect(&mut ui, "id:video-card-0")?;
    let play = |ui: &mut Headless| ui.press("id:video-card-0").map_err(|_| "normal playback");
    play(&mut ui)?;
    let normal = wait_media(&mut ui, 0)?;
    assert_eq!(checkpoint(&mut ui, normal, false, 8_205)?, 0);
    ui.press("id:card-more-0").map_err(|_| "actions")?;
    expect(&mut ui, "text:不记进度播放")?;
    ui.press("text:不记进度播放").map_err(|_| "launch")?;
    let once = wait_media(&mut ui, normal)?;
    assert_eq!(checkpoint(&mut ui, once, true, 17_621)?, 0);
    mode(&mut ui, true)?;
    expect(&mut ui, "text:本次不记")?;
    play(&mut ui)?;
    let paused = wait_media(&mut ui, once)?;
    assert_eq!(checkpoint(&mut ui, paused, true, 11_222)?, 0);
    mode(&mut ui, false)?;
    play(&mut ui)?;
    let restored = wait_media(&mut ui, paused)?;
    assert_eq!(checkpoint(&mut ui, restored, false, 8_205)?, 8_205);
    Ok(())
}
