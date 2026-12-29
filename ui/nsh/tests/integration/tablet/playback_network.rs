use crate::common::*;
use media_core::playback::Buffer;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn tablet_keeps_playback_tuning_and_dynamic_buffer_reset() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;

    ui.press("id:settings-interaction")?;
    ui.wait_for("id:interaction-settings")?;
    let volume = "id:settings-volume-balance";
    let vod_size = "id:settings-vod-buffer-size";
    let reset = "id:settings-reset-buffers";
    ui.wait_for(volume)?;
    assert_eq!(
        ui.screen().accessibility_state(volume)?.checked,
        Some(Checked::True)
    );
    ui.press("id:settings-parent")?;
    ui.press("id:settings-engine")?;
    ui.wait_for("id:engine-settings")?;
    for id in [
        vod_size,
        "id:settings-vod-buffer-duration",
        "id:settings-live-buffer-size",
        "id:settings-live-buffer-duration",
    ] {
        assert!(ui.screen().id(id).is_ok(), "missing {id}");
    }
    assert!(ui.screen().id(reset).is_err());

    ui.press(vod_size)?;
    ui.wait_for("id:choice-panel")?;
    let panel = ui
        .screen()
        .layout("id:choice-panel")?
        .ok_or("choice panel")?;
    assert!(!panel.hidden && !panel.clipped);
    ui.press("id:setting-choice-3")?;
    ui.wait_for("text:已保存")?;
    ui.wait_for(reset)?;
    assert_eq!(
        Preferences::load()
            .map_err(|_| "load tablet custom")?
            .vod_buffer
            .mib,
        64
    );

    ui.press(reset)?;
    ui.wait_until("tablet reset hidden", Duration::from_secs(4), |s| {
        s.id(reset).is_err()
    })?;
    let saved = Preferences::load().map_err(|_| "load tablet reset")?;
    assert_eq!(saved.vod_buffer, Buffer::VOD);
    assert_eq!(saved.live_buffer, Buffer::LIVE);
    assert!(saved.volume_balance);
    Ok(())
}
