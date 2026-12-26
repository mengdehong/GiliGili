mod common;
use common::*;
use serde_json::json;

#[test]
fn tablet_search_finds_current_and_default_bindings_across_rotation() -> Result<(), String> {
    use nsh_core::{
        platform::Os,
        prelude::{Size, px},
    };

    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    ui.send_host_event("giligili.shortcut", json!("secondary-,"))?;
    ui.press("id:settings-search")?;
    let field = "id:settings-query";
    let search = "id:find-settings-key-search";
    ui.type_text(field, &"查无此键".repeat(32))?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.clear(field)?;
    ui.type_text(field, "切换画中画")?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.set_environment("iPad keyboard", |env| env.os = Os::Ios)?;
    ui.clear(field)?;
    ui.type_text(field, "⌘F")?;
    ui.wait_for("id:find-settings-key-search >> text:Cmd + F")?;
    ui.clear(field)?;
    ui.type_text(field, "Ctrl+F")?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.set_environment("Android keyboard", |env| env.os = Os::Android)?;
    ui.clear(field)?;
    ui.type_text(field, "Ctrl+F")?;
    ui.wait_for("id:find-settings-key-search >> text:Ctrl + F")?;
    ui.clear(field)?;
    ui.type_text(field, "Shift + →")?;
    ui.wait_for("id:find-settings-key-skip")?;
    key(&mut ui, "down")?;
    for width in [390., 800., 1280.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        wait_selected(&mut ui, "id:find-settings-key-skip")?;
    }
    key(&mut ui, "back")?;
    wait_selected(&mut ui, "id:settings-search")?;
    key(&mut ui, "ok")?;
    ui.type_text(field, "Ctrl+F")?;
    ui.submit(field)?;
    wait_selected(&mut ui, "id:settings-key-search")?;
    ui.press("id:settings-key-search")?;
    ui.wait_for("id:settings-bind")?;
    ui.send_host_event("giligili.shortcut", json!("shift-x"))?;
    ui.wait_for("text:Shift + X")?;
    ui.press("id:settings-search")?;
    for term in ["Shift + X", "ctrl-f"] {
        ui.clear(field)?;
        ui.type_text(field, term)?;
        ui.wait_for("id:find-settings-key-search >> text:Shift + X")?;
    }
    ui.press(search)?;
    ui.press("id:settings-key-search")?;
    ui.wait_for("id:settings-bind")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:未绑定")?;
    ui.press("id:settings-search")?;
    ui.type_text(field, "Shift + X")?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.clear(field)?;
    ui.type_text(field, "Ctrl+F")?;
    ui.wait_for("id:find-settings-key-search >> text:未绑定")?;
    ui.clear(field)?;
    ui.type_text(field, "打开设置")?;
    ui.press("id:find-settings-key-settings")?;
    ui.press("id:settings-key-settings")?;
    ui.wait_for("id:settings-bind")?;
    ui.send_host_event("giligili.shortcut", json!("secondary-f"))?;
    ui.wait_for("id:settings-key-settings >> text:Ctrl + F")?;
    ui.press("id:settings-search")?;
    ui.type_text(field, "Ctrl+F")?;
    ui.wait_for("id:find-settings-key-search >> text:未绑定")?;
    key(&mut ui, "down")?;
    wait_selected(&mut ui, "id:find-settings-key-settings")?;
    Ok(())
}
