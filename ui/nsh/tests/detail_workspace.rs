mod common;
use common::*;
use nsh_core::{
    Command,
    prelude::{Size, point, px},
};
use nsh_testing::DragOptions;

#[test]
#[ignore = "loads a public multi-part video and comments as a guest"]
fn workspace_keeps_recommendations_while_reading_and_restores_video() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:comment-input")?;
    expect(&mut ui, "id:comment-0")?;
    let rect = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .layout(id)
            .ok()
            .flatten()
            .expect("workspace layout")
            .bounds
    };
    let stage = rect(&ui, "id:player");
    assert!((stage.size.width.0 - 832.).abs() < 4.);
    assert!((stage.size.height.0 - 468.).abs() < 4.);
    ui.drag(
        "id:detail-divider",
        point(px(-60.), px(0.)),
        DragOptions::default(),
    )?;
    assert!((rect(&ui, "id:player").size.width.0 - 772.).abs() < 4.);
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.drag(
        "id:detail-divider",
        point(px(60.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(rect(&ui, "id:player").size, stage.size);
    let rail = rect(&ui, "id:rail-home");
    assert!(rail.origin.x.0 + rail.size.width.0 < stage.origin.x.0);
    ui.press("id:detail-description")?;
    expect(&mut ui, "id:detail-inline-description")?;
    assert!(ui.shows("相关推荐"));
    let compact = rect(&ui, "id:player");
    assert!(compact.size.height.0 < 300.);
    assert!((compact.size.width.0 / compact.size.height.0 - 16. / 9.).abs() < 0.04);
    assert!(
        (compact.origin.x.0 * 2. + compact.size.width.0
            - (stage.origin.x.0 * 2. + stage.size.width.0))
            .abs()
            < 2.
    );
    ui.native_event("id:native-player","status",serde_json::json!({"id":media, "positionMs": 8100, "durationMs": 330000, "phase":"ready", "playing":false, "foreground":true, "firstFrame":true}))?;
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
    ui.press("text:弹幕列表")?;
    expect(&mut ui, "id:detail-timeline")?;
    assert!(ui.shows("相关推荐"));
    ui.press("text:选集")?;
    expect(&mut ui, "id:find-episode")?;
    ui.press("id:detail-main-comments")?;
    assert!(rect(&ui, "id:detail-left-info").size.height.0 > 420.);
    ui.set_environment("show keyboard", |env| env.keyboard_height = px(320.))?;
    for id in ["id:comment-input", "id:comment-send"] {
        let field = rect(&ui, id);
        assert!(field.origin.y.0 + field.size.height.0 <= 480.);
    }
    ui.set_environment("hide keyboard", |env| env.keyboard_height = px(0.))?;
    ui.press("id:comment-0")?;
    expect(&mut ui, "id:comment-replies")?;
    assert!(ui.shows("相关推荐"));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:comment-replies").is_err());
    key(&mut ui, "back")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    assert_eq!(rect(&ui, "id:player").size, stage.size);
    ui.set_viewport(Size {
        width: px(1200.),
        height: px(490.),
    })?;
    assert!(rect(&ui, "id:player").size.height.0 > 120.);
    ui.press("id:detail-main-comments")?;
    assert!(rect(&ui, "id:detail-left-info").size.height.0 > 200.);
    key(&mut ui, "back")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.press("id:detail-refresh")?;
    let refreshed = wait_media(&mut ui, media)?;
    assert!(refreshed > media);
    ui.press("id:detail-search")?;
    expect(&mut ui, "id:search-input")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:detail-description")?;
    expect(&mut ui, "id:find-episode")?;
    Ok(())
}
