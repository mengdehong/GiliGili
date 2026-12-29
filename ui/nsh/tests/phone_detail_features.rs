mod common;

use common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
#[ignore = "opens a public upload on phone to verify dislike/report, danmaku list, and public notes"]
fn phone_detail_more_danmaku_and_public_notes_end_to_end() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, true, Some(390))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })
    .map_err(|e| e.to_string())?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:detail-more")?;

    ui.press("id:detail-more")?;
    expect(&mut ui, "id:detail-actions-menu")?;
    assert!(ui.shows("点踩"));
    assert!(ui.shows("举报视频"));
    assert!(ui.shows("弹幕列表"));
    assert!(ui.shows("查看笔记"));
    ui.press("text:点踩")?;
    expect(&mut ui, "text:需要登录主账号")?;
    ui.back()?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;

    ui.press("id:player-more")?;
    expect(&mut ui, "id:player-more-tools")?;
    assert!(ui.screen().id("id:more-danmaku-list").is_err());
    ui.back()?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;

    ui.native_event(
        "id:native-player",
        "status",
        serde_json::json!({
            "id": id,
            "phase": "ready",
            "firstFrame": true,
            "playing": false,
            "foreground": true,
            "positionMs": 10000,
            "durationMs": 565799
        }),
    )?;
    ui.press("id:detail-more")?;
    ui.press("text:弹幕列表")?;
    expect(&mut ui, "id:detail-timeline")?;
    expect(&mut ui, "id:phone-detail-subheader")?;
    assert!(ui.screen().id("id:detail-tab-0").is_err());
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_err());
    expect(&mut ui, "id:danmaku-row-0")?;
    expect(&mut ui, "id:danmaku-more-0")?;
    ui.press("id:danmaku-more-0")?;
    expect(&mut ui, "id:detail-actions-menu")?;
    assert!(ui.shows("复制弹幕"));
    assert!(ui.shows("点赞"));
    assert!(!ui.shows("取消点赞"));
    assert!(ui.shows("举报"));
    ui.back()?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;
    ui.back()?;
    expect(&mut ui, "id:detail-overview-feed")?;

    ui.press("id:player-fullscreen")?;
    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })
    .map_err(|e| e.to_string())?;
    expect(&mut ui, "id:player-drawer-danmaku")?;
    expect(&mut ui, "id:player-danmaku-pill")?;
    ui.press("id:player-drawer-danmaku")?;
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    expect(&mut ui, "id:detail-timeline")?;
    ui.back()?;
    ui.wait_for_gone("id:player-fullscreen-drawer", Duration::from_secs(2))?;

    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })
    .map_err(|e| e.to_string())?;
    assert!(ui.screen().id("id:player-drawer-danmaku").is_err());
    assert!(ui.screen().id("id:player-danmaku-pill").is_err());
    ui.press("id:player-more")?;
    expect(&mut ui, "id:more-danmaku-list")?;
    ui.press("id:more-danmaku-list")?;
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    expect(&mut ui, "id:detail-timeline")?;
    ui.back()?;
    ui.back()?;
    expect(&mut ui, "id:detail-overview-feed")?;

    ui.press("id:detail-more")?;
    ui.press("text:查看笔记")?;
    expect(&mut ui, "id:video-notes")?;
    expect(&mut ui, "id:phone-detail-subheader")?;
    assert!(ui.screen().id("id:detail-tab-0").is_err());
    expect(&mut ui, "id:video-note-0")?;
    expect(&mut ui, "id:notes-page-2")?;
    ui.press("id:notes-page-2")?;
    expect(&mut ui, "id:notes-list-2")?;
    expect(&mut ui, "id:video-note-0")?;
    ui.press("id:video-note-0")?;
    ui.wait_until("article opened", Duration::from_secs(5), |s| {
        media_id(s).is_none()
    })?;
    ui.back()?;
    let restored = wait_media(&mut ui, id)?;
    assert!(restored > id);
    expect(&mut ui, "id:notes-list-2")?;
    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })
    .map_err(|e| e.to_string())?;
    assert!(ui.screen().id("id:notes-list-2").is_ok());
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })
    .map_err(|e| e.to_string())?;
    ui.back()?;
    expect(&mut ui, "id:detail-overview-feed")?;
    Ok(())
}
