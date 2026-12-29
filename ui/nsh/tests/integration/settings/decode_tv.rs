use crate::common::*;
use media_core::playback::HardwareDecode;
use mobile_client::preferences::Preferences;

#[test]
fn tv_exposes_decode_setting_without_super_resolution() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, false, true, None)?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-engine >> text:编码与解码")?;
    open_setting(&mut ui, "id:settings-engine")?;
    ui.wait_for("id:settings-hardware-decode")?;
    assert!(ui.screen().id("id:settings-vod-buffer-size").is_err());
    assert!(ui.screen().id("id:settings-super-resolution").is_err());
    ui.press("id:settings-hardware-decode")?;
    ui.wait_for("id:setting-choice-2 >> text:软件解码")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("id:settings-hardware-decode >> text:软件解码")?;
    assert_eq!(
        Preferences::load()
            .map_err(|_| "load tv prefs")?
            .hardware_decode,
        HardwareDecode::Off
    );
    key(&mut ui, "back")?;
    wait_selected(&mut ui, "id:settings-engine")?;
    ui.press("id:settings-cat-3")?;
    ui.wait_for("id:settings-subtitles")?;
    assert!(ui.screen().id("id:settings-drag-captions").is_err());
    Ok(())
}
