use crate::common::*;

#[test]
fn tablet_uses_the_edited_rates_and_remembers_stream_defaults() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    ui.press("id:settings-viewing")?;
    open_setting(&mut ui, "id:settings-rates")?;
    let input = "id:settings-rates-input";
    ui.wait_for(input)?;
    for index in [0, 1, 3, 4, 7] {
        ui.press(&format!("id:rate-option-{index}"))?;
    }
    ui.type_text(input, "NaN")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入 0.25 到 4 之间的倍速")?;
    ui.clear(input)?;
    ui.type_text(input, "1.35")?;
    ui.press("id:rates-add")?;
    ui.wait_for("id:rate-option-4 >> text:1.35")?;
    ui.press("id:rates-save")?;
    ui.wait_for("id:settings-rates >> text:3 档")?;
    ui.press("id:settings-rate")?;
    ui.wait_for("id:setting-choice-1 >> text:1.35×")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-rate >> text:1.35×")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "load rate")?
            .rate_percent,
        135
    );
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "HEVC")?;
    ui.press("id:find-settings-codec")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:setting-choice-2 >> text:HEVC")?;
    ui.press("id:setting-choice-2")?;
    wait_selected(&mut ui, "id:settings-codec-option-2")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "load codec")?
            .preferred_codec,
        Some(app_core::streams::Codec::Hevc)
    );
    Ok(())
}
