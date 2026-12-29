mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "requires public suggestion endpoint"]
fn phone_suggestion_arrow_edits_and_row_submits() -> Result<(), String> {
    let (_private, mut ui) = guest_live_with_device(false, false, false, false, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(640.),
    })?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "绿光")?;
    ui.wait_for("id:search-complete-0")?;
    let arrow = ui.screen().layout("id:search-complete-0")?.unwrap().bounds;
    assert!(arrow.size.width.0 >= 44. && arrow.origin.x + arrow.size.width <= px(320.));
    let words = ui.screen().match_texts("id:search-suggestion-0")?;
    let word = words.first().ok_or("missing suggestion")?;
    assert!(!ui.screen().accessibility_state("id:search-query")?.selected);
    ui.press("id:search-complete-0")?;
    let value = ui.screen().input_text("id:search-input")?.unwrap();
    assert_ne!(value, "绿光");
    assert_eq!(value, word);
    ui.press("id:search-clear")?;
    ui.type_text("id:search-input", "绿光")?;
    ui.wait_for("id:search-suggestion-0")?;
    let words = ui.screen().match_texts("id:search-suggestion-0")?;
    ui.press("id:search-suggestion-0")?;
    ui.wait_for("id:search-categories")?;
    assert!(ui.shows(words.first().ok_or("missing submitted suggestion")?));
    Ok(())
}
