mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;
#[test]
#[ignore = "uses public popular and weekly lists"]
fn phone_charts_restore_the_popular_list_after_a_weekly_visit() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(320))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(740.),
    })?;
    expect(&mut ui, "id:home-tab-1")?;
    ui.press("id:home-tab-1")?;
    expect(&mut ui, "id:video-card-0")?;
    let entry = "id:popular-entry-1";
    let before = ui
        .screen()
        .layout(entry)?
        .ok_or("weekly entry")?
        .bounds
        .origin
        .y
        .0;
    ui.scroll("id:videos", px(136.))?;
    assert!(
        ui.screen()
            .layout(entry)?
            .is_none_or(|row| row.clipped || row.bounds.origin.y.0 < before - 64.)
    );
    ui.scroll("id:videos", px(-124.))?;
    let initial = ui
        .screen()
        .layout("id:video-card-0")?
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    ui.press(entry)?;
    expect(&mut ui, "id:weekly-caption")?;
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|t| t.starts_with('第') && t.contains("期 · ") && t.ends_with("个视频"))
    );
    ui.press("id:chart-title")?;
    expect(&mut ui, "text:最新一期")?;
    assert!(ui.screen().id("id:weekly-search").is_err());
    key(&mut ui, "back")?;
    ui.press("id:play-list")?;
    expect(&mut ui, "text:顺序播放")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:weekly-caption")?;
    key(&mut ui, "back")?;
    ui.wait_until("restore popular offset", Duration::from_secs(3), |screen| {
        screen
            .layout("id:video-card-0")
            .ok()
            .flatten()
            .is_some_and(|item| (item.bounds.origin.y.0 - initial).abs() < 1.1)
    })?;
    expect(&mut ui, entry)?;
    Ok(())
}
