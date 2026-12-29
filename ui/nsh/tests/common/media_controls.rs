use nsh_testing::Headless;

pub fn configure(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    super::wait_selected(ui, "id:settings-track-buttons-option-0")?;
    ui.press("id:settings-private-title")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-pause-disconnect")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-track-buttons")?;
    ui.press("id:setting-choice-1")?;
    super::wait_selected(ui, "id:settings-track-buttons-option-1")?;
    ui.press("id:settings-skip")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("text:已保存")?;
    Ok(())
}
