mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;
use serde_json::json;

#[test]
fn narrow_tablet_separates_catalogs_from_home_and_tracks_workspace_history() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:workspace-toolbar")?;
    let mut y = 0.;
    for key in [
        "home",
        "social",
        "live",
        "anime",
        "film",
        "history",
        "downloads",
        "settings",
        "account",
    ] {
        let id = format!("id:rail-{key}");
        let slot = ui.screen().layout(&id)?.ok_or(id.clone())?;
        assert!(
            !slot.hidden && !slot.clipped && slot.bounds.origin.y.0 > y,
            "{id}"
        );
        y = slot.bounds.origin.y.0;
    }
    for key in [
        "id:home-tab-5",
        "id:home-tab-6",
        "id:nav-mine",
        "id:bottom-nav",
    ] {
        assert!(ui.screen().id(key).is_err(), "{key}");
    }
    for (shortcut, page) in [
        ("secondary-4", "id:rail-anime"),
        ("secondary-5", "id:rail-film"),
    ] {
        ui.send_host_event("lab.shortcut", json!(shortcut))?;
        assert!(ui.screen().accessibility_state(page)?.selected);
        assert!(ui.screen().id("id:home-tab-0").is_err());
        expect(&mut ui, "id:channel-option-0")?;
        ui.drag(
            "id:videos",
            point(px(-115.), px(5.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().accessibility_state(page)?.selected);
    }
    ui.press("id:rail-account")?;
    expect(&mut ui, "id:media-library")?;
    ui.press("id:workspace-back")?;
    assert!(ui.screen().accessibility_state("id:rail-film")?.selected);
    ui.press("id:workspace-forward")?;
    expect(&mut ui, "id:media-library")?;
    ui.press("id:rail-social")?;
    expect(&mut ui, "id:large-social-body")?;
    ui.press("id:rail-home")?;
    expect(&mut ui, "id:home-tab-0")?;
    assert!(ui.screen().accessibility_state("id:rail-home")?.selected);
    key(&mut ui, "back")?;
    expect(&mut ui, "id:large-social-body")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:media-library")?;
    Ok(())
}
