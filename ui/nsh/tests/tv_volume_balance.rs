mod common;
use common::*;
use media_core::playback::Buffer;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use serde_json::json;
use std::time::Duration;

#[test]
fn tv_exposes_volume_balance_with_dpad_and_hides_buffer_controls() -> Result<(), String> {
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let settings_dir = private
        .path()
        .join("files")
        .join("giligili")
        .join("settings");
    std::fs::create_dir_all(&settings_dir).map_err(|e| e.to_string())?;
    std::fs::write(
        settings_dir.join("settings.json"),
        serde_json::to_vec(&json!({
            "version": 1,
            "volume_balance": false,
            "vod_buffer": {"mib": 64, "seconds": 30},
            "live_buffer": {"mib": 16, "seconds": 10}
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let mut ui = guest_in(private.path(), true, false, true, false, None)?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-autoplay")?;

    let volume = "id:settings-volume-balance";
    assert!(ui.screen().id(volume).is_ok());
    assert_eq!(
        ui.screen().accessibility_state(volume)?.checked,
        Some(Checked::False)
    );
    for hidden in [
        "id:settings-vod-buffer-size",
        "id:settings-vod-buffer-duration",
        "id:settings-live-buffer-size",
        "id:settings-live-buffer-duration",
        "id:settings-reset-buffers",
    ] {
        assert!(ui.screen().id(hidden).is_err(), "unexpected {hidden} on TV");
    }

    for _ in 0..20 {
        if ui
            .screen()
            .accessibility_state(volume)
            .is_ok_and(|a| a.selected)
        {
            break;
        }
        key(&mut ui, "down")?;
    }
    ui.wait_until("volume balance focused", Duration::from_secs(2), |s| {
        s.accessibility_state(volume).is_ok_and(|a| a.selected)
            && s.layout(volume)
                .ok()
                .flatten()
                .is_some_and(|l| !l.clipped && !l.hidden)
    })?;

    key(&mut ui, "ok")?;
    ui.wait_until("volume balance enabled", Duration::from_secs(4), |s| {
        s.accessibility_state(volume)
            .is_ok_and(|a| a.checked == Some(Checked::True))
    })?;
    let saved = Preferences::load().map_err(|_| "load enabled volume")?;
    assert!(saved.volume_balance);
    assert_eq!(
        saved.vod_buffer,
        Buffer {
            mib: 64,
            seconds: 30
        }
    );

    key(&mut ui, "right")?;
    ui.wait_until("volume balance disabled", Duration::from_secs(4), |s| {
        s.accessibility_state(volume)
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    assert!(
        !Preferences::load()
            .map_err(|_| "load disabled volume")?
            .volume_balance
    );

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "响度")?;
    ui.wait_for("id:find-settings-volume-balance")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_until(
        "search jumped to volume balance",
        Duration::from_secs(2),
        |s| s.accessibility_state(volume).is_ok_and(|a| a.selected),
    )?;

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "缓冲")?;
    ui.wait_for("text:没有匹配的设置")?;
    for hidden in [
        "id:find-settings-vod-buffer-size",
        "id:find-settings-vod-buffer-duration",
        "id:find-settings-live-buffer-size",
        "id:find-settings-live-buffer-duration",
        "id:find-settings-reset-buffers",
    ] {
        assert!(
            ui.screen().id(hidden).is_err(),
            "unexpected search hit {hidden}"
        );
    }

    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-search")?
            .selected
    );
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings").is_err());
    ui.wait_for("id:rail-settings")?;
    Ok(())
}
