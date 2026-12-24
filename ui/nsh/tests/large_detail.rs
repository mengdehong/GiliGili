mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "opens a public upload using temporary guest data"]
fn a_narrow_tablet_keeps_the_workspace_and_active_episode_list() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:large-detail")?;
    ui.press("id:detail-tab-1")?;
    for (width, height, beside) in [
        (1280., 800., true),
        (390., 780., false),
        (800., 600., false),
        (1024., 640., true),
    ] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        expect(&mut ui, "id:find-episode")?;
        let rect = |name: &str| ui.screen().layout(name).ok().flatten().unwrap().bounds;
        let stage = rect("id:player");
        let summary = rect("id:detail-left-info");
        let browser = rect("id:detail-browser");
        assert_eq!(media_id(ui.screen()), Some(media));
        assert!(ui.screen().id("id:phone-detail").is_err());
        assert!((summary.origin.y.0 - stage.origin.y.0 - stage.size.height.0).abs() < 2.);
        assert_eq!(browser.origin.x.0 >= stage.size.width.0 - 1., beside);
        if !beside {
            assert!((browser.origin.y.0 - summary.origin.y.0 - summary.size.height.0).abs() < 2.);
        }
    }
    key(&mut ui, "right")?;
    assert!(ui.screen().id("id:find-episode").is_err());
    key(&mut ui, "left")?;
    expect(&mut ui, "id:find-episode")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    Ok(())
}
