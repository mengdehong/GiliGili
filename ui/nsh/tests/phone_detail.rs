mod common;

use common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
#[ignore = "opens a public upload with temporary guest data"]
fn phone_overview_keeps_two_tabs_and_restores_the_player() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(320))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(740.),
    })
    .map_err(|e| e.to_string())?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:detail-tab-1")?;
    assert!(ui.screen().id("id:detail-tab-2").is_err());
    assert!(ui.screen().id("id:video-notes").is_err());
    assert!(ui.shows("简介"));
    let mut widths = Vec::new();
    for key in [
        "id:detail-like",
        "id:detail-coin",
        "id:detail-favorite",
        "id:download-open",
        "id:detail-share",
    ] {
        let cell = ui.screen().layout(key)?.ok_or(key)?;
        assert!(!cell.hidden && !cell.clipped, "{key}");
        widths.push(cell.bounds.size.width.0);
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() < 1.1));
    ui.press("id:detail-intro-toggle")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:detail-intro-toggle")?
            .expanded,
        Some(true)
    );
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|t| t.contains("BV1et411b73Z"))
    );
    ui.press("id:detail-intro-toggle")?;
    ui.press("id:detail-parts")?;
    expect(&mut ui, "id:find-episode")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:detail-overview-feed")?;
    ui.press("id:detail-tab-1")?;
    ui.press("id:detail-tab-1")?;
    assert!(ui.screen().texts().iter().any(|t| t.starts_with("评论")));
    assert!(ui.screen().id("id:detail-tab-2").is_err());
    ui.press("id:detail-tab-0")?;
    ui.press("id:detail-share")?;
    expect(&mut ui, "id:video-share")?;
    key(&mut ui, "back")?;
    ui.wait_until("share closed", Duration::from_secs(2), |s| {
        s.id("id:video-share").is_err()
    })?;
    assert_eq!(media_id(ui.screen()), Some(id));
    ui.press("id:detail-coin")?;
    expect(&mut ui, "id:detail-actions-menu")?;
    assert!(ui.shows("登录主账号"));
    key(&mut ui, "back")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
