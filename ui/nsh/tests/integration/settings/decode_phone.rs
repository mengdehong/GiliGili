use crate::common::*;
use media_core::playback::HardwareDecode;
use mobile_client::preferences::SuperResolutionMode;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_exposes_manual_decode_and_super_resolution_settings() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, false, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(740.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings-audio-quality")?;
    assert!(ui.shows("画质与音质"));
    assert!(ui.screen().id("id:settings-quality").is_err());
    wait_selected(&mut ui, "id:settings-super-resolution-option-0")?;
    assert!(ui.screen().id("id:settings-hardware-decode").is_err());
    ui.press("id:settings-player")?;
    ui.wait_for("id:settings-quality")?;
    let mut bottom = 0.;
    for id in [
        "id:settings-quality",
        "id:settings-cellular-quality",
        "id:settings-live-quality",
    ] {
        let row = ui.screen().layout(id)?.ok_or(id)?;
        assert!(
            !row.clipped && !row.hidden && row.bounds.origin.y.0 >= bottom,
            "{id}"
        );
        bottom = row.bounds.origin.y.0 + row.bounds.size.height.0;
    }
    wait_selected(&mut ui, "id:settings-hardware-decode-option-0")?;
    ui.press("id:settings-hardware-decode-option-2")?;
    wait_selected(&mut ui, "id:settings-hardware-decode-option-2")?;
    ui.press("id:settings-parent")?;
    ui.wait_for("id:settings-player")?;
    ui.press("id:settings-super-resolution-option-2")?;
    wait_selected(&mut ui, "id:settings-super-resolution-option-2")?;
    let saved = mobile_client::load_preferences().map_err(|_| "load prefs")?;
    assert_eq!(saved.hardware_decode, HardwareDecode::Off);
    assert_eq!(saved.super_resolution, SuperResolutionMode::Quality);

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "软解")?;
    ui.wait_for("id:find-settings-hardware-decode")?;
    ui.press("id:find-settings-hardware-decode")?;
    ui.press("id:settings-hardware-decode-option-1")?;
    wait_selected(&mut ui, "id:settings-hardware-decode-option-1")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "load updated decode")?
            .hardware_decode,
        HardwareDecode::AutoCopy
    );

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "Anime4K")?;
    ui.wait_for("id:find-settings-super-resolution")?;
    ui.press("id:find-settings-super-resolution")?;
    ui.press("id:settings-super-resolution-option-1")?;
    wait_selected(&mut ui, "id:settings-super-resolution-option-1")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "load updated sr")?
            .super_resolution,
        SuperResolutionMode::Performance
    );
    Ok(())
}
