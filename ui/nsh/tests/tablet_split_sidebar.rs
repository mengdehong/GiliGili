mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
#[ignore = "loads a public multi-part video and comments as a guest"]
fn tablet_split_sidebar() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:detail-info")?;
    ui.press("id:detail-parts")?;
    ui.drag(
        "id:detail-tab-2",
        point(px(0.), px(460.)),
        DragOptions::default(),
    )?;
    let divider = "id:detail-split-divider";
    expect(&mut ui, divider)?;
    let y = |ui: &nsh_testing::Headless| {
        ui.screen()
            .layout(divider)
            .unwrap()
            .unwrap()
            .bounds
            .origin
            .y
            .0
    };
    let input_y = |ui: &nsh_testing::Headless| {
        ui.screen()
            .layout("id:comment-input")
            .unwrap()
            .unwrap()
            .bounds
            .origin
            .y
            .0
    };
    let middle = y(&ui);
    expect(&mut ui, "id:comment-input")?;
    assert!(input_y(&ui) > middle);
    expect(&mut ui, "id:detail-bottom-tab-2")?;
    assert!(ui.screen().id("id:detail-tab-2").is_err());
    assert!(ui.screen().id("id:detail-bottom-tab-1").is_err());
    ui.press("id:detail-info")?;
    assert!(input_y(&ui) > middle);
    ui.drag(divider, point(px(0.), px(-115.)), DragOptions::default())?;
    assert!(y(&ui) < middle - 90.);
    ui.drag(divider, point(px(0.), px(100.)), DragOptions::default())?;
    assert!((y(&ui) - middle).abs() < 25.);
    ui.drag(divider, point(px(0.), px(290.)), DragOptions::default())?;
    expect(&mut ui, "id:detail-tab-2")?;
    assert!(ui.screen().id(divider).is_err());
    ui.drag(
        "id:detail-tab-2",
        point(px(0.), px(530.)),
        DragOptions::default(),
    )?;
    expect(&mut ui, divider)?;
    ui.press("id:detail-close-bottom")?;
    ui.send_host_event("giligili.shortcut", serde_json::json!("t"))?;
    expect(&mut ui, "id:detail-sidebar-toggle")?;
    assert!(ui.screen().id("id:player-sidebar").is_err());
    ui.press("id:detail-sidebar-toggle")?;
    expect(&mut ui, "id:player-sidebar")?;
    expect(&mut ui, "id:theater-tab-intro")?;
    expect(&mut ui, "id:detail-overview-feed")?;
    expect(&mut ui, "id:detail-action-bar")?;
    expect(&mut ui, "id:theater-episode-card")?;
    ui.press("id:detail-intro-toggle")?;
    expect(&mut ui, "id:detail-inline-description")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:theater-tab-intro")?;
    ui.drag(
        "id:theater-tab-comments",
        point(px(0.), px(48.)),
        DragOptions::default(),
    )?;
    expect(&mut ui, "id:theater-split-divider")?;
    expect(&mut ui, "id:comment-input")?;
    ui.press("id:theater-lower-toggle")?;
    expect(&mut ui, "id:theater-lower-collapsed")?;
    ui.press("id:theater-lower-close")?;
    expect(&mut ui, "id:theater-tab-comments")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-sidebar").is_err());
    key(&mut ui, "back")?;
    expect(&mut ui, "id:detail-info")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    Ok(())
}
