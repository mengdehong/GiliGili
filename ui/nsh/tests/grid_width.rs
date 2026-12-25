mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::{DragOptions, Screen, TouchAction, TouchPointer};
use std::time::Duration;

fn edges(screen: &Screen) -> Result<(f32, f32), String> {
    let center = |id: &str| -> Result<f32, String> {
        let b = screen.layout(id)?.ok_or_else(|| id.to_owned())?.bounds;
        Ok(b.origin.x.0 + b.size.width.0 / 2.)
    };
    Ok((center("id:grid-left")?, center("id:grid-right")?))
}

#[test]
fn tablet_resizes_about_center_and_keeps_the_preferred_width() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:side-rail")?;
    let size = |w| Size {
        width: px(w),
        height: px(800.),
    };
    ui.set_viewport(size(1280.))?;
    let check_alignment = |screen: &Screen| -> Result<(), String> {
        let (left, right) = edges(screen)?;
        let first = screen.layout("id:home-tab-0")?.ok_or("first tab")?.bounds;
        let last = screen.layout("id:home-tab-4")?.ok_or("last tab")?.bounds;
        assert!((first.origin.x.0 + last.origin.x.0 + last.size.width.0 - 1280.).abs() <= 4.);
        let rail = screen.layout("id:side-rail")?.ok_or("rail")?.bounds;
        assert!((left + right - 1280. - rail.size.width.0).abs() <= 2.);
        Ok(())
    };
    check_alignment(ui.screen())?;
    let initial = edges(ui.screen())?;
    assert_eq!(ui.screen().count("id:resize-grip")?, 0);
    ui.drag_and_hold(
        "id:grid-left",
        point(px(100.), px(1.)),
        DragOptions::default(),
    )?;
    let target = (initial.0 + 100., initial.1 - 100.);
    ui.wait_until("grid drag preview", Duration::from_secs(1), |screen| {
        edges(screen).is_ok_and(|bounds| bounds == target)
    })?;
    assert_eq!(ui.screen().count("id:resize-grip")?, 1);
    assert!(ui.screen().id("id:grid-width-preview").is_ok());
    ui.drop_held()?;
    assert_eq!(ui.screen().count("id:resize-grip")?, 0);
    check_alignment(ui.screen())?;
    let fixed = edges(ui.screen())?;
    ui.wait(Duration::from_millis(180))?;
    assert_eq!(edges(ui.screen())?, fixed);
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    ui.set_viewport(size(540.))?;
    assert!(edges(ui.screen())?.1 < 540.);
    ui.set_viewport(size(1280.))?;
    assert_eq!(edges(ui.screen())?, fixed);
    let down = TouchAction::Down {
        target: "id:grid-right".into(),
        position: None,
    };
    ui.touch(&[TouchPointer::new(
        1,
        vec![
            down.clone(),
            TouchAction::Move {
                position: point(px(810.), px(200.)),
            },
            TouchAction::Cancel,
        ],
    )])?;
    assert_eq!(edges(ui.screen())?, fixed);
    ui.touch(&[TouchPointer::new(
        1,
        vec![down.clone(), TouchAction::Up, down, TouchAction::Up],
    )])?;
    assert_eq!(edges(ui.screen())?, initial);
    ui.drag(
        "id:grid-right",
        point(px(140.), px(0.)),
        DragOptions::default(),
    )?;
    assert!(edges(ui.screen())?.1 > initial.1);
    Ok(())
}
