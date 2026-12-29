use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_appearance_swatches_stack_and_fullscreen_caption_readout_fits_at_411dp()
-> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, true, Some(411))?;
    ui.set_viewport(Size {
        width: px(411.),
        height: px(891.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings")?;

    ui.wait_for("id:settings-cat-1")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-light-theme-option-0")?;
    ui.wait_for("id:settings-dark-theme-option-0")?;

    for id in [
        "id:settings-mode",
        "id:settings-color-source",
        "id:settings-density",
    ] {
        let row = ui.screen().layout(id)?.ok_or(id)?;
        assert!(
            row.bounds.size.height.0 <= 64.,
            "expected {id} to remain 1-row, got height {}",
            row.bounds.size.height.0
        );
    }

    let day_row = ui
        .screen()
        .layout("id:settings-light-theme")?
        .ok_or("missing day theme row")?;
    let day_title = ui
        .screen()
        .layout("id:settings-light-theme >> text:浅色主题")?
        .ok_or("missing day theme title")?;
    let day0 = ui
        .screen()
        .layout("id:settings-light-theme-option-0")?
        .ok_or("missing day option 0")?;
    let day1 = ui
        .screen()
        .layout("id:settings-light-theme-option-1")?
        .ok_or("missing day option 1")?;
    let day2 = ui
        .screen()
        .layout("id:settings-light-theme-option-2")?
        .ok_or("missing day option 2")?;
    assert!(
        day_row.bounds.size.height.0 > 72.,
        "expected day theme stacked, got height {}",
        day_row.bounds.size.height.0
    );
    assert!(
        day0.bounds.origin.y.0 > day_title.bounds.origin.y.0 + 10.,
        "expected day options below title"
    );
    assert!(
        !day_title.clipped && day_title.bounds.size.width.0 >= 28.,
        "expected untruncated day theme title, got width {} clipped {}",
        day_title.bounds.size.width.0,
        day_title.clipped
    );
    assert!((day0.bounds.size.width.0 - day1.bounds.size.width.0).abs() < 2.);
    assert!(day0.bounds.size.height.0 >= ui_nsh::tokens::MIN_TOUCH_TARGET);
    assert!(day2.bounds.origin.y.0 >= day0.bounds.origin.y.0 + day0.bounds.size.height.0);

    let night_row = ui
        .screen()
        .layout("id:settings-dark-theme")?
        .ok_or("missing night theme row")?;
    let night_title = ui
        .screen()
        .layout("id:settings-dark-theme >> text:深色主题")?
        .ok_or("missing night theme title")?;
    let night0 = ui
        .screen()
        .layout("id:settings-dark-theme-option-0")?
        .ok_or("missing night option 0")?;
    let night1 = ui
        .screen()
        .layout("id:settings-dark-theme-option-1")?
        .ok_or("missing night option 1")?;
    let night2 = ui
        .screen()
        .layout("id:settings-dark-theme-option-2")?
        .ok_or("missing night option 2")?;
    assert!(
        night_row.bounds.size.height.0 > 72.,
        "expected night theme stacked, got height {}",
        night_row.bounds.size.height.0
    );
    assert!(
        night0.bounds.origin.y.0 > night_title.bounds.origin.y.0 + 10.,
        "expected night options below title"
    );
    assert!(
        !night_title.clipped && night_title.bounds.size.width.0 >= 28.,
        "expected untruncated night theme title, got width {} clipped {}",
        night_title.bounds.size.width.0,
        night_title.clipped
    );
    assert!((night0.bounds.origin.y.0 - night1.bounds.origin.y.0).abs() < 2.);
    assert!((night1.bounds.origin.y.0 - night2.bounds.origin.y.0).abs() < 2.);
    assert!((night0.bounds.size.width.0 - night1.bounds.size.width.0).abs() < 2.);
    assert!((night1.bounds.size.width.0 - night2.bounds.size.width.0).abs() < 2.);
    assert!(
        night1.bounds.size.width.0 >= 110.,
        "expected 纯黑（OLED） option wide enough without clipping, got {}",
        night1.bounds.size.width.0
    );

    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-caption-style")?;
    ui.press("id:settings-caption-style")?;
    ui.wait_for("id:settings-caption-fullscreen-scale")?;

    let fs_row = ui
        .screen()
        .layout("id:settings-caption-fullscreen-scale")?
        .ok_or("missing fullscreen caption scale row")?;
    assert!(
        fs_row.bounds.size.height.0 <= 64.,
        "expected 1-row fullscreen caption scale slider, got height {}",
        fs_row.bounds.size.height.0
    );
    let readout_box = ui
        .screen()
        .layout("id:settings-caption-fullscreen-scale >> id:settings-slider-readout")?
        .ok_or("missing fullscreen caption slider readout box")?;
    assert!(
        readout_box.bounds.size.width.0 >= 58.,
        "expected slider readout width >= 58dp, got {}",
        readout_box.bounds.size.width.0
    );
    let readout_text = ui
        .screen()
        .layout("id:settings-caption-fullscreen-scale >> text:跟随窗口")?
        .ok_or("missing 跟随窗口 slider readout text")?;
    assert!(!readout_text.clipped, "expected 跟随窗口 readout unclipped");

    ui.set_viewport(Size {
        width: px(891.),
        height: px(411.),
    })?;
    ui.set_environment("landscape cutout", |env| {
        env.safe_area.left = px(48.);
        env.safe_area.right = px(16.);
    })?;
    let bar = ui
        .screen()
        .layout("id:settings-phone-categories")?
        .ok_or("phone categories")?
        .bounds;
    assert!(bar.origin.x.0 >= 48.);
    assert!(bar.origin.x.0 + bar.size.width.0 <= 891. - 16.);
    wait_selected(&mut ui, "id:settings-viewing")?;
    ui.wait_for("id:caption-settings")?;
    Ok(())
}
