use crate::common::*;

#[test]
fn remote_moves_between_the_toolbar_groups_and_an_anchored_choice() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, true, false, None)?;
    ui.wait_for("id:rail-settings")?;
    assert!(ui.screen().id("id:rail-notifications").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-autoplay")?;
    assert!(ui.screen().id("id:settings-sponsor").is_err());
    for step in ["up", "up", "left", "down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:choice-panel")?;
    assert!(ui.shows("标准") && ui.shows("大") && ui.shows("超大"));
    assert!(ui.screen().id("id:settings-density").is_err());
    assert!(ui.screen().id("id:settings-theme-mode").is_err());
    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-text-size")?
            .selected
    );
    for step in ["down", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:navigation-picker")?;
    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-home-start")?
            .selected
    );
    for step in ["up", "up", "right", "down", "right", "down"] {
        key(&mut ui, step)?;
    }
    ui.wait_for("id:settings-danmaku")?;
    assert!(ui.screen().id("id:settings-comment-rules").is_err());
    for _ in 0..5 {
        key(&mut ui, "pageDown")?;
    }
    let last = "id:settings-dm-advanced";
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
    for step in ["left", "right", "right", "down"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().id("id:settings-keys").is_err());
    assert!(ui.screen().id("id:settings-shortcuts").is_err());
    ui.send_host_event("giligili.shortcut", serde_json::json!("?"))?;
    assert!(ui.screen().id("id:keys-help").is_err());
    wait_selected(&mut ui, "id:settings-cache")?;
    ui.wait_for("id:settings-remember")?;
    assert!(ui.screen().id("id:settings-proxy").is_err());
    assert!(ui.screen().id("id:settings-wifi-only-download").is_err());
    ui.wait_for("id:settings-webdav")?;
    ui.press("id:settings-webdav")?;
    ui.wait_for("id:tv-webdav-summary")?;
    assert!(ui.screen().id("id:settings-webdav-restore").is_ok());
    assert!(ui.screen().id("id:settings-webdav-upload").is_err());
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:side-rail")?;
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
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-rates")?;
    ui.press("id:settings-rates")?;
    ui.wait_for("id:rate-option-grid")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已选 7 档 · 按确认键切换")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-rates >> text:8 档")?;
    Ok(())
}
