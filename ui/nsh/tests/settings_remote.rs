mod common;
use common::*;

#[test]
fn remote_moves_between_the_toolbar_groups_and_an_anchored_choice() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, true, false, None)?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-autoplay")?;
    for step in ["up", "up", "left", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:choice-panel")?;
    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-density")?
            .selected
    );
    for step in ["left", "right", "down", "right", "down"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:settings-danmaku")?;
    for _ in 0..5 {
        key(&mut ui, "pageDown")?;
    }
    let last = "id:settings-dm-colored";
    ui.wait_until(
        "last visible switch",
        std::time::Duration::from_secs(3),
        |s| {
            s.accessibility_state(last)
                .is_ok_and(|state| state.selected)
                && s.layout(last)
                    .ok()
                    .flatten()
                    .is_some_and(|item| !item.clipped && !item.hidden)
        },
    )?;
    for step in ["left", "right", "right", "down", "right", "down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:keys-help")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:settings-shortcuts")?
            .selected
    );
    for step in ["left", "left", "left", "left", "ok", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:navigation-settings")?;
    for step in ["down", "down", "down", "ok", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("text:已保存")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:side-rail")?;
    assert_eq!(
        ui.screen()
            .layout("id:side-rail")?
            .ok_or("rail")?
            .bounds
            .size
            .width
            .0,
        156.
    );
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-autoplay")?;
    let rail = ui.screen().layout("id:side-rail")?.ok_or("rail")?.bounds;
    let button = ui
        .screen()
        .layout("id:rail-settings")?
        .ok_or("settings")?
        .bounds;
    assert!(
        (button.origin.x.0 - rail.origin.x.0 + (button.size.width.0 - rail.size.width.0) / 2.)
            .abs()
            <= 1.
    );
    for step in ["left", "left", "left", "left", "down"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().accessibility_state("id:rail-account")?.selected);
    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-back")?
            .selected
    );
    for step in ["left", "down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:media-library")?;
    Ok(())
}
