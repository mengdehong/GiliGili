//! Exercise both input paths after NSH has reassigned the original cells.
//! A highlighted row, its action and its accessible state must still agree.
mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use nsh_testing::Headless;
use std::time::Duration;

fn focused(ui: &mut Headless, id: &'static str) -> Result<(), &'static str> {
    ui.wait_until("visible selection", Duration::from_secs(2), |s| {
        s.accessibility_state(id).is_ok_and(|a| a.selected)
            && s.layout(id)
                .ok()
                .flatten()
                .is_some_and(|l| !l.clipped && !l.hidden)
    })
    .map_err(|_| id)
}

#[test]
fn remote_and_touch_after_many_rows() -> Result<(), &'static str> {
    let (_private, mut ui) = guest()?;
    expect(&mut ui, "id:rail-settings")?;
    ui.press("id:rail-settings").map_err(|_| "settings")?;
    expect(&mut ui, "id:settings")?;
    ui.set_viewport(Size {
        width: px(960.),
        height: px(360.),
    })
    .map_err(|_| "resize")?;
    // Switch to Subtitles category, verify recycled rows, then verify Danmaku & Playback.
    ui.press("id:settings-cat-2").map_err(|_| "danmaku cat")?;
    for _ in 0..40 {
        if ui
            .screen()
            .accessibility_state("id:settings-caption-position")
            .is_ok_and(|state| state.selected)
        {
            break;
        }
        key(&mut ui, "down")?;
    }
    focused(&mut ui, "id:settings-caption-position")?;
    ui.press("id:settings-caption-position")
        .map_err(|_| "tap recycled position")?;
    expect(&mut ui, "id:settings-picker")?;
    expect(&mut ui, "text:上移")?;
    key(&mut ui, "back")?;
    key(&mut ui, "down")?;
    focused(&mut ui, "id:settings-caption-scale")?;
    ui.press("id:settings-cat-0").map_err(|_| "playback cat")?;
    key(&mut ui, "down")?;
    focused(&mut ui, "id:settings-muted")?;
    open_setting(&mut ui, "id:settings-rate")?;
    expect(&mut ui, "id:settings-picker")?;
    for _ in 0..8 {
        key(&mut ui, "down")?;
    }
    let choice = "id:setting-choice-8";
    focused(&mut ui, choice)?;
    assert!(
        ui.screen()
            .matches("id:setting-choice-8 >> text:3.00×")
            .map_err(|_| "last rate")?
    );
    ui.press(choice).map_err(|_| "rate")?;
    ui.wait_until("changed", Duration::from_secs(3), |s| {
        s.id("id:settings-picker").is_err()
            && s.matches("id:settings-rate >> text:3.00×").unwrap_or(false)
    })
    .map_err(|_| "incorrect saved speed")?;
    Ok(())
}
