mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn mine_fits_a_narrow_window_and_restores_keyboard_focus() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })
    .map_err(|e| e.to_string())?;

    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    expect(&mut ui, "id:mine-history")?;
    expect(&mut ui, "id:mine-account")?;
    let account = ui.screen().layout("id:mine-account")?.ok_or("account")?;
    assert!(account.bounds.size.height.0 >= 60.);
    expect(&mut ui, "id:mine-cloud")?;
    let mut widths = Vec::new();
    for id in [
        "id:mine-downloads",
        "id:mine-history",
        "id:mine-favorites",
        "id:mine-later",
    ] {
        let layout = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!layout.hidden && !layout.clipped);
        widths.push(layout.bounds.size.width.0);
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() <= 1.));
    key(&mut ui, "down")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:library-section-0")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-history")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:library-section-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:library-section-1")?
            .selected
    );
    key(&mut ui, "back")?;
    ui.press("id:mine-account")?;
    expect(&mut ui, "id:account-back")?;
    expect(&mut ui, "id:account-refresh")?;
    expect(&mut ui, "text:扫码登录")?;
    assert!(!ui.shows("取消扫码登录"));
    key(&mut ui, "up")?;
    key(&mut ui, "right")?;
    assert!(
        ui.screen()
            .accessibility_state("id:account-refresh")?
            .selected
    );
    key(&mut ui, "left")?;
    key(&mut ui, "ok")?;
    ui.press("id:mine-later")?;
    ui.press("id:library-filters")?;
    expect(&mut ui, "text:仅显示未看完")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:稍后再看 · 未看完")?;
    key(&mut ui, "back")?;
    ui.press("id:mine-downloads")?;
    expect(&mut ui, "id:downloads-search")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-history")?;
    Ok(())
}
