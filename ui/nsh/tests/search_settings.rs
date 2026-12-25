mod common;
#[path = "common/navigation.rs"]
mod navigation;
use common::*;
use mobile_client::preferences::Preferences;
use navigation::{position, selected};
use nsh_core::{
    Checked,
    prelude::{Size, px},
};
use std::time::Duration;

#[test]
fn disabling_search_modules_skips_their_controls_and_keeps_playback_history() -> Result<(), String>
{
    let (_private, mut ui) = guest_with_device(false, false, false, false, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.press("id:settings-content")?;
    assert!(ui.screen().id("id:settings-check-visibility").is_err());
    let suggestions = "id:settings-search-suggestions";
    let hot = "id:settings-search-hot";
    let last = "id:settings-search-default";
    let first = position(ui.screen(), suggestions).ok_or("search suggestions")?;
    let end = position(ui.screen(), last).ok_or("default word")?;
    assert!(first.0 < end.0 && first.1 == end.1);
    let record = "id:settings-search-record";
    ui.press(record)?;
    ui.wait_until("recording off", Duration::from_secs(3), |s| {
        s.accessibility_state(record)
            .is_ok_and(|v| v.checked == Some(Checked::False))
    })?;
    key(&mut ui, "down")?;
    assert!(selected(ui.screen(), suggestions));
    key(&mut ui, "right")?;
    assert!(selected(ui.screen(), hot));
    assert_eq!(
        ui.screen().accessibility_state(hot)?.checked,
        Some(Checked::True)
    );
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    assert!(selected(ui.screen(), hot));
    let first = position(ui.screen(), suggestions).ok_or("narrow search suggestions")?;
    let end = position(ui.screen(), last).ok_or("narrow default word")?;
    assert!(first.1 < end.1);
    ui.set_viewport(Size {
        width: px(960.),
        height: px(540.),
    })?;
    assert!(selected(ui.screen(), hot));
    key(&mut ui, "down")?;
    assert!(selected(ui.screen(), "id:settings-discussion"));
    key(&mut ui, "up")?;
    assert!(selected(ui.screen(), last));
    for _ in 0..3 {
        key(&mut ui, "left")?;
    }
    assert!(selected(ui.screen(), suggestions));
    key(&mut ui, "up")?;
    assert!(selected(ui.screen(), record));
    for name in ["hot", "discovery", "suggestions", "default"] {
        let id = format!("id:settings-search-{name}");
        ui.press(&id)?;
        ui.wait_until("disable search option", Duration::from_secs(3), |s| {
            s.accessibility_state(&id)
                .is_ok_and(|v| v.checked == Some(Checked::False))
        })?;
    }
    let saved = Preferences::load().map_err(|_| "load settings")?;
    assert!(saved.remember());
    let options = saved.search.ok_or("search prefs")?;
    assert!(
        !options.recording
            && !options.hot
            && !options.discovery
            && !options.suggestions
            && !options.default_word
    );
    key(&mut ui, "back")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    assert!(ui.screen().id("id:search-recent").is_err());
    for id in [
        "id:search-hot",
        "id:search-discovery",
        "id:search-suggestions",
    ] {
        assert!(ui.screen().id(id).is_err());
    }
    ui.type_text("id:search-input", "Rust")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    assert!(ui.screen().id("id:search-recent").is_err());
    assert!(ui.screen().id("id:clear-searches").is_err());
    Ok(())
}
