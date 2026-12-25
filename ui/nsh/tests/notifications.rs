mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn notifications_keep_the_rail_and_return_from_account_management() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-notifications")?;
    assert!(ui.screen().id("id:rail-unread").is_err());
    let top = |id: &str| {
        ui.screen()
            .layout(id)
            .ok()
            .flatten()
            .map(|l| l.bounds.origin.y.0)
    };
    assert!(
        top("id:rail-notifications").ok_or("bell")? < top("id:rail-settings").ok_or("settings")?
    );
    ui.press("id:rail-notifications")?;
    ui.wait_for("id:notifications-login")?;
    assert!(
        ui.screen()
            .accessibility_state("id:rail-notifications")?
            .selected
    );
    ui.set_viewport(Size {
        width: px(390.),
        height: px(720.),
    })?;
    assert!(
        ui.screen()
            .accessibility_state("id:notifications-inbox")?
            .selected
    );
    for i in 0..4 {
        key(&mut ui, "right")?;
        ui.wait_for("id:notifications-login")?;
        assert!(
            ui.screen()
                .accessibility_state(&format!("id:notifications-tab-{i}"))?
                .selected
        );
    }
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:account-back")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:notifications-login")?;
    assert!(
        ui.screen()
            .accessibility_state("id:notifications-tab-3")?
            .selected
    );
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings")?;
    ui.press("id:rail-notifications")?;
    ui.wait_for("id:notifications")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:notifications").is_err());
    ui.wait_for("id:rail-home")?;
    Ok(())
}
