use crate::common::*;
use mobile_client::maintenance;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_exposes_error_log_and_clear_all_data_controls() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(740.),
    })?;
    maintenance::clear_error_log().map_err(|_| "initial clear")?;
    maintenance::record_error("ui_nsh::phone_test", "phone warning sample");

    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:diagnostic-settings")?;
    ui.wait_for("id:settings-error-log")?;
    ui.wait_for("id:settings-clear-error-log")?;
    ui.wait_for("id:settings-copy-info-icon")?;
    assert!(
        ui.screen()
            .id("id:settings-copy-info >> text:复制")
            .is_err()
    );
    ui.press("id:settings-copy-info")?;
    ui.wait_for("id:settings-copy-info >> text:已复制")?;

    ui.press("id:settings-error-log")?;
    ui.wait_for("id:settings-error-log-sheet")?;
    ui.wait_for("id:settings-error-log-content")?;
    ui.back()?;

    ui.back()?;
    ui.wait_for("id:settings-diagnostics")?;
    ui.wait_for("id:settings-reset")?;
    ui.press("id:settings-reset")?;
    ui.wait_for("id:settings-reset-backup")?;
    ui.press("id:settings-reset-backup")?;
    ui.wait_for("id:backup-settings")?;
    ui.wait_for("id:settings-export")?;
    ui.back()?;
    ui.wait_for("id:settings-reset")?;
    ui.wait_for("id:settings-clear-all-data")?;
    ui.press("id:settings-clear-all-data")?;
    ui.wait_for("id:settings-confirm-clear-all-data")?;
    assert!(ui.screen().id("id:settings-reset-backup").is_err());
    ui.back()?;
    Ok(())
}
