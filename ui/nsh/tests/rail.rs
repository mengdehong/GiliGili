mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn short_tv_rail_scrolls_with_remote_focus() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, true, true, None)?;
    ui.set_viewport(Size {
        width: px(700.),
        height: px(260.),
    })
    .map_err(|e| e.to_string())?;
    expect(&mut ui, "id:rail-home")?;
    assert!(ui.screen().id("id:nav-mine").is_err());
    key(&mut ui, "left")?;
    for _ in 0..8 {
        if ui
            .screen()
            .accessibility_state("id:rail-settings")?
            .selected
        {
            break;
        }
        key(&mut ui, "down")?;
    }
    assert!(
        ui.screen()
            .accessibility_state("id:rail-settings")?
            .selected
    );
    let settings = ui.screen().layout("id:rail-settings")?.ok_or("settings")?;
    assert!(!settings.hidden && !settings.clipped);
    assert!(settings.bounds.origin.y.0 + settings.bounds.size.height.0 <= 260.);
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:settings-autoplay")?;
    key(&mut ui, "ok")?;
    ui.wait_until("remote switch", std::time::Duration::from_secs(3), |s| {
        s.accessibility_state("id:settings-autoplay")
            .is_ok_and(|state| state.selected && state.checked == Some(nsh_core::Checked::False))
    })?;
    Ok(())
}
