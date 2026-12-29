//! Real guest room catalogue with injected native frame status. Device
//! tests and manual checks cover the host's decoder and connection.
mod common;
use common::*;
use nsh_core::{Command, geometry::point, prelude::px};
use nsh_testing::{Headless, Screen};
use serde_json::json;
use std::time::Duration;

fn room_id(s: &Screen) -> Option<i64> {
    let player = s.native_component("id:live-player").ok()??;
    player.props.get("source")?.get("id")?.as_i64()
}

fn volume(ui: &Headless) -> Result<f64, &'static str> {
    ui.screen()
        .native_component("id:live-player")
        .ok()
        .flatten()
        .and_then(|view| view.props.get("volume")?.as_f64())
        .ok_or("volume")
}

#[test]
#[ignore = "opens a public live room as a guest"]
fn room_controls_keep_the_stream_and_ignore_horizontal_seek() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:rail-live")?;
    ui.press("id:rail-live").map_err(|_| "live")?;
    expect(&mut ui, "id:channel-option-1")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:video-card-0").map_err(|_| "room")?;
    expect(&mut ui, "id:live-room")?;
    ui.wait_until("live", Duration::from_secs(20), |s| room_id(s).is_some())
        .map_err(|_| "room source")?;
    let id = room_id(ui.screen()).ok_or("source")?;
    ui.native_event(
        "id:live-player",
        "status",
        json!({"id":id,"phase":"loading","requested":true,"foreground":true,"retries":1}),
    )
    .map_err(|_| "retry")?;
    expect(&mut ui, "text:正在连接备用线路 · 第 1 次")?;
    ui.native_event(
        "id:live-player",
        "status",
        json!({
            "id":id,"foreground":true,"phase":"ready","firstFrame":true,"playing":true,
            "requested":true, "width":1280, "height":720
        }),
    )
    .map_err(|_| "frame")?;
    ui.press("id:live-more").map_err(|_| "more")?;
    ui.press("id:live-more-sound").map_err(|_| "sound")?;
    expect(&mut ui, "id:live-options")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:live-more-sound")?;
    let chat = |ui: &Headless| {
        ui.screen()
            .accessibility_state("id:live-more-chat")
            .ok()
            .and_then(|state| state.checked)
            .ok_or("chat switch")
    };
    let before = chat(&ui)?;
    ui.press("id:live-more-chat")
        .map_err(|_| "toggle messages")?;
    ui.press("id:live-more").map_err(|_| "more")?;
    assert_ne!(chat(&ui)?, before);
    ui.press("id:live-more-lock").map_err(|_| "live lock")?;
    expect(&mut ui, "id:locked-stage")?;
    assert!(ui.screen().id("id:live-mute").is_err());
    ui.clear_commands();
    key(&mut ui, "down")?;
    key(&mut ui, "menu")?;
    ui.send_host_event("giligili.shortcut", json!("secondary-r"))
        .map_err(|_| "refresh")?;
    ui.wheel("id:locked-stage", point(px(0.), px(45.)))
        .map_err(|_| "wheel")?;
    assert_eq!(volume(&ui)?, 1.);
    assert_eq!(room_id(ui.screen()), Some(id));
    assert!(ui.screen().id("id:live-quality").is_err());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("text:正在连接备用线路 · 第 1 次").is_err());
    expect(&mut ui, "id:live-mute")?;
    ui.press("id:live-mute").map_err(|_| "mute")?;
    ui.clear_commands();
    let stage = "id:live-stage";
    ui.wheel(stage, point(px(45.), px(0.)))
        .map_err(|_| "horizontal")?;
    assert_eq!(volume(&ui)?, 1.);
    ui.wheel(stage, point(px(0.), px(45.)))
        .map_err(|_| "down")?;
    let lowered = volume(&ui)?;
    assert!(lowered > 0. && lowered < 1.);
    expect(&mut ui, "id:live-unmute")?;
    assert!(!ui.screen().commands().iter().any(|(_, cmd)| matches!(cmd,Command::Native { name,.. } if matches!(name.as_ref(),"seek"|"mute"|"toggle"))));
    key(&mut ui, "menu")?;
    expect(&mut ui, "text:播放器音量 · 已静音")?;
    expect(&mut ui, "id:live-volume")?;
    for _ in 0..20 {
        key(&mut ui, "left")?;
    }
    key(&mut ui, "ok")?;
    assert_eq!(volume(&ui)?, 0.);
    key(&mut ui, "ok")?;
    assert_eq!(volume(&ui)?, 0.25);
    expect(&mut ui, "id:live-mute")?;
    ui.press("id:live-more").map_err(|_| "more")?;
    ui.press("id:live-more-stats").map_err(|_| "stats")?;
    expect(&mut ui, "id:media-statistics")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:media-statistics").is_err());
    assert_eq!(room_id(ui.screen()), Some(id));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:channel-option-1")?;
    Ok(())
}

#[test]
fn tv_live_toolbar_dpad_and_back_restoration() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(true, false, true, true, Some(540))?;
    expect(&mut ui, "id:rail-live")?;
    ui.press("id:rail-live")?;
    expect(&mut ui, "id:channel-option-0")?;
    expect(&mut ui, "id:channel-option-1")?;
    assert!(ui.screen().id("id:channel-option-2").is_err());
    assert!(ui.shows("推荐") && ui.shows("全部分区"));
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    assert!(ui.screen().id("id:live-heading").is_err());
    assert!(ui.screen().id("id:live-open").is_err());
    assert!(ui.screen().id("id:areas-open").is_err());
    expect(&mut ui, "id:search-open")?;
    expect(&mut ui, "id:refresh")?;
    expect(&mut ui, "id:recording-mode")?;

    ui.press("id:rail-live")?;
    assert!(ui.screen().id("id:choices").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );

    key(&mut ui, "up")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    key(&mut ui, "right")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:live-area-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );

    ui.press("id:rail-home")?;
    expect(&mut ui, "id:home-tab-0")?;
    ui.press("id:rail-live")?;
    expect(&mut ui, "id:live-area-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );

    key(&mut ui, "up")?;
    key(&mut ui, "up")?;
    key(&mut ui, "left")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    key(&mut ui, "left")?;
    key(&mut ui, "left")?;
    assert!(ui.shows("首页") && ui.shows("直播"));
    key(&mut ui, "right")?;
    assert!(!ui.shows("首页"));
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-back")?
            .selected
    );

    key(&mut ui, "back")?;
    expect(&mut ui, "id:home-tab-0")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:channel-option-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );
    key(&mut ui, "back")?;
    expect(&mut ui, "id:channel-option-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    Ok(())
}
