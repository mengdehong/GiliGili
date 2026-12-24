mod common;
use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn disabling_search_modules_skips_their_controls_and_keeps_playback_history() -> Result<(), String>
{
    let (_private, mut ui) = guest_with_device(false, false, false, false, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.press("id:settings-content")?;
    assert!(ui.screen().id("id:settings-check-visibility").is_err());
    for name in ["record", "hot", "discovery", "suggestions", "default"] {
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
    ui.wait_for("id:search-recent")?;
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
    ui.wait_for("id:search-recent")?;
    assert!(ui.screen().id("id:clear-searches").is_err());
    Ok(())
}
