//! Real Rust root and layout. The test supplies paused/playing status and
//! inspects native commands. Decoder speed needs separate device coverage.
mod common;

use common::*;
use nsh_core::Command;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn inputs(ui: &Headless) -> Vec<(&str, f64)> {
    ui.screen()
        .commands()
        .iter()
        .filter_map(|(_, c)| match c {
            Command::Native { name, args } if matches!(name.as_ref(), "hold" | "seek") => {
                Some((name.as_ref(), args.as_f64()?))
            }
            _ => None,
        })
        .collect()
}

fn down(ui: &mut Headless) -> Result<(), &'static str> {
    ui.send_host_event("giligili.key", json!("right"))
        .map_err(|_| "down")
}

fn release(ui: &mut Headless, cancelled: bool) -> Result<(), &'static str> {
    ui.send_host_event(
        "giligili.keyUp",
        json!(if cancelled { "cancel" } else { "right" }),
    )
    .map_err(|_| "release")
}

#[test]
#[ignore = "resolves a public guest video"]
fn right_tap_hold_repeat_cancel_and_touch() -> Result<(), &'static str> {
    let (_private, mut ui) = guest()?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV?t=12");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    let status = |ui: &mut Headless, playing: bool| {
        ui.native_event("id:native-player","status",
        json!({"id":id,"phase":"ready","foreground":true,"requested":playing,"playing":playing,"speed":1.,
        "firstFrame":true,"durationMs":589622,"positionMs":12000})).map_err(|_|"status")
    };
    status(&mut ui, true)?;
    ui.clear_commands();
    for arrow in ["down", "right", "up"] {
        key(&mut ui, arrow)?;
    }
    expect(&mut ui, "text:时间与分享")?;
    key(&mut ui, "back")?;
    key(&mut ui, "down")?;
    assert!(inputs(&ui).is_empty());
    down(&mut ui)?;
    ui.wait(Duration::from_millis(170)).map_err(|_| "wait")?;
    assert!(inputs(&ui).is_empty());
    release(&mut ui, false)?;
    assert_eq!(inputs(&ui), [("seek", 22_000.)]);
    ui.clear_commands();
    down(&mut ui)?;
    down(&mut ui)?;
    expect(&mut ui, "id:player-hold")?;
    down(&mut ui)?;
    assert_eq!(inputs(&ui), [("hold", 2.)]);
    release(&mut ui, false)?;
    release(&mut ui, false)?;
    assert_eq!(inputs(&ui), [("hold", 2.), ("hold", 0.)]);
    assert!(ui.screen().id("id:player-hold").is_err());
    ui.clear_commands();
    down(&mut ui)?;
    ui.send_host_event("giligili.shortcut", json!("l"))
        .map_err(|_| "lock")?;
    expect(&mut ui, "id:locked-stage")?;
    release(&mut ui, false)?;
    for step in ["right", "left", "menu", "pageDown"] {
        key(&mut ui, step)?;
    }
    for chord in ["9", "m", "shift-q", "z", "shift-l", "secondary-f"] {
        ui.send_host_event("giligili.shortcut", json!(chord))
            .map_err(|_| "locked chord")?;
    }
    assert!(!ui.screen().commands().iter().any(|(_, cmd)| matches!(cmd,
        Command::Native {name, ..} if matches!(name.as_ref(),"rate" | "mute" | "seek" | "hold"))));
    assert!(inputs(&ui).is_empty());
    assert!(ui.screen().id("id:player-stage").is_err());
    assert!(ui.screen().id("id:player-options").is_err());
    assert_eq!(media_id(ui.screen()), Some(id));
    ui.wait(Duration::from_millis(3200))
        .map_err(|_| "auto-hide")?;
    assert!(ui.screen().id("id:unlock-controls").is_err());
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:unlock-controls")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:player-stage")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    down(&mut ui)?;
    release(&mut ui, true)?;
    ui.wait(Duration::from_millis(510)).map_err(|_| "cancel")?;
    assert!(inputs(&ui).is_empty());
    ui.long_press("id:player-stage").map_err(|_| "stage")?;
    assert_eq!(inputs(&ui), [("hold", 2.), ("hold", 0.)]);
    ui.clear_commands();
    down(&mut ui)?;
    expect(&mut ui, "id:player-hold")?;
    status(&mut ui, false)?;
    release(&mut ui, false)?;
    assert_eq!(inputs(&ui), [("hold", 2.), ("hold", 0.)]);
    ui.clear_commands();
    down(&mut ui)?;
    assert_eq!(inputs(&ui).len(), 1);
    assert_eq!(inputs(&ui)[0].0, "seek");
    release(&mut ui, false)?;
    assert_eq!(inputs(&ui).len(), 1);
    Ok(())
}
