#[path = "common/card_widths.rs"]
mod card_widths;
mod common;
use card_widths::*;
use common::*;
use mobile_client::preferences::{CardDensity, CardList, Preferences};

#[test]
fn tablet_widths_have_separate_values_and_reset_to_the_selected_preset() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    appearance(&mut ui)?;
    ui.wait_for("id:settings-browse-width >> text:232 dp")?;
    ui.wait_for("id:settings-search-width >> text:260 dp")?;
    ui.press(BROWSE)?;
    ui.clear(INPUT)?;
    ui.type_text(INPUT, "521")?;
    ui.submit(INPUT)?;
    ui.wait_for("text:请输入 160 到 520 之间的整数。")?;
    ui.clear(INPUT)?;
    ui.type_text(INPUT, "520")?;
    ui.submit(INPUT)?;
    ui.wait_for("id:settings-density >> text:自定义")?;
    change(&mut ui, SEARCH, "160")?;
    let saved = Preferences::load().map_err(|_| "custom widths")?;
    assert_eq!(saved.card_width(CardList::Browse), 520);
    assert_eq!(saved.card_width(CardList::Search), 160);
    change(&mut ui, BROWSE, "")?;
    ui.wait_for("id:settings-browse-width >> text:232 dp")?;
    ui.wait_for("id:settings-search-width >> text:160 dp")?;
    ui.press("id:settings-density")?;
    ui.press("id:setting-choice-0")?;
    wait_selected(&mut ui, "id:settings-density-option-0")?;
    let saved = Preferences::load().map_err(|_| "preset widths")?;
    assert!(!saved.card_widths.custom());
    assert_eq!(saved.card_density, CardDensity::Compact);
    Ok(())
}
