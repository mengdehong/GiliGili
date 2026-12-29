mod common;
use common::*;
use nsh_core::prelude::px;
use nsh_testing::Screen;
use std::time::Duration;
fn room_id(s: &Screen) -> Option<i64> {
    let player = s.native_component("id:live-player").ok()??;
    player.props.get("source")?.get("id")?.as_i64()
}

#[test]
#[ignore = "opens a public live room as a guest"]
fn tablet_preserves_stream_across_chat_and_fullscreen() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(nsh_core::prelude::Size {
        width: px(1280.),
        height: px(800.),
    })
    .map_err(|_| "viewport")?;
    expect(&mut ui, "id:rail-live")?;
    ui.press("id:rail-live").map_err(|_| "live")?;
    expect(&mut ui, "id:live-open")?;
    ui.press("id:channel-option-1").map_err(|_| "hot")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:video-card-0").map_err(|_| "room")?;
    expect(&mut ui, "id:live-room")?;
    ui.wait_until("live", Duration::from_secs(20), |s| room_id(s).is_some())
        .map_err(|_| "room source")?;
    let id = room_id(ui.screen()).ok_or("source")?;
    expect(&mut ui, "id:live-input")?;
    ui.press("id:live-quality").map_err(|_| "quality")?;
    expect(&mut ui, "id:live-options")?;
    key(&mut ui, "back")?;
    ui.press("id:live-fullscreen").map_err(|_| "fullscreen")?;
    expect(&mut ui, "id:live-chat")?;
    assert!(ui.screen().id("id:live-input").is_err());
    ui.press("id:live-chat").map_err(|_| "chat")?;
    expect(&mut ui, "id:live-input")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:live-chat")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:live-input")?;
    assert_eq!(room_id(ui.screen()), Some(id));
    Ok(())
}
