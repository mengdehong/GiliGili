mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "loads a public single-part upload as a guest"]
fn tablet_starts_with_recommendations_and_switches_timeline_tabs() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1xx411c7mD")?;
    expect(&mut ui, "id:detail-related-0")?;
    assert!(ui.screen().id("id:detail-timeline").is_err());
    let rect = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .layout(id)
            .ok()
            .flatten()
            .expect("detail layout")
            .bounds
    };
    let top = |ui: &nsh_testing::Headless| rect(ui, "id:detail-related-0").origin.y.0;
    let collapsed = top(&ui);
    assert!(collapsed > rect(&ui, "id:detail-action-bar").origin.y.0);
    ui.press("text:弹幕")?;
    expect(&mut ui, "id:detail-timeline")?;
    assert!(ui.screen().id("id:detail-related-0").is_err());
    ui.press("text:简介")?;
    expect(&mut ui, "id:detail-related-0")?;
    assert_eq!(top(&ui), collapsed);
    ui.press("text:弹幕")?;
    ui.set_viewport(Size {
        width: px(1100.),
        height: px(580.),
    })?;
    expect(&mut ui, "id:detail-timeline")?;
    for width in [800., 600.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(1120.),
        })?;
        if width == 800. {
            expect(&mut ui, "id:detail-timeline")?;
            ui.press("text:简介")?;
        }
        expect(&mut ui, "id:detail-related-1")?;
        let first = rect(&ui, "id:detail-related-0");
        let second = rect(&ui, "id:detail-related-1");
        assert_eq!(first.origin.y, second.origin.y);
        assert!(first.origin.x.0 + first.size.width.0 <= second.origin.x.0);
        let author = rect(&ui, "id:detail-creator");
        let like = rect(&ui, "id:detail-like");
        assert!(like.origin.y.0 > author.origin.y.0 + 8.);
        let stats = rect(&ui, "id:detail-stats-line");
        assert!(author.origin.y.0 + author.size.height.0 <= stats.origin.y.0);
    }
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:detail-related-0")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    ui.native_event("id:native-player","status",serde_json::json!({"id":media,"phase":"ended","firstFrame":true,"foreground":true,"positionMs":300000,"durationMs":300000,"playing":false}))?;
    expect(&mut ui, "id:playback-replay")?;
    expect(&mut ui, "id:finished-related-0")?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(600.),
    })?;
    assert!(ui.screen().id("id:finished-related-0").is_err());
    ui.clear_commands();
    ui.press("id:playback-replay")?;
    assert!(
        ui.screen().commands().iter().any(
            |(_, cmd)| matches!(cmd,nsh_core::Command::Native{name,..} if name.as_ref()=="play")
        )
    );
    Ok(())
}
