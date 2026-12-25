mod common;
use common::*;
use nsh_testing::Headless;
use serde_json::json;

fn chord(ui: &mut Headless, key: &str) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!(key))
        .map_err(|_| "shortcut")
}

fn bindings(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-keys")?;
    ui.wait_for("id:settings-key-settings")?;
    Ok(())
}

#[test]
fn change_shortcut_by_key_or_list_and_reset_with_confirmation() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    chord(&mut ui, "secondary-,")?;
    bindings(&mut ui)?;
    ui.press("id:settings-key-settings")?;
    ui.wait_for("id:settings-bind")?;
    chord(&mut ui, "m")?;
    ui.wait_for("text:已绑定到“切换静音”")?;
    chord(&mut ui, "shift-x")?;
    ui.wait_for("text:已保存")?;
    assert!(ui.shows("Shift + X"));
    assert!(ui.screen().id("id:settings-bind").is_err());
    key(&mut ui, "back")?;
    chord(&mut ui, "secondary-,")?;
    assert!(ui.screen().id("id:settings").is_err());
    chord(&mut ui, "shift-x")?;
    bindings(&mut ui)?;
    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    assert!(ui.shows("Shift + X"));
    key(&mut ui, "back")?;
    ui.press("id:settings-key-settings")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:未绑定")?;
    ui.press("id:settings-reset-keys")?;
    ui.wait_for("id:settings-confirm-keys")?;
    key(&mut ui, "ok")?;
    assert!(ui.shows("未绑定"));
    ui.press("id:settings-reset-keys")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已恢复默认快捷键")?;
    key(&mut ui, "back")?;
    chord(&mut ui, "shift-x")?;
    assert!(ui.screen().id("id:settings").is_err());
    chord(&mut ui, "secondary-,")?;
    ui.wait_for("id:settings")?;
    Ok(())
}
