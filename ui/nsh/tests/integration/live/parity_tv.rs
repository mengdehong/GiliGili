use crate::common::*;
use std::time::Duration;

#[test]
fn tv_live_exposes_shields_and_hides_phone_tablet_only_tools() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_with_device(true, false, false, false, None)?;
    expect(&mut ui, "id:rail-home")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://live.bilibili.com/42");
    ui.wait_until("live offer", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "live link dialog")?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept live link")?;
    expect(&mut ui, "id:live-room")?;

    ui.press("id:live-more").map_err(|_| "more")?;
    expect(&mut ui, "id:live-more-shields")?;
    assert!(ui.screen().id("id:live-more-audio-only").is_err());
    assert!(ui.screen().id("id:live-more-like").is_err());
    assert!(ui.screen().id("id:live-more-medals").is_err());

    ui.press("id:live-more-shields")
        .map_err(|_| "open tv shields")?;
    expect(&mut ui, "id:live-shields")?;
    assert!(ui.screen().id("id:live-shield-input").is_err());
    key(&mut ui, "back")?;
    ui.wait_until("tv shields closed", Duration::from_secs(3), |s| {
        s.id("id:live-shields").is_err()
    })
    .map_err(|_| "tv shields did not close")?;
    Ok(())
}
