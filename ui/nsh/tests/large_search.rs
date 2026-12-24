mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn search_directory_direct_filters_and_compact_fallback() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    let viewport = |width| Size {
        width: px(width),
        height: px(800.),
    };
    ui.set_viewport(viewport(1280.))?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    for id in [
        "id:search-input",
        "id:search-recent",
        "id:search-hot",
        "id:search-discovery",
    ] {
        ui.wait_for(id)?;
    }
    ui.type_text("id:search-input", "Rust")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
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
    ui.wait_for("id:search-filters")?;
    assert!(ui.screen().id("id:search-options").is_err());
    ui.press("id:search-filters")?;
    ui.wait_for("id:choices")?;
    key(&mut ui, "back")?;
    ui.set_viewport(viewport(1280.))?;
    ui.wait_for("text:10 分内")?;
    Ok(())
}
