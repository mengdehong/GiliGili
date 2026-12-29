use crate::common::*;

#[test]
fn tv_hides_error_log_and_clear_all_data_controls() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, false, false, None)?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:diagnostic-settings")?;
    assert!(ui.screen().id("id:settings-cdn-start").is_err());
    assert!(ui.screen().id("id:settings-error-log").is_err());
    assert!(ui.screen().id("id:settings-clear-error-log").is_err());

    key(&mut ui, "back")?;
    ui.wait_for("id:settings-diagnostics")?;
    ui.wait_for("id:settings-reset")?;
    assert!(ui.screen().id("id:settings-clear-all-data").is_err());
    Ok(())
}
