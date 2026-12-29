mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "loads public weekly issues"]
fn tablet_weekly_popover_filters_by_issue_and_restores_the_trigger() -> Result<(), String> {
    let (_guest, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:home-tab-3")?;
    ui.press("id:home-tab-3")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:weekly-issue")?;
    expect(&mut ui, "id:weekly-search")?;
    key(&mut ui, "down")?;
    assert!(!ui.screen().accessibility_state("id:video-card-0")?.selected);
    key(&mut ui, "back")?;
    assert!(ui.screen().accessibility_state("id:weekly-issue")?.selected);
    key(&mut ui, "ok")?;
    ui.wait_for("id:weekly-search")?;
    assert!(!ui.screen().accessibility_state("id:weekly-issue")?.selected);
    ui.type_text("id:weekly-search", "not-an-issue-0000000000")?;
    ui.wait_for("text:未找到匹配的期数")?;
    ui.press("id:weekly-reset")?;
    ui.type_text("id:weekly-search", "第 13 期")?;
    ui.wait_for("id:weekly-option-13")?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    ui.press("id:weekly-option-13")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:weekly-issue")?;
    ui.wait_for("id:weekly-option-13")?;
    assert!(
        ui.screen()
            .accessibility_state("id:weekly-option-13")?
            .selected
    );
    key(&mut ui, "back")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:weekly-search")?;
    Ok(())
}
