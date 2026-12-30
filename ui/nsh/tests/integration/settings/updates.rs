use crate::common::*;
use app_core::updates::UpdateChannel;
use nsh_core::Checked;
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

    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "load")?
            .auto_check_updates
    );
    ui.press("id:settings-auto-check-updates")?;
    ui.wait_until("auto check disabled", Duration::from_secs(10), |s| {
        !s.shows("正在处理…")
            && s.accessibility_state("id:settings-auto-check-updates")
                .is_ok_and(|state| state.checked == Some(Checked::False))
            && mobile_client::load_preferences().is_ok_and(|prefs| !prefs.auto_check_updates)
    })?;

    ui.press("id:settings-update-channel")?;
    ui.wait_for("text:预览版")?;
    ui.press("text:预览版")?;
    ui.wait_until(
        "channel switched to preview and triggered check",
        Duration::from_secs(10),
        |s| {
            !s.shows("正在处理…")
                && s.id("id:settings-picker").is_err()
                && s.matches("id:settings-update-channel >> text:预览版") == Ok(true)
                && !s.texts().contains(&"尚未检查更新")
                && mobile_client::load_preferences()
                    .is_ok_and(|prefs| prefs.update_channel == UpdateChannel::Preview)
        },
    )?;

    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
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
