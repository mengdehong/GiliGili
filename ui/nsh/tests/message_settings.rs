mod common;
use common::*;

#[test]
fn guests_reach_the_main_account_without_seeing_unavailable_preferences() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-account")?;
    ui.press("id:settings-account")?;
    ui.wait_for("id:settings-space-privacy")?;
    ui.press("id:settings-badges")?;
    ui.wait_for("id:badge-settings")?;
    ui.press("id:settings-badge-like")?;
    ui.wait_for("text:已保存")?;
    let saved = mobile_client::preferences::Preferences::load().map_err(|_| "badge settings")?;
    assert!(!saved.badges.like && saved.badges.reply && saved.badges.system);
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-badges >> text:已开启 3 项")?;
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
    ui.type_text("id:settings-query", "私信提醒")?;
    ui.wait_for("id:find-settings-inbox-alerts")?;
    ui.press("id:find-settings-inbox-alerts")?;
    ui.wait_for("id:settings-inbox-refresh >> text:登录主账号")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:account-back")?;
    Ok(())
}
