use crate::common::guest_with_device;
use mobile_client::comments::Control;
use nsh_core::{
    EventKind, EventPayload, PayloadValue,
    geometry::{Axis, point},
    prelude::{Size, px},
};
use nsh_testing::{DragOptions, TouchAction, TouchPointer};
use std::time::Duration;

const SLIDER: &str = "id:settings-dm-weight >> role:adjustable";

fn saved_level() -> Result<u16, String> {
    let settings = mobile_client::load_preferences().map_err(|_| "cannot read preferences")?;
    Ok(Control::Weight.slider_value(&settings.danmaku))
}

#[test]
fn cloud_scale_previews_then_saves_and_remains_adjustable_after_rotation() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size::new(px(320.), px(900.)))?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-danmaku-options")?;
    ui.wait_for(SLIDER)?;
    let slider = ui.screen().layout(SLIDER)?.ok_or(SLIDER)?;
    assert!(!slider.clipped && slider.bounds.size.height.0 >= ui_nsh::tokens::MIN_TOUCH_TARGET);
    assert_eq!(
        ui.screen().accessibility_orientation(SLIDER)?,
        Some(Axis::Horizontal)
    );
    let tick = |i| {
        ui.screen()
            .layout(&format!("id:settings-level-{i}"))?
            .map(|v| v.bounds)
            .ok_or_else(|| format!("missing tick {i}"))
    };
    let major = tick(3)?;
    let minor = tick(4)?;
    let last = tick(11)?;
    let axis = ui
        .screen()
        .layout("id:settings-level-axis")?
        .ok_or("axis")?
        .bounds;
    assert!(major.size.height > minor.size.height);
    for marker in [major, minor, last] {
        assert!((marker.center().y.0 - axis.center().y.0).abs() < 1.);
    }
    assert!(last.right() <= slider.bounds.right());
    let dx = last.center().x - slider.bounds.center().x;
    ui.drag_and_hold(SLIDER, point(dx, px(0.)), DragOptions::default())?;
    ui.wait_for("id:settings-dm-weight >> text:11 级")?;
    assert_eq!(saved_level()?, 0);
    ui.drop_held()?;
    ui.wait_until("level saved", Duration::from_secs(4), |_| {
        saved_level() == Ok(11)
    })?;
    ui.set_viewport(Size::new(px(960.), px(800.)))?;
    ui.wait_for("id:settings-dm-weight >> text:11 级")?;
    ui.touch(&[TouchPointer::new(
        1,
        vec![TouchAction::Down {
            target: SLIDER.into(),
            position: Some(point(px(1.), px(20.))),
        }],
    )])?;
    ui.wait_for("id:settings-dm-weight >> text:关闭")?;
    ui.touch(&[TouchPointer::new(1, vec![TouchAction::Cancel])])?;
    ui.wait_for("id:settings-dm-weight >> text:11 级")?;
    assert_eq!(saved_level()?, 11);
    let target = ui.screen().id(SLIDER)?;
    ui.engine().control().dispatch_event(
        target,
        EventKind::AccessibilityAction,
        EventPayload::Map(vec![("actionName", PayloadValue::Str("decrement".into()))]),
    );
    ui.wait_until("accessibility step saved", Duration::from_secs(4), |_| {
        saved_level() == Ok(10)
    })?;
    ui.wait_for("id:settings-dm-weight >> text:10 级")?;
    let width = ui.screen().layout(SLIDER)?.ok_or(SLIDER)?.bounds.size.width;
    let input = "id:settings-dm-weight-input";
    for (before, typed, expected, label) in [("10", "0", 0, "关闭"), ("0", "15", 11, "11 级")] {
        ui.press("id:settings-dm-weight-value")?;
        ui.wait_for(input)?;
        assert_eq!(ui.screen().input_text(input)?, Some(before));
        ui.clear(input)?;
        ui.type_text(input, typed)?;
        ui.submit(input)?;
        ui.wait_for(&format!("id:settings-dm-weight >> text:{label}"))?;
        assert_eq!(saved_level()?, expected);
        assert_eq!(
            ui.screen().layout(SLIDER)?.ok_or(SLIDER)?.bounds.size.width,
            width
        );
    }
    Ok(())
}
