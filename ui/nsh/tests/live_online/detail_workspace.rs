use crate::common::*;
use nsh_core::{
    Command,
    prelude::{Size, point, px},
};
use nsh_testing::DragOptions;

#[test]
#[ignore = "loads a public multi-part video and comments as a guest"]
fn workspace_keeps_player_size_while_reading_and_restores_video() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:detail-related-0")?;
    let rect = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .layout(id)
            .ok()
            .flatten()
            .expect("workspace layout")
            .bounds
    };
    let stage = rect(&ui, "id:player");
    assert!((stage.size.height.0 - rect(&ui, "id:detail-browser").size.height.0).abs() <= 2.);
    assert!(ui.screen().id("id:detail-left-info").is_err());
    ui.drag(
        "id:detail-divider",
        point(px(-60.), px(0.)),
        DragOptions::default(),
    )?;
    assert!((rect(&ui, "id:player").size.width.0 - stage.size.width.0 + 60.).abs() < 4.);
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.drag(
        "id:detail-divider",
        point(px(60.), px(0.)),
        DragOptions::default(),
    )?;
    assert!((rect(&ui, "id:player").size.width.0 - stage.size.width.0).abs() < 1.);
    let stage = rect(&ui, "id:player");
    let rail = rect(&ui, "id:rail-home");
    assert!(rail.origin.x.0 + rail.size.width.0 < stage.origin.x.0);
    ui.send_host_event("giligili.shortcut", serde_json::json!("t"))?;
    assert!(rect(&ui, "id:player").size.width.0 > stage.size.width.0);
    expect(&mut ui, "id:detail-theater")?;
    key(&mut ui, "back")?;
    assert_eq!(rect(&ui, "id:player").size, stage.size);
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.press("id:detail-info")?;
    ui.press("id:detail-intro-toggle")?;
    expect(&mut ui, "id:detail-inline-description")?;
    assert!(ui.shows("简介"));
    let compact = rect(&ui, "id:player");
    assert_eq!(compact.size, stage.size);

    assert!(
        (compact.origin.x.0 * 2. + compact.size.width.0
            - (stage.origin.x.0 * 2. + stage.size.width.0))
            .abs()
            < 2.
    );
    ui.native_event("id:native-player","status",serde_json::json!({"id":media, "positionMs": 8100, "durationMs": 330000, "phase":"ready", "playing":false, "foreground":true, "firstFrame":true}))?;
    ui.press("id:detail-share")?;
    expect(&mut ui, "text:复制当前时间点链接")?;
    ui.press("text:复制当前时间点链接")?;
    assert_eq!(
        ui.screen().clipboard(),
        Some("https://www.bilibili.com/video/BV1et411b73Z?p=2&t=8.1")
    );
    ui.press("id:detail-share")?;
    ui.press("text:二维码分享")?;
    expect(&mut ui, "id:share-qr")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:share-qr").is_err());
    expect(&mut ui, "id:detail-inline-description")?;
    ui.clear_commands();
    ui.drag(
        "id:player-progress",
        point(px(38.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(
        ui.screen()
            .commands()
            .iter()
            .filter(|(_, cmd)| matches!(cmd, Command::Native{name,..} if name.as_ref()=="seek"))
            .count(),
        1
    );
    ui.press("id:player-fullscreen")?;
    assert_eq!(stage_size(&ui)?.width.0, 1280.);
    key(&mut ui, "back")?;
    assert_eq!(rect(&ui, "id:player").size, compact.size);
    assert_eq!(media_id(ui.screen()), Some(media));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail-inline-description").is_err());
    ui.press("text:弹幕")?;
    expect(&mut ui, "id:detail-timeline")?;
    assert!(ui.screen().id("id:detail-inline-description").is_err());
    for (width, height) in [(800., 1280.), (1280., 800.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        expect(&mut ui, "id:detail-timeline")?;
        assert_eq!(media_id(ui.screen()), Some(media));
    }
    ui.press("id:detail-parts")?;
    expect(&mut ui, "id:find-episode")?;
    ui.press("text:评论")?;
    expect(&mut ui, "id:comment-input")?;
    expect(&mut ui, "id:comment-1")?;
    assert!(rect(&ui, "id:comment-input").origin.x.0 >= rect(&ui, "id:detail-browser").origin.x.0);
    ui.set_environment("show keyboard", |env| env.keyboard_height = px(320.))?;
    assert!(ui.screen().accessibility_state("id:comment-send")?.disabled);
    let field = rect(&ui, "id:comment-input");
    assert!(field.origin.y.0 + field.size.height.0 <= 480.);
    ui.set_environment("hide keyboard", |env| env.keyboard_height = px(0.))?;
    for step in ["down", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "id:comment-replies")?;
    assert!(ui.screen().id("id:detail-inline-description").is_err());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:comment-replies").is_err());
    ui.press("id:detail-parts")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    assert_eq!(rect(&ui, "id:player").size, stage.size);
    ui.set_viewport(Size {
        width: px(1200.),
        height: px(490.),
    })?;
    assert!(rect(&ui, "id:player").size.height.0 > 120.);
    ui.press("id:detail-info")?;
    ui.press("id:detail-intro-toggle")?;
    expect(&mut ui, "id:detail-inline-description")?;
    key(&mut ui, "back")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.press("id:detail-refresh")?;
    let refreshed = wait_media(&mut ui, media)?;
    assert!(refreshed > media);
    ui.press("id:detail-search")?;
    expect(&mut ui, "id:search-input")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:detail-intro-toggle")?;
    let creator_top = rect(&ui, "id:detail-creator").origin.y.0;
    ui.press("id:detail-overview-parts")?;
    expect(&mut ui, "id:find-episode")?;
    ui.press("id:find-episode")?;
    expect(&mut ui, "text:P301 – P314")?;
    ui.press("text:P301 – P314")?;
    expect(&mut ui, "text:/P301/")?;
    ui.press("text:/P301/")?;
    expect(&mut ui, "text:301 / 314")?;
    ui.press("id:detail-info")?;
    expect(&mut ui, "id:detail-creator")?;
    let creator = ui
        .screen()
        .layout("id:detail-creator")?
        .expect("detail creator");
    assert!(!creator.clipped && (creator.bounds.origin.y.0 - creator_top).abs() <= 1.);
    Ok(())
}
