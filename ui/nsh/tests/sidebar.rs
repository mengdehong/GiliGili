mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::{DragOptions, Headless, TouchAction, TouchPointer};
use std::time::Duration;

fn rail(ui: &Headless) -> Result<f32, String> {
    Ok(ui
        .screen()
        .layout("id:side-rail")?
        .ok_or("missing rail")?
        .bounds
        .size
        .width
        .0)
}

#[test]
fn rail_previews_collapses_and_restores_across_split_screen() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    ui.wait_for("id:side-rail")?;
    assert_eq!(rail(&ui)?, 56.);
    ui.drag_and_hold(
        "id:sidebar-divider",
        point(px(24.), px(0.)),
        DragOptions::default(),
    )?;
    let home = ui.screen().layout("id:rail-home")?.unwrap().bounds;
    let divider = ui.screen().layout("id:sidebar-divider")?.unwrap().bounds;
    assert_eq!(divider.center().x.0, rail(&ui)?);
    assert!(divider.origin.x >= home.right());
    assert_eq!(home.size.width.0, rail(&ui)? - 16.);
    assert_eq!(home.size.height.0, 38.);
    ui.drop_held()?;
    assert_eq!(rail(&ui)?, 104.);
    ui.drag(
        "id:sidebar-divider",
        point(px(-48.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(rail(&ui)?, 56.);
    ui.drag_and_hold(
        "id:sidebar-divider",
        point(px(70.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(rail(&ui)?, 126.);
    ui.drop_held()?;
    ui.wait_until("rail width persisted", Duration::from_secs(2), |s| {
        s.layout("id:side-rail")
            .ok()
            .flatten()
            .is_some_and(|l| (l.bounds.size.width.0 - 126.).abs() < 1.)
            && mobile_client::preferences::Preferences::load()
                .is_ok_and(|p| p.sidebars.navigation == Some(126))
    })?;
    assert_eq!(rail(&ui)?, 126.);
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-autoplay")?;
    assert_eq!(rail(&ui)?, 126.);
    for (width, expected) in [(550., 110.), (390., 56.), (960., 126.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(700.),
        })?;
        assert_eq!(rail(&ui)?, expected);
        let account = ui
            .screen()
            .layout("id:rail-account")?
            .ok_or("account")?
            .bounds;
        let (button, inset) = if expected == 56. {
            (40., 16.)
        } else {
            (36., 12.)
        };
        assert_eq!(account.size.height.0, button);
        assert_eq!(account.origin.y.0 + button, 700. - inset);
    }
    ui.set_viewport(Size {
        width: px(1080.),
        height: px(700.),
    })?;
    let viewing = "id:settings-viewing";
    let tab = ui.screen().layout(viewing)?.ok_or(viewing)?;
    ui.drag(
        "id:sidebar-divider",
        point(px(-60.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(rail(&ui)?, 56.);
    let category = ui.screen().layout(viewing)?.ok_or(viewing)?;
    assert!(!category.hidden && !category.clipped);
    assert_eq!(category.bounds.origin.y, tab.bounds.origin.y);
    assert!(ui.screen().id("id:settings-account").is_err());
    wait_selected(&mut ui, viewing)?;
    ui.press("id:rail-home")?;
    assert_eq!(rail(&ui)?, 56.);
    let down = TouchAction::Down {
        target: "id:sidebar-divider".into(),
        position: None,
    };
    ui.touch(&[TouchPointer::new(
        1,
        vec![
            down.clone(),
            TouchAction::Move {
                position: point(px(90.), px(100.)),
            },
            TouchAction::Cancel,
        ],
    )])?;
    assert_eq!(rail(&ui)?, 56.);
    ui.touch(&[TouchPointer::new(
        1,
        vec![down.clone(), TouchAction::Up, down, TouchAction::Up],
    )])?;
    assert_eq!(rail(&ui)?, 110.);
    ui.drag_and_hold(
        "id:sidebar-divider",
        point(px(32.), px(0.)),
        DragOptions::default(),
    )?;
    assert_eq!(rail(&ui)?, 142.);
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.drop_held()?;
    assert_eq!(rail(&ui)?, 110.);
    Ok(())
}
