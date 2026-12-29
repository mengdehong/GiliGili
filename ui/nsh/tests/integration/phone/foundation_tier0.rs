use crate::common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn phone_settings_align_compact_rows_inline_hold_and_speed_grid() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, true, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    ui.wait_for("id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings")?;

    let cat_bar = ui
        .screen()
        .layout("id:settings-phone-categories")?
        .ok_or("missing phone category bar")?;
    assert_eq!(cat_bar.bounds.size.width.0, 360.);

    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    ui.wait_for("id:settings-cat-0")?;
    ui.wait_for("id:settings-hold-option-0")?;

    let sub0 = ui
        .screen()
        .layout("id:settings-cat-0")?
        .ok_or("missing playback subtab")?;
    let sub1 = ui
        .screen()
        .layout("id:settings-cat-2")?
        .ok_or("missing danmaku subtab")?;
    assert!((sub0.bounds.size.width.0 - sub1.bounds.size.width.0).abs() < 2.);

    assert!(
        ui.screen()
            .matches("id:settings-hold-option-0 >> text:1.5×")?
    );
    assert!(
        ui.screen()
            .matches("id:settings-hold-option-1 >> text:2×")?
    );
    assert!(
        ui.screen()
            .matches("id:settings-hold-option-2 >> text:3×")?
    );
    assert!(ui.screen().id("id:settings-hold-option-3").is_err());
    assert!(
        ui.screen()
            .matches("id:settings-skip-option-2 >> text:15 秒")?
    );
    assert!(ui.screen().id("id:settings-skip-option-3").is_err());

    let hold_row = ui
        .screen()
        .layout("id:settings-hold")?
        .ok_or("missing hold row")?;
    assert!(
        hold_row.bounds.size.height.0 <= 64.,
        "expected 1-row hold control, got height {}",
        hold_row.bounds.size.height.0
    );

    ui.press("id:settings-engine")?;
    ui.wait_for("id:settings-codec")?;
    let codec_row = ui
        .screen()
        .layout("id:settings-codec")?
        .ok_or("missing codec row")?;
    assert!(
        codec_row.bounds.size.height.0 <= 64.,
        "expected 1-row codec control, got height {}",
        codec_row.bounds.size.height.0
    );
    assert!(
        ui.screen()
            .matches("id:settings-codec-option-0 >> text:自动")?
    );

    ui.back()?;
    ui.wait_for("id:settings-hold-option-2")?;
    ui.press("id:settings-hold-option-2")?;
    wait_selected(&mut ui, "id:settings-hold-option-2")?;

    ui.press("id:settings-rate")?;
    ui.wait_for("id:settings-picker")?;
    ui.wait_for("id:setting-choice-grid")?;
    assert!(ui.screen().matches("id:setting-choice-0 >> text:0.5×")?);
    assert!(ui.screen().matches("id:setting-choice-2 >> text:1×")?);
    assert!(ui.screen().matches("id:setting-choice-5 >> text:2×")?);
    assert!(ui.screen().matches("id:setting-choice-6 >> text:3×")?);
    assert!(ui.screen().id("id:setting-choice-7").is_err());

    ui.press("id:setting-choice-5")?;
    ui.wait_until("rate saved", Duration::from_secs(3), |s| {
        s.id("id:settings-picker").is_err()
            && s.matches("id:settings-rate >> text:2×").unwrap_or(false)
    })?;

    ui.press("id:settings-rates")?;
    ui.wait_for("id:rate-option-grid")?;
    let mut rows = Vec::new();
    for (index, label) in ["0.5", "0.75", "1", "1.25", "1.5", "2", "2.5", "3"]
        .iter()
        .enumerate()
    {
        let id = format!("id:rate-option-{index}");
        assert!(ui.screen().matches(&format!("{id} >> text:{label}"))?);
        let y = ui.screen().layout(&id)?.ok_or("rate")?.bounds.origin.y;
        if index % 4 == 0 {
            rows.push(y);
        }
        assert_eq!(y, rows[index / 4]);
    }
    assert!(rows[1] > rows[0]);
    assert!(ui.screen().id("id:rate-option-8").is_err());
    for id in [
        "id:rate-option-7",
        "id:settings-rates-input",
        "id:rates-save",
    ] {
        let item = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!item.clipped && !item.hidden, "{id}");
    }
    ui.press("id:rate-option-5")?;
    ui.press("id:rates-save")?;
    ui.wait_for("id:settings-rate >> text:1×")?;
    ui.wait_for("id:settings-rates >> text:6 档")?;
    ui.press("id:settings-rates")?;
    ui.wait_for("id:rates-reset")?;
    ui.press("id:rates-reset")?;
    wait_selected(&mut ui, "id:rate-option-5")?;
    ui.press("id:rates-save")?;
    ui.wait_for("id:settings-rates >> text:7 档")?;

    ui.press("id:settings-cat-2")?;
    ui.wait_for("id:settings-dm-opacity")?;
    let opacity_row = ui
        .screen()
        .layout("id:settings-dm-opacity")?
        .ok_or("missing dm opacity row")?;
    assert!(
        opacity_row.bounds.size.height.0 <= 64.,
        "expected 1-row compact slider, got height {}",
        opacity_row.bounds.size.height.0
    );

    Ok(())
}
