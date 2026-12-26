mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn wide_tablet_settings_categories_are_visible_and_keep_the_active_page() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    let viewport = |width, height| Size {
        width: px(width),
        height: px(height),
    };
    ui.set_viewport(viewport(1280., 800.))?;
    expect(&mut ui, "id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    let categories = [
        "id:settings-account",
        "id:settings-cat-1",
        "id:settings-viewing",
        "id:settings-content",
        "id:settings-cat-4",
    ];
    let mut bottom = 0.;
    for id in categories {
        let item = ui.screen().layout(id)?.ok_or(id)?;
        let bounds = item.bounds;
        assert!(!item.hidden && !item.clipped, "{id}: {item:?}");
        assert!(
            bounds.size.height.0 >= 44. && bounds.origin.y.0 >= bottom,
            "{id}: {item:?}"
        );
        bottom = bounds.origin.y.0 + bounds.size.height.0;
    }
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-density")?;
    key(&mut ui, "left")?;
    key(&mut ui, "down")?;
    wait_selected(&mut ui, "id:settings-viewing")?;
    key(&mut ui, "right")?;
    key(&mut ui, "right")?;
    wait_selected(&mut ui, "id:settings-cat-2")?;
    ui.press("id:settings-cat-3")?;
    for (w, h) in [(800., 1280.), (390., 800.), (1280., 800.)] {
        ui.set_viewport(viewport(w, h))?;
        wait_selected(&mut ui, "id:settings-viewing")?;
        wait_selected(&mut ui, "id:settings-cat-3")?;
        let item = ui
            .screen()
            .layout("id:settings-viewing")?
            .ok_or("viewing")?;
        assert!(!item.hidden && !item.clipped, "{item:?}");
    }

    ui.press("id:settings-cat-1")?;
    ui.set_viewport(viewport(1280., 220.))?;
    for step in ["left", "down", "down", "down"] {
        key(&mut ui, step)?;
    }
    let system = "id:settings-cat-4";
    wait_selected(&mut ui, system)?;
    ui.wait_until(
        "focused category is visible",
        std::time::Duration::from_secs(3),
        |screen| {
            screen
                .layout(system)
                .ok()
                .flatten()
                .is_some_and(|item| !item.clipped && !item.hidden)
        },
    )?;
    key(&mut ui, "up")?;
    wait_selected(&mut ui, "id:settings-content")?;
    Ok(())
}
