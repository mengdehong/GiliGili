mod common;
use common::*;
use nsh_core::prelude::px;
use std::time::Duration;

#[test]
fn phone_live_exposes_interaction_bar_and_audio_only_toggle() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(390))?;
    ui.set_viewport(nsh_core::prelude::Size {
        width: px(390.),
        height: px(844.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://live.bilibili.com/42");
    ui.wait_until("live offer", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("打开".into()))?;
    expect(&mut ui, "id:live-room")?;

    expect(&mut ui, "id:live-listen")?;
    expect(&mut ui, "id:live-share")?;
    expect(&mut ui, "id:live-details-toggle")?;
    assert!(ui.screen().id("id:live-details-drawer").is_err());

    ui.press("id:live-details-toggle")?;
    expect(&mut ui, "id:live-details-drawer")?;
    ui.wait_for("text:关注在播")?;
    assert!(!ui.shows("重新连接"));
    assert!(!ui.shows("在浏览器中打开"));

    ui.back()?;
    ui.wait_until("details drawer closed", Duration::from_secs(3), |s| {
        s.id("id:live-details-drawer").is_err()
    })?;
    expect(&mut ui, "id:live-input")?;

    ui.press("id:live-share")?;
    expect(&mut ui, "id:live-share-sheet")?;
    expect(&mut ui, "id:live-share-browser")?;
    ui.back()?;
    ui.wait_until("share sheet closed", Duration::from_secs(3), |s| {
        s.id("id:live-share-sheet").is_err()
    })?;

    ui.press("id:live-listen")?;
    expect(&mut ui, "id:live-audio-only")?;
    expect(&mut ui, "id:live-input")?;
    ui.press("id:live-listen")?;
    ui.wait_until("video restored", Duration::from_secs(3), |s| {
        s.id("id:live-audio-only").is_err()
    })?;

    ui.press("id:live-more")?;
    expect(&mut ui, "id:live-more-audio-only")?;
    expect(&mut ui, "id:live-more-medals")?;
    expect(&mut ui, "id:live-more-shields")?;
    ui.press("id:live-more-audio-only")?;
    expect(&mut ui, "id:live-audio-only")?;
    expect(&mut ui, "id:live-restore-video")?;
    ui.press("id:live-restore-video")?;
    ui.wait_until("phone video restored", Duration::from_secs(3), |s| {
        s.id("id:live-audio-only").is_err()
    })?;
    Ok(())
}
