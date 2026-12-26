mod common;
use common::*;

#[test]
fn settings_overlays_replace_cleanly_and_dismiss_visible_surface_on_back() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;

    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-data")?;
    ui.press("id:settings-network")?;
    ui.wait_for("id:network-settings")?;
    ui.press("id:settings-proxy")?;
    ui.wait_for("id:choice-panel")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("id:settings-proxy-input")?;
    assert!(ui.screen().id("id:choice-panel").is_err());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings-proxy-input").is_err());
    assert!(ui.screen().id("id:choice-panel").is_err());
    ui.wait_for("id:network-settings")?;

    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings-query").is_err());
    ui.wait_for("id:network-settings")?;

    ui.press("id:settings-content")?;
    ui.press("id:settings-blacklist")?;
    ui.wait_for("id:blacklist-settings")?;
    ui.press("id:settings-hide-add")?;
    ui.wait_for("id:settings-block-uid")?;
    ui.type_text("id:settings-block-uid", "12345")?;
    ui.submit("id:settings-block-uid")?;
    ui.wait_for("id:settings-confirm-block")?;
    assert!(ui.screen().id("id:settings-block-uid").is_err());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings-confirm-block").is_err());
    assert!(ui.screen().id("id:settings-block-uid").is_err());
    ui.wait_for("id:blacklist-settings")?;

    ui.press("id:settings-hidden")?;
    ui.wait_for("id:feed-settings")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:feed-settings").is_err());
    ui.wait_for("id:blacklist-settings")?;

    ui.press("id:settings-viewing")?;
    ui.press("id:settings-cat-2")?;
    ui.wait_for("id:settings-comment-rules")?;
    ui.press("id:settings-comment-rules")?;
    ui.wait_for("id:comment-rules")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:comment-rules").is_err());
    ui.wait_for("id:settings-comment-rules")?;

    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-keys")?;
    ui.wait_for("id:settings-key-settings")?;
    ui.press("id:settings-key-settings")?;
    ui.wait_for("id:settings-bind")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings-bind").is_err());
    ui.wait_for("id:settings-key-settings")?;

    ui.press("id:settings-shortcuts")?;
    ui.wait_for("id:keys-help")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:keys-help").is_err());
    ui.wait_for("id:settings-shortcuts")?;

    ui.press("id:settings-account")?;
    ui.wait_for("id:settings-manage-accounts")?;
    ui.press("id:settings-manage-accounts")?;
    ui.wait_for("id:account-back")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:account-back").is_err());
    ui.wait_for("id:settings-manage-accounts")?;

    Ok(())
}
