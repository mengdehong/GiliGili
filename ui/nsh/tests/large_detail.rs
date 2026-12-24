mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "opens a public upload using temporary guest data"]
fn tablet_keeps_the_active_episode_list_and_comments_sort_across_layouts() -> Result<(), String> {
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
        if beside {
            let comments = rect("id:detail-main-comments");
            assert!(comments.origin.y.0 > summary.origin.y.0);
            assert!(comments.origin.x.0 + comments.size.width.0 <= browser.origin.x.0);
            for target in [
                "id:detail-like",
                "id:detail-coin",
                "id:detail-favorite",
                "id:detail-description",
                "id:save-video",
                "id:comment-refresh",
            ] {
                let area = rect(target);
                assert!(
                    area.origin.x.0 >= stage.origin.x.0 - 1.
                        && area.origin.x.0 + area.size.width.0 <= browser.origin.x.0 + 1.,
                    "{target} outside main pane"
                );
            }
            assert!(ui.shows("相关推荐"));
        } else {
            assert!((browser.origin.y.0 - summary.origin.y.0 - summary.size.height.0).abs() < 2.);
            assert!(ui.screen().id("id:detail-main-comments").is_err());
        }
    }
    key(&mut ui, "right")?;
    assert!(ui.screen().id("id:find-episode").is_err());
    key(&mut ui, "left")?;
    expect(&mut ui, "id:find-episode")?;
    assert_eq!(media_id(ui.screen()), Some(media));
    let selected = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .accessibility_state(id)
            .is_ok_and(|state| state.selected)
    };
    let comment_tab = |ui: &nsh_testing::Headless| {
        ui.screen()
            .texts()
            .into_iter()
            .find(|text| *text == "评论" || text.starts_with("评论 "))
            .map(|title| format!("text:{title}"))
            .ok_or("comment tab")
    };
    ui.press(&comment_tab(&ui)?)?;
    expect(&mut ui, "id:comment-sort-hot")?;
    assert!(selected(&ui, "id:comment-sort-hot"));
    for step in ["down", "right", "ok"] {
        key(&mut ui, step)?;
    }
    assert!(selected(&ui, "id:comment-sort-new"));
    assert!(!ui.shows("热评"));
    ui.press(&comment_tab(&ui)?)?;
    assert!(selected(&ui, "id:comment-sort-new"));
    ui.press("id:comment-refresh")?;
    assert!(selected(&ui, "id:comment-sort-new"));
    ui.send_host_event("lab.shortcut", serde_json::json!("f"))?;
    ui.press("id:player-drawer-comments")?;
    expect(&mut ui, "id:comment-sort-new")?;
    assert!(selected(&ui, "id:comment-sort-new"));
    for step in ["up", "left", "ok"] {
        key(&mut ui, step)?;
    }
    assert!(selected(&ui, "id:comment-sort-hot"));
    assert_eq!(media_id(ui.screen()), Some(media));
    Ok(())
}
