use crate::common::*;
use mobile_client::preferences::appearance::{AccentChoice, AppearanceMode};
use nsh_core::prelude::{Size, px};
use std::time::Duration;
use ui_model::design::theme::LightTheme;

#[test]
fn changing_appearance_recolors_the_open_page_and_existing_navigation() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-1")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-mode")?;
    let color = |screen: &nsh_testing::Screen, id: &str| {
        screen
            .view_style(id)
            .ok()
            .flatten()?
            .background_color
            .map(|c| c >> 8)
    };
    assert_eq!(
        color(ui.screen(), "id:settings"),
        Some(ui_model::design::BG)
    );
    assert_eq!(
        color(ui.screen(), "id:side-rail"),
        Some(ui_model::design::CHROME)
    );
    ui.wait_for("id:settings-mode-option-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-mode-option-2")?
            .selected
    );
    ui.press("id:settings-mode-option-1")?;
    let (glacier, _) = LightTheme::Glacier.palette();
    ui.wait_until("recolor settings and rail", Duration::from_secs(3), |s| {
        color(s, "id:settings") == Some(glacier.background)
            && color(s, "id:side-rail") == Some(glacier.chrome)
    })?;
    assert!(ui.screen().id("id:settings-picker").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:settings-mode-option-1")?
            .selected
    );
    assert!(ui.screen().id("id:settings-text-size-reset").is_err());
    ui.press("id:settings-text-size-value")?;
    ui.wait_for("id:settings-text-size-input")?;
    ui.type_text("id:settings-text-size-input", "106")?;
    ui.submit("id:settings-text-size-input")?;
    ui.wait_for("id:settings-text-size >> text:105%")?;
    ui.press("id:settings-text-size-reset")?;
    ui.wait_for("id:settings-text-size >> text:跟随系统")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "appearance")?
            .appearance
            .font_scale,
        None
    );
    ui.press("id:settings-light-theme")?;
    ui.press("id:setting-choice-3")?;
    let (mint, _) = LightTheme::Mint.palette();
    ui.wait_until("mint", Duration::from_secs(3), |s| {
        color(s, "id:settings") == Some(mint.background)
            && color(s, "id:side-rail") == Some(mint.chrome)
    })?;
    ui.press("id:settings-accent")?;
    ui.press("id:setting-choice-3")?;
    ui.wait_for("id:settings-accent >> text:樱粉")?;
    let saved = mobile_client::load_preferences()
        .map_err(|_| "appearance")?
        .appearance;
    assert_eq!(saved.mode, AppearanceMode::Light);
    assert_eq!(saved.light, LightTheme::Mint);
    assert_eq!(saved.accent, AccentChoice::Rose);
    ui.set_viewport(Size {
        width: px(390.),
        height: px(900.),
    })?;
    ui.wait_for("id:settings-mode >> text:浅色")?;
    wait_selected(&mut ui, "id:settings-mode-option-1")?;
    ui.press("id:settings-mode")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_until("restore dark mode", Duration::from_secs(3), |s| {
        color(s, "id:settings") == Some(ui_model::design::BG)
    })?;
    ui.set_viewport(Size {
        width: px(960.),
        height: px(650.),
    })?;
    ui.wait_for("id:settings-mode-option-2")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-mode-option-2")?
            .selected
    );
    assert!(ui.screen().id("id:settings-cat-1").is_ok());
    Ok(())
}
