use crate::common::*;

#[test]
fn guests_reach_the_main_account_without_seeing_unavailable_preferences() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-account")?;
    ui.press("id:settings-account")?;
    ui.wait_for("id:settings-space-privacy")?;
    ui.wait_for("id:settings-badge-private")?;
    ui.wait_for("id:settings-badge-like")?;
    let badges_label = ui
        .screen()
        .layout("text:未读红点标记")?
        .ok_or("badges label")?
        .bounds;
    let private_chip = ui
        .screen()
        .layout("id:settings-badge-private")?
        .ok_or("private chip")?
        .bounds;
    assert!(
        private_chip.origin.x.0 > badges_label.origin.x.0 + badges_label.size.width.0,
        "badge pills should sit inline to the right of the label on wide tablet"
    );
    let label = ui
        .screen()
        .layout("id:settings-badge-private >> text:私信")?
        .ok_or("private label")?
        .bounds;
    assert!((label.center().x.0 - private_chip.center().x.0).abs() <= 1.);
    let like = ui
        .screen()
        .layout("id:settings-badge-like")?
        .ok_or("like chip")?
        .bounds;
    ui.press("id:settings-badge-like")?;
    ui.wait_for("text:已保存")?;
    assert_eq!(
        ui.screen()
            .layout("id:settings-badge-like")?
            .ok_or("like chip")?
            .bounds,
        like
    );
    let saved = mobile_client::load_preferences().map_err(|_| "badge settings")?;
    assert!(
        !saved.badges.like && saved.badges.private && saved.badges.reply && saved.badges.system
    );
    assert_eq!(
        ui.screen()
            .accessibility_state("id:settings-badge-like")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    ui.press("id:settings-space-privacy")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    ui.press("id:settings-inbox")?;
    ui.wait_for("id:settings-inbox-refresh >> text:登录主账号")?;
    assert!(ui.screen().id("id:settings-inbox-alerts").is_err());
    ui.press("id:settings-inbox-refresh")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-message-words")?;
    ui.press("id:settings-message-words")?;
    ui.wait_for("id:settings-words-refresh >> text:登录主账号")?;
    assert!(ui.screen().id("id:settings-inbox-add").is_err());
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "私信")?;
    ui.wait_for("id:find-settings-badges")?;
    assert!(ui.screen().id("id:find-settings-badge-private").is_err());
    ui.press("id:find-settings-badges")?;
    ui.wait_for("id:settings-badge-private")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "私信提醒")?;
    ui.wait_for("id:find-settings-inbox-alerts")?;
    ui.press("id:find-settings-inbox-alerts")?;
    ui.wait_for("id:settings-inbox-refresh >> text:登录主账号")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:account-back")?;
    Ok(())
}
