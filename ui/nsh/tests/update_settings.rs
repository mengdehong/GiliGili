mod common;
use app_core::updates::UpdateChannel;
use common::*;
use mobile_client::preferences::Preferences;
use std::time::Duration;

#[test]
fn about_and_updates_section_persists_channel_auto_check_and_adapts_for_tv() -> Result<(), String> {
    let root = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let mut ui = guest_in(root.path(), false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;

    ui.wait_for("text:关于与更新")?;
    ui.wait_for("id:settings-app-update")?;
    ui.wait_for("id:app-update-status")?;
    ui.wait_for("id:app-update-action")?;
    ui.wait_for("text:尚未检查更新")?;
    ui.wait_for("id:settings-update-channel")?;
    ui.wait_for("id:settings-auto-check-updates")?;
    ui.wait_for("id:settings-support")?;
    ui.wait_for("id:settings-feedback")?;
    ui.wait_for("id:settings-star")?;
    ui.wait_for("id:settings-diagnostics")?;

    assert!(Preferences::load().map_err(|_| "load")?.auto_check_updates);
    ui.press("id:settings-auto-check-updates")?;
    ui.wait_until("auto check disabled", Duration::from_secs(3), |_| {
        Preferences::load().is_ok_and(|prefs| !prefs.auto_check_updates)
    })?;

    ui.press("id:settings-update-channel")?;
    ui.wait_for("text:预览版")?;
    ui.press("text:预览版")?;
    ui.wait_until(
        "channel switched to preview",
        Duration::from_secs(3),
        |_| Preferences::load().is_ok_and(|prefs| prefs.update_channel == UpdateChannel::Preview),
    )?;
    ui.wait_until(
        "channel switch triggers check",
        Duration::from_secs(3),
        |screen| !screen.texts().contains(&"尚未检查更新"),
    )?;

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "更新通道")?;
    ui.wait_for("id:find-settings-update-channel")?;
    ui.press("id:find-settings-update-channel")?;
    ui.wait_for("id:settings-update-channel")?;
    drop(ui);

    let mut tv = guest_in(root.path(), true, false, false, false, None)?;
    tv.wait_for("id:rail-settings")?;
    tv.press("id:rail-settings")?;
    tv.wait_for("id:settings-cat-4")?;
    tv.press("id:settings-cat-4")?;

    tv.wait_for("text:关于与更新")?;
    tv.wait_for("id:settings-app-update")?;
    tv.wait_for("id:settings-update-channel")?;
    tv.wait_for("id:settings-auto-check-updates")?;
    assert!(tv.screen().id("id:settings-support").is_err());
    assert!(tv.screen().id("id:settings-feedback").is_err());
    assert!(tv.screen().id("id:settings-star").is_err());
    Ok(())
}
