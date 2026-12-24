use nsh_testing::Headless;

pub fn configure(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-track-buttons >> text:切换选集")?;
    ui.press("id:settings-private-title")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-pause-disconnect")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-track-buttons")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-track-buttons >> text:快进快退")?;
    ui.press("id:settings-skip")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("text:已保存")?;
    Ok(())
}
