mod common;
#[path = "common/media_controls.rs"]
mod media_controls;
use app_core::system_media::MediaTrackButtons;
use common::*;
use media_controls::*;
use mobile_client::preferences::Preferences;
use std::time::Duration;

#[test]
fn system_media_children_follow_the_switch_without_resetting_choices() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    configure(&mut ui)?;
    ui.press("id:settings-system-media")?;
    ui.wait_until("controls hidden", Duration::from_secs(4), |s| {
        s.id("id:settings-private-title").is_err() && s.id("id:settings-track-buttons").is_err()
    })?;
    assert!(ui.screen().id("id:settings-pause-disconnect").is_ok());
    let saved = Preferences::load().map_err(|_| "read media preferences")?;
    assert_eq!(saved.skip_seconds, 15);
    assert!(!saved.system_media.enabled);
    assert!(!saved.system_media.pause_on_disconnect);
    assert!(saved.system_media.hide_metadata);
    assert_eq!(saved.system_media.track_buttons, MediaTrackButtons::Seek);
    ui.press("id:settings-system-media")?;
    wait_selected(&mut ui, "id:settings-track-buttons-option-1")?;
    Ok(())
}
