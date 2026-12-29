//! Uses the real public graph, loading and media selection through NSH.
//! Playback progress is injected. Actual end-of-stream is checked on devices.
mod common;

use common::*;
use nsh_core::prelude::{Size, px};
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn status(ui: &mut Headless, id: i64, duration: u64, ended: bool) -> Result<(), &'static str> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id,"phase": if ended {"ended"} else {"ready"}, "firstFrame":true,
            "durationMs":duration, "positionMs":duration-140, "foreground":true,
        }),
    )
    .map_err(|_| "status")
}

fn source(ui: &Headless) -> Result<(u64, bool, u64), &'static str> {
    let view = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "view")?
        .ok_or("native player")?;
    let item = view.props.get("source").ok_or("source")?;
    Ok((
        item["positionMs"].as_u64().ok_or("position")?,
        item["playing"].as_bool().ok_or("playing")?,
        item["expectedMs"].as_u64().ok_or("estimate")?,
    ))
}

#[test]
#[ignore = "resolves public interactive clips"]
fn choose_backtrack_and_ignore_late_end_events() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(false, true, true)?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV11t411n7EH?t=26");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let root = wait_media(&mut ui, 0)?;
    assert_eq!(source(&ui)?.0, 26000);
    assert!(ui.screen().id("id:download-open").is_err());
    status(&mut ui, root, 30000, false)?;
    assert!(ui.screen().id("id:story-panel").is_err());
    ui.send_host_event("giligili.shortcut", json!("f"))
        .map_err(|_| "full")?;
    ui.send_host_event("giligili.shortcut", json!("l"))
        .map_err(|_| "lock")?;
    expect(&mut ui, "id:locked-stage")?;
    status(&mut ui, root, 30000, true)?;
    expect(&mut ui, "id:story-row-3")?;
    assert!(ui.screen().id("id:locked-stage").is_err());
    for (w, h) in [(360., 720.), (420., 460.), (640., 340.), (960., 540.)] {
        ui.set_viewport(Size {
            width: px(w),
            height: px(h),
        })
        .map_err(|_| "resize")?;
        let rect = |name| {
            ui.screen()
                .layout(name)
                .ok()
                .flatten()
                .map(|item| item.bounds)
                .ok_or("bounds")
        };
        let frame = rect("id:player")?;
        let panel = rect("id:story-choices")?;
        assert!(
            frame.origin.x.0 + frame.size.width.0 <= panel.origin.x.0 + 1.
                || frame.origin.y.0 + frame.size.height.0 <= panel.origin.y.0 + 1.
        );
        assert!(rect("id:story-row-0")?.size.height.0 >= 44.);
    }
    key(&mut ui, "down")?;
    assert!(
        ui.screen()
            .accessibility_state("id:story-row-1")
            .is_ok_and(|s| s.selected)
    );
    key(&mut ui, "ok")?;
    key(&mut ui, "ok")?;
    let child = wait_media(&mut ui, root)?;
    assert_eq!(source(&ui)?, (0, true, 0));
    assert!(ui.screen().id("id:locked-stage").is_err());
    ui.send_host_event("giligili.shortcut", json!("f"))
        .map_err(|_| "return to details")?;
    status(&mut ui, root, 30000, true)?;
    assert!(ui.screen().id("id:story-panel").is_err());
    status(&mut ui, child, 14000, true)?;
    expect(&mut ui, "text:返回上次选择")?;
    ui.press("text:返回上次选择").map_err(|_| "backtrack")?;
    let back = wait_media(&mut ui, child)?;
    let (position, playing, expected) = source(&ui)?;
    assert!(!playing && expected > 0 && position > 28_000);
    key(&mut ui, "ok")?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":back, "phase":"ready", "firstFrame":true, "playing":true,
            "durationMs":30000, "positionMs":position, "foreground":true,
        }),
    )
    .map_err(|_| "late playback")?;
    status(&mut ui, back, 30000, false)?;
    expect(&mut ui, "id:story-panel")?;
    assert!(ui.screen().id("id:player-stage").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:story-row-1")
            .is_ok_and(|s| s.selected)
    );
    ui.press("id:story-row-0").map_err(|_| "new choice")?;
    let another = wait_media(&mut ui, back)?;
    assert_eq!(source(&ui)?, (0, true, 0));
    status(&mut ui, child, 14000, true)?;
    assert!(ui.screen().id("id:story-panel").is_err());
    assert_eq!(media_id(ui.screen()), Some(another));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail").is_err());
    Ok(())
}
