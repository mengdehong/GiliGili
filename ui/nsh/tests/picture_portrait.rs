//! The public player resolves a real source. Only the decoder status is injected.
mod common;

use common::*;
use nsh_core::prelude::{Size, px};
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn bounds(ui: &Headless, id: &'static str) -> Result<(f32, f32), &'static str> {
    let rect = ui.screen().layout(id).ok().flatten().ok_or(id)?.bounds;
    Ok((rect.origin.y.0, rect.size.height.0))
}

fn resize(ui: &mut Headless, width: f32, height: f32) -> Result<(), &'static str> {
    ui.set_viewport(Size {
        width: px(width),
        height: px(height),
    })
    .map_err(|_| "viewport")
}

#[test]
#[ignore = "resolves a public guest video"]
fn portrait_stage_preserves_the_media_and_the_detail_tabs() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, true, false)?;
    resize(&mut ui, 410., 800.)?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1et411b73Z?p=2&t=44");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    let status = |ui: &mut Headless, width: u32, height: u32, ratio: f64| {
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id,"phase":if width > 0 {"ready"} else {"buffering"},
                "foreground":true,"firstFrame":true,"positionMs":44000,"durationMs":565799,
                "width":width,"height":height,"pixelRatio":ratio
            }),
        )
        .map_err(|_| "status")
    };
    let stage = |ui: &Headless| bounds(ui, "id:player").map(|(_, height)| height);
    status(&mut ui, 1920, 1080, 1.)?;
    let wide = stage(&ui)?;
    assert!((wide - 230.625).abs() < 1.);
    ui.send_host_event("giligili.shortcut", json!("shift-r"))
        .map_err(|_| "rotate")?;
    let tall = stage(&ui)?;
    assert!(tall > wide + 200.);
    let (tab, height) = bounds(&ui, "id:detail-tab-1")?;
    assert!(tab >= tall && tab + height < 800.);
    status(&mut ui, 0, 0, 0.)?;
    assert_eq!(stage(&ui)?, tall);
    ui.press("id:player-fit").map_err(|_| "menu")?;
    expect(&mut ui, "id:player-options")?;
    let (reset, _) = bounds(&ui, "id:player-choice-0")?;
    assert!(reset >= tab + 30., "reset={reset}, tab={tab}");
    ui.press("id:player-choice-0").map_err(|_| "reset")?;
    assert_eq!(stage(&ui)?, wide);
    status(&mut ui, 1080, 1920, 1.)?;
    assert_eq!(stage(&ui)?, tall);
    status(&mut ui, 1080, 1920, 3.2)?;
    assert_eq!(stage(&ui)?, wide);
    resize(&mut ui, 960., 540.)?;
    let side = stage(&ui)?;
    status(&mut ui, 1080, 1920, 1.)?;
    assert_eq!(stage(&ui)?, side);
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}
