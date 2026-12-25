mod common;
use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn watch_sync_is_explicit_and_independent_from_local_history() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-account")?;
    ui.press("id:settings-account")?;
    let row = "id:settings-watch-sync";
    ui.wait_for(row)?;
    assert_eq!(
        ui.screen().accessibility_state(row)?.checked,
        Some(Checked::False)
    );
    for enabled in [true, false] {
        ui.press(row)?;
        ui.wait_until("changed cloud policy", Duration::from_secs(3), |s| {
            s.accessibility_state(row).is_ok_and(|v| {
                v.checked
                    == Some(if enabled {
                        Checked::True
                    } else {
                        Checked::False
                    })
            })
        })?;
        let saved = Preferences::load().map_err(|_| "policy")?;
        assert_eq!(saved.watch_sync, enabled);
        assert!(saved.remember());
    }
    ui.press("id:settings-remember-option-2")?;
    wait_selected(&mut ui, "id:settings-remember-option-2")?;
    let saved = Preferences::load().map_err(|_| "persistent privacy")?;
    assert!(!saved.remember() && !saved.watch_sync);
    ui.press("id:settings-cat-4")?;
    wait_selected(&mut ui, "id:settings-remember-option-2")?;
    ui.press("id:settings-remember-option-1")?;
    wait_selected(&mut ui, "id:settings-remember-option-1")?;
    assert!(
        Preferences::load()
            .map_err(|_| "session privacy")?
            .remember()
    );
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "启动 无痕")?;
    let hit = "id:find-settings-remember";
    ui.wait_for(hit)?;
    assert_eq!(ui.screen().count(hit)?, 1);
    ui.press(hit)?;
    wait_selected(&mut ui, "id:settings-account")?;
    wait_selected(&mut ui, "id:settings-remember-option-1")?;
    ui.press("id:settings-remember-option-0")?;
    wait_selected(&mut ui, "id:settings-remember-option-0")?;
    assert!(Preferences::load().map_err(|_| "saved")?.remember());
    Ok(())
}
