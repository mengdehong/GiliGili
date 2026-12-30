use crate::common::*;

#[test]
fn tv_live_toolbar_dpad_and_back_restoration() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(true, false, true, true, Some(540))?;
    expect(&mut ui, "id:rail-live")?;
    ui.press("id:rail-live")?;
    expect(&mut ui, "id:channel-option-0")?;
    expect(&mut ui, "id:channel-option-1")?;
    assert!(ui.screen().id("id:channel-option-2").is_err());
    assert!(ui.shows("推荐") && ui.shows("全部分区"));
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    assert!(ui.screen().id("id:live-heading").is_err());
    assert!(ui.screen().id("id:live-open").is_err());
    assert!(ui.screen().id("id:areas-open").is_err());
    expect(&mut ui, "id:search-open")?;
    expect(&mut ui, "id:refresh")?;
    expect(&mut ui, "id:recording-mode")?;

    ui.press("id:rail-live")?;
    assert!(ui.screen().id("id:choices").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );

    key(&mut ui, "up")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    key(&mut ui, "right")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:live-area-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );

    ui.press("id:rail-home")?;
    expect(&mut ui, "id:home-tab-0")?;
    ui.press("id:rail-live")?;
    expect(&mut ui, "id:live-area-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );

    key(&mut ui, "up")?;
    key(&mut ui, "up")?;
    key(&mut ui, "left")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    key(&mut ui, "left")?;
    key(&mut ui, "left")?;
    assert!(ui.shows("首页") && ui.shows("直播"));
    key(&mut ui, "right")?;
    assert!(!ui.shows("首页"));
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-back")?
            .selected
    );

    key(&mut ui, "back")?;
    expect(&mut ui, "id:home-tab-0")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:channel-option-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-1")?
            .selected
    );
    key(&mut ui, "back")?;
    expect(&mut ui, "id:channel-option-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:channel-option-0")?
            .selected
    );
    Ok(())
}
