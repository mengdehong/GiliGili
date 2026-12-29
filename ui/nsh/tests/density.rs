//! The same guest card should remain selected and fully visible across
//! a density edit, rotation and a split-screen sized viewport.
mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use nsh_testing::{Headless, Screen};
use serde_json::json;
use std::time::Duration;

const CARD: &str = "id:video-card-8";

fn selected(screen: &Screen) -> Option<(String, f32)> {
    let layout = screen.layout(CARD).ok()??;
    if layout.hidden || layout.clipped || !screen.accessibility_state(CARD).ok()?.selected {
        return None;
    }
    let title = screen.accessibility(Some(CARD)).ok()??.label?;
    Some((title, layout.bounds.size.width.0))
}

fn adjust(ui: &mut Headless, keys: &[&'static str]) -> Result<(), &'static str> {
    ui.send_host_event("giligili.shortcut", json!("secondary-,"))
        .map_err(|_| "settings")?;
    expect(ui, "id:settings-cat-1")?;
    ui.press("id:settings-cat-1").map_err(|_| "appearance")?;
    open_setting(ui, "id:settings-density")?;
    expect(ui, "id:settings-picker")?;
    for direction in keys {
        key(ui, direction)?;
    }
    key(ui, "ok")?;
    ui.wait_until("saved", Duration::from_secs(3), |s| {
        s.id("id:settings-picker").is_err() && s.id("text:已保存").is_ok()
    })
    .map_err(|_| "save")?;
    key(ui, "back")
}

#[test]
#[ignore = "uses the public guest catalog"]
fn selected_card_stays_in_view_when_columns_change() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:video-card-0")?;
    for direction in ["right", "right", "down", "down"] {
        key(&mut ui, direction)?;
    }
    ui.wait_until("card", Duration::from_secs(3), |s| selected(s).is_some())
        .map_err(|_| "original focus")?;
    let (title, initial) = selected(ui.screen()).ok_or("initial selection")?;
    if title.is_empty() || (initial - 242.).abs() > 1. {
        return Err("standard card width");
    }
    adjust(&mut ui, &["up"])?;
    ui.wait_until("compact", Duration::from_secs(3), |s| {
        selected(s).is_some_and(|(item, width)| item == title && width < initial)
    })
    .map_err(|_| "compact focus")?;
    adjust(&mut ui, &["down", "down"])?;
    ui.wait_until("spacious", Duration::from_secs(3), |s| {
        selected(s).is_some_and(|(item, width)| item == title && width > initial)
    })
    .map_err(|_| "spacious focus")?;
    let three_columns = (960. - 56. - 2. * 24. - 2. * 16.) / 3. + 10.;
    for (width, height, expected) in [
        (410., 800., 288.),
        (1280., 800., 288.),
        (960., 540., three_columns),
    ] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })
        .map_err(|_| "viewport")?;
        ui.wait_until("reflow", Duration::from_secs(3), |s| {
            selected(s).is_some_and(|(item, w)| item == title && (expected - w).abs() <= 1.)
        })
        .map_err(|_| "resized focus")?;
    }
    Ok(())
}
