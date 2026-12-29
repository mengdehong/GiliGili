mod common;
use common::*;
use nsh_core::platform::Os;
use nsh_testing::Headless;
use serde_json::json;

fn chord(ui: &mut Headless, key: &str) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!(key))
        .map_err(|_| "shortcut")
}

#[test]
fn builtin_shortcuts_open_settings_and_read_only_cheat_sheet() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;

    chord(&mut ui, "shift-x")?;
    assert!(ui.screen().id("id:settings").is_err());

    chord(&mut ui, "shift-/")?;
    ui.wait_for("id:keys-help")?;
    assert!(ui.shows("Ctrl + F"));
    assert!(ui.shows("Shift + →"));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());

    chord(&mut ui, "secondary-,")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-shortcuts")?;

    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    assert!(ui.shows("打开设置"));
    assert!(ui.shows("Ctrl + ,"));
    assert!(ui.shows("切换静音"));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());
    ui.wait_for("id:settings-shortcuts")?;

    ui.set_environment("iPad keyboard", |env| env.os = Os::Ios)?;
    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    assert!(ui.shows("Cmd + ,"));
    assert!(ui.shows("Cmd + F"));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings").is_err());
    Ok(())
}
