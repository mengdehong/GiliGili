use super::{wait_checked, wait_selected};
use nsh_core::Checked;
use nsh_testing::Headless;

pub fn configure(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    wait_selected(ui, "id:settings-track-buttons-option-0")?;
    ui.press("id:settings-private-title")?;
    wait_checked(ui, "id:settings-private-title", Checked::True)?;
    ui.press("id:settings-pause-disconnect")?;
    wait_checked(ui, "id:settings-pause-disconnect", Checked::False)?;
    ui.press("id:settings-track-buttons-option-1")?;
    wait_selected(ui, "id:settings-track-buttons-option-1")?;
    ui.press("id:settings-skip-option-2")?;
    wait_selected(ui, "id:settings-skip-option-2")?;
    Ok(())
}
