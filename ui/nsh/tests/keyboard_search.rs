mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use serde_json::json;

#[test]
fn settings_search_locates_shortcut_cheat_sheet_across_viewports() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    ui.send_host_event("giligili.shortcut", json!("secondary-,"))?;
    ui.press("id:settings-search")?;
    let field = "id:settings-query";
    ui.type_text(field, &"查无此键".repeat(32))?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.clear(field)?;
    ui.type_text(field, "速查")?;
    ui.wait_for("id:find-settings-shortcuts")?;
    key(&mut ui, "down")?;
    for width in [390., 800., 1280.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        wait_selected(&mut ui, "id:find-settings-shortcuts")?;
    }
    key(&mut ui, "ok")?;
    wait_selected(&mut ui, "id:settings-shortcuts")?;
    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());
    Ok(())
}
