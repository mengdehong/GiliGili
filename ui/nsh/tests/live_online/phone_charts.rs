use crate::common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

fn check_heading(screen: &nsh_testing::Screen) -> Result<(), String> {
    let heading = screen.match_texts("id:chart-title")?.remove(0);
    let number = screen.match_texts("id:weekly-caption")?.remove(0);
    let subject = heading.strip_suffix(&number).ok_or("weekly heading")?;
    assert!(!subject.is_empty() && !subject.contains("每周必看"));
    assert!(number.starts_with('第') && number.ends_with('期'));
    let title = screen
        .layout(&format!("id:chart-title >> text:{subject}"))?
        .ok_or("theme")?;
    let caption = screen.layout("id:weekly-caption")?.ok_or("issue number")?;
    assert!(!title.clipped && !caption.clipped);
    assert!(title.bounds.origin.x.0 + title.bounds.size.width.0 <= caption.bounds.origin.x.0);
    assert!((title.bounds.origin.y.0 - caption.bounds.origin.y.0).abs() < 4.);
    Ok(())
}

#[test]
#[ignore = "uses public popular and weekly lists"]
fn phone_charts_restore_the_popular_list_after_a_weekly_visit() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(320))?;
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
    check_heading(ui.screen())?;
    ui.press("id:chart-title")?;
    expect(&mut ui, "text:最新一期")?;
    assert!(ui.screen().id("id:weekly-search").is_err());
    ui.back()?;
    assert!(ui.screen().id("id:play-list").is_err());
    ui.long_press("id:video-card-0")?;
    expect(&mut ui, "text:播放列表")?;
    ui.press("text:播放列表")?;
    expect(&mut ui, "text:顺序播放")?;
    ui.back()?;
    expect(&mut ui, "id:weekly-caption")?;
    ui.press("id:video-card-1")?;
    expect(&mut ui, "id:detail-queue")?;
    assert!(
        ui.screen()
            .accessibility(Some("id:detail-queue"))?
            .and_then(|a| a.label)
            .is_some_and(|label| label.contains(" 2/"))
    );
    ui.back()?;
    expect(&mut ui, "id:weekly-caption")?;
    ui.press("id:chart-title")?;
    expect(&mut ui, "text:最新一期")?;
    ui.press("text:2022 年")?;
    ui.wait_for("text:/^第 197 期 /")?;
    let choice = ui
        .screen()
        .texts()
        .into_iter()
        .find(|t| t.starts_with("第 197 期 "))
        .ok_or("long weekly title")?
        .to_owned();
    let theme = choice.trim_start_matches("第 197 期 ").trim();
    ui.press(&format!("text:{choice}"))?;
    ui.wait_for(&format!("text:{theme}"))?;
    assert_eq!(
        ui.screen().match_texts("id:chart-title")?,
        [format!("{theme}第197期")]
    );
    for width in [320., 360., 320.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(740.),
        })?;
        check_heading(ui.screen())?;
    }
    ui.back()?;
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
