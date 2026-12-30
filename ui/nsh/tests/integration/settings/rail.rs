use crate::common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn phone_swipes_follow_visible_settings_categories_from_lists_and_details() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, false, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(740.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings-autoplay")?;
    let left = point(px(-120.), px(4.));
    let right = point(px(120.), px(4.));
    for (row, direction, category) in [
        ("settings-autoplay", right, "settings-cat-1"),
        ("settings-mode", right, "settings-cat-1"),
        ("settings-mode", left, "settings-viewing"),
        ("settings-autoplay", left, "settings-content"),
        ("settings-source", left, "settings-cat-4"),
        ("settings-proxy", left, "settings-cat-4"),
        ("settings-proxy", right, "settings-content"),
        ("settings-source", right, "settings-viewing"),
    ] {
        ui.drag(&format!("id:{row}"), direction, DragOptions::default())?;
        assert!(
            navigation::selected(ui.screen(), &format!("id:{category}")),
            "{row} to {category}"
        );
    }
    ui.press("id:settings-player")?;
    ui.wait_for("id:settings-quality")?;
    ui.drag("id:settings-quality", left, DragOptions::default())?;
    wait_selected(&mut ui, "id:settings-content")?;
    ui.drag("id:settings-source", right, DragOptions::default())?;
    wait_selected(&mut ui, "id:settings-viewing")?;
    ui.wait_for("id:settings-autoplay")?;
    assert!(ui.screen().id("id:settings-parent").is_err());
    Ok(())
}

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
    let mut right = 0.;
    let mut row_y = None;
    for id in categories {
        let item = ui.screen().layout(id)?.ok_or(id)?;
        let bounds = item.bounds;
        assert!(!item.hidden && !item.clipped, "{id}: {item:?}");
        assert!(bounds.origin.x.0 >= right, "{id}: {item:?}");
        let y = *row_y.get_or_insert(bounds.origin.y.0);
        assert!((bounds.origin.y.0 - y).abs() <= 2., "{id}: {item:?}");
        right = bounds.origin.x.0 + bounds.size.width.0;
    }
    let first = ui.screen().layout(categories[0])?.ok_or("first")?.bounds;
    let last = ui.screen().layout(categories[4])?.ok_or("last")?.bounds;
    let center = (first.origin.x.0 + last.origin.x.0 + last.size.width.0) * 0.5;
    assert!(
        (center - 640.).abs() < 120.,
        "categories not centered: {center}"
    );
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-density")?;
    let row = ui
        .screen()
        .layout("id:settings-density")?
        .ok_or("density")?;
    assert!(row.bounds.size.width.0 <= ui_nsh::tokens::space::SETTINGS_MAX_WIDTH);
    key(&mut ui, "left")?;
    key(&mut ui, "right")?;
    wait_selected(&mut ui, "id:settings-viewing")?;
    key(&mut ui, "down")?;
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
    for step in ["left", "right", "right", "right"] {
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
    key(&mut ui, "left")?;
    wait_selected(&mut ui, "id:settings-content")?;
    Ok(())
}
