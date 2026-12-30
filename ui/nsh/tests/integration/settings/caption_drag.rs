use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_exposes_drag_captions_setting() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(390))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-caption-style")?;
    ui.wait_for("id:settings-drag-captions")?;
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "prefs")?
            .drag_captions
    );
    ui.press("id:settings-drag-captions")?;
    ui.wait_for("text:已保存")?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "prefs")?
            .drag_captions
    );
    Ok(())
}
