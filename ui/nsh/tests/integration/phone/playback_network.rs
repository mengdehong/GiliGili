use crate::common::*;
use media_core::playback::Buffer;
use mobile_client::preferences::Preferences;
use nsh_core::{
    Checked,
    prelude::{Size, px},
};
use std::time::Duration;

#[test]
fn phone_playback_loudness_buffers_reset_search_and_rotation() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(390))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    expect(&mut ui, "id:settings-autoplay")?;

    ui.press("id:settings-interaction")?;
    ui.wait_for("id:interaction-settings")?;
    let defaults = Preferences::load().map_err(|_| "load defaults")?;
    assert!(defaults.volume_balance);
    assert_eq!(defaults.vod_buffer, Buffer::VOD);
    assert_eq!(defaults.live_buffer, Buffer::LIVE);
    assert!(!defaults.has_custom_buffers());

    let volume = "id:settings-volume-balance";
    let vod_size = "id:settings-vod-buffer-size";
    let vod_duration = "id:settings-vod-buffer-duration";
    let live_size = "id:settings-live-buffer-size";
    let live_duration = "id:settings-live-buffer-duration";
    let reset = "id:settings-reset-buffers";

    assert_eq!(
        ui.screen().accessibility_state(volume)?.checked,
        Some(Checked::True)
    );
    assert!(ui.screen().id("id:settings-volume-balance-help").is_ok());
    assert!(ui.screen().id(vod_size).is_err());
    ui.press(volume)?;
    ui.wait_for("text:已保存")?;
    assert_eq!(
        ui.screen().accessibility_state(volume)?.checked,
        Some(Checked::False)
    );
    assert!(
        !Preferences::load()
            .map_err(|_| "load volume")?
            .volume_balance
    );

    ui.press("id:settings-parent")?;
    ui.press("id:settings-engine")?;
    ui.wait_for("id:engine-settings")?;
    assert!(ui.shows("编码与解码") && ui.shows("网络缓冲"));
    for id in [
        "id:settings-vod-buffer-size-help",
        "id:settings-vod-buffer-duration-help",
        "id:settings-live-buffer-size-help",
        "id:settings-live-buffer-duration-help",
    ] {
        assert!(ui.screen().id(id).is_ok(), "missing {id}");
    }
    assert!(ui.screen().id(reset).is_err());

    ui.press(vod_size)?;
    ui.wait_for("id:settings-picker")?;
    let portrait_picker = ui
        .screen()
        .layout("id:settings-picker")?
        .ok_or("portrait picker")?;
    assert!(!portrait_picker.hidden && !portrait_picker.clipped);

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    let landscape_picker = ui
        .screen()
        .layout("id:settings-picker")?
        .ok_or("landscape picker")?;
    assert!(!landscape_picker.hidden && !landscape_picker.clipped);

    ui.press("id:setting-choice-3")?;
    ui.wait_for("text:已保存")?;
    ui.wait_for(reset)?;

    for (id, option) in [
        (vod_duration, "id:setting-choice-7"),
        (live_size, "id:setting-choice-1"),
        (live_duration, "id:setting-choice-3"),
    ] {
        ui.press(id)?;
        ui.wait_for("id:settings-picker")?;
        ui.press(option)?;
        ui.wait_for("text:已保存")?;
    }

    let custom = Preferences::load().map_err(|_| "load custom buffers")?;
    assert!(!custom.volume_balance);
    assert_eq!(
        custom.vod_buffer,
        Buffer {
            mib: 64,
            seconds: 30
        }
    );
    assert_eq!(
        custom.live_buffer,
        Buffer {
            mib: 16,
            seconds: 10
        }
    );
    assert!(custom.has_custom_buffers());

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "响度")?;
    ui.wait_for("id:find-settings-volume-balance")?;
    ui.clear("id:settings-query")?;
    ui.type_text("id:settings-query", "缓冲")?;
    for hit in [
        "id:find-settings-vod-buffer-size",
        "id:find-settings-vod-buffer-duration",
        "id:find-settings-live-buffer-size",
        "id:find-settings-live-buffer-duration",
        "id:find-settings-reset-buffers",
    ] {
        ui.wait_for(hit)?;
    }
    ui.clear("id:settings-query")?;
    ui.type_text("id:settings-query", "恢复默认 缓冲")?;
    ui.wait_for("id:find-settings-reset-buffers")?;
    ui.press("id:find-settings-reset-buffers")?;
    ui.wait_for(reset)?;

    ui.press(reset)?;
    ui.wait_until("reset buffers row hidden", Duration::from_secs(4), |s| {
        s.id(reset).is_err()
    })?;
    let restored = Preferences::load().map_err(|_| "load restored buffers")?;
    assert_eq!(restored.vod_buffer, Buffer::VOD);
    assert_eq!(restored.live_buffer, Buffer::LIVE);
    assert!(!restored.has_custom_buffers());
    assert!(!restored.volume_balance);

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "恢复默认 缓冲")?;
    ui.wait_for("text:没有匹配的设置")?;
    assert!(ui.screen().id("id:find-settings-reset-buffers").is_err());
    ui.back()?;

    for (width, height) in [(320., 640.), (844., 390.), (390., 844.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        assert!(ui.screen().id(vod_size).is_ok());
        assert!(ui.screen().id(reset).is_err());
    }

    ui.back()?;
    ui.wait_for("id:settings-interaction")?;
    assert!(ui.screen().id(vod_size).is_err());
    ui.back()?;
    assert!(ui.screen().id("id:settings").is_err());
    ui.press("id:mine-settings")?;
    ui.press("id:settings-interaction")?;
    expect(&mut ui, volume)?;
    assert_eq!(
        ui.screen().accessibility_state(volume)?.checked,
        Some(Checked::False)
    );
    assert!(ui.screen().id(reset).is_err());
    Ok(())
}
