use crate::common::*;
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
        let saved = mobile_client::load_preferences().map_err(|_| "policy")?;
        assert_eq!(saved.watch_sync, enabled);
        assert!(saved.remember());
    }
    let remember = "id:settings-remember";
    assert_eq!(
        ui.screen().accessibility_state(remember)?.checked,
        Some(Checked::False)
    );
    ui.press(remember)?;
    ui.wait_until("enabled startup incognito", Duration::from_secs(3), |s| {
        s.accessibility_state(remember)
            .is_ok_and(|v| v.checked == Some(Checked::True))
    })?;
    let saved = mobile_client::load_preferences().map_err(|_| "persistent privacy")?;
    assert!(!saved.remember() && !saved.watch_sync);
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "启动 无痕")?;
    let hit = "id:find-settings-remember";
    ui.wait_for("id:find-settings-remember >> text:启动时开启无痕模式")?;
    assert_eq!(ui.screen().count(hit)?, 1);
    ui.press(hit)?;
    wait_selected(&mut ui, "id:settings-account")?;
    assert_eq!(
        ui.screen().accessibility_state(remember)?.checked,
        Some(Checked::True)
    );
    ui.press(remember)?;
    ui.wait_until("disabled startup incognito", Duration::from_secs(3), |s| {
        s.accessibility_state(remember)
            .is_ok_and(|v| v.checked == Some(Checked::False))
    })?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "saved")?
            .remember()
    );
    Ok(())
}
