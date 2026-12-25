mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn download_sections_survive_resize_and_remote_navigation() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-account")?;
    ui.press("id:rail-account")?;
    ui.press("id:mine-downloads")?;
    ui.wait_for("id:cached-tab")?;
    assert!(ui.screen().accessibility_state("id:rail-account")?.selected);
    for (dx, id) in [
        (-135., "id:downloading-tab"),
        (-135., "id:downloading-tab"),
        (135., "id:cached-tab"),
    ] {
        ui.drag(
            "id:download-content",
            point(px(dx), px(4.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().accessibility_state(id)?.selected);
    }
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
