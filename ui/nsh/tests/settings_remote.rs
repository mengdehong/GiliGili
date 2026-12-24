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
    for step in ["left", "right", "right", "down", "down", "ok"] {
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
    Ok(())
}
