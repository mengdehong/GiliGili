mod common;

use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn visitor_check_is_opt_in_and_independent_of_recording_sent_comments() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "防吞")?;
    ui.press("id:find-settings-check-visibility")?;
    let check = "id:settings-check-visibility";
    ui.wait_for(check)?;
    assert_eq!(
        ui.screen().accessibility_state(check)?.checked,
        Some(Checked::False)
    );
    ui.press(check)?;
    ui.wait_until("saved visibility check", Duration::from_secs(4), |s| {
        s.accessibility_state(check)
            .is_ok_and(|state| state.checked == Some(Checked::True))
    })?;
    let saved = Preferences::load().map_err(|_| "preferences")?;
    assert!(saved.interactions.check_visibility && saved.comments.record_sent);
    let data = mobile_client::backup::export(&saved).map_err(|_| "export")?;
    assert!(!data.contains("check_visibility"));
    ui.press("id:settings-record-sent")?;
    ui.wait_for("text:已保存")?;
    let saved = Preferences::load().map_err(|_| "preferences")?;
    assert!(saved.interactions.check_visibility && !saved.comments.record_sent);
    Ok(())
}
