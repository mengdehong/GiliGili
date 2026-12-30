use crate::common::guest_with_device;
use mobile_client::comments::Control;
use nsh_core::{
    EventKind, EventPayload, PayloadValue,
    prelude::{Size, px},
};

#[test]
fn phone_numeric_editor_cancels_snaps_and_resets_without_moving_the_track() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-danmaku-options")?;
    let slider = "id:settings-dm-opacity >> role:adjustable";
    let readout = "id:settings-dm-opacity-value";
    let input = "id:settings-dm-opacity-input";
    let reset = "id:settings-danmaku-reset";
    let row_reset = "id:settings-dm-opacity-reset";
    let saved = || {
        mobile_client::load_preferences()
            .map(|p| Control::Opacity.slider_value(&p.danmaku))
            .map_err(|_| "read preferences")
    };
    ui.wait_for(readout)?;
    assert!(ui.screen().id(reset).is_err());
    assert!(ui.screen().id(row_reset).is_err());
    let track = ui.screen().layout(slider)?.ok_or(slider)?.bounds;
    let readout_bounds = ui.screen().layout(readout)?.ok_or(readout)?.bounds;
    for cancel in [true, false] {
        ui.press(readout)?;
        ui.wait_for(input)?;
        ui.clear(input)?;
        ui.type_text(input, "72")?;
        assert_eq!(saved()?, 100);
        if cancel {
            let field = ui.screen().id(input)?;
            ui.engine().control().dispatch_event(
                field,
                EventKind::KeyPress,
                EventPayload::Map(vec![("key", PayloadValue::Str("Escape".into()))]),
            );
            ui.wait_for(readout)?;
            assert_eq!(saved()?, 100);
        } else {
            ui.submit(input)?;
            ui.wait_for("id:settings-dm-opacity >> text:70%")?;
            assert_eq!(saved()?, 70);
        }
    }
    assert_eq!(track, ui.screen().layout(slider)?.ok_or(slider)?.bounds);
    assert_eq!(
        readout_bounds,
        ui.screen().layout(readout)?.ok_or(readout)?.bounds
    );
    assert!(ui.screen().id(row_reset).is_err());
    ui.press(reset)?;
    ui.wait_for("id:settings-dm-opacity >> text:100%")?;
    assert_eq!(saved()?, 100);
    assert!(ui.screen().id(reset).is_err());
    Ok(())
}
