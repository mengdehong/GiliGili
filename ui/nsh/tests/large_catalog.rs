mod common;
use common::*;

#[test]
#[ignore = "uses public weekly issues, schedules and film filters"]
fn toolbar_and_in_page_choices_restore_the_selected_query() -> Result<(), String> {
    let (_guest, mut ui) = guest()?;
    expect(&mut ui, "id:home-tab-3")?;
    ui.press("id:home-tab-3")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:weekly-issue")?;
    expect(&mut ui, "id:section-options")?;
    assert!(ui.screen().id("id:weekly-search").is_err());
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(!ui.screen().accessibility_state("id:week-next")?.disabled);
    ui.press("id:week-next")?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(ui.screen().accessibility_state("id:week-next")?.disabled);
    ui.press("id:rail-anime")?;
    ui.press("id:channel-option-2")?;
    expect(&mut ui, "id:schedule-0")?;
    ui.press("id:schedule-0")?;
    assert!(ui.screen().accessibility_state("id:schedule-0")?.selected);
    ui.press("id:channel-option-0")?;
    ui.press("id:channel-option-2")?;
    assert!(ui.screen().accessibility_state("id:schedule-0")?.selected);
    ui.press("id:rail-film")?;
    ui.press("id:channel-option-2")?;
    expect(&mut ui, "id:pgc-filter-0")?;
    ui.press("id:pgc-sort")?;
    expect(&mut ui, "id:section-options")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:pgc-reset").is_err());
    assert!(ui.screen().accessibility_state("id:pgc-sort")?.selected);
    ui.press("id:pgc-filter-0")?;
    expect(&mut ui, "id:section-options")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:pgc-reset")?;
    ui.press("id:pgc-reset")?;
    assert!(ui.screen().id("id:pgc-reset").is_err());
    assert!(ui.screen().accessibility_state("id:pgc-sort")?.selected);
    Ok(())
}
