use crate::common::navigation::{position, selected};
use crate::common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn search_directory_keeps_direct_filters_in_compact_windows() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    let viewport = |width| Size {
        width: px(width),
        height: px(800.),
    };
    ui.set_viewport(viewport(1280.))?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    for id in ["id:search-input", "id:search-hot", "id:search-discovery"] {
        ui.wait_for(id)?;
    }
    let bounds = ui
        .screen()
        .layout("id:search-panel")?
        .ok_or("panel")?
        .bounds;
    assert_eq!(bounds.origin.y, px(0.));
    assert_eq!(bounds.size.height, px(800.));
    let page = ui.screen().layout("id:search-box")?.ok_or("page")?.bounds;
    assert_eq!(page.size, viewport(1280.));
    assert!((bounds.origin.x.0 * 2. + bounds.size.width.0 - 1280.).abs() <= 1.);
    assert!(ui.screen().id("id:search-recent").is_err());
    ui.press("id:search-refresh")?;
    ui.press("id:search-recording")?;
    ui.wait_for("text:本机观看和搜索记录")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "Rust")?;
    ui.set_environment("tablet keyboard", |env| env.keyboard_height = px(310.))?;
    ui.set_viewport(viewport(360.))?;
    let directory = ui
        .screen()
        .layout("id:search-directory")?
        .ok_or("directory")?
        .bounds;
    assert_eq!(directory.origin.y + directory.size.height, px(490.));
    for id in [
        "id:search-back",
        "id:search-input",
        "id:search-clear",
        "id:search-submit",
    ] {
        assert!(position(ui.screen(), id).is_some(), "{id}");
    }
    ui.set_environment("hide keyboard", |env| env.keyboard_height = px(0.))?;
    ui.set_viewport(viewport(1280.))?;
    assert_eq!(ui.screen().input_text("id:search-input")?, Some("Rust"));
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    assert!(ui.shows("直播"));
    assert!(!ui.shows("直播间"));
    assert!(ui.screen().id("id:search-reset").is_err());
    ui.press("id:search-filter-0")?;
    ui.wait_for("id:search-options")?;
    ui.press("id:search-option-1")?;
    ui.wait_for("text:10 分内")?;
    assert!(ui.screen().id("id:search-reset").is_ok());
    ui.press("id:workspace-back")?;
    ui.wait_for("text:全部时长")?;
    ui.press("id:workspace-forward")?;
    ui.wait_for("text:10 分内")?;
    ui.press("id:search-filter-3")?;
    ui.wait_for("text:最多播放")?;
    ui.set_viewport(viewport(390.))?;
    ui.wait_for("id:search-filter-3")?;
    assert!(ui.screen().id("id:search-options").is_err());
    key(&mut ui, "ok")?;
    ui.wait_for("id:search-options")?;
    key(&mut ui, "back")?;
    ui.set_viewport(viewport(1280.))?;
    ui.press("id:category-4")?;
    ui.press("id:category-0")?;
    ui.wait_for("text:10 分内")?;
    for group in [1, 2, 3] {
        ui.press(&format!("id:search-filter-{group}"))?;
        ui.wait_for("id:search-options")?;
        ui.press("id:search-option-1")?;
    }
    wait_selected(&mut ui, "id:category-video")?;
    assert!(ui.shows("今天"));
    for width in [800., 390.] {
        ui.set_viewport(viewport(width))?;
        for id in ["id:search-filter-3", "id:search-reset"] {
            assert!(position(ui.screen(), id).is_some(), "{width}: {id}");
        }
        if width == 800. {
            let date = ui.screen().layout("id:search-filter-2")?.unwrap();
            let sort = ui.screen().layout("id:search-filter-3")?.unwrap();
            assert!(!date.clipped && !date.hidden);
            assert!(date.bounds.origin.x + date.bounds.size.width < sort.bounds.origin.x);
        }
        let reset = ui.screen().layout("id:search-reset")?.unwrap().bounds;
        assert!(reset.size.width.0 >= 44. && reset.size.height.0 >= 44.);
        assert!(reset.origin.x.0 + reset.size.width.0 <= width);
    }
    key(&mut ui, "right")?;
    ui.wait_until("focused reset in view", Duration::from_secs(2), |s| {
        selected(s, "id:search-reset") && position(s, "id:search-reset").is_some()
    })?;
    key(&mut ui, "shiftTab")?;
    key(&mut ui, "tab")?;
    assert!(selected(ui.screen(), "id:search-reset"));
    key(&mut ui, "ok")?;
    wait_selected(&mut ui, "id:category-0")?;
    assert!(ui.screen().id("id:search-reset").is_err());
    assert!(ui.screen().id("id:search-options").is_err());
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    wait_selected(&mut ui, "id:category-video")?;
    ui.set_viewport(viewport(1280.))?;
    ui.press("id:workspace-back")?;
    for label in ["Rust", "全部时长", "全部分区", "全部日期", "默认排序"] {
        assert!(ui.shows(label), "{label}");
    }
    ui.press("id:workspace-back")?;
    assert!(ui.shows("今天") && ui.shows("10 分内"));
    ui.press("id:workspace-forward")?;
    assert!(ui.screen().id("id:search-reset").is_err());

    ui.press("id:category-video")?;
    ui.press("id:search-reset")?;
    wait_selected(&mut ui, "id:category-0")?;
    assert!(ui.shows("默认排序"));
    for category in ["id:category-4", "id:category-5"] {
        ui.press(category)?;
        ui.press("id:search-filter-0")?;
        ui.press("id:search-option-1")?;
        ui.press("id:search-reset")?;
        wait_selected(&mut ui, category)?;
        assert!(ui.shows("Rust"));
        assert!(ui.screen().id("id:search-reset").is_err());
    }
    Ok(())
}
