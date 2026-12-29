mod common;
use common::*;
use nsh_core::{Command, EventKind, EventPayload, prelude::*};
use nsh_testing::DragOptions;
use serde_json::json;
use std::time::Duration;

#[test]
#[ignore = "uses public guest video metadata"]
fn tablet_menus_adjust_multiple_times_without_leaking_controls_or_exiting_fullscreen()
-> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    ui.native_event("id:native-player","status",json!({"id":id,"phase":"ready","playing":false,"firstFrame":true,"foreground":true,"durationMs":650000,"positionMs":12000}))?;
    ui.press("id:player-fullscreen")?;
    ui.wait_for("id:player-rate")?;
    check_double_tap_playback(&mut ui, 0.7)?;
    ui.press("id:player-drawer-danmaku")?;
    ui.wait_for("id:detail-timeline")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:player-exit-fullscreen")?;
    ui.clear_commands();
    ui.press("id:player-rate")?;
    assert!(ui.screen().accessibility_state("id:player-rate")?.selected);
    for index in [3, 4] {
        let choice = format!("id:player-choice-{index}");
        ui.press(&choice)?;
        assert!(ui.screen().accessibility_state(&choice)?.selected);
    }
    assert_eq!(
        ui.screen()
            .commands()
            .iter()
            .filter(|(_, cmd)| matches!(cmd,Command::Native{name,..} if name.as_ref()=="rate"))
            .count(),
        2
    );
    ui.clear_commands();
    ui.press("id:player-choice-5")?;
    assert!(ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd, Command::Native {name, args} if name.as_ref()=="rate" && args.as_f64().is_some_and(|rate| rate > 1.5))
    }));
    key(&mut ui, "left")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:player-options").is_ok());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-options").is_err());
    assert!(!ui.screen().accessibility_state("id:player-rate")?.selected);
    ui.wait_for("id:player-exit-fullscreen")?;
    ui.press("id:player-more")?;
    ui.press("id:more-sound")?;
    ui.wait_for("id:player-volume")?;
    ui.drag(
        "label:播放器音量",
        point(px(-65.), px(0.)),
        DragOptions::default(),
    )?;
    let volume = |ui: &nsh_testing::Headless| {
        ui.screen()
            .native_component("id:native-player")
            .ok()
            .flatten()
            .and_then(|p| p.props.get("volume")?.as_f64())
            .unwrap_or(-1.)
    };
    let start = volume(&ui);
    assert!(start > 0. && start < 1.);
    key(&mut ui, "right")?;
    assert!(volume(&ui) > start);
    assert!(!ui.screen().commands().iter().any(|(_,cmd)|matches!(cmd,Command::Native{name,..} if matches!(name.as_ref(),"seek"|"toggle"|"hold"))));
    key(&mut ui, "back")?;
    ui.wait_for("id:player-more-tools")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:player-exit-fullscreen")?;
    key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-exit-fullscreen", Duration::from_secs(2))?;
    assert_eq!(media_id(ui.screen()), Some(id));
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:player-rate")?;
    assert!(ui.screen().id("id:player-floating-back").is_err());
    ui.press("id:player-danmaku-settings")?;
    ui.wait_for("id:player-options")?;
    key(&mut ui, "back")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    ui.press("id:more-danmaku")?;
    ui.wait_for("id:player-options")?;
    ui.drag(
        "label:不透明度",
        point(px(-50.), px(0.)),
        DragOptions::default(),
    )?;
    ui.wait_for("text:设为全局默认")?;
    ui.press("text:半屏")?;
    ui.press("text:顶部")?;
    ui.press("text:设为全局默认")?;
    ui.wait_for("text:✓ 已设为全局")?;
    let prefs = mobile_client::preferences::Preferences::load().map_err(|_| "defaults")?;
    assert!(mobile_client::comments::Control::Opacity.slider_value(&prefs.danmaku) < 100);
    assert_eq!(
        mobile_client::comments::Control::Top.selected(&prefs.danmaku),
        1
    );
    ui.wait_for("id:player-danmaku-settings")?;
    assert!(ui.screen().id("id:player-options").is_ok());
    key(&mut ui, "back")?;
    ui.wait_for("id:player-more-tools")?;
    let tools = ui.screen().layout("id:player-more-tools")?.ok_or("tools")?;
    assert!(!tools.hidden && !tools.clipped);
    assert!(tools.bounds.origin.y.0 > 0. && tools.bounds.bottom().0 < 800.);
    assert!(tools.bounds.size.width.0 < 360.);
    key(&mut ui, "back")?;
    ui.press("id:player-tracks")?;
    ui.wait_for("id:player-options")?;
    let tracks = ui.screen().layout("id:player-options")?.ok_or("tracks")?;
    assert!(!tracks.hidden && !tracks.clipped && tracks.bounds.size.width.0 < 360.);
    key(&mut ui, "back")?;
    let mouse =
        |ui: &mut nsh_testing::Headless, selector: &str, event: EventKind| -> Result<(), String> {
            let target = ui.screen().id(selector)?;
            let pos = point(px(6.), px(7.));
            ui.engine().control().dispatch_event(
                target,
                event,
                EventPayload::Mouse(nsh_core::MouseEvent::new(
                    pos,
                    pos,
                    Default::default(),
                    None,
                )),
            );
            ui.wait(Duration::from_millis(32))
        };
    mouse(&mut ui, "id:player", EventKind::MouseEnter)?;
    mouse(&mut ui, "id:player-mute", EventKind::MouseEnter)?;
    ui.wait_for("id:player-volume")?;
    mouse(&mut ui, "id:player-mute", EventKind::MouseLeave)?;
    mouse(&mut ui, "id:player", EventKind::MouseLeave)?;
    ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
    assert!(ui.screen().id("id:player-mute").is_err());
    mouse(&mut ui, "id:player-rate", EventKind::MouseEnter)?;
    ui.wait_for("id:player-options")?;
    mouse(&mut ui, "id:player-rate", EventKind::MouseLeave)?;
    mouse(&mut ui, "id:player-options", EventKind::MouseEnter)?;
    ui.wait(Duration::from_millis(400))?;
    assert!(ui.screen().id("id:player-options").is_ok());
    mouse(&mut ui, "id:player-options", EventKind::MouseLeave)?;
    ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
