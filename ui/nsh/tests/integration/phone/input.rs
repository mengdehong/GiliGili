use crate::common::*;
use nsh_core::prelude::{Size, px};
use serde_json::json;

#[test]
fn phone_ignores_keyboard_navigation_and_hides_shortcuts() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(412.),
        height: px(915.),
    })?;
    ui.wait_for("id:bottom-nav")?;

    for chord in ["shift-/", "secondary-,", "secondary-f", "secondary-2"] {
        ui.send_host_event("giligili.shortcut", json!(chord))?;
    }
    assert!(ui.screen().id("id:keys-help").is_err());
    assert!(ui.screen().id("id:settings").is_err());
    assert!(ui.screen().id("id:search-input").is_err());
    assert!(ui.screen().id("id:social-guest").is_err());

    for action in ["down", "right", "tab", "ok", "search", "menu"] {
        key(&mut ui, action)?;
    }
    assert!(ui.screen().id("id:search-input").is_err());

    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings")?;
    assert!(!ui.shows("播放器和快捷键共用"));

    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-proxy")?;
    assert!(ui.screen().id("id:settings-keys").is_err());
    assert!(ui.screen().id("id:settings-shortcuts").is_err());

    ui.press("id:settings-diagnostics")?;
    ui.wait_for("text:输入方式")?;
    assert!(ui.shows("触控"));
    assert!(!ui.shows("键盘与指针"));
    ui.back()?;

    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
    ui.type_text("id:settings-query", "快捷键")?;
    ui.wait_for("text:没有匹配的设置")?;
    assert!(ui.screen().id("id:find-settings-shortcuts").is_err());
    ui.clear("id:settings-query")?;
    ui.type_text("id:settings-query", "速查")?;
    ui.wait_for("text:没有匹配的设置")?;
    assert!(ui.screen().id("id:find-settings-shortcuts").is_err());

    ui.back()?;
    assert!(ui.screen().id("id:settings-query").is_err());
    ui.back()?;
    assert!(ui.screen().id("id:settings").is_err());
    Ok(())
}
