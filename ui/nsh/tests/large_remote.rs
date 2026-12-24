mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn short_tv_rail_scrolls_to_the_last_account_entry() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(true, false, true, true, Some(540))?;
    for edge in ["id:rail-home", "id:rail-account"] {
        expect(&mut ui, edge)?;
        assert!(
            ui.screen()
                .layout(edge)?
                .is_some_and(|l| !l.hidden && !l.clipped),
            "{edge}"
        );
    }
    ui.set_viewport(Size {
        width: px(800.),
        height: px(375.),
    })?;
    expect(&mut ui, "id:side-rail")?;
    key(&mut ui, "left")?;
    for _ in 0..12 {
        if ui
            .screen()
            .accessibility_state("id:rail-account")
            .is_ok_and(|state| state.selected)
        {
            break;
        }
        key(&mut ui, "down")?;
    }
    ui.wait_until(
        "last destination fully in view",
        Duration::from_secs(2),
        |s| {
            s.layout("id:rail-account")
                .ok()
                .flatten()
                .is_some_and(|l| !l.clipped && !l.hidden)
                && s.accessibility_state("id:rail-account")
                    .is_ok_and(|a| a.selected)
        },
    )?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:media-library")?;
    key(&mut ui, "down")?;
    assert!(ui.screen().accessibility_state("id:mine-account")?.selected);
    ui.send_host_event("giligili.shortcut", serde_json::json!("secondary-r"))?;
    assert!(ui.screen().accessibility_state("id:mine-account")?.selected);
    key(&mut ui, "up")?;
    key(&mut ui, "up")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:search-input")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:media-library")?;
    Ok(())
}
