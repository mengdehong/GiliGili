use crate::common::*;
use nsh_core::{
    Checked,
    platform::{Network, NetworkKind},
};
use std::time::Duration;

#[test]
fn wifi_only_download_toggles_in_settings_and_downloads_and_reacts_to_network_changes()
-> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-wifi-only-download")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:settings-wifi-only-download")?
            .checked,
        Some(Checked::False)
    );
    ui.press("id:settings-wifi-only-download")?;
    ui.wait_until("wifi only enabled", Duration::from_secs(4), |s| {
        s.accessibility_state("id:settings-wifi-only-download")
            .is_ok_and(|a| a.checked == Some(Checked::True))
    })?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "load")?
            .wifi_only_download
    );

    ui.set_environment("cellular", |e| {
        e.network = Network::new(NetworkKind::Cellular).expensive(true);
    })?;
    ui.press("id:rail-account")?;
    ui.press("id:mine-downloads")?;
    ui.wait_for("id:downloads-actions")?;
    ui.press("id:downloads-actions")?;
    ui.wait_for("text:仅 Wi-Fi 下载")?;
    ui.wait_for("text:已开启 · 点击关闭")?;
    ui.press("text:仅 Wi-Fi 下载")?;
    ui.wait_for("text:已关闭仅 Wi-Fi 下载")?;
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "load after toggle")?
            .wifi_only_download
    );

    ui.set_environment("wifi", |e| {
        e.network = Network::new(NetworkKind::Wifi);
    })?;
    Ok(())
}
