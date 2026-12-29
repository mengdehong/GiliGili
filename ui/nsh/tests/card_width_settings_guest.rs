#[path = "common/card_widths.rs"]
mod card_widths;
mod common;
use card_widths::*;
use common::*;
use nsh_core::prelude::{Size, px};
use nsh_testing::Headless;
use std::time::Duration;

#[test]
#[ignore = "compares guest feed and search result geometry across layout changes"]
fn tablet_widths_reflow_loaded_cards_and_respect_split_screen() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    let width = |ui: &mut Headless, min: f32, max: f32| {
        ui.wait_until("visible card width", Duration::from_secs(15), |s| {
            s.layout("id:video-card-0")
                .ok()
                .flatten()
                .is_some_and(|node| !node.hidden && (min..=max).contains(&node.bounds.size.width.0))
        })
    };
    width(&mut ui, 180., 420.)?;
    appearance(&mut ui)?;
    change(&mut ui, BROWSE, "520")?;
    change(&mut ui, SEARCH, "160")?;
    key(&mut ui, "back")?;
    width(&mut ui, 700., 960.)?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(700.),
    })?;
    width(&mut ui, 200., 390.)?;
    ui.set_viewport(Size {
        width: px(960.),
        height: px(700.),
    })?;
    width(&mut ui, 700., 960.)?;
    ui.press("id:search-open")?;
    ui.type_text("id:search-input", "Rust")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    width(&mut ui, 150., 260.)?;
    Ok(())
}
