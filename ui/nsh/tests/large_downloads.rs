mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn download_sections_survive_resize_and_remote_navigation() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-account")?;
    ui.press("id:rail-account")?;
    ui.press("id:mine-downloads")?;
    ui.wait_for("id:cached-tab")?;
    ui.press("id:downloading-tab")?;
    ui.set_viewport(Size {
        width: px(370.),
        height: px(700.),
    })?;
    assert!(
        ui.screen()
            .accessibility_state("id:downloading-tab")?
            .selected
    );
    key(&mut ui, "left")?;
    assert!(ui.screen().accessibility_state("id:cached-tab")?.selected);
    key(&mut ui, "back")?;
    ui.wait_for("id:mine-downloads")?;
    Ok(())
}
