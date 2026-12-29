mod common;
#[path = "common/media_controls.rs"]
mod media_controls;
use common::*;
use media_controls::*;
use nsh_core::Command;
use serde_json::json;

#[test]
#[ignore = "opens a public guest upload and checks the native playback contract"]
fn private_metadata_and_media_keys_reach_the_current_player() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, false, true, Some(800))?;
    configure(&mut ui)?;
    ui.press("id:settings-interaction")?;
    ui.wait_for("id:interaction-settings")?;
    ui.press("id:settings-volume-balance")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-parent")?;
    ui.press("id:settings-engine")?;
    ui.wait_for("id:engine-settings")?;
    for (id, option) in [
        ("id:settings-vod-buffer-size", "id:setting-choice-3"),
        ("id:settings-vod-buffer-duration", "id:setting-choice-7"),
        ("id:settings-live-buffer-size", "id:setting-choice-1"),
    ] {
        ui.press(id)?;
        ui.press(option)?;
        ui.wait_for("text:已保存")?;
    }
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    let props = ui
        .screen()
        .native_component("id:native-player")?
        .ok_or("player")?
        .props;
    let source = props.get("source").ok_or("source")?;
    assert_eq!(source["volumeGainDb"], 0.);
    assert_eq!(source["buffer"], json!({"mib":64,"seconds":30}));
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
