mod common;
use app_core::system_media::MediaTrackButtons;
use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Command;
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;

fn configure(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-track-buttons >> text:切换选集")?;
    ui.press("id:settings-private-title")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-pause-disconnect")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-track-buttons")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-track-buttons >> text:快进快退")?;
    ui.press("id:settings-skip")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("text:已保存")?;
    Ok(())
}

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
    ui.wait_for("id:settings-track-buttons >> text:快进快退")?;
    Ok(())
}

#[test]
#[ignore = "opens a public guest upload and checks the native playback contract"]
fn private_metadata_and_media_keys_reach_the_current_player() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    configure(&mut ui)?;
    key(&mut ui, "back")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    let props = ui
        .screen()
        .native_component("id:native-player")?
        .ok_or("player")?
        .props;
    let source = props.get("source").ok_or("source")?;
    assert_eq!(source["title"], "GiliGili");
    assert_eq!(source["systemMedia"], true);
    assert_eq!(source["pauseOnDisconnect"], false);
    assert_eq!(source["seekTrackKeys"], true);
    assert_eq!(source["skipSeconds"], 15);
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id,"phase":"ready","foreground":true,"firstFrame":true,
            "positionMs":40000,"durationMs":120000,"playing":false
        }),
    )?;
    ui.clear_commands();
    key(&mut ui, "next")?;
    assert!(ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd, Command::Native {name, args} if name.as_ref() == "seek" && *args == json!(55000))
    }));
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
