mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_mine_opens_messages_and_returns() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })?;
    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-messages")?;
    ui.press("id:mine-messages")?;
    ui.wait_for("id:notifications-login")?;
    for id in [
        "notifications-tab-0",
        "notifications-tab-3",
        "notifications-inbox",
    ] {
        let id = format!("id:{id}");
        ui.press(&id)?;
        ui.wait_for("id:notifications-login")?;
        assert!(ui.screen().accessibility_state(&id)?.selected);
    }
    ui.press("id:notifications-back")?;
    ui.wait_for("id:mine-messages")?;
    assert!(ui.screen().id("id:notifications").is_err());
    Ok(())
}
