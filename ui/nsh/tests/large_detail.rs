mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "opens a public upload using temporary guest data"]
fn tablet_keeps_the_active_episode_list_and_comments_sort_across_layouts() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-home")?;
    let media = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:large-detail")?;
    ui.press("id:detail-parts")?;
    for (width, height, beside) in [
        (1280., 800., true),
        (390., 780., false),
        (800., 600., false),
        (840., 620., false),
        (1024., 640., true),
    ] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        expect(&mut ui, "id:find-episode")?;
        let rect = |name: &str| ui.screen().layout(name).ok().flatten().unwrap().bounds;
        let stage = rect("id:player");
        let browser = rect("id:detail-browser");
        assert_eq!(media_id(ui.screen()), Some(media));
        assert!(ui.screen().id("id:phone-detail").is_err());
        assert_eq!(browser.origin.x.0 >= stage.size.width.0 - 1., beside);
        assert!(ui.shows("简介"));
        if beside {
            let summary = rect("id:detail-left-info");
            assert!((summary.origin.y.0 - stage.origin.y.0 - stage.size.height.0).abs() < 2.);
            assert!(rect("id:detail-share").origin.x.0 < browser.origin.x.0);
        } else {
            assert!((browser.origin.y.0 - stage.origin.y.0 - stage.size.height.0).abs() < 2.);
            ui.press("text:简介")?;
        }
        let rect = |name: &str| ui.screen().layout(name).ok().flatten().unwrap().bounds;
        if beside {
            assert!(ui.screen().id("id:detail-title").is_err());
        } else {
            assert!(rect("id:detail-title").origin.y.0 < rect("id:detail-stats-line").origin.y.0);
        }
        assert!(rect("id:detail-creator").origin.y.0 < rect("id:detail-stats-line").origin.y.0);
        let bar = rect("id:detail-action-bar");
        assert!(bar.origin.y.0 > rect("id:detail-follow").origin.y.0);
        for (i, id) in [
            "id:detail-like",
            "id:detail-coin",
            "id:detail-favorite",
            "id:download-open",
            "id:detail-share",
        ]
        .iter()
        .enumerate()
        {
            let cell = rect(id);
            assert!((cell.size.width.0 - bar.size.width.0 / 5.).abs() < 1.1);
            assert!(
                (cell.origin.x.0 - bar.origin.x.0 - i as f32 * bar.size.width.0 / 5.).abs() < 1.1
            );
            assert_eq!(cell.origin.y, bar.origin.y);
        }
        ui.press("id:detail-parts")?;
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
            .find(|text| *text == "评论")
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
    ui.send_host_event("giligili.shortcut", serde_json::json!("f"))?;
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
