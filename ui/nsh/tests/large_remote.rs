mod common;
use common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn tv_rail_restores_focus_and_reaches_the_last_account_entry_on_short_screens() -> Result<(), String>
{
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
    check_rail_return(&mut ui)?;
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
    for step in ["right", "right", "right"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().accessibility_state("id:search-open")?.selected);
    key(&mut ui, "left")?;
    assert!(ui.screen().accessibility_state("id:mine-space")?.selected);
    for step in ["left", "left", "down"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().accessibility_state("id:mine-account")?.selected);
    ui.send_host_event("giligili.shortcut", serde_json::json!("secondary-r"))?;
    assert!(ui.screen().accessibility_state("id:mine-account")?.selected);
    key(&mut ui, "up")?;
    key(&mut ui, "up")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:search-input")?;
    for step in ["left", "left", "down"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().accessibility_state("id:rail-social")?.selected);
    assert!(!ui.screen().accessibility_state("id:search-back")?.selected);
    key(&mut ui, "back")?;
    assert!(ui.screen().accessibility_state("id:search-back")?.selected);
    key(&mut ui, "back")?;
    expect(&mut ui, "id:media-library")?;
    Ok(())
}

fn check_rail_return(ui: &mut nsh_testing::Headless) -> Result<(), String> {
    expect(ui, "id:side-rail")?;
    let bounds = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .layout(id)?
            .map(|layout| layout.bounds)
            .ok_or_else(|| format!("missing layout for {id}"))
    };
    let grid = bounds(ui, "id:videos")?;
    let rail = bounds(ui, "id:side-rail")?;
    key(ui, "up")?;
    key(ui, "left")?;
    key(ui, "down")?;
    assert!(ui.screen().accessibility_state("id:rail-social")?.selected);
    assert!(ui.shows("动态") && ui.shows("首页"));
    assert!(bounds(ui, "id:side-rail")?.size.width > rail.size.width);
    assert_eq!(bounds(ui, "id:videos")?, grid);
    key(ui, "back")?;
    assert_eq!(bounds(ui, "id:side-rail")?, rail);
    assert!(!ui.shows("首页"));
    key(ui, "right")?;
    assert!(ui.screen().accessibility_state("id:home-tab-1")?.selected);
    key(ui, "left")?;
    key(ui, "left")?;
    key(ui, "right")?;
    key(ui, "right")?;
    assert!(ui.screen().accessibility_state("id:home-tab-1")?.selected);
    key(ui, "ok")?;
    key(ui, "left")?;
    key(ui, "back")?;
    assert!(ui.screen().accessibility_state("id:home-tab-1")?.selected);
    key(ui, "back")?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    Ok(())
}
