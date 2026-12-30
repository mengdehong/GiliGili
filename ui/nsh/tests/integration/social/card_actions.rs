use crate::common::*;

#[test]
fn empty_tablet_history_has_no_card_share_target() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, false, Some(800))?;
    ui.wait_for("id:rail-account")?;
    ui.press("id:rail-account")?;
    ui.wait_for("id:mine-history")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:grid-empty")?;
    ui.set_clipboard(Some("unchanged".into()));
    key(&mut ui, "menu")?;
    assert!(ui.screen().id("id:card-actions").is_err());
    assert_eq!(ui.screen().clipboard(), Some("unchanged"));
    Ok(())
}
