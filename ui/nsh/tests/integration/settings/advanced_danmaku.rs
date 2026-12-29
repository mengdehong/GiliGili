use crate::common::*;
use mobile_client::{comments::Control, preferences::Preferences};
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn phone_exposes_advanced_danmaku_block_toggle_and_persists_choice() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(640.),
    })
    .map_err(|e| e.to_string())?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-danmaku")?;
    ui.press("id:settings-danmaku-options")?;
    ui.wait_for("id:settings-dm-advanced")?;
    let toggle = ui
        .screen()
        .layout("id:settings-dm-advanced")?
        .ok_or("settings-dm-advanced")?;
    assert!(
        !toggle.hidden
            && toggle.bounds.size.width.0 > 40.
            && toggle.bounds.origin.x.0 >= 0.
            && toggle.bounds.origin.x.0 + toggle.bounds.size.width.0 <= 320.,
        "advanced toggle bounds out of horizontal viewport: {toggle:?}"
    );
    ui.press("id:settings-dm-advanced")?;
    ui.wait_until("advanced blocked", Duration::from_secs(4), |_| {
        Preferences::load().is_ok_and(|prefs| Control::Advanced.selected(&prefs.danmaku) == 1)
    })?;
    ui.press("id:settings-cloud")?;
    ui.wait_for("id:cloud-settings")?;
    ui.back()?;
    ui.wait_for("id:danmaku-settings")?;
    ui.back()?;
    ui.wait_for("id:settings-autoplay")?;
    ui.press("id:settings-skipping")?;
    ui.wait_for("id:settings-opening")?;
    ui.press("id:settings-sponsor")?;
    ui.wait_for("id:sponsor-settings")?;
    ui.back()?;
    ui.wait_for("id:settings-ending")?;
    ui.back()?;
    ui.wait_for("id:settings-skipping")?;
    Ok(())
}
