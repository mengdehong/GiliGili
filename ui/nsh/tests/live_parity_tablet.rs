mod common;
use common::*;
use nsh_core::prelude::px;
use std::time::Duration;

#[test]
fn tablet_live_audio_only_shields_medals_and_like_controls_work() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(nsh_core::prelude::Size {
        width: px(1280.),
        height: px(800.),
    })
    .map_err(|_| "viewport")?;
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

    expect(&mut ui, "id:live-listen")?;
    expect(&mut ui, "id:live-share")?;

    ui.press("id:live-more").map_err(|_| "more")?;
    expect(&mut ui, "id:live-more-audio-only")?;
    expect(&mut ui, "id:live-more-medals")?;
    expect(&mut ui, "id:live-more-shields")?;

    ui.press("id:live-more-audio-only")
        .map_err(|_| "enable audio only")?;
    expect(&mut ui, "id:live-audio-only")?;
    expect(&mut ui, "id:live-restore-video")?;
    expect(&mut ui, "id:live-background-audio")?;
    ui.press("id:live-restore-video")
        .map_err(|_| "restore video")?;
    ui.wait_until("video restored", Duration::from_secs(3), |s| {
        s.id("id:live-audio-only").is_err()
    })
    .map_err(|_| "audio only did not close")?;

    ui.press("id:live-more").map_err(|_| "more for shields")?;
    ui.press("id:live-more-shields")
        .map_err(|_| "open shields")?;
    expect(&mut ui, "id:live-shields")?;
    expect(&mut ui, "id:live-shield-input")?;
    ui.type_text("id:live-shield-input", "广告刷屏")
        .map_err(|_| "type keyword")?;
    ui.press("id:live-shield-add-keyword")
        .map_err(|_| "add keyword")?;
    expect(&mut ui, "id:live-shield-kw-0")?;

    ui.type_text("id:live-shield-input", "bad-uid")
        .map_err(|_| "type invalid uid")?;
    ui.press("id:live-shield-add-user")
        .map_err(|_| "submit invalid uid")?;
    expect(&mut ui, "text:请输入有效的用户 UID")?;

    ui.clear("id:live-shield-input")
        .map_err(|_| "clear bad uid")?;
    ui.type_text("id:live-shield-input", "12345")
        .map_err(|_| "type uid")?;
    ui.press("id:live-shield-add-user")
        .map_err(|_| "add user shield")?;
    expect(&mut ui, "id:live-shield-user-0")?;

    ui.press("id:live-shield-kw-0")
        .map_err(|_| "remove keyword")?;
    ui.wait_until("keyword removed", Duration::from_secs(3), |s| {
        s.id("id:live-shield-kw-0").is_err()
    })
    .map_err(|_| "keyword stayed")?;
    key(&mut ui, "back")?;

    struct AutoWearGuard(bool);
    impl Drop for AutoWearGuard {
        fn drop(&mut self) {
            mobile_client::live::set_auto_wear_enabled(self.0);
        }
    }

    let auto_wear_guard = AutoWearGuard(mobile_client::live::auto_wear_enabled());
    let initial_auto = auto_wear_guard.0;
    ui.press("id:live-more").map_err(|_| "more for medals")?;
    ui.press("id:live-more-medals").map_err(|_| "open medals")?;
    expect(&mut ui, "id:live-medals")?;
    expect(&mut ui, "id:live-medal-auto-wear")?;
    ui.press("id:live-medal-auto-wear")
        .map_err(|_| "toggle auto wear")?;
    assert_ne!(mobile_client::live::auto_wear_enabled(), initial_auto);
    drop(auto_wear_guard);
    key(&mut ui, "back")?;

    Ok(())
}
