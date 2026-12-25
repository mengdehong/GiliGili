mod common;
use common::*;
use nsh_core::prelude::{Size, px};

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
    assert!(ui.screen().id("id:search-recent").is_err());
    ui.press("id:search-refresh")?;
    ui.press("id:search-recording")?;
    ui.wait_for("text:本机观看和搜索记录")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "Rust")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    assert!(ui.shows("直播"));
    assert!(!ui.shows("直播间"));
    ui.press("id:search-filter-0")?;
    ui.wait_for("id:search-options")?;
    ui.press("id:search-option-1")?;
    ui.wait_for("text:10 分内")?;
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
    Ok(())
}
